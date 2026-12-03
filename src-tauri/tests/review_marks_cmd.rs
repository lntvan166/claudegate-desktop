//! The Review rows' git marks against real repositories: a main checkout, a worktree, a nested
//! repository and a folder outside any repository. Read-only: `.git` must not change.
mod gitfix;

use claudegate_core::gitlog::mark::Mark;
use claudegate_core::paths::session_file_for;
use claudegate_desktop_lib::gitlog::{GitLog, Runner, STALE};
use claudegate_desktop_lib::review_marks::{known_paths, project_inputs, ReviewMarksView, UNKNOWN_PROJECT};
use gitfix::tmp;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

fn gl() -> GitLog {
    GitLog::new(Runner::new(PathBuf::from("git")))
}

/// Fixture-side git: none of the test process's `GIT_*`, no user or system config.
fn g(dir: &Path, args: &[&str]) -> String {
    let mut c = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            c.env_remove(&k);
        }
    }
    let out = c
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Dana", "-c", "user.email=dana@example.com", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write(dir: &Path, p: &str, body: &str) {
    let f = dir.join(p);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, body).unwrap();
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

struct Fx {
    _t: tempfile::TempDir,
    base: PathBuf,
    shop: PathBuf,
    wt: PathBuf,
    nested: PathBuf,
    plain: PathBuf,
}

const COMMITTED: &[&str] = &["src/app.ts", "README.md", "docs/gone.md", "old.ts", "-dash.md", "src/[x]*.ts", "src/staged.ts", "gone/deep/f.go", ".gitignore"];

fn fx() -> Fx {
    let (t, base) = tmp();
    let shop = base.join("shop");
    std::fs::create_dir_all(&shop).unwrap();
    g(&shop, &["init", "-q", "-b", "main"]);
    for p in COMMITTED {
        write(&shop, p, if *p == ".gitignore" { "*.log\nvendor-lib/\n" } else { "v1\n" });
    }
    g(&shop, &["add", "-A"]);
    g(&shop, &["commit", "-q", "-m", "base"]);

    let wt = base.join("shop-wt");
    g(&shop, &["worktree", "add", "-q", "-b", "feat", &s(&wt)]);
    write(&wt, "src/app.ts", "wt edit\n");

    write(&shop, "README.md", "edited\n");
    write(&shop, "src/staged.ts", "staged\n");
    g(&shop, &["add", "src/staged.ts"]);
    write(&shop, "notes/todo.md", "todo\n");
    std::fs::remove_file(shop.join("docs/gone.md")).unwrap();
    std::fs::remove_dir_all(shop.join("gone")).unwrap();
    write(&shop, "debug.log", "noise\n");
    g(&shop, &["mv", "old.ts", "new.ts"]);
    write(&shop, "src/xa.ts", "matches the glob, untracked\n");

    let nested = shop.join("vendor-lib");
    std::fs::create_dir_all(&nested).unwrap();
    g(&nested, &["init", "-q", "-b", "main"]);
    write(&nested, "lib.go", "package lib\n");
    g(&nested, &["add", "-A"]);
    g(&nested, &["commit", "-q", "-m", "lib"]);

    let plain = base.join("plain");
    write(&plain, "notes.txt", "not a repo\n");
    Fx { _t: t, base, shop, wt, nested, plain }
}

fn scopes(f: &Fx) -> Vec<PathBuf> {
    vec![f.shop.clone(), f.wt.clone(), f.nested.clone(), f.plain.clone()]
}

fn rows(f: &Fx) -> Vec<String> {
    let mut v: Vec<String> = ["src/app.ts", "README.md", "src/staged.ts", "notes/todo.md", "docs/gone.md", "gone/deep/f.go", "debug.log", "src/never.ts", "old.ts", "new.ts", "-dash.md", "src/[x]*.ts"]
        .iter()
        .map(|p| s(&f.shop.join(p)))
        .collect();
    v.push(s(&f.wt.join("src/app.ts")));
    v.push(s(&f.wt.join("README.md")));
    v.push(s(&f.nested.join("lib.go")));
    v.push(s(&f.plain.join("notes.txt")));
    v
}

