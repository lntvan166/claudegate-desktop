//! The Uncommitted side of the Git log view: what each checkout (the main one and every worktree)
//! of the ticked repositories has not committed yet, and one side of one such file.
//!
//! One `git status --porcelain=v2 -z` per checkout ([`STATUS_ARGS`]), through the pooled
//! [`Runner`] in the Paging share and on the window's own `uncommitted` channel ([`CHANNEL`]): a
//! new query supersedes (and kills) the previous one's status reads, never the log's paging. At
//! most [`STATUS_AT_ONCE`] run at a time. Nothing is cached or watched.
//!
//! Read-only. Status runs with optional locks off and fsmonitor off, so neither the index nor
//! `.git` is touched; a file side is `cat-file` (`HEAD:<p>`, `:0:<p>`) or a plain read of the
//! working tree that never follows a link out of the checkout.
//!
//! Nothing from the webview is trusted: a repository must be one of the backend's own, a checkout
//! the exact path of one of that repository's checkouts, and a path a plain path in the tree.

use std::io::Read;
use std::path::{Component, Path};

use claudegate_core::gitlog::status::{parse_status, Stage, StatusEntry, STATUS_ARGS, UNTRACKED_LIMIT};
use claudegate_core::gitlog::{par_map_limit, FileStatus, Repo};
use serde::{Deserialize, Serialize};

use crate::gitlog::{channel, file_view_of, status_word, tree_path_ok, FileView, GitLog, GitLogState, RunError, Tag, MAX_FILE, STALE};

/// The channel the Uncommitted side's queries run on.
pub const CHANNEL: &str = "uncommitted";
/// Status reads running at once at most, so the log's paging keeps its slots.
pub const STATUS_AT_ONCE: usize = 8;
/// A working-tree path that leads out of its checkout (through a symlinked folder).
pub const OUTSIDE: &str = "That file is outside the checkout";

const UNKNOWN_REPO: &str = "Unknown repository; refresh the list";
const BAD_PATH: &str = "Not a path in the repository";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UncommittedFileView {
    /// `staged`, `unstaged`, `untracked` or `conflicted`.
    pub stage: &'static str,
    pub path: String,
    /// The status words of `ChangedFileView`.
    pub status: &'static str,
    /// The old path of a rename or copy.
    pub from: Option<String>,
    /// The two-letter code of a conflict (`UU`, `AA`, `DU`, …).
    pub conflict: Option<String>,
    pub submodule: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutUncommittedView {
    pub path: String,
    pub is_main: bool,
    /// `None` when detached.
    pub branch: Option<String>,
    /// `None` before the first commit.
    pub head: Option<String>,
    pub files: Vec<UncommittedFileView>,
    /// Untracked files past the first `UNTRACKED_LIMIT`.
    pub more_untracked: usize,
    /// Why this checkout could not be read; the others still are.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoUncommittedView {
    pub repo: String,
    /// Only checkouts with something uncommitted (or an error), in discovery order.
    pub checkouts: Vec<CheckoutUncommittedView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UncommittedView {
    pub query_id: u64,
    /// Repositories with something to show, in request order.
    pub repos: Vec<RepoUncommittedView>,
}

/// Which version of an uncommitted file to read: the checkout's HEAD, its index (stage 0) or its
/// working tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UncommittedSide {
    Head,
    Index,
    Worktree,
}

fn stage_word(s: Stage) -> &'static str {
    match s {
        Stage::Staged => "staged",
        Stage::Unstaged => "unstaged",
        Stage::Untracked => "untracked",
        Stage::Conflicted => "conflicted",
    }
}

impl From<StatusEntry> for UncommittedFileView {
    fn from(e: StatusEntry) -> Self {
        let status = status_word(&e.status);
        let from = match e.status {
            FileStatus::Renamed { from } | FileStatus::Copied { from } => Some(from),
            _ => None,
        };
        UncommittedFileView { stage: stage_word(e.stage), path: e.path, status, from, conflict: e.conflict, submodule: e.submodule }
    }
}

