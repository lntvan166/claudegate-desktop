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
use std::path::Path;

use claudegate_core::gitlog::status::{parse_status, Stage, StatusEntry, STATUS_ARGS, UNTRACKED_LIMIT};
use claudegate_core::gitlog::{is_sha, par_map_limit, FileStatus, Repo};
use serde::{Deserialize, Serialize};

use crate::gitlog::{channel, file_view_of, status_word, tree_path_ok, FileView, GitLog, GitLogState, RunError, Tag, MAX_FILE, NO_FSMONITOR, STALE};

/// The channel the Uncommitted side's queries run on.
pub const CHANNEL: &str = "uncommitted";
/// Status reads running at once at most, so the log's paging keeps its slots.
pub const STATUS_AT_ONCE: usize = 8;

/// How many status reads one sweep may run at once: the caller's `limit` clamped to
/// `1..=STATUS_AT_ONCE`, [`STATUS_AT_ONCE`] when none is given. A sweep started by window focus
/// while the Commits side shows asks for fewer, so it leaves the pool to log paging.
pub fn status_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(STATUS_AT_ONCE).clamp(1, STATUS_AT_ONCE)
}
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
    /// The read failed because the checkout's folder is gone (a stale worktree `git worktree
    /// prune` would clean up). `error` still says what happened.
    pub gone: bool,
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
        self.uncommitted_limited(window, query_id, repos, STATUS_AT_ONCE)
    }

    /// [`Self::uncommitted`] running at most `at_once` status reads at a time (clamped to
    /// `1..=STATUS_AT_ONCE`).
    pub fn uncommitted_limited(&self, window: &str, query_id: u64, repos: &[String], at_once: usize) -> Result<UncommittedView, String> {
        let at_once = status_limit(Some(at_once));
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
        let reads = par_map_limit(&jobs, at_once, |&(ri, ci)| {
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
                gone: !Path::new(&c.path).is_dir(),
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
                        gone: false,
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
    /// `submodule` is the row's flag: it only picks how a side with no object here is shown (a
    /// submodule's commit, else missing), so it needs no checking.
    pub fn uncommitted_file(&self, repo: &str, checkout: &str, path: &str, side: UncommittedSide, submodule: bool) -> Result<FileView, String> {
        if !tree_path_ok(path) {
            return Err(BAD_PATH.into());
        }
        let cwd = self.checkout_of(repo, checkout)?;
        let spec = match side {
            UncommittedSide::Head => format!("HEAD:{path}"),
            // Stage 0 spelled out: `:<path>` would read a leading `1:` as a stage number.
            UncommittedSide::Index => format!(":0:{path}"),
            UncommittedSide::Worktree => return worktree_view(&cwd, path),
        };
        match self.blob_view(&cwd, &spec)? {
            // Only a submodule row: a blob missing from a partial clone stays missing.
            FileView::Missing if submodule => self.gitlink_view(&cwd, &spec),
            v => Ok(v),
        }
    }

    /// A name with no object behind it in this repository may be a submodule: its entry is the
    /// submodule's commit, which lives in the submodule's own repository. Shown as `git diff`
    /// shows it (`Subproject commit <sha>`); anything else is missing.
    fn gitlink_view(&self, cwd: &Path, spec: &str) -> Result<FileView, String> {
        let args = [NO_FSMONITOR[0], NO_FSMONITOR[1], "rev-parse", "--verify", "--quiet", spec];
        match self.runner.text(None, cwd, &args) {
            Ok(out) if is_sha(out.trim()) => Ok(FileView::Text(format!("Subproject commit {}\n", out.trim()))),
            Ok(_) | Err(RunError::Failed(_)) => Ok(FileView::Missing),
            Err(e) => Err(e.reason()),
        }
    }
}

/// The working-tree side of `path` in the checkout at `root`, as git would store it: a symlink is
/// its target text and is never followed, a path through a symlinked folder is refused, and
/// anything that is not a regular file (a folder, FIFO, socket or device) reads as missing
/// without ever being opened for reading. A file over `MAX_FILE` is `TooLarge`, never read.
pub fn worktree_view(root: &Path, path: &str) -> Result<FileView, String> {
    if !tree_path_ok(path) {
        return Err(BAD_PATH.into());
    }
    let fail = |e: std::io::Error| format!("Couldn't read {path}: {e}");
    match read_in(root, path) {
        Ok(v) => Ok(v),
        Err(Walk::Missing) => Ok(FileView::Missing),
        Err(Walk::Outside) => Err(OUTSIDE.into()),
        Err(Walk::Io(e)) => Err(fail(e)),
    }
}

/// Why a working-tree read stopped.
enum Walk {
    /// Nothing there (`ENOENT`, or a parent that is a file).
    Missing,
    /// A parent folder is a symlink.
    Outside,
    /// Anything else (`EACCES`, `EIO`, …): an error, not an answer.
    Io(std::io::Error),
}

/// The bytes of a regular file, `TooLarge` past `MAX_FILE`.
fn read_capped(mut file: std::fs::File) -> Result<FileView, Walk> {
    let meta = file.metadata().map_err(Walk::Io)?;
    // Checked on the open file: it may have been swapped for a FIFO or a folder since.
    if !meta.is_file() {
        return Err(Walk::Missing);
    }
    if meta.len() > MAX_FILE {
        return Ok(FileView::TooLarge(meta.len()));
    }
    let mut bytes = Vec::new();
    (&mut file).take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(Walk::Io)?;
    if bytes.len() as u64 > MAX_FILE {
        return Ok(FileView::TooLarge(meta.len().max(bytes.len() as u64)));
    }
    Ok(file_view_of(bytes))
}

/// An `openat` walk: each parent is opened relative to the one before with `O_NOFOLLOW`, so no
/// symlink swapped in at any moment is ever followed, and the file is opened relative to its own
/// folder.
#[cfg(unix)]
fn read_in(root: &Path, path: &str) -> Result<FileView, Walk> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let c = |b: &[u8]| CString::new(b).map_err(|_| Walk::Missing);
    let last = std::io::Error::last_os_error;
    let owned = |fd: libc::c_int| if fd < 0 { Err(last()) } else { Ok(unsafe { OwnedFd::from_raw_fd(fd) }) };
    let errno = |e: &std::io::Error| e.raw_os_error().unwrap_or(0);
    // SAFETY (every libc call below): each path is a live NUL-terminated `CString` and each fd a
    // live `OwnedFd`; every fd opened here is owned at once by an `OwnedFd`, and every flag only reads.
    let root_c = c(root.as_os_str().as_bytes())?;
    let mut dir = owned(unsafe { libc::open(root_c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) }).map_err(|e| match errno(&e) {
        libc::ENOENT | libc::ENOTDIR => Walk::Missing,
        _ => Walk::Io(e),
    })?;
    let parts: Vec<&str> = path.split('/').collect();
    let (name, parents) = parts.split_last().ok_or(Walk::Missing)?;
    let lstat = |dir: &OwnedFd, n: &CString| -> std::io::Result<libc::stat> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstatat(dir.as_raw_fd(), n.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } < 0 {
            return Err(last());
        }
        Ok(st)
    };
    let is = |st: &libc::stat, kind: libc::mode_t| st.st_mode & libc::S_IFMT == kind;
    for p in parents {
        let pc = c(p.as_bytes())?;
        dir = match owned(unsafe { libc::openat(dir.as_raw_fd(), pc.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) }) {
            Ok(fd) => fd,
            Err(e) if errno(&e) == libc::ELOOP => return Err(Walk::Outside),
            Err(e) if errno(&e) == libc::ENOENT => return Err(Walk::Missing),
            // Some systems answer a symlink under O_DIRECTORY with ENOTDIR: look before calling it missing.
            Err(e) if errno(&e) == libc::ENOTDIR => return Err(if lstat(&dir, &pc).is_ok_and(|st| is(&st, libc::S_IFLNK)) { Walk::Outside } else { Walk::Missing }),
            Err(e) => return Err(Walk::Io(e)),
        };
    }
    let nc = c(name.as_bytes())?;
    let st = lstat(&dir, &nc).map_err(|e| match errno(&e) {
        libc::ENOENT | libc::ENOTDIR => Walk::Missing,
        _ => Walk::Io(e),
    })?;
    if is(&st, libc::S_IFLNK) {
        let mut buf = vec![0u8; (st.st_size.max(0) as usize).max(255) + 1];
        loop {
            let n = unsafe { libc::readlinkat(dir.as_raw_fd(), nc.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
            if n < 0 {
                let e = last();
                return Err(if errno(&e) == libc::ENOENT { Walk::Missing } else { Walk::Io(e) });
            }
            if (n as usize) < buf.len() {
                buf.truncate(n as usize);
                return Ok(FileView::Text(String::from_utf8_lossy(&buf).into_owned()));
            }
            // Grew since the stat: try again with room to spare, up to far past any PATH_MAX.
            if buf.len() >= 1 << 20 {
                return Err(Walk::Io(std::io::Error::other("link target too long")));
            }
            buf.resize(buf.len() * 2, 0);
        }
    }
    if !is(&st, libc::S_IFREG) {
        return Err(Walk::Missing);
    }
    if st.st_size as u64 > MAX_FILE {
        return Ok(FileView::TooLarge(st.st_size as u64));
    }
    let fd = owned(unsafe { libc::openat(dir.as_raw_fd(), nc.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) }).map_err(|e| match errno(&e) {
        // Removed, or swapped for a symlink, since the stat.
        libc::ENOENT | libc::ELOOP => Walk::Missing,
        _ => Walk::Io(e),
    })?;
    read_capped(std::fs::File::from(fd))
}

/// Without `openat`: the same checks, one path at a time.
#[cfg(not(unix))]
fn read_in(root: &Path, path: &str) -> Result<FileView, Walk> {
    let not_found = |e: std::io::Error| if e.kind() == std::io::ErrorKind::NotFound { Walk::Missing } else { Walk::Io(e) };
    let mut dir = root.to_path_buf();
    let parts: Vec<&str> = path.split('/').collect();
    let (name, parents) = parts.split_last().ok_or(Walk::Missing)?;
    for p in parents {
        dir.push(p);
        let m = std::fs::symlink_metadata(&dir).map_err(not_found)?;
        if m.file_type().is_symlink() {
            return Err(Walk::Outside);
        }
        if !m.is_dir() {
            return Err(Walk::Missing);
        }
    }
    let full = dir.join(name);
    let m = std::fs::symlink_metadata(&full).map_err(not_found)?;
    if m.file_type().is_symlink() {
        let t = std::fs::read_link(&full).map_err(not_found)?;
        return Ok(FileView::Text(t.to_string_lossy().into_owned()));
    }
    if !m.is_file() {
        return Err(Walk::Missing);
    }
    if m.len() > MAX_FILE {
        return Ok(FileView::TooLarge(m.len()));
    }
    read_capped(std::fs::File::open(&full).map_err(not_found)?)
}

// ---------------------------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------------------------

/// Every ticked repository's checkouts with uncommitted files.
#[tauri::command]
/// `limit` caps the status reads run at once (1..=[`STATUS_AT_ONCE`], default [`STATUS_AT_ONCE`]).
pub async fn gitlog_uncommitted(
    query_id: u64,
    repos: Vec<String>,
    limit: Option<usize>,
    window: tauri::Window,
    state: tauri::State<'_, GitLogState>,
) -> Result<UncommittedView, String> {
    let gl = state.inner().0.clone();
    let label = window.label().to_string();
    crate::commands::blocking(move || {
        // Asked for before the list was ever loaded: discover first, as a page does.
        if !gl.loaded() {
            let (roots, depth, exclude) = crate::gitlog::workspace_scan(&crate::config::config_path(), &claudegate_core::paths::claudegate_home());
            gl.repos_for(&roots, depth, &exclude, false);
        }
        gl.uncommitted_limited(&label, query_id, &repos, status_limit(limit))
    })
    .await?
}

/// One side (`head`, `index` or `worktree`) of an uncommitted file of one checkout.
#[tauri::command]
pub async fn gitlog_uncommitted_file(
    repo: String,
    checkout: String,
    path: String,
    side: UncommittedSide,
    submodule: Option<bool>,
    state: tauri::State<'_, GitLogState>,
) -> Result<FileView, String> {
    let gl = state.inner().0.clone();
    crate::commands::blocking(move || gl.uncommitted_file(&repo, &checkout, &path, side, submodule.unwrap_or(false))).await?
}