fn by_path(v: &ReviewMarksView) -> HashMap<String, (Mark, String, Option<String>)> {
    v.marks.iter().map(|m| (m.path.clone(), (m.mark, m.repo.clone(), m.head.clone()))).collect()
}

#[test]
fn marks_follow_the_committed_rule_per_repository() {
    let f = fx();
    let v = gl().review_marks("main", 1, &scopes(&f), &rows(&f)).unwrap();
    assert_eq!(v.query_id, 1);
    let m = by_path(&v);
    let at = |root: &Path, p: &str| m.get(&s(&root.join(p))).map(|x| x.0);
    assert_eq!(at(&f.shop, "src/app.ts"), Some(Mark::Committed));
    assert_eq!(at(&f.shop, "README.md"), Some(Mark::Modified));
    assert_eq!(at(&f.shop, "src/staged.ts"), Some(Mark::Staged));
    assert_eq!(at(&f.shop, "notes/todo.md"), Some(Mark::Untracked));
    assert_eq!(at(&f.shop, "docs/gone.md"), Some(Mark::Deleted));
    // Its folders are gone too: mapped from the nearest folder that is left.
    assert_eq!(at(&f.shop, "gone/deep/f.go"), Some(Mark::Deleted));
    assert_eq!(at(&f.shop, "old.ts"), Some(Mark::Deleted));
    assert_eq!(at(&f.shop, "new.ts"), Some(Mark::Staged));
    // Ignored, and missing and never tracked: no mark.
    assert_eq!(at(&f.shop, "debug.log"), None);
    assert_eq!(at(&f.shop, "src/never.ts"), None);
    // A leading dash and glob characters are plain names.
    assert_eq!(at(&f.shop, "-dash.md"), Some(Mark::Committed));
    assert_eq!(at(&f.shop, "src/[x]*.ts"), Some(Mark::Committed));
    // The worktree is its own repository, with its own HEAD.
    assert_eq!(at(&f.wt, "src/app.ts"), Some(Mark::Modified));
    assert_eq!(at(&f.wt, "README.md"), Some(Mark::Committed));
    assert_eq!(m[&s(&f.wt.join("README.md"))].1, s(&f.wt));
    assert_eq!(m[&s(&f.wt.join("README.md"))].2.as_deref(), Some(g(&f.wt, &["rev-parse", "HEAD"]).as_str()));
    // The nested repository too.
    assert_eq!(at(&f.nested, "lib.go"), Some(Mark::Committed));
    assert_eq!(m[&s(&f.nested.join("lib.go"))].1, s(&f.nested));
    // Outside any repository: no mark.
    assert_eq!(at(&f.plain, "notes.txt"), None);
    let shop_head = g(&f.shop, &["rev-parse", "HEAD"]);
    assert_eq!(m[&s(&f.shop.join("src/app.ts"))].1, s(&f.shop));
    assert_eq!(m[&s(&f.shop.join("src/app.ts"))].2.as_deref(), Some(shop_head.as_str()));
}

#[test]
fn many_paths_are_chunked() {
    let f = fx();
    let mut paths = rows(&f);
    // Enough long names to need several git calls per repository.
    for i in 0..1500 {
        paths.push(s(&f.shop.join(format!("src/generated/a-rather-long-module-name-{i:05}/component.ts"))));
    }
    let v = gl().review_marks("main", 1, &scopes(&f), &paths).unwrap();
    let m = by_path(&v);
    assert_eq!(m.get(&s(&f.shop.join("README.md"))).map(|x| x.0), Some(Mark::Modified));
    assert_eq!(m.get(&s(&f.shop.join("src/app.ts"))).map(|x| x.0), Some(Mark::Committed));
}

#[test]
fn a_newer_refresh_supersedes() {
    let f = fx();
    let gl = gl();
    assert!(gl.review_marks("main", 5, &scopes(&f), &rows(&f)).is_ok());
    assert_eq!(gl.review_marks("main", 4, &scopes(&f), &rows(&f)), Err(STALE.to_string()));
    // Another window has its own channel.
    assert!(gl.review_marks("other", 1, &scopes(&f), &rows(&f)).is_ok());
}

