//! Porcelain v2 `-z` status parsing, by position.
use claudegate_core::gitlog::status::{parse_status, CheckoutStatus, Stage, StatusEntry, STATUS_ARGS};
use claudegate_core::gitlog::FileStatus;

fn z(recs: &[&str]) -> String {
    recs.iter().map(|r| format!("{r}\0")).collect()
}
fn h() -> String {
    "1".repeat(40)
}
const M: &str = "100644 100644 100644 aaa bbb";
const ERR: &str = "Unexpected output from git status";

fn e(stage: Stage, path: &str, status: FileStatus) -> StatusEntry {
    StatusEntry { stage, path: path.to_string(), status, conflict: None, submodule: false }
}
fn rec1(xy: &str, path: &str) -> String {
    format!("1 {xy} N... {M} {path}")
}

#[test]
fn status_args_never_write() {
    for a in ["--no-optional-locks", "core.fsmonitor=false", "--porcelain=v2", "-z", "--untracked-files=all"] {
        assert!(STATUS_ARGS.contains(&a), "{a}");
    }
    let pos = |x: &str| STATUS_ARGS.iter().position(|a| *a == x).unwrap();
    assert!(pos("--no-optional-locks") < pos("status"));
    assert!(pos("-c") < pos("status"));
}

#[test]
fn empty_output_is_clean() {
    assert_eq!(parse_status("", 500), Ok(CheckoutStatus::default()));
}

#[test]
fn parses_ordinary_records() {
    let hh = h();
    let recs = [
        format!("# branch.oid {hh}"),
        "# branch.head main".to_string(),
        "# branch.upstream origin/main".to_string(),
        "1 M. N... M src/app.ts".to_string(),
        "1 .M N... M README.md".to_string(),
        "1 A. N... M src/new.ts".to_string(),
        "1 D. N... M old.txt".to_string(),
        "1 .D N... M gone.txt".to_string(),
        "1 .T N... M link".to_string(),
    ];
    // The brief's `M` is a stand-in for the mode block; use full records.
    let full: Vec<String> = recs.iter().map(|r| if r.starts_with("1 ") { let p: Vec<&str> = r.splitn(5, ' ').collect(); format!("1 {} N... {M} {}", p[1], p[4]) } else { r.clone() }).collect();
    let refs: Vec<&str> = full.iter().map(|s| s.as_str()).collect();
    let st = parse_status(&z(&refs), 500).unwrap();
    assert_eq!(st.head, Some(hh));
    assert_eq!(st.branch, Some("main".to_string()));
    assert_eq!(
        st.entries,
        vec![
            e(Stage::Staged, "src/app.ts", FileStatus::Modified),
            e(Stage::Unstaged, "README.md", FileStatus::Modified),
            e(Stage::Staged, "src/new.ts", FileStatus::Added),
            e(Stage::Staged, "old.txt", FileStatus::Deleted),
            e(Stage::Unstaged, "gone.txt", FileStatus::Deleted),
            e(Stage::Unstaged, "link", FileStatus::TypeChanged),
        ]
    );
}

#[test]
fn both_staged_and_unstaged_gives_two_entries() {
    let st = parse_status(&z(&[&rec1("MM", "src/app.ts")]), 500).unwrap();
    assert_eq!(st.entries, vec![e(Stage::Staged, "src/app.ts", FileStatus::Modified), e(Stage::Unstaged, "src/app.ts", FileStatus::Modified)]);
}

#[test]
fn renames_and_copies() {
    let r = |xy: &str, score: &str, new: &str| format!("2 {xy} N... {M} {score} {new}");
    let st = parse_status(&z(&[&r("R.", "R100", "src/new name.ts"), "src/old.ts"]), 500).unwrap();
    assert_eq!(st.entries, vec![e(Stage::Staged, "src/new name.ts", FileStatus::Renamed { from: "src/old.ts".into() })]);
    let st = parse_status(&z(&[&r("RM", "R087", "b.ts"), "a.ts"]), 500).unwrap();
    assert_eq!(st.entries, vec![e(Stage::Staged, "b.ts", FileStatus::Renamed { from: "a.ts".into() }), e(Stage::Unstaged, "b.ts", FileStatus::Modified)]);
    let st = parse_status(&z(&[&r("C.", "C100", "copy.ts"), "orig.ts"]), 500).unwrap();
    assert_eq!(st.entries, vec![e(Stage::Staged, "copy.ts", FileStatus::Copied { from: "orig.ts".into() })]);
}

