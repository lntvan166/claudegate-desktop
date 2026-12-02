//! Switching to a newer `.deb` installed outside the app (by apt, by hand or with the copied
//! command): on window focus, at most once every 10 s, the UI asks `switch_check`. It compares the
//! file at the starting binary's path with the one recorded at startup; only when that file changed
//! does it ask dpkg which `claude-gate` version is installed. A strictly newer version, not already
//! switched to once, is offered; the UI waits until the user is idle and calls `switch_now`, which
//! checks everything again, records the version (the loop guard) and the view and project to reopen
//! on in the app's own config.json, and restarts.
//!
//! Only for a `.deb` install (`update::this_install_is_deb`): an AppImage and macOS restart
//! themselves after the updater, and a hand-copied binary has no dpkg version to trust. Nothing
//! runs in the background, and nothing under the ClaudeGate home is written.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::AppHandle;

use crate::deb_update;

/// At most one check every this long, however often the window gains focus.
pub const CHECK_EVERY: Duration = Duration::from_secs(10);

/// What identifies the file at a path: replacing it (dpkg writes a new file and renames it over
/// the old) changes the inode, and rewriting it in place changes the mtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileId {
    pub dev: u64,
    pub ino: u64,
    pub mtime_ns: i128,
}

#[cfg(unix)]
pub fn file_id(path: &Path) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path).ok()?;
    Some(FileId { dev: m.dev(), ino: m.ino(), mtime_ns: m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128 })
}

#[cfg(not(unix))]
pub fn file_id(_path: &Path) -> Option<FileId> {
    None
}

/// The binary at the starting path is not the one this process started from. No baseline means no
/// switch; a path that cannot be read right now (an install in progress) is "not yet", not changed.
pub fn binary_changed(at_start: Option<FileId>, now: Option<FileId>) -> bool {
    matches!((at_start, now), (Some(a), Some(b)) if a != b)
}

