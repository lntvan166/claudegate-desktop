import { describe, expect, it } from "vitest";
import { folderUncommitted, markGlyph, markLabel, markMap, markPaths, mergeMarks, markTooltip, type GitMarkKind, type PathMark } from "./gitMark";
import { buildTree } from "./tree";

const mk = (path: string, mark: GitMarkKind): PathMark => ({ path, mark, repo: "/w/shop-api", head: "0123456789abcdef0123456789abcdef01234567" });

describe("the mark of a row", () => {
  it("uses one glyph per state, staged and modified alike", () => {
    expect(markGlyph("committed")).toBe("✓");
    expect(markGlyph("modified")).toBe("●");
    expect(markGlyph("staged")).toBe("●");
    expect(markGlyph("untracked")).toBe("U");
    expect(markGlyph("deleted")).toBe("D");
  });

  it("says the design's tooltips word for word", () => {
    expect(markTooltip(mk("/w/shop-api/a.ts", "committed"))).toBe("Current file committed in shop-api (HEAD 0123456)");
    expect(markTooltip({ mark: "committed", repo: "/w/shop-api/", head: null })).toBe("Current file committed in shop-api");
    expect(markTooltip(mk("a", "modified"))).toBe("Modified, not committed");
    expect(markTooltip(mk("a", "staged"))).toBe("Staged, not committed");
    expect(markTooltip(mk("a", "untracked"))).toBe("New file, not tracked by git");
    expect(markTooltip(mk("a", "deleted"))).toBe("Deleted, not committed");
    expect(markTooltip({ mark: "committed", repo: "C:\\src\\shop-api", head: null })).toBe("Current file committed in shop-api");
  });

  it("gives every state a spoken label, so colour never carries it alone", () => {
    const kinds: GitMarkKind[] = ["committed", "modified", "staged", "untracked", "deleted"];
    const labels = kinds.map(markLabel);
    expect(new Set(labels).size).toBe(kinds.length);
    for (const l of labels) expect(l.length).toBeGreaterThan(0);
  });
});

describe("folders", () => {
  const rows = [
    { rel: "src/api/client.ts", path: "/w/src/api/client.ts" },
    { rel: "src/api/orders.ts", path: "/w/src/api/orders.ts" },
    { rel: "docs/a.md", path: "/w/docs/a.md" },
    { rel: "docs/b.md", path: "/w/docs/b.md" },
    { rel: "scratch/x.txt", path: "/w/scratch/x.txt" },
  ];
  const tree = buildTree(rows);
  const folder = (name: string) => tree.find((n) => n.name === name)!;

  it("shows the dot when any file below is not committed", () => {
    const marks = markMap({ queryId: 1, marks: [mk("/w/src/api/client.ts", "committed"), mk("/w/src/api/orders.ts", "untracked"), mk("/w/docs/a.md", "committed"), mk("/w/docs/b.md", "committed")] });
    expect(folderUncommitted(folder("src/api"), marks)).toBe(true);
    expect(folderUncommitted(folder("docs"), marks)).toBe(false);
    // No marks at all (outside any repository): nothing to say.
    expect(folderUncommitted(folder("scratch"), marks)).toBe(false);
  });

  it("counts every uncommitted state", () => {
    for (const k of ["modified", "staged", "untracked", "deleted"] as const) {
      expect(folderUncommitted(folder("docs"), markMap({ queryId: 1, marks: [mk("/w/docs/b.md", k)] }))).toBe(true);
    }
  });
});

describe("markPaths", () => {
  it("asks once per path across the three tabs, sorted", () => {
    const r = (path: string) => ({ id: `t::${path}`, path, rel: path, scope: "/w", decidedAt: "t", added: 0, removed: 0 });
    const p = (path: string) => ({ path, rel: path, scope: "/w", newFile: false, capturedAt: null, added: 0, removed: 0, waiting: false, rejectOutcome: "restore" as const });
    expect(markPaths({ pending: [p("/w/b"), p("/w/a")], accepted: [r("/w/a"), r("/w/c"), r("/w/c")], rejected: [r("/w/d")] })).toEqual(["/w/a", "/w/b", "/w/c", "/w/d"]);
  });
});

describe("mergeMarks", () => {
  it("keeps the old mark only for a path whose repository could not be read", () => {
    const prev = markMap({ queryId: 1, marks: [mk("/w/a", "modified"), mk("/w/b", "committed"), mk("/w/c", "staged")] });
    const next = mergeMarks(prev, { queryId: 2, marks: [mk("/w/a", "committed")], unknown: ["/w/b"] });
    expect(next.get("/w/a")?.mark).toBe("committed");
    expect(next.get("/w/b")?.mark).toBe("committed");
    // Read fine and no mark now (committed away, ignored, or gone): dropped.
    expect(next.has("/w/c")).toBe(false);
  });
});

describe("folder memo", () => {
  it("answers per marks map, so a new read is never served an old answer", () => {
    const tree = buildTree([{ rel: "d/x.ts", path: "/w/d/x.ts" }]);
    const dirty = markMap({ queryId: 1, marks: [mk("/w/d/x.ts", "modified")] });
    const clean = markMap({ queryId: 2, marks: [mk("/w/d/x.ts", "committed")] });
    expect(folderUncommitted(tree[0], dirty)).toBe(true);
    expect(folderUncommitted(tree[0], clean)).toBe(false);
    expect(folderUncommitted(tree[0], dirty)).toBe(true);
  });
});
