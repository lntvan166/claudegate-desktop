import { describe, expect, it } from "vitest";
import { QueryGate } from "./log";
import {
  checkoutLabel,
  countFor,
  focusRead,
  focusRefreshDue,
  FOCUS_BACKGROUND_AT_ONCE,
  switchCount,
  uncommittedCount,
  entryKey,
  isNestedRepo,
  stageMarker,
  stillListed,
  submoduleSides,
  uncommittedBlameSides,
  uncommittedLetter,
  uncommittedRows,
  uncommittedSides,
  UncommittedLoad,
  WORKTREE_GONE,
  type CheckoutUncommitted,
  type UncommittedFile,
  type UncommittedState,
  type UncommittedView,
} from "./uncommitted";

const H = "1234567abcdef0123456789abcdef0123456789";
const REPO = "/w/acme-web/.git";

const fc = (stage: UncommittedFile["stage"], path: string, status: UncommittedFile["status"], extra: Partial<UncommittedFile> = {}): UncommittedFile => ({
  stage,
  path,
  status,
  from: null,
  conflict: null,
  submodule: false,
  ...extra,
});

const ck = (path: string, opts: Partial<CheckoutUncommitted> = {}): CheckoutUncommitted => ({
  path,
  isMain: false,
  branch: null,
  head: H,
  files: [],
  moreUntracked: 0,
  error: null,
  gone: false,
  ...opts,
});

const view = (...checkouts: CheckoutUncommitted[]): UncommittedView => ({ queryId: 1, repos: [{ repo: REPO, checkouts }] });