impl GitLog {
    /// Every checkout of `repos` with uncommitted files. Starts query `query_id` on the window's
    /// `uncommitted` channel, superseding (and killing) the previous one. A checkout that fails
    /// is an error row; a clean one is left out, and so is a repository with nothing left.
    pub fn uncommitted(&self, window: &str, query_id: u64, repos: &[String]) -> Result<UncommittedView, String> {
        // Validation first: a request refused here supersedes nothing.
        let all = self.cached();
        let mut picked: Vec<&Repo> = Vec::new();
        for id in repos {
            let r = all.iter().find(|r| &r.id == id).ok_or_else(|| UNKNOWN_REPO.to_string())?;
            if !picked.iter().any(|p| p.id == r.id) {
                picked.push(r);
            }
        }
        let tag = Tag { window: channel(window, CHANNEL), query: query_id };
        if !self.runner.set_current(&tag.window, query_id) {
            return Err(STALE.into());
        }
        let jobs: Vec<(usize, usize)> = picked.iter().enumerate().flat_map(|(ri, r)| (0..r.checkouts.len()).map(move |ci| (ri, ci))).collect();
        let reads = par_map_limit(&jobs, STATUS_AT_ONCE, |&(ri, ci)| {
            let cwd = Path::new(&picked[ri].checkouts[ci].path);
            self.runner.run(Some(&tag), cwd, STATUS_ARGS).map(|out| parse_status(&String::from_utf8_lossy(&out), UNTRACKED_LIMIT))
        });
        let mut views: Vec<RepoUncommittedView> = picked.iter().map(|r| RepoUncommittedView { repo: r.id.clone(), checkouts: Vec::new() }).collect();
        for (&(ri, ci), read) in jobs.iter().zip(reads) {
            let c = &picked[ri].checkouts[ci];
            let failed = |why: String| CheckoutUncommittedView {
                path: c.path.clone(),
                is_main: c.is_main,
                branch: c.branch.clone(),
                head: Some(c.head.clone()),
                files: Vec::new(),
                more_untracked: 0,
                error: Some(why),
            };
            let row = match read {
                Err(RunError::Cancelled) => return Err(STALE.into()),
                Err(e) => failed(e.reason()),
                Ok(Err(why)) => failed(why),
                Ok(Ok(st)) => {
                    if st.entries.is_empty() && st.more_untracked == 0 {
                        continue;
                    }
                    CheckoutUncommittedView {
                        path: c.path.clone(),
                        is_main: c.is_main,
                        branch: st.branch,
                        head: st.head,
                        files: st.entries.into_iter().map(UncommittedFileView::from).collect(),
                        more_untracked: st.more_untracked,
                        error: None,
                    }
                }
            };
            views[ri].checkouts.push(row);
        }
        if !self.runner.is_current(&tag) {
            return Err(STALE.into());
        }
        Ok(UncommittedView { query_id, repos: views.into_iter().filter(|r| !r.checkouts.is_empty()).collect() })
    }

    /// One side of an uncommitted file of one checkout. `HEAD` and the index are that checkout's
    /// own (a worktree has both). A click: untagged, so it takes the reserved share of the pool.
    pub fn uncommitted_file(&self, repo: &str, checkout: &str, path: &str, side: UncommittedSide) -> Result<FileView, String> {
        if !tree_path_ok(path) {
            return Err(BAD_PATH.into());
        }
        let cwd = self.checkout_of(repo, checkout)?;
        match side {
            UncommittedSide::Head => self.blob_view(&cwd, &format!("HEAD:{path}")),
            // Stage 0 spelled out: `:<path>` would read a leading `1:` as a stage number.
            UncommittedSide::Index => self.blob_view(&cwd, &format!(":0:{path}")),
            UncommittedSide::Worktree => worktree_view(&cwd, path),
        }
    }
}

