//! The Uncommitted side's commands against real fixture repositories and worktrees.
mod gitfix;

use claudegate_desktop_lib::gitlog::{channel, FileView, FilterView, GitLog, Runner, Tag, BAD_CHECKOUT, MAX_FILE, STALE};
use claudegate_desktop_lib::gitlog_uncommitted::{CheckoutUncommittedView, RepoUncommittedView, UncommittedSide, UncommittedView, OUTSIDE};
use gitfix::{canon, repo_at, tmp, BASE};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const UNKNOWN: &str = "Unknown repository; refresh the list";
const BAD_PATH: &str = "Not a path in the repository";

fn gl() -> GitLog {
    GitLog::new(Runner::new(PathBuf::from("git")))
}

/// Fixture-side git: no `GIT_*` variable of the test process, no user or system config (a global
/// `core.fsmonitor` would start a daemon in the fixture), and fixed dates.
fn raw(dir: &Path, args: &[&str], t: i64) -> Output {
    let mut c = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            c.env_remove(&k);
        }
    }
    c.env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_COMMITTER_DATE", format!("@{t} +0000"))
        .env("GIT_AUTHOR_DATE", format!("@{t} +0000"))
        .args(["-c", "user.name=Dana", "-c", "user.email=dana@example.com", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn gt(dir: &Path, args: &[&str], t: i64) -> String {
    let out = raw(dir, args, t);
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn g(dir: &Path, args: &[&str]) -> String {
    gt(dir, args, BASE)
}

fn write(dir: &Path, p: &str, body: &[u8]) {
    let f = dir.join(p);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, body).unwrap();
}

/// Writes the files, then commits everything at time `t`; the new sha.
fn commit_at(dir: &Path, files: &[(&str, &[u8])], msg: &str, t: i64) -> String {
    for (p, b) in files {
        write(dir, p, b);
    }
    gt(dir, &["add", "-A"], t);
    gt(dir, &["commit", "-q", "-m", msg], t);
    g(dir, &["rev-parse", "HEAD"])
}

fn init(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    g(dir, &["init", "-q", "-b", "main"]);
}

const APP0: &[u8] = b"export const app = 0;\n";
const OLD: &[u8] = b"export const old = 1;\n";
const README0: &[u8] = b"# acme-web\n";

struct Web {
    _t: tempfile::TempDir,
    root: PathBuf,
    g: GitLog,
    id: String,
    main: String,
    wt: String,
    det: String,
    clean: String,
    c0: String,
}

fn str_of(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn web() -> Web {
    let (t, root) = tmp();
    let w = root.join("acme-web");
    init(&w);
    let c0 = commit_at(&w, &[("src/app.ts", APP0), ("src/old.ts", OLD), ("README.md", README0), ("docs/gone.md", b"gone\n")], "base", BASE);

    g(&w, &["worktree", "add", "-q", "-b", "feat", "../acme-web-wt"]);
    let wt = root.join("acme-web-wt");
    commit_at(&wt, &[("README.md", b"feat\n")], "feat readme", BASE + 10);
    write(&wt, "wt.txt", b"wt\n");
    g(&w, &["worktree", "add", "-q", "--detach", "../acme-web-det", &c0]);
    let det = root.join("acme-web-det");
    write(&det, "README.md", b"detached edit\n");
    g(&w, &["worktree", "add", "-q", "-b", "clean", "../acme-web-clean"]);

    write(&w, "src/app.ts", b"staged\n");
    g(&w, &["add", "src/app.ts"]);
    write(&w, "src/app.ts", b"latest\n");
    g(&w, &["mv", "src/old.ts", "src/new.ts"]);
    write(&w, "README.md", b"# acme-web, edited\n");
    std::fs::remove_file(w.join("docs/gone.md")).unwrap();
    write(&w, "notes/todo.md", b"todo\n");

    let s = root.join("svc-lib");
    init(&s);
    commit_at(&s, &[("lib/a.go", b"package lib\n")], "lib", BASE + 20);

    let gl = gl();
    let list = gl.repos_for(&[root.clone()], 2, &[], true);
    let id = list.iter().find(|r| r.name == "acme-web").expect("acme-web discovered").id.clone();
    assert!(list.iter().any(|r| r.name == "svc-lib"), "{list:?}");
    Web {
        _t: t,
        g: gl,
        id,
        main: str_of(&canon(&w)),
        wt: str_of(&canon(&wt)),
        det: str_of(&canon(&det)),
        clean: str_of(&canon(&root.join("acme-web-clean"))),
        c0,
        root,
    }
}

fn ids(g: &GitLog) -> Vec<String> {
    g.known_ids().unwrap()
}

fn checkout<'a>(r: &'a RepoUncommittedView, path: &str) -> &'a CheckoutUncommittedView {
    r.checkouts.iter().find(|c| c.path == path).unwrap_or_else(|| panic!("{path} not listed: {:?}", r.checkouts.iter().map(|c| &c.path).collect::<Vec<_>>()))
}

type Row = (String, String, String, Option<String>);

fn rows(c: &CheckoutUncommittedView) -> BTreeSet<Row> {
    c.files.iter().map(|f| (f.stage.to_string(), f.path.clone(), f.status.to_string(), f.from.clone())).collect()
}

fn row(stage: &str, path: &str, status: &str, from: Option<&str>) -> Row {
    (stage.into(), path.into(), status.into(), from.map(String::from))
}

#[test]
fn uncommitted_lists_every_checkout() {
    let fx = web();
    let v = fx.g.uncommitted("main", 1, &ids(&fx.g)).unwrap();
    assert_eq!(v.query_id, 1);
    assert_eq!(v.repos.len(), 1, "svc-lib is clean: {:?}", v.repos.iter().map(|r| &r.repo).collect::<Vec<_>>());
    let r = &v.repos[0];
    assert_eq!(r.repo, fx.id);
    assert!(r.checkouts.iter().all(|c| c.path != fx.clean), "a clean worktree is left out");
    for c in &r.checkouts {
        assert_eq!(c.error, None, "{}", c.path);
    }
    // Checkouts keep discovery order: the main one first.
    assert_eq!(r.checkouts[0].path, fx.main);

    let main = checkout(r, &fx.main);
    assert!(main.is_main);
    assert_eq!(main.branch.as_deref(), Some("main"));
    assert_eq!(main.head.as_deref(), Some(fx.c0.as_str()));
    let want: BTreeSet<Row> = [
        row("staged", "src/app.ts", "modified", None),
        row("unstaged", "src/app.ts", "modified", None),
        row("staged", "src/new.ts", "renamed", Some("src/old.ts")),
        row("unstaged", "README.md", "modified", None),
        row("unstaged", "docs/gone.md", "deleted", None),
        row("untracked", "notes/todo.md", "added", None),
    ]
    .into_iter()
    .collect();
    assert_eq!(rows(main), want);
    assert_eq!(main.files.len(), 6);

    let feat = checkout(r, &fx.wt);
    assert!(!feat.is_main);
    assert_eq!(feat.branch.as_deref(), Some("feat"));
    assert_eq!(feat.files.iter().map(|f| (f.stage, f.path.as_str())).collect::<Vec<_>>(), [("untracked", "wt.txt")]);

    let det = checkout(r, &fx.det);
    assert_eq!(det.branch, None);
    assert_eq!(det.head.as_deref(), Some(fx.c0.as_str()));
    assert_eq!(det.files.iter().map(|f| (f.stage, f.path.as_str(), f.status)).collect::<Vec<_>>(), [("unstaged", "README.md", "modified")]);

    // The camelCase shape the webview reads.
    let j = serde_json::to_value(&v).unwrap();
    assert_eq!(j["queryId"], 1);
    let c = &j["repos"][0]["checkouts"][0];
    assert_eq!(c["isMain"], true);
    assert_eq!(c["moreUntracked"], 0);
    assert!(c["error"].is_null());
    assert!(c["files"][0]["submodule"].is_boolean());
}

fn text(s: &str) -> FileView {
    FileView::Text(s.to_string())
}

#[test]
fn uncommitted_file_reads_each_side() {
    let fx = web();
    let read = |co: &str, path: &str, side| fx.g.uncommitted_file(&fx.id, co, path, side, false).unwrap();
    let app0 = String::from_utf8(APP0.to_vec()).unwrap();
    let old = String::from_utf8(OLD.to_vec()).unwrap();
    assert_eq!(read(&fx.main, "src/app.ts", UncommittedSide::Head), text(&app0));
    assert_eq!(read(&fx.main, "src/app.ts", UncommittedSide::Index), text("staged\n"));
    assert_eq!(read(&fx.main, "src/app.ts", UncommittedSide::Worktree), text("latest\n"));
    assert_eq!(read(&fx.main, "src/old.ts", UncommittedSide::Head), text(&old));
    assert_eq!(read(&fx.main, "src/new.ts", UncommittedSide::Index), text(&old));
    assert_eq!(read(&fx.main, "docs/gone.md", UncommittedSide::Worktree), FileView::Missing);
    assert_eq!(read(&fx.main, "notes/todo.md", UncommittedSide::Index), FileView::Missing);
    assert_eq!(read(&fx.main, "notes/todo.md", UncommittedSide::Head), FileView::Missing);
    // Each checkout's own HEAD.
    assert_eq!(read(&fx.wt, "README.md", UncommittedSide::Head), text("feat\n"));
    assert_eq!(read(&fx.main, "README.md", UncommittedSide::Head), text(&String::from_utf8(README0.to_vec()).unwrap()));
    assert_eq!(read(&fx.det, "README.md", UncommittedSide::Worktree), text("detached edit\n"));
    // The side words the webview sends.
    let s: UncommittedSide = serde_json::from_value(serde_json::json!("index")).unwrap();
    assert_eq!(s, UncommittedSide::Index);
    assert!(serde_json::from_value::<UncommittedSide>(serde_json::json!("before")).is_err());
}

#[test]
fn uncommitted_conflict_mid_merge() {
    let (_t, root) = tmp();
    let d = root.join("acme-api");
    init(&d);
    commit_at(&d, &[("api/limit.go", b"package api\n\nconst Limit = 1\n")], "limit", BASE);
    g(&d, &["checkout", "-q", "-b", "side"]);
    commit_at(&d, &[("api/limit.go", b"package api\n\nconst Limit = 2\n")], "side", BASE + 10);
    g(&d, &["checkout", "-q", "main"]);
    commit_at(&d, &[("api/limit.go", b"package api\n\nconst Limit = 3\n")], "main", BASE + 20);
    assert!(!raw(&d, &["merge", "-q", "side"], BASE + 30).status.success(), "the merge conflicts");

    let gl = gl();
    let r = repo_at(&d);
    let id = r.id.clone();
    let co = r.checkouts[0].path.clone();
    gl.set_repos(vec![r]);
    let v = gl.uncommitted("main", 1, std::slice::from_ref(&id)).unwrap();
    let c = &v.repos[0].checkouts[0];
    assert_eq!(c.error, None);
    assert_eq!(c.files.iter().map(|f| (f.stage, f.path.as_str(), f.conflict.as_deref())).collect::<Vec<_>>(), [("conflicted", "api/limit.go", Some("UU"))]);
    assert_eq!(gl.uncommitted_file(&id, &co, "api/limit.go", UncommittedSide::Head, false).unwrap(), text("package api\n\nconst Limit = 3\n"));
    let FileView::Text(wt) = gl.uncommitted_file(&id, &co, "api/limit.go", UncommittedSide::Worktree, false).unwrap() else { panic!("not text") };
    assert!(wt.contains("<<<<<<<"), "{wt}");
}

#[test]
fn uncommitted_huge_untracked_dir() {
    let (_t, root) = tmp();
    let d = root.join("svc-lib");
    init(&d);
    commit_at(&d, &[("lib/a.go", b"package lib\n")], "lib", BASE);
    std::fs::create_dir_all(d.join("junk")).unwrap();
    for i in 0..620 {
        std::fs::write(d.join(format!("junk/f{i}.txt")), "x").unwrap();
    }
    let gl = gl();
    let r = repo_at(&d);
    let id = r.id.clone();
    gl.set_repos(vec![r]);
    let started = Instant::now();
    let v = gl.uncommitted("main", 1, &[id]).unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    let c = &v.repos[0].checkouts[0];
    assert_eq!(c.files.len(), 500);
    assert!(c.files.iter().all(|f| f.stage == "untracked"));
    assert_eq!(c.more_untracked, 120);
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

/// What `.git` looks like on disk: object files and bytes, and each index's bytes and mtime (the
/// main checkout's and every worktree's).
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
fn uncommitted_writes_nothing() {
    let fx = web();
    let w = fx.root.join("acme-web");
    // A user who turned fsmonitor on: every read must still keep it off (no daemon, no socket).
    g(&w, &["config", "core.fsmonitor", "true"]);
    g(Path::new(&fx.wt), &["config", "core.fsmonitor", "true"]);
    // Old enough that a rewrite within the same second would still change the mtime.
    std::thread::sleep(Duration::from_millis(1100));
    let before = snapshot(&w);
    assert_eq!(before.indexes.len(), 4, "the main index and three worktree indexes");
    let v = fx.g.uncommitted("main", 1, &ids(&fx.g)).unwrap();
    let mut reads = 0;
    for r in &v.repos {
        for c in &r.checkouts {
            for f in &c.files {
                for side in [UncommittedSide::Head, UncommittedSide::Index, UncommittedSide::Worktree] {
                    fx.g.uncommitted_file(&r.repo, &c.path, &f.path, side, f.submodule).unwrap();
                    reads += 1;
                }
            }
        }
    }
    assert_eq!(reads, 3 * 8);
    assert_eq!(snapshot(&w), before);
    assert!(locks(&w).is_empty(), "{:?}", locks(&w));
    let mut all = Vec::new();
    walk(&w.join(".git"), &mut all);
    assert!(!all.iter().any(|p| p.to_string_lossy().contains("fsmonitor--daemon")), "an fsmonitor daemon was started");
}

#[test]
fn uncommitted_rejects_bad_input() {
    let fx = web();
    assert!(fx.g.uncommitted("main", 1, &ids(&fx.g)).is_ok());
    assert_eq!(fx.g.uncommitted("main", 2, &["/nope/.git".to_string()]), Err(UNKNOWN.to_string()));
    assert_eq!(fx.g.uncommitted("main", 2, &[fx.id.clone(), "/nope/.git".to_string()]), Err(UNKNOWN.to_string()));
    assert!(fx.g.runner.is_current(&Tag { window: channel("main", "uncommitted"), query: 1 }), "a refused request supersedes nothing");

    // A repository asked for twice is answered once.
    let v = fx.g.uncommitted("main", 3, &[fx.id.clone(), fx.id.clone()]).unwrap();
    assert_eq!(v.repos.len(), 1);

    for bad in ["../x", "/etc/passwd", "a\\b", "", "src/../README.md"] {
        for side in [UncommittedSide::Head, UncommittedSide::Index, UncommittedSide::Worktree] {
            assert_eq!(fx.g.uncommitted_file(&fx.id, &fx.main, bad, side, false), Err(BAD_PATH.to_string()), "{bad:?}");
        }
    }
    assert_eq!(fx.g.uncommitted_file(&fx.id, "/etc", "passwd", UncommittedSide::Worktree, false), Err(BAD_CHECKOUT.to_string()));
    assert_eq!(fx.g.uncommitted_file(&fx.id, &format!("{}/", fx.main), "README.md", UncommittedSide::Worktree, false), Err(BAD_CHECKOUT.to_string()), "exact match only");
    assert_eq!(fx.g.uncommitted_file("/nope/.git", &fx.main, "README.md", UncommittedSide::Worktree, false), Err(UNKNOWN.to_string()));
    let svc = id_named(&fx.g, "svc-lib");
    assert_eq!(fx.g.uncommitted_file(&svc, &fx.wt, "wt.txt", UncommittedSide::Worktree, false), Err(BAD_CHECKOUT.to_string()), "another repository's checkout");
}

/// The id (`<checkout>/.git`) of the repository named `name`.
fn id_named(g: &GitLog, name: &str) -> String {
    ids(g).into_iter().find(|id| Path::new(id).parent().and_then(|p| p.file_name()).is_some_and(|n| n == name)).unwrap_or_else(|| panic!("{name} not known"))
}

#[cfg(unix)]
#[test]
fn worktree_side_never_leaves_the_checkout() {
    let fx = web();
    let outside = fx.root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "secret\n").unwrap();
    let w = fx.root.join("acme-web");
    std::os::unix::fs::symlink(&secret, w.join("link-out")).unwrap();
    std::os::unix::fs::symlink(&outside, w.join("outdir")).unwrap();
    assert!(Command::new("mkfifo").arg(w.join("pipe")).status().unwrap().success());
    std::fs::write(w.join("big.bin"), vec![b'a'; MAX_FILE as usize + 1]).unwrap();

    let read = |p: &str| fx.g.uncommitted_file(&fx.id, &fx.main, p, UncommittedSide::Worktree, false);
    let link = read("link-out").unwrap();
    assert_eq!(link, text(&str_of(&secret)), "a symlink is its target text");
    let FileView::Text(t) = &link else { unreachable!() };
    assert!(!t.contains("secret\n") && !t.ends_with("secret"), "{t}");
    assert_eq!(read("outdir/secret.txt"), Err(OUTSIDE.to_string()));
    let started = Instant::now();
    assert_eq!(read("pipe"), Ok(FileView::Missing));
    assert!(started.elapsed() < Duration::from_secs(2), "a FIFO never blocks");
    assert_eq!(read("src"), Ok(FileView::Missing), "a folder is not a file");
    assert_eq!(read("big.bin"), Ok(FileView::TooLarge(MAX_FILE + 1)));

    // A symlinked folder pointing back inside is still refused: the path goes through a link.
    std::os::unix::fs::symlink(w.join("src"), w.join("srclink")).unwrap();
    assert_eq!(read("srclink/app.ts"), Err(OUTSIDE.to_string()));
}

#[test]
fn hostile_names_round_trip() {
    let (_t, root) = tmp();
    let d = root.join("acme-web");
    init(&d);
    let names = ["a\nb.txt", "x\u{1e}y.txt", "-lead.txt", "1:colon.txt"];
    let base: Vec<(String, Vec<u8>)> = names.iter().map(|n| (n.to_string(), format!("{n} base").into_bytes())).collect();
    let refs: Vec<(&str, &[u8])> = base.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    commit_at(&d, &refs, "base", BASE);
    for n in names {
        write(&d, n, format!("{n} staged").as_bytes());
        g(&d, &["add", "--", n]);
    }
    write(&d, "new\nfile.txt", b"new\n");

    let gl = gl();
    let r = repo_at(&d);
    let (id, co) = (r.id.clone(), r.checkouts[0].path.clone());
    gl.set_repos(vec![r]);
    let v = gl.uncommitted("main", 1, std::slice::from_ref(&id)).unwrap();
    let c = &v.repos[0].checkouts[0];
    for n in names {
        assert!(c.files.iter().any(|f| f.stage == "staged" && f.path == n && f.status == "modified"), "{n:?} not listed: {:?}", c.files);
        assert_eq!(gl.uncommitted_file(&id, &co, n, UncommittedSide::Index, false).unwrap(), text(&format!("{n} staged")), "{n:?}");
        assert_eq!(gl.uncommitted_file(&id, &co, n, UncommittedSide::Head, false).unwrap(), text(&format!("{n} base")), "{n:?}");
    }
    assert!(c.files.iter().any(|f| f.stage == "untracked" && f.path == "new\nfile.txt"), "{:?}", c.files);
    assert_eq!(c.files.len(), names.len() + 1);
}

#[test]
fn a_failing_checkout_is_an_error_row() {
    let fx = web();
    std::fs::remove_dir_all(&fx.det).unwrap();
    let v = fx.g.uncommitted("main", 1, std::slice::from_ref(&fx.id)).unwrap();
    let r = &v.repos[0];
    let det = checkout(r, &fx.det);
    assert!(det.error.as_deref().is_some_and(|e| e.contains("missing")), "{:?}", det.error);
    assert_eq!(det.head.as_deref(), Some(fx.c0.as_str()), "from discovery");
    assert!(det.files.is_empty());
    assert_eq!(checkout(r, &fx.main).error, None);
    assert_eq!(checkout(r, &fx.wt).error, None);

    let (_t, root) = tmp();
    let plain = root.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let gl = gl();
    let r = repo_at(&plain);
    let id = r.id.clone();
    gl.set_repos(vec![r]);
    let v = gl.uncommitted("main", 1, &[id]).unwrap();
    assert_eq!(v.repos.len(), 1);
    assert_eq!(v.repos[0].checkouts.len(), 1);
    let e = v.repos[0].checkouts[0].error.clone().unwrap();
    assert!(e.starts_with("fatal: not a git repository"), "{e}");
}

/// A git wrapper that never answers in a folder named `*slow*`, and is plain git elsewhere.
/// Copied from `gitlog_combined_cmd.rs`.
fn slow_git(dir: &Path) -> PathBuf {
    let p = dir.join("slowgit");
    std::fs::write(&p, "#!/bin/sh\ncase \"$(pwd -P)\" in *slow*) exec sleep 30;; esac\nexec git \"$@\"\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn alive(pid: u32) -> bool {
    Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

fn wait_for_pids(g: &GitLog, tag: &Tag) -> Vec<u32> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let pids = g.runner.pids(tag);
        if !pids.is_empty() {
            return pids;
        }
        assert!(Instant::now() < deadline, "{tag:?} never started git");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn all_dead_within(pids: &[u32], d: Duration) {
    let deadline = Instant::now() + d;
    while pids.iter().any(|p| alive(*p)) {
        assert!(Instant::now() < deadline, "still alive: {:?}", pids.iter().filter(|p| alive(**p)).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A slow repository and a good one (with an untracked file), behind the slow git wrapper.
fn slow_and_good() -> (tempfile::TempDir, Arc<GitLog>, String, String) {
    let (t, root) = tmp();
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let slow = root.join("ws/slow-repo");
    let good = root.join("ws/acme-api");
    for d in [&slow, &good] {
        init(d);
        commit_at(d, &[("a.txt", b"a\n")], "first", BASE);
    }
    write(&good, "new.txt", b"new\n");
    let g = Arc::new(GitLog::new(Runner::new(slow_git(&tools))));
    let (s, gd) = (repo_at(&slow), repo_at(&good));
    let ids = (s.id.clone(), gd.id.clone());
    g.set_repos(vec![s, gd]);
    (t, g, ids.0, ids.1)
}

#[test]
fn uncommitted_superseded_is_stale_and_killed() {
    let (_t, g, slow, good) = slow_and_good();
    let g1 = g.clone();
    let q1 = std::thread::spawn(move || g1.uncommitted("main", 1, &[slow]));
    let tag1 = Tag { window: channel("main", "uncommitted"), query: 1 };
    let pids = wait_for_pids(&g, &tag1);
    assert!(pids.iter().all(|p| alive(*p)));

    let started = Instant::now();
    let v2: UncommittedView = g.uncommitted("main", 2, &[good]).unwrap();
    assert_eq!(v2.query_id, 2);
    assert_eq!(v2.repos.len(), 1);
    assert_eq!(v2.repos[0].checkouts[0].error, None);
    assert_eq!(v2.repos[0].checkouts[0].files.len(), 1);
    assert_eq!(q1.join().unwrap(), Err(STALE.to_string()));
    assert!(started.elapsed() < Duration::from_secs(10), "the supersede must not wait for the slow child");
    all_dead_within(&pids, Duration::from_secs(2));
    assert!(g.runner.pids(&tag1).is_empty());
}

#[test]
fn uncommitted_channel_leaves_the_log_alone() {
    let (_t, g, slow, good) = slow_and_good();
    let g1 = g.clone();
    let page = std::thread::spawn(move || g1.page("main", 1, &[slow], &FilterView::default(), false, None));
    let log_tag = Tag { window: "main".into(), query: 1 };
    let pids = wait_for_pids(&g, &log_tag);

    let v = g.uncommitted("main", 7, &[good]).unwrap();
    assert_eq!(v.repos[0].checkouts[0].error, None);
    assert!(pids.iter().all(|p| alive(*p)), "an uncommitted query must not kill the log's paging");
    assert!(g.runner.is_current(&log_tag));
    assert_eq!(g.runner.pids(&log_tag), pids);

    g.forget_window("main");
    assert_eq!(page.join().unwrap(), Err(STALE.to_string()));
    all_dead_within(&pids, Duration::from_secs(2));
    assert!(!g.runner.is_current(&Tag { window: channel("main", "uncommitted"), query: 7 }), "the window's channels are forgotten too");
}

#[test]
fn worktree_path_takes_a_checkout() {
    let fx = web();
    let p = fx.g.worktree_path(&fx.id, "wt.txt", None, Some(&fx.wt)).unwrap();
    assert!(p.ends_with("acme-web-wt/wt.txt"), "{p}");
    assert!(fx.g.worktree_path(&fx.id, "wt.txt", None, None).unwrap_err().contains("no longer in the working tree"));
    assert_eq!(fx.g.worktree_path(&fx.id, "wt.txt", None, Some("/etc")), Err(BAD_CHECKOUT.to_string()));
    assert_eq!(fx.g.worktree_path("/nope/.git", "wt.txt", None, Some(&fx.wt)), Err(UNKNOWN.to_string()));
}

/// A user's `core.fsmonitor` naming a hook script: git runs it whenever it loads the index (on
/// Linux too, unlike the daemon). No read of ours may run it.
#[cfg(unix)]
#[test]
fn index_reads_never_run_fsmonitor() {
    use std::os::unix::fs::PermissionsExt;
    let fx = web();
    let w = fx.root.join("acme-web");
    let marker = fx.root.join("fsmonitor-ran");
    let hook = fx.root.join("fsmonitor-hook.sh");
    std::fs::write(&hook, format!("#!/bin/sh\necho \"$@\" >> '{}'\nexit 1\n", marker.display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    g(&w, &["config", "core.fsmonitor", &str_of(&hook)]);

    let v = fx.g.uncommitted("main", 1, std::slice::from_ref(&fx.id)).unwrap();
    for c in &v.repos[0].checkouts {
        for f in &c.files {
            for side in [UncommittedSide::Head, UncommittedSide::Index, UncommittedSide::Worktree] {
                fx.g.uncommitted_file(&fx.id, &c.path, &f.path, side, f.submodule).unwrap();
            }
        }
    }
    assert!(!marker.exists(), "the fsmonitor hook ran: {:?}", std::fs::read_to_string(&marker));

    // The test can fail: git without the override does run the hook on an index read.
    let mut c = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            c.env_remove(&k);
        }
    }
    let out = c.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_OPTIONAL_LOCKS", "0").args(["cat-file", "-s", ":0:src/app.ts"]).current_dir(&w).output().unwrap();
    assert!(out.status.success());
    assert!(marker.exists(), "git ran no hook here, so the check above proves nothing");
}

/// A submodule's sides read as `git diff` shows them: its commit, not a file.
#[test]
fn submodule_sides_are_its_commit() {
    let (_t, root) = tmp();
    let lib = root.join("svc-lib");
    init(&lib);
    let l1 = commit_at(&lib, &[("lib/a.go", b"package lib\n")], "lib", BASE);
    let api = root.join("acme-api");
    init(&api);
    commit_at(&api, &[("main.go", b"package main\n")], "main", BASE + 10);
    g(&api, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", &str_of(&lib), "vendor/lib"]);
    gt(&api, &["commit", "-q", "-m", "add lib"], BASE + 20);
    let sub = api.join("vendor/lib");
    let l2 = commit_at(&sub, &[("lib/b.go", b"package lib\n")], "more", BASE + 30);
    g(&api, &["add", "vendor/lib"]);

    let gl = gl();
    let r = repo_at(&api);
    let (id, co) = (r.id.clone(), r.checkouts[0].path.clone());
    gl.set_repos(vec![r]);
    let v = gl.uncommitted("main", 1, std::slice::from_ref(&id)).unwrap();
    let c = &v.repos[0].checkouts[0];
    assert_eq!(c.error, None);
    assert_eq!(c.files.iter().map(|f| (f.stage, f.path.as_str(), f.status, f.submodule)).collect::<Vec<_>>(), [("staged", "vendor/lib", "modified", true)]);
    assert_eq!(gl.uncommitted_file(&id, &co, "vendor/lib", UncommittedSide::Head, true).unwrap(), text(&format!("Subproject commit {l1}\n")));
    assert_eq!(gl.uncommitted_file(&id, &co, "vendor/lib", UncommittedSide::Index, true).unwrap(), text(&format!("Subproject commit {l2}\n")));
    assert_eq!(gl.uncommitted_file(&id, &co, "vendor/lib", UncommittedSide::Worktree, true).unwrap(), FileView::Missing, "a folder");
    assert_eq!(gl.uncommitted_file(&id, &co, "vendor/lib", UncommittedSide::Head, false).unwrap(), FileView::Missing, "not a submodule row");
    // A name that is in neither is still missing.
    assert_eq!(gl.uncommitted_file(&id, &co, "vendor/none", UncommittedSide::Head, true).unwrap(), FileView::Missing);
}

/// Only "nothing there" and "through a link" are answers; any other failure is an error.
#[cfg(unix)]
#[test]
fn unreadable_is_an_error_not_missing() {
    use std::os::unix::fs::PermissionsExt;
    let uid = String::from_utf8(Command::new("id").arg("-u").output().unwrap().stdout).unwrap();
    if uid.trim() == "0" {
        return; // root reads anything
    }
    let fx = web();
    let w = fx.root.join("acme-web");
    write(&w, "locked/f.txt", b"x\n");
    write(&w, "secret.txt", b"x\n");
    let mode = |p: &Path, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    mode(&w.join("locked"), 0o000);
    mode(&w.join("secret.txt"), 0o000);
    let read = |p: &str| fx.g.uncommitted_file(&fx.id, &fx.main, p, UncommittedSide::Worktree, false);
    let (a, b) = (read("locked/f.txt"), read("secret.txt"));
    mode(&w.join("locked"), 0o755);
    mode(&w.join("secret.txt"), 0o644);
    for (p, r) in [("locked/f.txt", a), ("secret.txt", b)] {
        let e = r.unwrap_err();
        assert!(e.starts_with(&format!("Couldn't read {p}")), "{e}");
    }
    // A parent that is a file is missing, not an error.
    assert_eq!(read("README.md/x"), Ok(FileView::Missing));
    assert_eq!(read("nowhere/x"), Ok(FileView::Missing));
}

/// A name with no object here is shown as a submodule's commit only on a submodule row: a blob
/// missing from the object store (as in a partial clone, where it is never fetched) stays missing.
#[test]
fn only_a_submodule_row_reads_as_a_commit() {
    let (_t, root) = tmp();
    let d = root.join("acme-web");
    init(&d);
    commit_at(&d, &[("src/app.ts", b"export const app = 0;\n")], "base", BASE);
    write(&d, "src/app.ts", b"export const app = 1;\n");
    let blob = g(&d, &["rev-parse", "HEAD:src/app.ts"]);
    std::fs::remove_file(d.join(".git/objects").join(&blob[..2]).join(&blob[2..])).unwrap();

    let gl = gl();
    let r = repo_at(&d);
    let (id, co) = (r.id.clone(), r.checkouts[0].path.clone());
    gl.set_repos(vec![r]);
    assert_eq!(gl.uncommitted_file(&id, &co, "src/app.ts", UncommittedSide::Head, false).unwrap(), FileView::Missing);
    // The flag only picks the label: the same read on a submodule row names the entry's id.
    assert_eq!(gl.uncommitted_file(&id, &co, "src/app.ts", UncommittedSide::Head, true).unwrap(), text(&format!("Subproject commit {blob}\n")));
    assert_eq!(gl.uncommitted_file(&id, &co, "src/none.ts", UncommittedSide::Head, true).unwrap(), FileView::Missing);
}