#[test]
fn only_session_paths_inside_a_scope_are_kept() {
    let f = fx();
    let sc = scopes(&f);
    let inside = s(&f.shop.join("README.md"));
    let known: HashSet<String> = [inside.clone(), "/etc/passwd".to_string(), s(&f.base.join("elsewhere/x.ts"))].into();
    let asked = vec![
        inside.clone(),
        inside.clone(),
        // Held by no session.
        s(&f.shop.join("src/app.ts")),
        // Held, but outside every scope.
        "/etc/passwd".to_string(),
        s(&f.base.join("elsewhere/x.ts")),
        // Relative, or climbing out.
        "README.md".to_string(),
        format!("{}/../plain/notes.txt", s(&f.shop)),
    ];
    assert_eq!(known_paths(&asked, &sc, &known), vec![inside]);
}

#[test]
fn project_inputs_come_from_the_registered_project() {
    let f = fx();
    let home = f.base.join("cg");
    std::fs::create_dir_all(home.join("sessions")).unwrap();
    assert_eq!(project_inputs(&home, &f.shop, None, 8), Err(UNKNOWN_PROJECT.to_string()));
    std::fs::write(home.join("workspace-roots.json"), json!([s(&f.shop)]).to_string()).unwrap();
    let pending = s(&f.shop.join("README.md"));
    let accepted = s(&f.shop.join("src/app.ts"));
    let rejected = s(&f.shop.join("docs/gone.md"));
    let session = json!({
        "sessionId": "x", "status": "active",
        "files": { pending.clone(): { "originalContent": "v1\n", "reviewStatus": "pending", "sessionId": "x", "capturedAt": "2026-01-01T00:00:00Z" } },
        "accepted": [{ "id": format!("2026-01-01T00:00:00Z::{accepted}"), "path": accepted, "before": "a", "after": "b", "decidedAt": "2026-01-01T00:00:00Z", "sessionId": "x" }],
        "rejected": { rejected.clone(): { "id": format!("2026-01-01T00:00:00Z::{rejected}"), "path": rejected, "before": "a", "after": "b", "decidedAt": "2026-01-01T00:00:00Z", "sessionId": "x" } },
    });
    std::fs::write(session_file_for(&home, &f.shop), session.to_string()).unwrap();
    let (sc, known) = project_inputs(&home, &f.shop, None, 8).unwrap();
    assert!(sc.contains(&f.shop), "{sc:?}");
    assert_eq!(known, [pending.clone(), accepted.clone(), rejected.clone()].into_iter().collect::<HashSet<_>>());
    // The scope list the Review's load found is used as it is, with no new walk.
    let loaded = vec![f.shop.clone(), f.nested.clone()];
    let (sc, _) = project_inputs(&home, &f.shop, Some(loaded.clone()), 8).unwrap();
    assert_eq!(sc, loaded);
    // A session that changed (another length) is read again, not served from the cache.
    let more = s(&f.shop.join("notes/todo.md"));
    let mut v: serde_json::Value = session;
    v["files"][more.clone()] = json!({ "originalContent": null, "reviewStatus": "pending", "sessionId": "x", "capturedAt": "2026-01-01T00:00:00Z" });
    std::fs::write(session_file_for(&home, &f.shop), v.to_string()).unwrap();
    let (_, known) = project_inputs(&home, &f.shop, None, 8).unwrap();
    assert!(known.contains(&more) && known.contains(&pending));
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd {
        let p = e.unwrap().path();
        if p.is_dir() && !p.is_symlink() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// What `.git` looks like on disk: object files and bytes, and each index's bytes and mtime.
#[derive(Debug, PartialEq)]
struct Snapshot {
    objects: (usize, u64),
    indexes: Vec<(PathBuf, Vec<u8>, SystemTime)>,
}

fn snapshot(dir: &Path) -> Snapshot {
    let git = dir.join(".git");
    let mut idx = vec![git.join("index")];
    if let Ok(rd) = std::fs::read_dir(git.join("worktrees")) {
        for e in rd {
            idx.push(e.unwrap().path().join("index"));
        }
    }
    idx.sort();
    let indexes = idx.into_iter().map(|p| (p.clone(), std::fs::read(&p).unwrap(), std::fs::metadata(&p).unwrap().modified().unwrap())).collect();
    let mut files = Vec::new();
    walk(&git.join("objects"), &mut files);
    let bytes = files.iter().map(|f| std::fs::metadata(f).unwrap().len()).sum();
    Snapshot { objects: (files.len(), bytes), indexes }
}

fn locks(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    walk(&dir.join(".git"), &mut files);
    files.into_iter().filter(|f| f.extension().is_some_and(|e| e == "lock")).collect()
}

#[test]
fn marks_write_nothing() {
    let f = fx();
    // A user who turned fsmonitor on: every read must still keep it off.
    g(&f.shop, &["config", "core.fsmonitor", "true"]);
    g(&f.nested, &["config", "core.fsmonitor", "true"]);
    // A stat-dirty index: a read that refreshed it would rewrite it.
    write(&f.shop, "src/app.ts", "v1\n");
    // Old enough that a rewrite within the same second would still change the mtime.
    std::thread::sleep(Duration::from_millis(1100));
    let before = (snapshot(&f.shop), snapshot(&f.nested));
    assert_eq!(before.0.indexes.len(), 2, "the main index and the worktree's");
    let gl = gl();
    for q in 1..=3 {
        let v = gl.review_marks("main", q, &scopes(&f), &rows(&f)).unwrap();
        assert!(!v.marks.is_empty());
    }
    assert_eq!((snapshot(&f.shop), snapshot(&f.nested)), before);
    assert!(locks(&f.shop).is_empty(), "{:?}", locks(&f.shop));
    assert!(locks(&f.nested).is_empty(), "{:?}", locks(&f.nested));
    for d in [&f.shop, &f.nested] {
        let mut all = Vec::new();
        walk(&d.join(".git"), &mut all);
        assert!(!all.iter().any(|p| p.to_string_lossy().contains("fsmonitor--daemon")), "an fsmonitor daemon was started");
    }
}

#[test]
fn skip_worktree_and_assume_unchanged_are_never_committed() {
    let f = fx();
    for p in ["src/app.ts", "-dash.md"] {
        write(&f.shop, p, "edited behind git's back\n");
    }
    g(&f.shop, &["update-index", "--skip-worktree", "src/app.ts"]);
    g(&f.shop, &["update-index", "--assume-unchanged", "--", "-dash.md"]);
    let v = gl().review_marks("main", 1, &scopes(&f), &rows(&f)).unwrap();
    let m = by_path(&v);
    assert!(!m.contains_key(&s(&f.shop.join("src/app.ts"))), "skip-worktree: {:?}", m.get(&s(&f.shop.join("src/app.ts"))));
    assert!(!m.contains_key(&s(&f.shop.join("-dash.md"))), "assume-unchanged: {:?}", m.get(&s(&f.shop.join("-dash.md"))));
    // The rest of the repository still reads.
    assert_eq!(m.get(&s(&f.shop.join("README.md"))).map(|x| x.0), Some(Mark::Modified));
}

#[cfg(unix)]
#[test]
fn a_symlinked_folder_out_of_its_scope_gets_no_mark() {
    let f = fx();
    // shop/linked -> the worktree: its files belong to the worktree, not to shop's scope.
    std::os::unix::fs::symlink(&f.wt, f.shop.join("linked")).unwrap();
    let p = s(&f.shop.join("linked/README.md"));
    let v = gl().review_marks("main", 1, &[f.shop.clone()], &[p.clone()]).unwrap();
    assert!(v.marks.is_empty() && v.unknown.is_empty(), "{v:?}");
}

#[test]
fn a_repository_that_cannot_be_read_is_unknown_not_unmarked() {
    let f = fx();
    // A broken index: status fails in this repository only.
    std::fs::write(f.nested.join(".git/index"), b"not an index").unwrap();
    let v = gl().review_marks("main", 1, &scopes(&f), &rows(&f)).unwrap();
    assert_eq!(v.unknown, vec![s(&f.nested.join("lib.go"))]);
    assert!(by_path(&v).contains_key(&s(&f.shop.join("src/app.ts"))));
}