describe("uncommitted helpers", () => {
  it("labels a checkout", () => {
    expect(checkoutLabel(ck("/w/acme-web", { isMain: true, branch: "main" }))).toEqual({ name: "Main checkout", detail: "main" });
    expect(checkoutLabel(ck("/w/acme-web-wt", { branch: "feat" }))).toEqual({ name: "feat", detail: "acme-web-wt" });
    expect(checkoutLabel(ck("/w/hotfix", { head: "1234567abcdef" })).name).toBe("detached at 1234567");
    expect(checkoutLabel(ck("/w/hotfix", { head: null })).name).toBe("detached");
    expect(checkoutLabel(ck("/w/acme-web", { isMain: true, head: "1234567abcdef" })).detail).toBe("detached at 1234567");
  });

  it("groups repo → checkout → folder → file", () => {
    const v: UncommittedView = {
      queryId: 1,
      repos: [
        {
          repo: REPO,
          checkouts: [
            ck("/w/acme-web", { isMain: true, branch: "main", files: [fc("unstaged", "src/b.ts", "modified"), fc("unstaged", "src/a.ts", "modified")] }),
            ck("/w/acme-web-wt", { branch: "feat", files: [fc("untracked", "wt.txt", "added")] }),
          ],
        },
        { repo: "/w/acme-api/.git", checkouts: [ck("/w/acme-api", { isMain: true, branch: "main", files: [fc("untracked", "x.md", "added")] })] },
      ],
    };
    const rows = uncommittedRows({ ...v, repos: [v.repos[0]] }, new Set());
    expect(rows.map((r) => r.kind)).toEqual(["repo", "checkout", "folder", "file", "file", "checkout", "file"]);
    expect(rows.map((r) => r.depth)).toEqual([0, 1, 2, 3, 3, 1, 2]);
    const files = rows.filter((r) => r.kind === "file");
    expect(files.map((r) => (r.kind === "file" ? r.file.path : ""))).toEqual(["src/a.ts", "src/b.ts", "wt.txt"]);
    // Repos keep the view's order.
    const all = uncommittedRows(v, new Set()).filter((r) => r.kind === "repo");
    expect(all.map((r) => (r.kind === "repo" ? r.repo.repo : ""))).toEqual([REPO, "/w/acme-api/.git"]);
    expect(rows[0].id).toBe(`r:${REPO}`);
    expect(rows[1].id).toBe(`c:${REPO}\u0001/w/acme-web`);
    expect(rows[2].id).toBe(`d:${REPO}\u0001/w/acme-web\u0001src`);
    expect(rows[3].id).toBe(`f:${entryKey(REPO, "/w/acme-web", { stage: "unstaged", path: "src/a.ts" })}`);
  });

  it("a file staged and unstaged is two rows", () => {
    // Given unstaged first: the staged row still comes first.
    const rows = uncommittedRows(view(ck("/w/acme-web", { isMain: true, files: [fc("unstaged", "src/app.ts", "modified"), fc("staged", "src/app.ts", "modified")] })), new Set());
    const files = rows.filter((r) => r.kind === "file");
    expect(files).toHaveLength(2);
    expect(new Set(files.map((r) => r.depth)).size).toBe(1);
    expect(files.map((r) => (r.kind === "file" ? stageMarker(r.file) : ""))).toEqual(["staged", "unstaged"]);
    expect(files[0].id).not.toBe(files[1].id);
  });

  it("collapsing hides what is under it", () => {
    const v = view(ck("/w/acme-web", { isMain: true, files: [fc("unstaged", "src/a.ts", "modified")] }), ck("/w/acme-web-wt", { branch: "feat", files: [fc("untracked", "wt.txt", "added")] }));
    const open = uncommittedRows(v, new Set());
    const main = open[1].id;
    const rows = uncommittedRows(v, new Set([main]));
    expect(rows[1].id).toBe(main);
    expect(rows[2].kind).toBe("checkout");
    expect(rows[2].id).toBe(`c:${REPO}\u0001/w/acme-web-wt`);
    expect(uncommittedRows(v, new Set([`r:${REPO}`])).map((r) => r.kind)).toEqual(["repo"]);
    // A folder: its files go, the folder row stays.
    const folder = open[2].id;
    expect(uncommittedRows(v, new Set([folder])).map((r) => r.kind)).toEqual(["repo", "checkout", "folder", "checkout", "file"]);
  });

  it("+N more and error rows", () => {
    const more = uncommittedRows(view(ck("/w/acme-web", { isMain: true, files: [fc("untracked", "a.md", "added")], moreUntracked: 120 })), new Set());
    const last = more[more.length - 1];
    expect(last.kind).toBe("more");
    expect(last.kind === "more" && last.text).toBe("+120 more untracked files");
    expect(last.id).toBe(`m:${more[1].id}`);
    const one = uncommittedRows(view(ck("/w/acme-web", { isMain: true, files: [], moreUntracked: 1 })), new Set());
    expect(one[one.length - 1].kind === "more" && one[one.length - 1]).toMatchObject({ text: "+1 more untracked file" });

    const err = uncommittedRows(view(ck("/w/acme-web-wt", { branch: "feat", error: "fatal: x", files: [fc("untracked", "a.md", "added")] })), new Set());
    expect(err.map((r) => r.kind)).toEqual(["repo", "checkout", "error"]);
    expect(err[2].kind === "error" && err[2].text).toBe("Couldn't read feat: fatal: x");
    expect(err[2].id).toBe(`e:${err[1].id}`);
    expect(err[2].depth).toBe(2);
    expect(err[2].kind === "error" && err[2].title).toBe("Couldn't read feat: fatal: x");

    // A stale worktree: what to do, with the reason kept in the tooltip.
    const why = "The folder /w/acme-web-wt is missing";
    const gone = uncommittedRows(view(ck("/w/acme-web-wt", { branch: "feat", error: why, gone: true })), new Set());
    expect(gone[2].kind === "error" && [gone[2].text, gone[2].title]).toEqual([WORKTREE_GONE, why]);
    expect(WORKTREE_GONE).toBe("This worktree's folder is gone. Run `git worktree prune` in the repository to clean it up.");
    // The main checkout gone is not a worktree to prune.
    const main = uncommittedRows(view(ck("/w/acme-web", { isMain: true, branch: "main", error: why, gone: true })), new Set());
    expect(main[2].kind === "error" && main[2].text).toBe(`Couldn't read Main checkout: ${why}`);
  });

  it("which sides a row reads", () => {
    const p = "src/p.ts";
    const at = (side: "head" | "index" | "worktree", path = p) => ({ side, path });
    const cases: [UncommittedFile, ReturnType<typeof uncommittedSides>][] = [
      [fc("staged", p, "modified"), { left: at("head"), right: at("index") }],
      [fc("staged", p, "added"), { left: null, right: at("index") }],
      [fc("staged", p, "deleted"), { left: at("head"), right: null }],
      [fc("staged", p, "renamed", { from: "o" }), { left: at("head", "o"), right: at("index") }],
      [fc("unstaged", p, "modified"), { left: at("index"), right: at("worktree") }],
      [fc("unstaged", p, "deleted"), { left: at("index"), right: null }],
      [fc("untracked", p, "added"), { left: null, right: at("worktree") }],
      [fc("conflicted", p, "modified", { conflict: "UU" }), { left: at("head"), right: at("worktree") }],
      [fc("staged", "vendor/lib", "modified", { submodule: true }), null],
      [fc("untracked", "nested/", "added"), null],
    ];
    for (const [f, want] of cases) expect([f.stage, f.status, uncommittedSides(f)]).toEqual([f.stage, f.status, want]);
  });

  it("a submodule reads its commit on the sides git records", () => {
    expect(submoduleSides(fc("staged", "vendor/lib", "modified", { submodule: true }))).toEqual({ left: { side: "head", path: "vendor/lib" }, right: { side: "index", path: "vendor/lib" } });
    expect(submoduleSides(fc("staged", "vendor/lib", "added", { submodule: true }))).toEqual({ left: null, right: { side: "index", path: "vendor/lib" } });
    // The working tree of a submodule is a folder, not a commit: nothing to read.
    expect(submoduleSides(fc("unstaged", "vendor/lib", "modified", { submodule: true }))).toBeNull();
    expect(submoduleSides(fc("staged", "src/a.ts", "modified"))).toBeNull();
  });

  it("letters and markers", () => {
    expect(uncommittedLetter(fc("untracked", "a", "added"))).toBe("U");
    expect(uncommittedLetter(fc("conflicted", "a", "modified", { conflict: "UU" }))).toBe("!");
    expect(uncommittedLetter(fc("staged", "a", "renamed", { from: "b" }))).toBe("R");
    expect(stageMarker(fc("conflicted", "a", "modified"))).toBe("conflict");
    expect(stageMarker(fc("untracked", "a", "added"))).toBe("untracked");
    expect(isNestedRepo(fc("untracked", "tools/scratch/", "added"))).toBe(true);
    expect(isNestedRepo(fc("untracked", "tools/scratch", "added"))).toBe(false);
  });

  it("blames only sides a commit is behind", () => {
    const repo = REPO;
    const p = "src/p.ts";
    const c = (files: UncommittedFile[], head: string | null = H) => ck("/w/acme-web", { isMain: true, files, head });
    const staged = fc("staged", p, "modified");
    expect(uncommittedBlameSides(repo, c([staged]), staged)).toEqual({ original: { repo, rev: H, path: p }, modified: null });
    const ren = fc("staged", p, "renamed", { from: "o" });
    expect(uncommittedBlameSides(repo, c([ren]), ren)).toEqual({ original: { repo, rev: H, path: "o" }, modified: null });
    const added = fc("staged", p, "added");
    expect(uncommittedBlameSides(repo, c([added]), added)).toEqual({ original: null, modified: null });
    const unstaged = fc("unstaged", p, "modified");
    expect(uncommittedBlameSides(repo, c([unstaged]), unstaged)).toEqual({ original: { repo, rev: H, path: p }, modified: null });
    expect(uncommittedBlameSides(repo, c([staged, unstaged]), unstaged)).toEqual({ original: null, modified: null });
    const untracked = fc("untracked", p, "added");
    const conflict = fc("conflicted", p, "modified", { conflict: "UU" });
    expect(uncommittedBlameSides(repo, c([untracked]), untracked)).toEqual({ original: null, modified: null });
    expect(uncommittedBlameSides(repo, c([conflict]), conflict)).toEqual({ original: null, modified: null });
    expect(uncommittedBlameSides(repo, c([staged], null), staged)).toEqual({ original: null, modified: null });
  });

  it("keeps the open file only while it is listed", () => {
    const f = fc("unstaged", "src/a.ts", "modified");
    const v = view(ck("/w/acme-web", { isMain: true, files: [f] }));
    const got = stillListed(v, { repo: REPO, checkout: "/w/acme-web", file: f });
    expect(got?.f).toEqual(f);
    expect(got?.c.path).toBe("/w/acme-web");
    const moved = view(ck("/w/acme-web", { isMain: true, files: [fc("staged", "src/a.ts", "modified")] }));
    expect(stillListed(moved, { repo: REPO, checkout: "/w/acme-web", file: f })).toBeNull();
    expect(stillListed(v, { repo: REPO, checkout: "/w/other", file: f })).toBeNull();
    expect(stillListed(v, { repo: "/w/x/.git", checkout: "/w/acme-web", file: f })).toBeNull();
  });

  it("a superseded answer is ignored", async () => {
    type D = { id: number; resolve: (v: UncommittedView) => void; reject: (e: unknown) => void };
    const pending: D[] = [];
    const states: UncommittedState[] = [];
    const load = new UncommittedLoad(
      (id) => new Promise<UncommittedView>((resolve, reject) => pending.push({ id, resolve, reject })),
      (s) => states.push(s),
      new QueryGate(),
    );
    const a = load.start(["a"]);
    const b = load.start(["b"]);
    const vA: UncommittedView = { queryId: pending[0].id, repos: [{ repo: "A", checkouts: [] }] };
    const vB: UncommittedView = { queryId: pending[1].id, repos: [{ repo: "B", checkouts: [] }] };
    expect(states[states.length - 1].loading).toBe(true);
    pending[1].resolve(vB);
    await b;
    pending[0].resolve(vA);
    await a;
    expect(states[states.length - 1]).toEqual({ loading: false, view: vB, error: null });
    expect(load.reposKey).toBe("b");

    const c = load.start(["c"]);
    pending[2].reject("stale query");
    await c;
    expect(states[states.length - 1]).toEqual({ loading: false, view: vB, error: null });

    const d = load.start(["d"]);
    pending[3].reject("boom");
    await d;
    expect(states[states.length - 1]).toEqual({ loading: false, view: vB, error: "boom" });
    expect(load.reposKey).toBe("b");
  });

  it("keeps hostile names", () => {
    const a = fc("untracked", "a\nb.txt", "added");
    const b = fc("untracked", "x\u001ey.txt", "added");
    const rows = uncommittedRows(view(ck("/w/acme-web", { isMain: true, files: [a, b] })), new Set());
    const names = rows.flatMap((r) => (r.kind === "file" ? [r.node.name] : []));
    expect(names.sort()).toEqual(["a\nb.txt", "x\u001ey.txt"].sort());
    expect(entryKey(REPO, "/w/acme-web", a)).not.toBe(entryKey(REPO, "/w/acme-web", b));
  });

  it("counts each file once", () => {
    const v = view(
      ck("/w/acme-web", {
        isMain: true,
        branch: "main",
        files: [fc("staged", "src/app.ts", "modified"), fc("unstaged", "src/app.ts", "modified"), fc("staged", "src/new.ts", "renamed", { from: "src/old.ts" }), fc("untracked", "n.md", "added")],
        moreUntracked: 120,
      }),
      ck("/w/acme-web-wt", { branch: "feat", files: [fc("untracked", "src/app.ts", "added")] }),
      ck("/w/acme-web-broken", { branch: "x", files: [fc("untracked", "z.md", "added")], moreUntracked: 7, error: "fatal: x" }),
    );
    expect(uncommittedCount(v)).toBe(124);
    expect(uncommittedCount({ queryId: 1, repos: [] })).toBe(0);
  });

  it("never shows 0", () => {
    expect(switchCount(0)).toBeNull();
    expect(switchCount(null)).toBeNull();
    expect(switchCount(3)).toBe("3");
  });

  it("focus refresh is throttled from when the last read landed", () => {
    expect(focusRefreshDue(10_000, null, false)).toBe(true);
    expect(focusRefreshDue(10_000, 6_000, false)).toBe(false);
    expect(focusRefreshDue(11_000, 6_000, false)).toBe(true);
  });

  it("focus never supersedes a read in flight", () => {
    // A sweep slower than the throttle: still running long after it started, so focus must wait.
    expect(focusRefreshDue(60_000, null, true)).toBe(false);
    expect(focusRefreshDue(60_000, 1_000, true)).toBe(false);
  });

  it("focus reads narrowly behind the Commits side, never while the log pages, never with nothing ticked", () => {
    expect(focusRead({ ticked: 0, uncommittedShown: true, logPaging: false })).toBeNull();
    expect(focusRead({ ticked: 0, uncommittedShown: false, logPaging: false })).toBeNull();
    expect(focusRead({ ticked: 2, uncommittedShown: true, logPaging: true })).toEqual({ limit: undefined });
    expect(focusRead({ ticked: 2, uncommittedShown: false, logPaging: true })).toBeNull();
    expect(focusRead({ ticked: 2, uncommittedShown: false, logPaging: false })).toEqual({ limit: FOCUS_BACKGROUND_AT_ONCE });
    expect(FOCUS_BACKGROUND_AT_ONCE).toBe(2);
  });

  it("passes the limit to the read", async () => {
    const asked: (number | undefined)[] = [];
    const load = new UncommittedLoad(
      async (id, _r, limit) => {
        asked.push(limit);
        return { queryId: id, repos: [] };
      },
      () => {},
      new QueryGate(),
    );
    await load.start(["a"], 2);
    await load.start(["a"]);
    expect(asked).toEqual([2, undefined]);
  });

  it("a count read for other ticks is not shown", () => {
    const v = view(ck("/w/acme-web", { isMain: true, files: [fc("untracked", "n.md", "added")], moreUntracked: 123 }));
    const s: UncommittedState = { loading: false, view: v, error: null };
    expect(countFor(s, "a", ["a", "b"])).toBeNull();
    expect(countFor(s, "a\nb", ["a", "b"])).toBe(124);
    expect(countFor({ loading: false, view: null, error: null }, "a", ["a"])).toBeNull();
    expect(countFor(s, null, [])).toBeNull();
  });
});
