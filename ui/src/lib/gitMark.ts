// The git mark on a Review row (review_marks.rs): whether the file's current content is committed.
// Pure: FileTree.svelte draws it, App.svelte asks for it.
import type { ProjectView } from "./api";
import type { TreeNode } from "./tree";

export type GitMarkKind = "committed" | "modified" | "staged" | "untracked" | "deleted";

/** One row's mark, by the path its session stores. */
export type PathMark = { path: string; mark: GitMarkKind; repo: string; head: string | null };

export type ReviewMarksView = { queryId: number; marks: PathMark[] };

/** The marks by path. */
export type MarkMap = ReadonlyMap<string, PathMark>;

export const NO_MARKS: MarkMap = new Map();

export function markMap(v: ReviewMarksView): MarkMap {
  return new Map(v.marks.map((m) => [m.path, m]));
}

const GLYPH: Record<GitMarkKind, string> = { committed: "✓", modified: "●", staged: "●", untracked: "U", deleted: "D" };

export const markGlyph = (k: GitMarkKind) => GLYPH[k];

const baseName = (p: string) => p.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || p;

/** The tooltip, word for word from the design. */
export function markTooltip(m: Pick<PathMark, "mark" | "repo" | "head">): string {
  switch (m.mark) {
    case "committed":
      return m.head ? `Committed in ${baseName(m.repo)} (HEAD ${m.head.slice(0, 7)})` : `Committed in ${baseName(m.repo)}`;
    case "modified":
      return "Modified, not committed";
    case "staged":
      return "Staged, not committed";
    case "untracked":
      return "New file, not tracked by git";
    case "deleted":
      return "Deleted, not committed";
  }
}

/** What a screen reader hears after the row's name: the meaning, never the colour. */
export function markLabel(k: GitMarkKind): string {
  switch (k) {
    case "committed":
      return "committed";
    case "modified":
      return "modified, not committed";
    case "staged":
      return "staged, not committed";
    case "untracked":
      return "new file, not tracked by git";
    case "deleted":
      return "deleted, not committed";
  }
}

export const isUncommitted = (k: GitMarkKind) => k !== "committed";

export const FOLDER_TOOLTIP = "Has files that are not committed";
export const FOLDER_LABEL = "has uncommitted files";

/** Whether any file under `n` carries an uncommitted mark: a folder row then shows `●`. */
export function folderUncommitted<T extends { path: string }>(n: TreeNode<T>, marks: MarkMap): boolean {
  if (n.kind === "file") {
    const m = n.item ? marks.get(n.item.path) : undefined;
    return !!m && isUncommitted(m.mark);
  }
  return (n.children ?? []).some((c) => folderUncommitted(c, marks));
}

/** Every path the three tabs show, each once, sorted: what one refresh asks marks for. */
export function markPaths(v: Pick<ProjectView, "pending" | "accepted" | "rejected">): string[] {
  const all = new Set<string>();
  for (const p of v.pending) all.add(p.path);
  for (const r of v.accepted) all.add(r.path);
  for (const r of v.rejected) all.add(r.path);
  return [...all].sort();
}
