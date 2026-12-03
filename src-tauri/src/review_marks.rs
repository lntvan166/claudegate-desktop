//! The git mark on each Review row (Pending, Accepted, Rejected): is the file's current content
//! committed? The rules are pure, in `claudegate_core::gitlog::mark`; this runs the reads.
//!
//! - **Inputs.** Only the app's own data: the project must be a registered root, its scopes are
//!   computed here as the Review loads them, and a path is kept only when one of those scopes'
//!   sessions holds it (pending, accepted or rejected) and it lies inside that scope. Anything
//!   else from the webview is dropped before a single git process starts.
//! - **Reads.** Per folder, `rev-parse --show-toplevel --show-prefix` (cached for this refresh);
//!   per repository, `git status --porcelain=v2 -z` ([`STATUS_ARGS`]) limited to its paths, then
//!   `ls-files -z` for the paths status did not list and that exist on disk. Paths go after `--`
//!   as `:(literal)…`, chunked under [`ARGV_BUDGET`].
//! - **Read-only.** Optional locks off and fsmonitor off on every call that may load the index,
//!   so neither the index nor anything in `.git` is written and no `index.lock` is taken.
//! - **Pool.** Tagged on the window's own `reviewmark` channel ([`CHANNEL`]), in the Paging share,
//!   at most [`MARKS_AT_ONCE`] at a time: a newer refresh kills the older one's children, never
//!   the Git log's paging.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use claudegate_core::gitlog::mark::{chunks, inside_scope, literal, mark_of, parse_ls_files, parse_toplevel, repo_rel, seen_by_path, Mark, Seen, ARGV_BUDGET};
use claudegate_core::gitlog::par_map_limit;
use claudegate_core::gitlog::status::{parse_status, STATUS_ARGS};
use claudegate_core::model::parse_session;
use claudegate_core::paths::session_file_for;
use serde::Serialize;

use crate::gitlog::{channel, GitLog, RunError, Tag, STALE};