#[test]
fn conflicts() {
    for code in ["UU", "AA", "DU"] {
        let rec = format!("u {code} N... 100644 100644 100644 100644 h1 h2 h3 src/app.ts");
        let st = parse_status(&z(&[&rec]), 500).unwrap();
        assert_eq!(st.entries, vec![StatusEntry { stage: Stage::Conflicted, path: "src/app.ts".into(), status: FileStatus::Modified, conflict: Some(code.into()), submodule: false }]);
    }
}

#[test]
fn untracked_capped() {
    let st = parse_status(&z(&["? a", "? b", "? c"]), 2).unwrap();
    assert_eq!(st.entries, vec![e(Stage::Untracked, "a", FileStatus::Added), e(Stage::Untracked, "b", FileStatus::Added)]);
    assert_eq!(st.more_untracked, 1);
}

#[test]
fn detached_and_initial() {
    let st = parse_status(&z(&["# branch.oid (initial)", "# branch.head main"]), 500).unwrap();
    assert_eq!((st.head, st.branch), (None, Some("main".to_string())));
    let hh = h();
    let st = parse_status(&z(&[&format!("# branch.oid {hh}"), "# branch.head (detached)"]), 500).unwrap();
    assert_eq!((st.head, st.branch), (Some(hh), None));
}

#[test]
fn submodule_flag() {
    let st = parse_status(&z(&["1 .M SC.. 160000 160000 160000 aaa aaa vendor/lib"]), 500).unwrap();
    assert_eq!(st.entries, vec![StatusEntry { stage: Stage::Unstaged, path: "vendor/lib".into(), status: FileStatus::Modified, conflict: None, submodule: true }]);
}

#[test]
fn hostile_names() {
    for name in ["a\nb.txt", "x\u{1e}y.txt", "tab\there.txt", "sp ace.txt", "-lead.txt", "1:colon.txt"] {
        let st = parse_status(&z(&[&rec1("M.", name)]), 500).unwrap();
        assert_eq!(st.entries, vec![e(Stage::Staged, name, FileStatus::Modified)], "{name:?}");
        let st = parse_status(&z(&[&format!("? {name}")]), 500).unwrap();
        assert_eq!(st.entries, vec![e(Stage::Untracked, name, FileStatus::Added)], "{name:?}");
    }
    let st = parse_status(&z(&["? 1 M. N... fake"]), 500).unwrap();
    assert_eq!(st.entries[0].path, "1 M. N... fake");
    let st = parse_status(&z(&[&format!("2 R. N... {M} R100 new\nname"), "old\u{1e}name"]), 500).unwrap();
    assert_eq!(st.entries, vec![e(Stage::Staged, "new\nname", FileStatus::Renamed { from: "old\u{1e}name".into() })]);
}

#[test]
fn malformed_is_an_error() {
    let bad = [
        "1 M. N... 100644".to_string(),
        z(&[&format!("2 R. N... {M} R100 new")]),
        "Z foo".to_string(),
    ];
    for b in bad {
        assert_eq!(parse_status(&b, 500), Err(ERR.to_string()), "{b:?}");
    }
}

#[test]
fn worktree_side_rename_has_no_staged_entry() {
    // `git add -N` plus a rename in the working tree gives a `2` record with X `.`.
    let r = |xy: &str, score: &str| format!("2 {xy} N... {M} {score} new.ts");
    let st = parse_status(&z(&[&r(".R", "R100"), "old.ts"]), 500).unwrap();
    assert_eq!(st.entries, vec![e(Stage::Unstaged, "new.ts", FileStatus::Renamed { from: "old.ts".into() })]);
    let st = parse_status(&z(&[&r(".C", "C100"), "old.ts"]), 500).unwrap();
    assert_eq!(st.entries, vec![e(Stage::Unstaged, "new.ts", FileStatus::Copied { from: "old.ts".into() })]);
}

#[test]
fn an_empty_path_is_an_error() {
    let recs = [
        z(&[&format!("1 M. N... {M} ")]),
        z(&[&format!("2 R. N... {M} R100 "), "old.ts"]),
        z(&["u UU N... 100644 100644 100644 100644 h1 h2 h3 "]),
        z(&["? "]),
        z(&["? a", "? "]),
        z(&[&format!("2 R. N... {M} R100 new.ts"), ""]),
    ];
    for b in recs {
        assert_eq!(parse_status(&b, 500), Err(ERR.to_string()), "{b:?}");
    }
}

#[test]
fn a_truncated_last_record_is_an_error() {
    let whole = z(&["# branch.head main", &rec1("M.", "src/app.ts")]);
    assert!(parse_status(&whole, 500).is_ok());
    let cut = &whole[..whole.len() - 1];
    assert_eq!(parse_status(cut, 500), Err(ERR.to_string()));
    let cut = &whole[..whole.len() - 4];
    assert_eq!(parse_status(cut, 500), Err(ERR.to_string()));
}
