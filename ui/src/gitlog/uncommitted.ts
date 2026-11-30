// The Uncommitted side of the Git log view (gitlog_uncommitted.rs): every ticked repository's
// checkouts with uncommitted files, drawn as repo → checkout → folder → file, and which sides of a
// file each row reads. Pure; UncommittedTree.svelte and GitLogView.svelte draw from it.
import { buildTree, type TreeNode } from "../lib/tree";
import type { BlameSides } from "./blame";
import { statusLetter, visibleNodes, type FileStatus } from "./changes";
import { isStale, queryGate, shortSha, type QueryGate } from "./log";

export type Stage = "staged" | "unstaged" | "untracked" | "conflicted";

export type UncommittedFile = { stage: Stage; path: string; status: FileStatus; from: string | null; conflict: string | null; submodule: boolean };

export type CheckoutUncommitted = {
  path: string;
  isMain: boolean;
  branch: string | null;
  head: string | null;
  files: UncommittedFile[];
  moreUntracked: number;
  error: string | null;
  /** The read failed because the checkout's folder is gone (a stale worktree). */
  gone: boolean;
};

export type RepoUncommitted = { repo: string; checkouts: CheckoutUncommitted[] };

export type UncommittedView = { queryId: number; repos: RepoUncommitted[] };

export type UncommittedSide = "head" | "index" | "worktree";

export const UNCOMMITTED_EMPTY = { title: "No uncommitted changes in the ticked repositories", body: "Edits, staged files and new files show here." };
/** Discovery needs a commit to find a repository by, so an unborn one never reaches this view. */
export const UNCOMMITTED_UNBORN = "Repositories with no commits yet aren't listed.";
export const NESTED_REPO = "nested repository (not added)";

const detached = (head: string | null) => (head ? `detached at ${shortSha(head)}` : "detached");

/** The main checkout by that name with its branch beside it; a worktree by its branch with its folder beside it. */
export function checkoutLabel(c: CheckoutUncommitted): { name: string; detail: string } {
  if (c.isMain) return { name: "Main checkout", detail: c.branch ?? detached(c.head) };
  return { name: c.branch ?? detached(c.head), detail: c.path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? c.path };
}

export function stageMarker(f: UncommittedFile): "staged" | "unstaged" | "untracked" | "conflict" {
  return f.stage === "conflicted" ? "conflict" : f.stage;
}

export function uncommittedLetter(f: UncommittedFile): string {
  if (f.stage === "untracked") return "U";
  if (f.stage === "conflicted") return "!";
  return statusLetter({ path: f.path, status: f.status, added: null, removed: null });
}

/** An untracked folder git lists whole because it is a repository of its own (`tools/scratch/`). */
export const isNestedRepo = (f: Pick<UncommittedFile, "stage" | "path">) => f.stage === "untracked" && f.path.endsWith("/");

export const entryKey = (repo: string, checkout: string, f: Pick<UncommittedFile, "stage" | "path">) => `${repo}\u0001${checkout}\u0001${f.stage}\u0001${f.path}`;

export type SideRead = { side: UncommittedSide; path: string };

/**
 * The two sides a row compares. Staged: HEAD ↔ index. Unstaged: index ↔ working tree. Untracked:
 * nothing ↔ working tree. Conflicted: HEAD ↔ the working tree with git's markers in it. A null side
 * is a file that side does not have. A submodule or a nested repository has no file to read: null.
 */
export function uncommittedSides(f: UncommittedFile): { left: SideRead | null; right: SideRead | null } | null {
  if (f.submodule || isNestedRepo(f)) return null;
  const p = f.path;
  switch (f.stage) {
    case "staged":
      return {
        left: f.status === "added" ? null : { side: "head", path: f.from ?? p },
        right: f.status === "deleted" ? null : { side: "index", path: p },
      };
    case "unstaged":
      return {
        left: f.status === "added" ? null : { side: "index", path: f.from ?? p },
        right: f.status === "deleted" ? null : { side: "worktree", path: p },
      };
    case "untracked":
      return { left: null, right: { side: "worktree", path: p } };
    case "conflicted":
      return { left: { side: "head", path: p }, right: { side: "worktree", path: p } };
  }
}

/**
 * A staged submodule's sides: the commit HEAD records against the one the index records, read as
 * `Subproject commit <sha>` lines. An unstaged one moved inside its own folder, which is no commit
 * of this repository: nothing to read.
 */
export function submoduleSides(f: UncommittedFile): { left: SideRead | null; right: SideRead | null } | null {
  if (!f.submodule || f.stage !== "staged") return null;
  return {
    left: f.status === "added" ? null : { side: "head", path: f.from ?? f.path },
    right: f.status === "deleted" ? null : { side: "index", path: f.path },
  };
}