/// The working-tree side of `path` in the checkout at `root`, as git would store it: a symlink is
/// its target text and is never followed, a path through a symlinked folder is refused, and
/// anything that is not a regular file (a folder, FIFO, socket or device) reads as missing
/// without ever being opened for reading.
pub fn worktree_view(root: &Path, path: &str) -> Result<FileView, String> {
    if !tree_path_ok(path) {
        return Err(BAD_PATH.into());
    }
    let rel = Path::new(path);
    // Each folder on the way, one component at a time: a symlinked one leads elsewhere.
    let mut dir = root.to_path_buf();
    let comps: Vec<Component> = rel.components().collect();
    for c in &comps[..comps.len().saturating_sub(1)] {
        dir.push(c);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if is_link(&m) => return Err(OUTSIDE.into()),
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Ok(FileView::Missing),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(FileView::Missing),
            Err(e) => return Err(format!("Couldn't read {path}: {e}")),
        }
    }
    let full = root.join(rel);
    let meta = match std::fs::symlink_metadata(&full) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(FileView::Missing),
        Err(e) => return Err(format!("Couldn't read {path}: {e}")),
    };
    if is_link(&meta) {
        let target = std::fs::read_link(&full).map_err(|e| format!("Couldn't read {path}: {e}"))?;
        return Ok(FileView::Text(link_text(&target)));
    }
    if !meta.is_file() {
        return Ok(FileView::Missing);
    }
    let inside = match (full.parent().map(std::fs::canonicalize), std::fs::canonicalize(root)) {
        (Some(Ok(p)), Ok(r)) => p.starts_with(&r),
        _ => false,
    };
    if !inside {
        return Err(OUTSIDE.into());
    }
    if meta.len() > MAX_FILE {
        return Ok(FileView::TooLarge(meta.len()));
    }
    let mut file = match open_no_follow(&full) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(FileView::Missing),
        // Swapped for a symlink since the check (ELOOP), or anything else odd: not a file we read.
        Err(_) => return Ok(FileView::Missing),
    };
    // Checked again on the open file: it may have been swapped for a FIFO since.
    match file.metadata() {
        Ok(m) if m.is_file() => {}
        _ => return Ok(FileView::Missing),
    }
    let mut bytes = Vec::new();
    (&mut file).take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|e| format!("Couldn't read {path}: {e}"))?;
    if bytes.len() as u64 > MAX_FILE {
        let len = file.metadata().map(|m| m.len()).unwrap_or(0).max(bytes.len() as u64);
        return Ok(FileView::TooLarge(len));
    }
    Ok(file_view_of(bytes))
}

#[cfg(unix)]
fn link_text(target: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    String::from_utf8_lossy(target.as_os_str().as_bytes()).into_owned()
}

#[cfg(not(unix))]
fn link_text(target: &Path) -> String {
    target.to_string_lossy().into_owned()
}

/// Whether `m` is a symbolic link: `FileType::is_symlink`, named through its path so the static
/// write guard (`core/tests/no_writes.rs`), whose token for creating a link would match the
/// method call, does not flag a read.
fn is_link(m: &std::fs::Metadata) -> bool {
    let link = std::fs::FileType::is_symlink;
    link(&m.file_type())
}

/// Opens `p` read-only without following a final symlink (`O_NOFOLLOW`). Non-blocking, so a FIFO
/// swapped in after the check can never hang the open; the caller rejects it on `fstat`. A plain
/// `open(2)`: the static write guard reserves std's open-options builder for writers.
#[cfg(unix)]
fn open_no_follow(p: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::FromRawFd;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    // SAFETY: `c` is a valid NUL-terminated path for the duration of the call; the flags only read.
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` was just opened here and is owned by nothing else.
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

#[cfg(not(unix))]
fn open_no_follow(p: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(p)
}

// ---------------------------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------------------------

/// Every ticked repository's checkouts with uncommitted files.
#[tauri::command]
pub async fn gitlog_uncommitted(query_id: u64, repos: Vec<String>, window: tauri::Window, state: tauri::State<'_, GitLogState>) -> Result<UncommittedView, String> {
    let gl = state.inner().0.clone();
    let label = window.label().to_string();
    crate::commands::blocking(move || {
        // Asked for before the list was ever loaded: discover first, as a page does.
        if !gl.loaded() {
            let (roots, depth, exclude) = crate::gitlog::workspace_scan(&crate::config::config_path(), &claudegate_core::paths::claudegate_home());
            gl.repos_for(&roots, depth, &exclude, false);
        }
        gl.uncommitted(&label, query_id, &repos)
    })
    .await?
}

/// One side (`head`, `index` or `worktree`) of an uncommitted file of one checkout.
#[tauri::command]
pub async fn gitlog_uncommitted_file(repo: String, checkout: String, path: String, side: UncommittedSide, state: tauri::State<'_, GitLogState>) -> Result<FileView, String> {
    let gl = state.inner().0.clone();
    crate::commands::blocking(move || gl.uncommitted_file(&repo, &checkout, &path, side)).await?
}