/// `MAJOR.MINOR.PATCH` as numbers, only for a strict version (`deb_update::valid_version`).
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = deb_update::valid_version(v.trim()).ok()?;
    let mut it = v.split('.').map(|p| p.parse::<u64>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

/// `installed` is strictly newer than `running`. Anything that is not a strict version (a dpkg
/// revision, nothing at all) is never newer.
pub fn is_newer(installed: &str, running: &str) -> bool {
    matches!((parse_version(installed), parse_version(running)), (Some(i), Some(r)) if i > r)
}

/// Switch to `installed`: newer than `running`, and not the version a switch already went to once.
/// The second rule is the loop guard: a restart that lands on the same old version again (the new
/// binary is not where the restart looked, say) must not restart again, and again.
pub fn should_switch(running: &str, installed: &str, attempted: Option<&str>) -> bool {
    is_newer(installed, running) && attempted.map(str::trim) != Some(installed.trim())
}

/// A check may run now: none before, or the last one at least `every` ago.
pub fn check_due(last: Option<Instant>, now: Instant, every: Duration) -> bool {
    last.is_none_or(|l| now.saturating_duration_since(l) >= every)
}

/// The view a switch reopens on; anything else from the webview is refused.
pub fn valid_view(view: &str) -> Result<&str, String> {
    match view {
        "review" | "gitlog" => Ok(view),
        _ => Err(format!("Unknown view: {view:?}")),
    }
}

/// `dpkg-query -W -f='${db:Status-Abbrev}\t${Version}'` printed `out`: the version, only when the
/// package is fully installed (`ii`). Half-installed, unpacked or removed states give nothing.
pub fn installed_from_dpkg(out: &str) -> Option<String> {
    let (status, version) = out.split_once('\t')?;
    (status.trim() == "ii").then(|| version.trim().to_string()).filter(|v| !v.is_empty())
}

/// The loop guard `attempted` still guards something: it is newer than the running version. Once
/// the app runs that version (or a later one) it is dropped.
pub fn keep_attempted(attempted: &str, running: &str) -> bool {
    is_newer(attempted, running)
}

/// A hand-off older than this is ignored: it belongs to a restart that happened long ago.
pub const HANDOFF_MAX_AGE_MS: i64 = 2 * 60 * 1000;

/// The hand-off was written within `HANDOFF_MAX_AGE_MS` (allowing the clock 5 s of slack the other
/// way). One without a time is ignored.
pub fn handoff_fresh(at_ms: Option<i64>, now_ms: i64) -> bool {
    at_ms.is_some_and(|at| at <= now_ms + 5_000 && now_ms.saturating_sub(at) <= HANDOFF_MAX_AGE_MS)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The longest project path kept for the hand-off (a path, not a payload).
pub const MAX_PROJECT_LEN: usize = 4096;

/// The project to reopen on: an absolute path of sane length, else none.
pub fn handoff_project(project: Option<&str>) -> Option<&str> {
    project.filter(|p| !p.is_empty() && p.len() <= MAX_PROJECT_LEN && !p.contains('\0') && Path::new(p).is_absolute())
}

// ---------------------------------------------------------------------------------------------

/// The starting binary's identity, recorded once at startup (`remember_start`).
static START_ID: Mutex<Option<FileId>> = Mutex::new(None);
static LAST_CHECK: Mutex<Option<Instant>> = Mutex::new(None);

/// The path Tauri cached at startup, the one `restart` relaunches.
fn starting_binary() -> Option<std::path::PathBuf> {
    tauri::utils::platform::current_exe().ok()
}

/// Records the starting binary's identity. Called from `setup`, before anything can replace it.
pub fn remember_start() {
    if let Some(id) = starting_binary().as_deref().and_then(file_id) {
        *START_ID.lock().unwrap_or_else(|p| p.into_inner()) = Some(id);
    }
}

fn running_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

/// The `claude-gate` version dpkg reports, with `dpkg-query` from the fixed system directories.
#[cfg(unix)]
fn installed_version() -> Option<String> {
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    let tool = deb_update::pick_root_tool("dpkg-query", &canon, &deb_update::root_tool)?;
    installed_from_dpkg(&deb_update::dpkg_status_version(&tool).ok()?)
}

#[cfg(not(unix))]
fn installed_version() -> Option<String> {
    None
}

/// Everything but the throttle: the version to switch to, if any.
fn pending_switch(app: &AppHandle) -> Option<String> {
    if !crate::update::this_install_is_deb() {
        return None;
    }
    let start = *START_ID.lock().unwrap_or_else(|p| p.into_inner());
    if !binary_changed(start, starting_binary().as_deref().and_then(file_id)) {
        return None;
    }
    let installed = installed_version()?;
    let attempted = crate::config::read_switch_attempted(&crate::config::config_path());
    should_switch(&running_version(app), &installed, attempted.as_deref()).then_some(installed)
}

/// The newer installed version to switch to, or `None`. Throttled: a call within `CHECK_EVERY` of
/// the last one answers `None` without looking.
#[tauri::command]
pub async fn switch_check(app: AppHandle) -> Result<Option<String>, String> {
    {
        let mut last = LAST_CHECK.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        if !check_due(*last, now, CHECK_EVERY) {
            return Ok(None);
        }
        *last = Some(now);
    }
    crate::commands::blocking(move || pending_switch(&app)).await
}

/// Checks again (the version always comes from dpkg, never from the webview), records the switch
/// and restarts into the installed binary. Holds the update's install flag throughout, so an
/// "Install and restart" cannot start alongside it; every failure releases it.
#[tauri::command]
pub async fn switch_now(app: AppHandle, view: String, project: Option<String>) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    let view = valid_view(&view)?.to_string();
    if crate::update::INSTALLING.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Err("An update is being installed.".into());
    }
    let result = prepare_switch(&app, view, project).await;
    if let Err(e) = result {
        crate::update::INSTALLING.store(false, Ordering::SeqCst);
        return Err(e);
    }
    app.restart()
}

