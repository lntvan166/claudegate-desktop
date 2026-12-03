//! The Review rows' git mark: the committed rule, repo mapping and path chunking.
use claudegate_core::gitlog::mark::{chunks, inside_scope, literal, mark_of, parse_ls_files, parse_toplevel, repo_rel, seen_by_path, Mark, Seen, ARGV_BUDGET};
use claudegate_core::gitlog::status::parse_status;
use std::path::Path;

fn z(recs: &[&str]) -> String {
    recs.iter().map(|r| format!("{r}\0")).collect()
}
const M: &str = "100644 100644 100644 aaa bbb";

fn seen(st: &str) -> std::collections::HashMap<String, Seen> {
    seen_by_path(&parse_status(st, usize::MAX).unwrap())
}

#[test]
fn committed_needs_absent_on_disk_and_tracked() {
    assert_eq!(mark_of(None, true, true), Some(Mark::Committed));
    // Missing on disk and not listed: nothing to say.
    assert_eq!(mark_of(None, false, true), None);
    assert_eq!(mark_of(None, false, false), None);
    // On disk, not listed, not tracked: an ignored file.
    assert_eq!(mark_of(None, true, false), None);
}

#[test]
fn listed_paths_map_to_their_mark() {
    let s = seen(&z(&[
        &format!("1 M. N... {M} src/staged.ts"),
        &format!("1 .M N... {M} src/edited.ts"),
        &format!("1 MM N... {M} src/both.ts"),
        &format!("1 A. N... {M} src/added.ts"),
        &format!("1 .D N... {M} docs/gone.md"),
        &format!("1 D. N... {M} docs/staged-gone.md"),
        "? notes/todo.md",
        &format!("u UU N... 100644 100644 100644 100644 a b c src/conflict.ts"),
    ]));
    let m = |p: &str, disk: bool| mark_of(s.get(p), disk, true);
    assert_eq!(m("src/staged.ts", true), Some(Mark::Staged));
    assert_eq!(m("src/edited.ts", true), Some(Mark::Modified));
    assert_eq!(m("src/both.ts", true), Some(Mark::Modified));
    assert_eq!(m("src/added.ts", true), Some(Mark::Staged));
    assert_eq!(m("docs/gone.md", false), Some(Mark::Deleted));
    assert_eq!(m("docs/staged-gone.md", false), Some(Mark::Deleted));
    assert_eq!(m("notes/todo.md", true), Some(Mark::Untracked));
    assert_eq!(m("src/conflict.ts", true), Some(Mark::Modified));
}

#[test]
fn a_deleted_path_back_on_disk_untracked_reads_untracked() {
    let s = seen(&z(&[&format!("1 D. N... {M} a.txt"), "? a.txt"]));
    assert_eq!(mark_of(s.get("a.txt"), true, false), Some(Mark::Untracked));
}

#[test]
fn a_rename_marks_its_old_path_deleted() {
    let s = seen(&z(&[&format!("2 R. N... {M} R100 src/new.ts"), "src/old.ts"]));
    assert_eq!(mark_of(s.get("src/new.ts"), true, true), Some(Mark::Staged));
    assert_eq!(mark_of(s.get("src/old.ts"), false, false), Some(Mark::Deleted));
    // A copy leaves its source as it was.
    let c = seen(&z(&[&format!("2 C. N... {M} C100 b.ts"), "a.ts"]));
    assert!(c.get("a.ts").is_none());
}

#[test]
fn toplevel_and_prefix() {
    assert_eq!(parse_toplevel("/w/repo\n\n"), Some(("/w/repo".into(), "".into())));
    assert_eq!(parse_toplevel("/w/repo\nsrc/api/\n"), Some(("/w/repo".into(), "src/api/".into())));
    assert_eq!(parse_toplevel("/w/repo\n"), Some(("/w/repo".into(), "".into())));
    assert_eq!(parse_toplevel(""), None);
    assert_eq!(parse_toplevel("/w/repo\nsrc\n"), None);
    assert_eq!(parse_toplevel("/w/repo\nsrc/\nextra\n"), None);
}

#[test]
fn repo_rel_joins_prefix_and_names() {
    assert_eq!(repo_rel("", &["README.md"]).as_deref(), Some("README.md"));
    assert_eq!(repo_rel("src/api/", &["client.ts"]).as_deref(), Some("src/api/client.ts"));
    // A file under folders that are gone: the names below the nearest existing folder.
    assert_eq!(repo_rel("src/", &["gone", "deep", "f.go"]).as_deref(), Some("src/gone/deep/f.go"));
    assert_eq!(repo_rel("src/", &[]), None);
    assert_eq!(repo_rel("", &[".."]), None);
    assert_eq!(repo_rel("../", &["x"]), None);
    assert_eq!(repo_rel("", &["a/b"]), None);
}

#[test]
fn literal_pathspecs_keep_globs_and_dashes_plain() {
    assert_eq!(literal("-rf"), ":(literal)-rf");
    assert_eq!(literal("src/*.ts"), ":(literal)src/*.ts");
}

#[test]
fn chunks_stay_under_the_budget_in_order() {
    let rels: Vec<String> = (0..2000).map(|i| format!("src/module-{i:04}/component-file.ts")).collect();
    let cs = chunks(&rels, ARGV_BUDGET);
    assert!(cs.len() > 1);
    let mut next = 0;
    for c in &cs {
        assert_eq!(c.start, next);
        next = c.end;
        let bytes: usize = rels[c.clone()].iter().map(|r| literal(r).len() + 1).sum();
        assert!(bytes <= ARGV_BUDGET, "{bytes}");
    }
    assert_eq!(next, rels.len());
    assert!(chunks(&[], ARGV_BUDGET).is_empty());
    // One path over the budget is a run of its own, never dropped.
    let big = vec!["a".repeat(50), "b".into()];
    assert_eq!(chunks(&big, 10), vec![0..1, 1..2]);
}

#[test]
fn ls_files_output() {
    let t = parse_ls_files("H a.ts\0H dir/b c.md\0S skip.ts\0h assumed.ts\0s both.ts\0");
    assert!(t.contains("a.ts") && t.contains("dir/b c.md"));
    // Skip-worktree and assume-unchanged: unknown, never committed.
    assert_eq!(t.len(), 2);
    assert!(parse_ls_files("").is_empty());
}

#[cfg(unix)]
#[test]
fn inside_scope_by_whole_components() {
    let s = Path::new("/w/shop");
    assert!(inside_scope(Path::new("/w/shop/src/a.ts"), s));
    assert!(!inside_scope(Path::new("/w/shop-other/a.ts"), s));
    assert!(!inside_scope(Path::new("/w/shop/../etc/passwd"), s));
    assert!(!inside_scope(Path::new("src/a.ts"), s));
}
