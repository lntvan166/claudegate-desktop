// The Uncommitted side of the Git log view (gitlog_uncommitted.rs): every ticked repository's
// checkouts with uncommitted files. Types only for now.
import type { FileStatus } from "./changes";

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
};

export type RepoUncommitted = { repo: string; checkouts: CheckoutUncommitted[] };

export type UncommittedView = { queryId: number; repos: RepoUncommitted[] };

export type UncommittedSide = "head" | "index" | "worktree";