/**
 * Blame runs on a commit, so only a side that is HEAD's version can be blamed: the left side of a
 * staged row, and the left side of an unstaged row whose index side is still HEAD's (no staged
 * twin). The index and the working tree are no commit.
 */
export function uncommittedBlameSides(repo: string, c: CheckoutUncommitted, f: UncommittedFile): BlameSides {
  const none = { original: null, modified: null };
  if (!c.head || f.submodule || f.status === "added") return none;
  if (f.stage === "staged") return { original: { repo, rev: c.head, path: f.from ?? f.path }, modified: null };
  if (f.stage === "unstaged" && !f.from && !c.files.some((x) => x.stage === "staged" && x.path === f.path)) {
    return { original: { repo, rev: c.head, path: f.path }, modified: null };
  }
  return none;
}

// ---- the tree ---------------------------------------------------------------------------------

export type UncItem = { rel: string; file: UncommittedFile };
export type UncNode = TreeNode<UncItem>;

export type UncRow =
  | { kind: "repo"; id: string; depth: number; repo: RepoUncommitted }
  | { kind: "checkout"; id: string; depth: number; repo: string; checkout: CheckoutUncommitted }
  | { kind: "folder"; id: string; depth: number; repo: string; checkout: CheckoutUncommitted; node: UncNode }
  | { kind: "file"; id: string; depth: number; repo: string; checkout: CheckoutUncommitted; node: UncNode; file: UncommittedFile }
  | { kind: "more"; id: string; depth: number; repo: string; checkout: CheckoutUncommitted; text: string }
  | { kind: "error"; id: string; depth: number; repo: string; checkout: CheckoutUncommitted; text: string; title: string };

export const WORKTREE_GONE = "This worktree's folder is gone. Run `git worktree prune` in the repository to clean it up.";

/** A checkout's error row: what to do about a stale worktree, else what failed. The tooltip keeps the reason as reported. */
export function errorText(c: CheckoutUncommitted, error: string): { text: string; title: string } {
  if (c.gone && !c.isMain) return { text: WORKTREE_GONE, title: error };
  const text = `Couldn't read ${checkoutLabel(c).name}: ${error}`;
  return { text, title: text };
}

export const repoRowId = (repo: string) => `r:${repo}`;
export const checkoutRowId = (repo: string, checkout: string) => `c:${repo}\u0001${checkout}`;
export const folderRowId = (repo: string, checkout: string, rel: string) => `d:${repo}\u0001${checkout}\u0001${rel}`;
export const fileRowId = (repo: string, checkout: string, f: Pick<UncommittedFile, "stage" | "path">) => `f:${entryKey(repo, checkout, f)}`;

/** Staged before unstaged for the same path (the tree keeps equal names in this order). */
const STAGE_RANK: Record<Stage, number> = { conflicted: 0, staged: 1, unstaged: 2, untracked: 3 };

/** The rows on screen, in order; `collapsed` holds repo, checkout and folder row ids. */
export function uncommittedRows(view: UncommittedView, collapsed: ReadonlySet<string>): UncRow[] {
  const out: UncRow[] = [];
  for (const r of view.repos) {
    const rid = repoRowId(r.repo);
    out.push({ kind: "repo", id: rid, depth: 0, repo: r });
    if (collapsed.has(rid)) continue;
    for (const c of r.checkouts) {
      const cid = checkoutRowId(r.repo, c.path);
      out.push({ kind: "checkout", id: cid, depth: 1, repo: r.repo, checkout: c });
      if (collapsed.has(cid)) continue;
      if (c.error) {
        out.push({ kind: "error", id: `e:${cid}`, depth: 2, repo: r.repo, checkout: c, ...errorText(c, c.error) });
        continue;
      }
      const prefix = folderRowId(r.repo, c.path, "");
      const closed = new Set([...collapsed].filter((k) => k.startsWith(prefix)).map((k) => k.slice(prefix.length)));
      const files = [...c.files].sort((a, b) => STAGE_RANK[a.stage] - STAGE_RANK[b.stage]);
      const tree = buildTree(files.map((file) => ({ rel: file.path, file })));
      for (const v of visibleNodes(tree, closed)) {
        const depth = v.depth + 2;
        if (v.node.kind === "folder") out.push({ kind: "folder", id: folderRowId(r.repo, c.path, v.node.rel), depth, repo: r.repo, checkout: c, node: v.node });
        else if (v.node.item) {
          const file = v.node.item.file;
          out.push({ kind: "file", id: fileRowId(r.repo, c.path, file), depth, repo: r.repo, checkout: c, node: v.node, file });
        }
      }
      if (c.moreUntracked > 0) {
        const n = c.moreUntracked;
        out.push({ kind: "more", id: `m:${cid}`, depth: 2, repo: r.repo, checkout: c, text: `+${n} more untracked ${n === 1 ? "file" : "files"}` });
      }
    }
  }
  return out;
}

