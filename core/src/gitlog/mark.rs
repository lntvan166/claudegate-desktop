//! The git mark on a Review row: whether a reviewed file's current content is committed. Pure:
//! the backend (`src-tauri/src/review_marks.rs`) runs the git reads and hands their output here.
//!
//! - **Repo mapping.** Each displayed file's nearest existing folder is asked once
//!   (`rev-parse --show-toplevel --show-prefix`), so a worktree or a nested repository is its own
//!   repository, and a path outside any repository gets no mark. The prefix git reports, joined
//!   with the rest of the path, is the file's path in that repository: no canonicalising, so a
//!   folder reached through a symlink still maps.
//! - **Committed rule.** A path is committed when `git status` does not list it, it exists on
//!   disk, and the index tracks it plainly (not skip-worktree, not assume-unchanged). Not listed and missing on disk (or not tracked: an ignored
//!   file) is no mark.
use std::collections::HashMap;

use serde::Serialize;

use super::parse::FileStatus;
use super::status::{CheckoutStatus, Stage};

/// The mark a row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    /// Worktree and index equal HEAD for the path.
    Committed,
    /// Changed in the working tree (staged as well, or not), or in a conflict.
    Modified,
    /// Staged, with nothing more in the working tree.
    Staged,
    /// A file git does not track and does not ignore.
    Untracked,
    /// Gone from disk, and the deletion is not committed.
    Deleted,
}

/// What `git status` said about one path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
    pub deleted: bool,
}

/// Every path a status names, by its path in the repository. A rename's old path counts as
/// deleted on the side that carries the rename; a copy's source is unchanged and is left out.
pub fn seen_by_path(st: &CheckoutStatus) -> HashMap<String, Seen> {
    let mut out: HashMap<String, Seen> = HashMap::new();
    for e in &st.entries {
        let s = out.entry(e.path.clone()).or_default();
        match e.stage {
            Stage::Untracked => s.untracked = true,
            Stage::Conflicted => s.unstaged = true,
            Stage::Staged => s.staged = true,
            Stage::Unstaged => s.unstaged = true,
        }
        if e.status == FileStatus::Deleted {
            s.deleted = true;
        }
        if let FileStatus::Renamed { from } = &e.status {
            let f = out.entry(from.clone()).or_default();
            f.deleted = true;
            match e.stage {
                Stage::Staged => f.staged = true,
                _ => f.unstaged = true,
            }
        }
    }
    out
}

/// The committed rule. `seen` is what status said about the path (`None`: not listed),
/// `on_disk` whether anything is at the path, `tracked` whether the index has it (asked only for
/// a path status did not list).
pub fn mark_of(seen: Option<&Seen>, on_disk: bool, tracked: bool) -> Option<Mark> {
    match seen {
        None => (on_disk && tracked).then_some(Mark::Committed),
        Some(s) if s.untracked => Some(Mark::Untracked),
        Some(s) if s.deleted && !on_disk => Some(Mark::Deleted),
        Some(s) if s.unstaged => Some(Mark::Modified),
        Some(s) if s.staged => Some(Mark::Staged),
        Some(_) => None,
    }
}

/// `git rev-parse --show-toplevel --show-prefix`: the repository's root and the folder's path in
/// it (`""` at the root, else ending in `/`). `None` for anything else.
pub fn parse_toplevel(out: &str) -> Option<(String, String)> {
    let mut lines = out.strip_suffix('\n').unwrap_or(out).split('\n');
    let top = lines.next().filter(|t| !t.is_empty())?.to_string();
    let prefix = lines.next().unwrap_or("").to_string();
    if lines.next().is_some() || (!prefix.is_empty() && !prefix.ends_with('/')) {
        return None;
    }
    Some((top, prefix))
}

/// A file's path in its repository: the folder's `prefix` (from [`parse_toplevel`]) and the
/// names below that folder. `None` when there is no name, or one that is not a plain name.
pub fn repo_rel(prefix: &str, rest: &[&str]) -> Option<String> {
    if rest.is_empty() || rest.iter().any(|n| n.is_empty() || *n == "." || *n == ".." || n.contains('/') || n.contains('\0')) {
        return None;
    }
    if prefix.split('/').any(|n| n == "." || n == "..") || prefix.starts_with('/') {
        return None;
    }
    Some(format!("{prefix}{}", rest.join("/")))
}

/// A path for git, after `--`, matched exactly: glob characters and a leading dash are plain.
pub fn literal(rel: &str) -> String {
    format!(":(literal){rel}")
}

/// Argument bytes one git call may carry in paths: far under every platform's command-line limit
/// (32 767 UTF-16 units on Windows, the smallest).
pub const ARGV_BUDGET: usize = 16_000;

/// `rels` cut into runs whose literal pathspecs stay within `budget` bytes, in order; one path
/// that is over the budget on its own is a run of its own.
pub fn chunks(rels: &[String], budget: usize) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (i, r) in rels.iter().enumerate() {
        let n = literal(r).len() + 1;
        if i > start && used + n > budget {
            out.push(start..i);
            start = i;
            used = 0;
        }
        used += n;
    }
    if start < rels.len() {
        out.push(start..rels.len());
    }
    out
}

/// `git ls-files -z -v` output: the paths tracked plainly (tag `H`). A skip-worktree entry (`S`)
/// or an assume-unchanged one (a lowercase tag) is left out: status does not look at its working
/// tree file, so whether it is committed is unknown, and it gets no mark.
pub fn parse_ls_files(out: &str) -> std::collections::HashSet<String> {
    out.split('\0').filter_map(|r| r.strip_prefix("H ")).filter(|p| !p.is_empty()).map(String::from).collect()
}

/// Whether `path` lies inside `scope` (or is it), by whole components, with no `.` or `..`
/// anywhere: an absolute path as the session stores it.
pub fn inside_scope(path: &std::path::Path, scope: &std::path::Path) -> bool {
    use std::path::Component;
    let plain = |p: &std::path::Path| p.is_absolute() && p.components().all(|c| !matches!(c, Component::CurDir | Component::ParentDir));
    plain(path) && plain(scope) && path.starts_with(scope)
}