/// The channel the Review marks run on.
pub const CHANNEL: &str = "reviewmark";
/// git reads running at once at most, so the Git log keeps most of the pool.
pub const MARKS_AT_ONCE: usize = 4;
/// Global options for a read that loads the index: no optional locks, no fsmonitor.
const READ_ONLY: [&str; 3] = ["--no-optional-locks", "-c", "core.fsmonitor=false"];
/// In front of every read: no hook can run, whatever the repository configures.
const NO_HOOKS: [&str; 2] = ["-c", "core.hooksPath=/dev/null"];
pub const UNKNOWN_PROJECT: &str = "Unknown project; refresh the list";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathMarkView {
    /// The row's path, exactly as the session stores it.
    pub path: String,
    pub mark: Mark,
    /// The repository's root folder.
    pub repo: String,
    /// The repository's HEAD; `None` before its first commit.
    pub head: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewMarksView {
    pub query_id: u64,
    /// Only paths with a mark; a path outside any repository is left out.
    pub marks: Vec<PathMarkView>,
    /// Paths whose repository could not be read this time: the UI keeps what it showed for them.
    pub unknown: Vec<String>,
}

type PathSet = std::sync::Arc<HashSet<String>>;

/// The paths of each session file, by its path, while its `(mtime, len)` is unchanged: a busy
/// session is multi-MB and the Review just parsed it.
static SESSION_PATHS: Mutex<Option<HashMap<PathBuf, (SystemTime, u64, PathSet)>>> = Mutex::new(None);

/// The paths one session file holds: pending keys, accepted and rejected paths. Empty when it
/// cannot be read.
fn paths_of_session(file: &Path) -> PathSet {
    let Ok(meta) = std::fs::metadata(file) else { return Default::default() };
    let stamp = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
    if let Some((_, _, set)) = SESSION_PATHS.lock().ok().and_then(|c| c.as_ref()?.get(file).filter(|(m, l, _)| (*m, *l) == stamp).cloned()) {
        return set;
    }
    let mut out = HashSet::new();
    if let Ok(bytes) = std::fs::read(file) {
        if let Ok((session, _)) = parse_session(&String::from_utf8_lossy(&bytes)) {
            out.extend(session.files.into_keys());
            out.extend(session.accepted.into_iter().map(|r| r.path));
            out.extend(session.rejected.into_values().map(|r| r.path));
        }
    }
    let set: PathSet = std::sync::Arc::new(out);
    if let Ok(mut c) = SESSION_PATHS.lock() {
        c.get_or_insert_with(Default::default).insert(file.to_path_buf(), (stamp.0, stamp.1, set.clone()));
    }
    set
}

/// Every path the sessions of `scopes` hold. A session that cannot be read adds nothing.
pub fn session_paths(home: &Path, scopes: &[PathBuf]) -> HashSet<String> {
    let mut out = HashSet::new();
    for s in scopes {
        out.extend(paths_of_session(&session_file_for(home, s)).iter().cloned());
    }
    out
}

/// The requested paths that are the app's own: held by a session (`known`) and inside one of
/// `scopes`, without repeats, in request order.
pub fn known_paths(requested: &[String], scopes: &[PathBuf], known: &HashSet<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    requested
        .iter()
        .filter(|p| known.contains(*p) && scopes.iter().any(|s| inside_scope(Path::new(p), s)) && seen.insert((*p).clone()))
        .cloned()
        .collect()
}

/// Where a path's git reads start: its nearest existing folder inside its scope (whose canonical
/// form must lie inside the canonical scope: a symlinked folder pointing out of it is refused), and the
/// names below that folder. `None` for a path in `.git`, a scope that is gone, or a name that is
/// not UTF-8.
fn anchor(path: &Path, scopes: &[PathBuf]) -> Option<(PathBuf, Vec<String>)> {
    let scope = scopes.iter().filter(|s| inside_scope(path, s)).max_by_key(|s| s.components().count())?;
    if path.components().any(|c| c == Component::Normal(std::ffi::OsStr::new(".git"))) {
        return None;
    }
    let mut dir = path.parent()?;
    while !dir.is_dir() {
        if dir == scope.as_path() {
            return None;
        }
        dir = dir.parent()?;
    }
    if !dir.starts_with(scope) {
        return None;
    }
    let rest = path.strip_prefix(dir).ok()?.components().map(|c| c.as_os_str().to_str().map(String::from)).collect::<Option<Vec<_>>>()?;
    let (real_dir, real_scope) = (std::fs::canonicalize(dir).ok()?, std::fs::canonicalize(scope).ok()?);
    if !real_dir.starts_with(&real_scope) {
        return None;
    }
    // The canonical forms only decide; git runs in `dir` as spelled (Windows' canonical form is the
    // verbatim `\\?\C:\…`, which git does not take as a working directory).
    Some((dir.to_path_buf(), rest))
}

/// One repository's reads: its root and the rows (index into the request, path in the repo).
struct RepoJob {
    top: String,
    rows: Vec<(usize, String)>,
}

impl GitLog {
    /// The marks of `paths` (already checked by [`known_paths`]) in the scopes `scopes`. Starts
    /// query `query_id` on the window's `reviewmark` channel, superseding the previous one.
    pub fn review_marks(&self, window: &str, query_id: u64, scopes: &[PathBuf], paths: &[String]) -> Result<ReviewMarksView, String> {
        let tag = Tag { window: channel(window, CHANNEL), query: query_id };
        if !self.runner.set_current(&tag.window, query_id) {
            return Err(STALE.into());
        }
        let cancelled = |e: &RunError| matches!(e, RunError::Cancelled);

        // Repo mapping: one rev-parse per folder for this refresh.
        let anchors: Vec<Option<(PathBuf, Vec<String>)>> = paths.iter().map(|p| anchor(Path::new(p), scopes)).collect();
        let dirs: Vec<PathBuf> = anchors.iter().flatten().map(|(d, _)| d.clone()).collect::<HashSet<_>>().into_iter().collect();
        let tops = par_map_limit(&dirs, MARKS_AT_ONCE, |d| self.runner.text(Some(&tag), d, &[NO_HOOKS[0], NO_HOOKS[1], "rev-parse", "--show-toplevel", "--show-prefix"]));
        let mut where_: HashMap<&Path, (String, String)> = HashMap::new();
        for (d, r) in dirs.iter().zip(tops) {
            match r {
                Ok(out) => {
                    if let Some(tp) = parse_toplevel(&out) {
                        where_.insert(d.as_path(), tp);
                    }
                }
                Err(e) if cancelled(&e) => return Err(STALE.into()),
                // Not in a repository (or git refused the folder): no mark.
                Err(_) => {}
            }
        }
        let mut repos: BTreeMap<String, RepoJob> = BTreeMap::new();
        for (i, a) in anchors.iter().enumerate() {
            let Some((dir, rest)) = a else { continue };
            let Some((top, prefix)) = where_.get(dir.as_path()) else { continue };
            let names: Vec<&str> = rest.iter().map(String::as_str).collect();
            let Some(rel) = repo_rel(prefix, &names) else { continue };
            repos.entry(top.clone()).or_insert_with(|| RepoJob { top: top.clone(), rows: Vec::new() }).rows.push((i, rel));
        }
        let repos: Vec<RepoJob> = repos.into_values().collect();

        // Status, per repository and chunk.
        let status_jobs: Vec<(usize, std::ops::Range<usize>)> = repos
            .iter()
            .enumerate()
            .flat_map(|(ri, r)| {
                let rels: Vec<String> = r.rows.iter().map(|(_, rel)| rel.clone()).collect();
                chunks(&rels, ARGV_BUDGET).into_iter().map(move |c| (ri, c))
            })
            .collect();
        let reads = par_map_limit(&status_jobs, MARKS_AT_ONCE, |(ri, range)| {
            let r = &repos[*ri];
            let specs: Vec<String> = r.rows[range.clone()].iter().map(|(_, rel)| literal(rel)).collect();
            let mut args: Vec<&str> = NO_HOOKS.to_vec();
            args.extend(STATUS_ARGS);
            args.push("--");
            args.extend(specs.iter().map(String::as_str));
            self.runner.run(Some(&tag), Path::new(&r.top), &args).map(|out| parse_status(&String::from_utf8_lossy(&out), usize::MAX))
        });
        let mut seen: Vec<HashMap<String, Seen>> = vec![HashMap::new(); repos.len()];
        let mut heads: Vec<Option<String>> = vec![None; repos.len()];
        let mut failed: Vec<bool> = vec![false; repos.len()];
        for ((ri, _), read) in status_jobs.iter().zip(reads) {
            match read {
                Ok(Ok(st)) => {
                    if st.head.is_some() {
                        heads[*ri] = st.head.clone();
                    }
                    seen[*ri].extend(seen_by_path(&st));
                }
                Err(e) if cancelled(&e) => return Err(STALE.into()),
                Err(_) | Ok(Err(_)) => failed[*ri] = true,
            }
        }

        // Tracked or not: only for paths status did not list that are on disk.
        let on_disk: Vec<bool> = paths.iter().map(|p| std::fs::symlink_metadata(p).is_ok()).collect();
        let asks: Vec<Vec<String>> = repos
            .iter()
            .enumerate()
            .map(|(ri, r)| {
                if failed[ri] {
                    return Vec::new();
                }
                r.rows.iter().filter(|(i, rel)| on_disk[*i] && !seen[ri].contains_key(rel)).map(|(_, rel)| rel.clone()).collect()
            })
            .collect();
        let ls_jobs: Vec<(usize, std::ops::Range<usize>)> = asks.iter().enumerate().flat_map(|(ri, a)| chunks(a, ARGV_BUDGET).into_iter().map(move |c| (ri, c))).collect();
        let lists = par_map_limit(&ls_jobs, MARKS_AT_ONCE, |(ri, range)| {
            let specs: Vec<String> = asks[*ri][range.clone()].iter().map(|rel| literal(rel)).collect();
            let mut args: Vec<&str> = NO_HOOKS.to_vec();
            args.extend(READ_ONLY);
            args.extend(["ls-files", "-z", "-v", "--"]);
            args.extend(specs.iter().map(String::as_str));
            self.runner.run(Some(&tag), Path::new(&repos[*ri].top), &args)
        });
        let mut tracked: Vec<HashSet<String>> = vec![HashSet::new(); repos.len()];
        let mut ls_failed: Vec<HashSet<String>> = vec![HashSet::new(); repos.len()];
        for ((ri, range), out) in ls_jobs.iter().zip(lists) {
            match out {
                Ok(b) => tracked[*ri].extend(parse_ls_files(&String::from_utf8_lossy(&b))),
                Err(e) if cancelled(&e) => return Err(STALE.into()),
                // Unknown this time: never claimed committed, and the UI keeps what it had.
                Err(_) => ls_failed[*ri].extend(asks[*ri][range.clone()].iter().cloned()),
            }
        }

        let mut marks = Vec::new();
        let mut unknown = Vec::new();
        for (ri, r) in repos.iter().enumerate() {
            if failed[ri] {
                unknown.extend(r.rows.iter().map(|(i, _)| paths[*i].clone()));
                continue;
            }
            for (i, rel) in &r.rows {
                if ls_failed[ri].contains(rel) {
                    unknown.push(paths[*i].clone());
                    continue;
                }
                if let Some(mark) = mark_of(seen[ri].get(rel), on_disk[*i], tracked[ri].contains(rel)) {
                    marks.push(PathMarkView { path: paths[*i].clone(), mark, repo: r.top.clone(), head: heads[ri].clone() });
                }
            }
        }
        if !self.runner.is_current(&tag) {
            return Err(STALE.into());
        }
        Ok(ReviewMarksView { query_id, marks, unknown })
    }
}

/// The scopes and known paths of the registered project at `root` (resolved), or why not.
/// `loaded` is the scope list the Review's last load of it found (`commands::scopes_of`); only
/// without one are the scopes worked out again here.
pub fn project_inputs(home: &Path, root: &Path, loaded: Option<Vec<PathBuf>>, max_attached: usize) -> Result<(Vec<PathBuf>, HashSet<String>), String> {
    use claudegate_core::paths::resolve_root;
    let primary = resolve_root(root);
    if !claudegate_core::roots::read_roots(home).iter().any(|r| resolve_root(r) == primary) {
        return Err(UNKNOWN_PROJECT.into());
    }
    let scopes: Vec<PathBuf> = match loaded {
        Some(s) if !s.is_empty() => s,
        _ => claudegate_core::project::review_scopes(home, &primary, max_attached).into_iter().map(|s| s.root).collect(),
    };
    let known = session_paths(home, &scopes);
    Ok((scopes, known))
}

/// The git mark of each requested row of the project at `root`. Paths the project's sessions do
/// not hold are dropped before anything runs.
#[tauri::command]
pub async fn review_git_marks(
    query_id: u64,
    root: String,
    paths: Vec<String>,
    window: tauri::Window,
    state: tauri::State<'_, crate::gitlog::GitLogState>,
) -> Result<ReviewMarksView, String> {
    let gl = state.inner().0.clone();
    let label = window.label().to_string();
    crate::commands::blocking(move || {
        let home = claudegate_core::paths::claudegate_home();
        let primary = claudegate_core::paths::resolve_root(Path::new(&root));
        let loaded = crate::commands::scopes_of(&primary.to_string_lossy());
        let max = if loaded.is_some() { 0 } else { crate::commands::max_attached_for(&crate::config::config_path(), &primary, &crate::commands::ext_sources()) };
        let (scopes, known) = project_inputs(&home, &primary, loaded, max)?;
        let paths = known_paths(&paths, &scopes, &known);
        gl.review_marks(&label, query_id, &scopes, &paths)
    })
    .await?
}