async fn prepare_switch(app: &AppHandle, view: String, project: Option<String>) -> Result<(), String> {
    let app2 = app.clone();
    let version = crate::commands::blocking(move || pending_switch(&app2))
        .await?
        .ok_or("There is no newer version to switch to.")?;
    let project = handoff_project(project.as_deref()).map(String::from);
    crate::commands::blocking(move || {
        let home = claudegate_core::paths::claudegate_home();
        crate::config::save_switch(&crate::config::config_path(), &version, &view, project.as_deref(), now_ms(), Some(&home))
    })
    .await?
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Handoff {
    pub view: String,
    pub project: Option<String>,
}

/// The view and project a switch left for this process, once, if it is fresh (`handoff_fresh`).
/// `None` on a normal start. Also drops a loop guard the running version has reached.
#[tauri::command]
pub async fn switch_handoff(app: AppHandle) -> Result<Option<Handoff>, String> {
    let running = running_version(&app);
    crate::commands::blocking(move || {
        let home = claudegate_core::paths::claudegate_home();
        let keep = |a: &str| keep_attempted(a, &running);
        let taken = crate::config::take_switch_handoff(&crate::config::config_path(), &keep, Some(&home))?;
        Ok(taken.filter(|h| handoff_fresh(h.at_ms, now_ms())).and_then(|h| {
            let view = valid_view(&h.view).ok()?.to_string();
            Some(Handoff { view, project: handoff_project(h.project.as_deref()).map(String::from) })
        }))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: FileId = FileId { dev: 2049, ino: 100, mtime_ns: 1_700_000_000_000_000_000 };

    #[test]
    fn only_a_different_file_at_the_path_counts_as_changed() {
        assert!(!binary_changed(Some(A), Some(A)));
        assert!(binary_changed(Some(A), Some(FileId { ino: 101, ..A })), "replaced by rename");
        assert!(binary_changed(Some(A), Some(FileId { mtime_ns: A.mtime_ns + 1, ..A })), "rewritten in place");
        assert!(binary_changed(Some(A), Some(FileId { dev: 2050, ..A })), "another filesystem");
        assert!(!binary_changed(None, Some(A)), "no baseline: never");
        assert!(!binary_changed(Some(A), None), "unreadable mid-install: not yet");
        assert!(!binary_changed(None, None));
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_has_a_new_identity() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bin");
        std::fs::write(&p, b"old").unwrap();
        let before = file_id(&p);
        assert!(before.is_some());
        assert_eq!(file_id(&p), before);
        // What dpkg does: write the new file beside it, rename it over the old one.
        let new = dir.path().join("bin.dpkg-new");
        std::fs::write(&new, b"new").unwrap();
        std::fs::rename(&new, &p).unwrap();
        assert!(binary_changed(before, file_id(&p)));
        assert_eq!(file_id(&dir.path().join("missing")), None);
    }

    #[test]
    fn newer_is_strict_semver_and_strictly_greater() {
        assert!(is_newer("0.6.1", "0.6.0"));
        assert!(is_newer("0.7.0", "0.6.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(is_newer("0.10.0", "0.9.0"), "numeric, not lexical");
        assert!(is_newer("0.6.1\n", "0.6.0"), "dpkg-query's output may end in a newline");
        assert!(!is_newer("0.6.0", "0.6.0"), "equal");
        assert!(!is_newer("0.5.9", "0.6.0"), "older");
        assert!(!is_newer("0.9.0", "0.10.0"));
        for bad in ["", "0.7", "0.7.0-1", "v0.7.0", "0.7.0~rc1", "1:0.7.0", "07.0.0"] {
            assert!(!is_newer(bad, "0.6.0"), "{bad:?}");
        }
        assert!(!is_newer("0.7.0", "garbage"));
    }

    #[test]
    fn the_same_version_is_never_switched_to_twice() {
        // First time: switch.
        assert!(should_switch("0.6.0", "0.7.0", None));
        // The restart came up on 0.6.0 again (attempted 0.7.0): no second restart, no loop.
        assert!(!should_switch("0.6.0", "0.7.0", Some("0.7.0")));
        // It landed on 0.7.0: nothing newer.
        assert!(!should_switch("0.7.0", "0.7.0", Some("0.7.0")));
        // A later release installed afterwards still switches once.
        assert!(should_switch("0.7.0", "0.7.1", Some("0.7.0")));
        assert!(should_switch("0.6.0", "0.7.1", Some("0.7.0")));
        // Never to an older or equal one, guard or not.
        assert!(!should_switch("0.7.0", "0.6.0", None));
        assert!(!should_switch("0.7.0", "0.7.0", None));
    }

    #[test]
    fn the_loop_guard_survives_a_restart_through_config() {
        // Process A switches to 0.7.0 and records it; process B comes up still on 0.6.0.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        assert!(should_switch("0.6.0", "0.7.0", crate::config::read_switch_attempted(&p).as_deref()));
        crate::config::save_switch(&p, "0.7.0", "review", None, 1_000, None).unwrap();
        // B takes the hand-off; the guard stays, since B still runs 0.6.0.
        let keep = |a: &str| keep_attempted(a, "0.6.0");
        assert!(crate::config::take_switch_handoff(&p, &keep, None).unwrap().is_some());
        assert!(!should_switch("0.6.0", "0.7.0", crate::config::read_switch_attempted(&p).as_deref()));
        // A later start that did reach 0.7.0 drops the guard; 0.7.1 then switches once more.
        let keep = |a: &str| keep_attempted(a, "0.7.0");
        crate::config::take_switch_handoff(&p, &keep, None).unwrap();
        assert_eq!(crate::config::read_switch_attempted(&p), None);
        assert!(should_switch("0.7.0", "0.7.1", crate::config::read_switch_attempted(&p).as_deref()));
    }

    #[test]
    fn only_a_fully_installed_package_counts() {
        assert_eq!(installed_from_dpkg("ii \t0.7.0"), Some("0.7.0".into()));
        assert_eq!(installed_from_dpkg("ii \t0.7.0\n"), Some("0.7.0".into()));
        for out in ["iU \t0.7.0", "iF \t0.7.0", "rc \t0.7.0", "un \t", "ii \t", "0.7.0", ""] {
            assert_eq!(installed_from_dpkg(out), None, "{out:?}");
        }
    }

    #[test]
    fn a_guard_is_kept_only_while_it_is_ahead() {
        assert!(keep_attempted("0.7.0", "0.6.0"));
        assert!(!keep_attempted("0.7.0", "0.7.0"));
        assert!(!keep_attempted("0.7.0", "0.8.0"));
        assert!(!keep_attempted("junk", "0.6.0"));
    }

    #[test]
    fn a_handoff_is_good_for_two_minutes() {
        let now = 10_000_000;
        assert!(handoff_fresh(Some(now), now));
        assert!(handoff_fresh(Some(now - HANDOFF_MAX_AGE_MS), now));
        assert!(!handoff_fresh(Some(now - HANDOFF_MAX_AGE_MS - 1), now));
        assert!(handoff_fresh(Some(now + 5_000), now), "a little clock slack");
        assert!(!handoff_fresh(Some(now + 60_000), now));
        assert!(!handoff_fresh(None, now));
        assert_eq!(HANDOFF_MAX_AGE_MS, 120_000);
    }

    #[test]
    fn checks_are_throttled() {
        let t0 = Instant::now();
        assert!(check_due(None, t0, CHECK_EVERY));
        assert!(!check_due(Some(t0), t0, CHECK_EVERY));
        assert!(!check_due(Some(t0), t0 + Duration::from_secs(9), CHECK_EVERY));
        assert!(check_due(Some(t0), t0 + Duration::from_secs(10), CHECK_EVERY));
        assert_eq!(CHECK_EVERY, Duration::from_secs(10));
    }

    #[test]
    fn the_handoff_takes_only_known_views_and_absolute_paths() {
        assert_eq!(valid_view("review"), Ok("review"));
        assert_eq!(valid_view("gitlog"), Ok("gitlog"));
        assert!(valid_view("settings").is_err());
        assert!(valid_view("").is_err());
        assert_eq!(handoff_project(Some("/w/a")), Some("/w/a"));
        assert_eq!(handoff_project(Some("rel/a")), None);
        assert_eq!(handoff_project(Some("")), None);
        assert_eq!(handoff_project(Some("/w/\0a")), None);
        assert_eq!(handoff_project(Some(&format!("/{}", "a".repeat(MAX_PROJECT_LEN)))), None);
        assert_eq!(handoff_project(None), None);
    }
}
