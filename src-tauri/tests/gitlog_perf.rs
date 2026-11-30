//! The performance targets on a workspace the size of the maintainer's: 70 repositories of
//! 300 commits each. Ignored by default; run it explicitly:
//! `cargo test -p claudegate-desktop --test gitlog_perf -- --ignored --nocapture`
mod gitfix;

use claudegate_desktop_lib::gitlog::{FilterView, GitLog, Runner};
use gitfix::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const REPOS: usize = 70;
const COMMITS: usize = 300;

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[test]
#[ignore]
fn first_page_and_changes_within_targets() {
    let (_t, root) = tmp();
    let built = Instant::now();
    for r in 0..REPOS {
        // Interleaved histories: every repository has commits throughout the range.
        bulk(&root.join(format!("group{}/acme-svc-{r:02}", r % 5)), COMMITS, |i| BASE - (i as i64) * 900 - r as i64 * 7);
    }
    println!("fixture: {REPOS} repos x {COMMITS} commits built in {:?}", built.elapsed());

    let g = GitLog::new(Runner::new(PathBuf::from("git")));
    let t = Instant::now();
    let repos = g.repos_for(&[root.clone()], 2, &[], true);
    println!("discovery (excluded from the target): {:?}", t.elapsed());
    assert_eq!(repos.len(), REPOS);
    let ids: Vec<String> = repos.iter().map(|r| r.id.clone()).collect();

    // Warm the page cache once, as the target is "on a warm cache".
    g.page("main", 1, &ids, &FilterView::default(), false, None).unwrap();

    let mut firsts = Vec::new();
    let mut last = None;
    for q in 2..7 {
        let t = Instant::now();
        let p = g.page("main", q, &ids, &FilterView::default(), false, None).unwrap();
        firsts.push(t.elapsed());
        assert_eq!(p.rows.len(), 200);
        assert!(p.failures.is_empty());
        last = Some(p);
    }
    let t = Instant::now();
    let more = g.page("main", 6, &ids, &FilterView::default(), true, None).unwrap();
    let more_t = t.elapsed();
    assert_eq!(more.rows.len(), 200);

    let within = FilterView { within: Some(7 * 86_400), search: Some("change 1".into()), ..Default::default() };
    let t = Instant::now();
    g.page("main", 50, &ids, &within, false, None).unwrap();
    let filtered_t = t.elapsed();

    let row = &last.unwrap().rows[17];
    let mut changes = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let c = g.changes(&row.repo, &row.sha).unwrap();
        changes.push(t.elapsed());
        assert_eq!(c.len(), 1);
    }
    let (first, ch) = (median(firsts.clone()), median(changes.clone()));
    println!("first page: median {first:?} (runs {firsts:?})");
    println!("load more: {more_t:?}");
    println!("first page, search + 7 days: {filtered_t:?}");
    println!("changes: median {ch:?} (runs {changes:?})");
    assert!(first < Duration::from_millis(300), "first page {first:?} over 300 ms");
    assert!(ch < Duration::from_millis(100), "changes {ch:?} over 100 ms");
}

/// The workspace above, each repository with a few uncommitted files so a status read has work.
fn dirty_workspace(root: &Path) {
    for r in 0..REPOS {
        let d = root.join(format!("group{}/acme-svc-{r:02}", r % 5));
        bulk(&d, COMMITS, |i| BASE - (i as i64) * 900 - r as i64 * 7);
        for k in 0..5 {
            std::fs::write(d.join(format!("scratch-{k}.md")), format!("note {k}\n")).unwrap();
        }
    }
}

/// Median first-page time over `runs` pages, query ids from `q0`.
fn page_median(g: &GitLog, ids: &[String], q0: u64, runs: u64) -> (Duration, Vec<Duration>) {
    let mut v = Vec::new();
    for q in q0..q0 + runs {
        let t = Instant::now();
        let p = g.page("main", q, ids, &FilterView::default(), false, None).unwrap();
        v.push(t.elapsed());
        assert_eq!(p.rows.len(), 200);
    }
    (median(v.clone()), v)
}

/// Uncommitted sweeps of `limit` reads at once, back to back until `stop`, query ids rising from
/// `q0` (the channel refuses an id below its current one); how many finished.
fn sweeping(g: Arc<GitLog>, ids: Vec<String>, limit: usize, q0: u64, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<u64> {
    let q = Arc::new(AtomicU64::new(q0));
    std::thread::spawn(move || {
        let mut done = 0;
        while !stop.load(Ordering::Relaxed) {
            let id = q.fetch_add(1, Ordering::Relaxed);
            let v = g.uncommitted_limited("main", id, &ids, limit).unwrap();
            assert_eq!(v.repos.len(), REPOS);
            done += 1;
        }
        done
    })
}

/// A focus read behind the Commits side runs at most 2 status reads at once, so log paging keeps
/// its pace. Reports the first-page time alone, beside a limit-2 sweep, and beside a full-width
/// (8) sweep for comparison.
#[test]
#[ignore]
fn log_page_beside_an_uncommitted_sweep() {
    let (_t, root) = tmp();
    let built = Instant::now();
    dirty_workspace(&root);
    println!("fixture: {REPOS} dirty repos x {COMMITS} commits built in {:?}", built.elapsed());

    let g = Arc::new(GitLog::new(Runner::new(PathBuf::from("git"))));
    let ids: Vec<String> = g.repos_for(&[root.clone()], 2, &[], true).iter().map(|r| r.id.clone()).collect();
    assert_eq!(ids.len(), REPOS);
    g.page("main", 1, &ids, &FilterView::default(), false, None).unwrap();
    let t = Instant::now();
    g.uncommitted_limited("main", 1_000_000, &ids, 8).unwrap();
    println!("one sweep alone, 8 at once: {:?}", t.elapsed());
    let t = Instant::now();
    g.uncommitted_limited("main", 1_000_001, &ids, 2).unwrap();
    println!("one sweep alone, 2 at once: {:?}", t.elapsed());

    let (alone, runs) = page_median(&g, &ids, 10, 7);
    println!("first page alone: median {alone:?} (runs {runs:?})");

    let mut beside = Vec::new();
    for (limit, q0, s0) in [(2, 100, 2_000_000), (8, 200, 3_000_000)] {
        let stop = Arc::new(AtomicBool::new(false));
        let h = sweeping(g.clone(), ids.clone(), limit, s0, stop.clone());
        std::thread::sleep(Duration::from_millis(50));
        let (m, runs) = page_median(&g, &ids, q0, 7);
        stop.store(true, Ordering::Relaxed);
        let sweeps = h.join().unwrap();
        println!("first page beside a sweep of {limit} at once: median {m:?} (runs {runs:?}; {sweeps} sweeps finished)");
        beside.push(m);
    }
    assert!(beside[0] <= beside[1] + Duration::from_millis(50), "a narrow sweep slowed paging more than a full one: {beside:?}");
    assert!(beside[0] < Duration::from_millis(300), "first page beside a 2-wide sweep {:?} over 300 ms", beside[0]);
}