/** The open file as the new answer lists it (same repo, checkout, stage and path), or null once it is gone. */
export function stillListed(
  view: UncommittedView,
  open: { repo: string; checkout: string; file: UncommittedFile },
): { c: CheckoutUncommitted; f: UncommittedFile } | null {
  const c = view.repos.find((r) => r.repo === open.repo)?.checkouts.find((x) => x.path === open.checkout);
  const f = c?.files.find((x) => x.stage === open.file.stage && x.path === open.file.path);
  return c && f ? { c, f } : null;
}

// ---- the read -----------------------------------------------------------------------------------

export type UncommittedState = { loading: boolean; view: UncommittedView | null; error: string | null };
export const EMPTY_UNCOMMITTED: UncommittedState = { loading: false, view: null, error: null };

/**
 * One read at a time: a new `start` supersedes the one in flight, whose answer is then dropped. The
 * last view stays while the next one loads, and after a failure. A STALE answer for the current read
 * ends the loading with no error (and no hang).
 */
export class UncommittedLoad {
  private current = 0;
  private key: string | null = null;
  state: UncommittedState = EMPTY_UNCOMMITTED;

  constructor(
    private readonly fetch: (id: number, repos: string[], limit?: number) => Promise<UncommittedView>,
    private readonly onstate: (s: UncommittedState) => void,
    private readonly gate: QueryGate = queryGate,
  ) {}

  /** `repos.join("\n")` of the last answer that landed. */
  get reposKey(): string | null {
    return this.key;
  }

  private set(s: UncommittedState) {
    this.state = s;
    this.onstate(s);
  }

  /** `limit`: status reads run at once (the backend's default, 8, when left out). */
  async start(repos: string[], limit?: number): Promise<void> {
    const id = this.gate.begin();
    this.current = id;
    const ask = [...repos];
    this.set({ ...this.state, loading: true, error: null });
    try {
      const view = await this.fetch(id, ask, limit);
      if (id !== this.current) return;
      // An answer for another query id is no answer to this one.
      if (view.queryId !== id) return this.set({ ...this.state, loading: false, error: null });
      this.key = ask.join("\n");
      this.set({ loading: false, view, error: null });
    } catch (e) {
      if (id !== this.current) return;
      this.set({ ...this.state, loading: false, error: isStale(e) ? null : String(e) });
    }
  }
}

// ---- the count on the switch --------------------------------------------------------------------

/**
 * Files not committed yet: each `(repo, checkout, path)` once (a file both staged and unstaged is
 * one file), plus each checkout's untracked files past the list's cap. A checkout that could not
 * be read counts nothing.
 */
export function uncommittedCount(view: UncommittedView): number {
  let n = 0;
  for (const r of view.repos) {
    for (const c of r.checkouts) {
      if (c.error) continue;
      n += new Set(c.files.map((f) => f.path)).size + c.moreUntracked;
    }
  }
  return n;
}

/** The switch never says "0": nothing to show is no number at all. */
export function switchCount(n: number | null): string | null {
  return n === null || n === 0 ? null : String(n);
}

/** Window focus reads again at most this often, counted from when the last read landed. */
export const FOCUS_REFRESH_MS = 5000;

/**
 * Whether window focus may start a read. Never while one is in flight: a new start supersedes
 * (and kills) the running one, so a sweep slower than the throttle would never finish. The
 * throttle runs from when the last read landed, not from when it started.
 */
export function focusRefreshDue(now: number, lastLanded: number | null, loading: boolean): boolean {
  if (loading) return false;
  return lastLanded === null || now - lastLanded >= FOCUS_REFRESH_MS;
}

/** Status reads at once for a focus read while the Commits side shows: it leaves the pool to log paging. */
export const FOCUS_BACKGROUND_AT_ONCE = 2;

/**
 * How a read started by window focus runs: `null` skips it, else `limit` caps the status reads
 * run at once (`undefined`: the backend's default). Nothing ticked reads nothing. On the Commits
 * side it is a background read of the switch's count: skipped while the log is paging, and at
 * most [`FOCUS_BACKGROUND_AT_ONCE`] reads at once otherwise. On the Uncommitted side it is the
 * shown view and runs at full width.
 */
export function focusRead(o: { ticked: number; uncommittedShown: boolean; logPaging: boolean }): { limit: number | undefined } | null {
  if (o.ticked === 0) return null;
  if (o.uncommittedShown) return { limit: undefined };
  if (o.logPaging) return null;
  return { limit: FOCUS_BACKGROUND_AT_ONCE };
}

/** The count, only when the shown view was read for exactly the repositories ticked now. */
export function countFor(s: UncommittedState, readFor: string | null, ticked: string[]): number | null {
  if (!s.view || readFor === null || readFor !== ticked.join("\n")) return null;
  return uncommittedCount(s.view);
}
