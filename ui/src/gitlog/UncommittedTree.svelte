<script lang="ts">
  import { tick, untrack } from "svelte";
  import { iconFor, type IconTheme } from "../lib/icons";
  import { foldersOf, STATUS_WORD } from "./changes";
  import { NAV_KEYS, navigate, type NavKey } from "./log";
  import { colorVar } from "./repos";
  import {
    checkoutLabel,
    checkoutRowId,
    entryKey,
    folderRowId,
    isNestedRepo,
    NESTED_REPO,
    repoRowId,
    stageMarker,
    uncommittedCount,
    uncommittedLetter,
    uncommittedRows,
    UNCOMMITTED_EMPTY,
    UNCOMMITTED_UNBORN,
    type CheckoutUncommitted,
    type RepoUncommitted,
    type UncommittedFile,
    type UncommittedView,
    type UncRow,
  } from "./uncommitted";

  // The Uncommitted side: every ticked repository's checkouts with uncommitted files, one tree
  // (repo → checkout → folder → file) with the review's Material icons, a status letter and the
  // stage word on each file. One tab stop (roving); arrows move, ←/→ fold, Enter opens the diff.
  let {
    view,
    loading,
    error,
    ticked,
    repoName,
    repoColor,
    active,
    theme,
    onopen,
    onrefresh,
  }: {
    view: UncommittedView | null;
    loading: boolean;
    error: string | null;
    /** How many repositories are ticked. */
    ticked: number;
    repoName: (id: string) => string;
    repoColor: (id: string) => number;
    /** The `entryKey` of the file whose diff is open. */
    active: string | null;
    theme: IconTheme;
    onopen: (repo: string, c: CheckoutUncommitted, f: UncommittedFile) => void;
    onrefresh: () => void;
  } = $props();

  let collapsed = $state(new Set<string>());
  let focusId = $state<string | null>(null);
  let treeEl: HTMLDivElement | undefined = $state();

  const rows = $derived(view ? uncommittedRows(view, collapsed) : []);
  const ids = $derived(rows.map((r) => r.id));
  const activeId = $derived(active ? `f:${active}` : null);
  // The one tab stop: the focused row, else the open file, else the first row.
  const tabId = $derived(focusId && ids.includes(focusId) ? focusId : activeId && ids.includes(activeId) ? activeId : (ids[0] ?? null));

  // The open file's repo, checkout and folders are never hidden from it.
  $effect(() => {
    const k = active;
    if (!k) return;
    const [repo, checkout, , ...rest] = k.split("\u0001");
    const path = rest.join("\u0001");
    if (!path) return;
    const hide = [repoRowId(repo), checkoutRowId(repo, checkout), ...foldersOf(path).map((f) => folderRowId(repo, checkout, f))];
    // Only when the open file changes: collapsing one of its folders afterwards is the user's call.
    untrack(() => {
      if (!hide.some((h) => collapsed.has(h))) return;
      const next = new Set(collapsed);
      for (const h of hide) next.delete(h);
      collapsed = next;
    });
  });

  const pad = (depth: number) => 12 + depth * 14;
  /** The same rule as the switch's count: a file staged and unstaged is one file. */
  const fileCount = (r: RepoUncommitted) => uncommittedCount({ queryId: 0, repos: [r] });
  /** Every checkout of the repo failed to read: its count would be a misleading "0 files". */
  const unreadable = (r: RepoUncommitted) => r.checkouts.length > 0 && r.checkouts.every((c) => c.error);
  const STAGE_WORD = { staged: "Staged", unstaged: "Unstaged", untracked: "Untracked", conflict: "Conflict" } as const;
  const describe = (f: UncommittedFile) =>
    isNestedRepo(f)
      ? NESTED_REPO
      : [STAGE_WORD[stageMarker(f)], f.submodule ? "submodule" : "", f.stage === "untracked" ? "" : STATUS_WORD[f.status], f.from ? `from ${f.from}` : ""]
          .filter(Boolean)
          .join(", ");

  function rowEl(id: string): HTMLElement | null {
    return treeEl?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`) ?? null;
  }
  async function focusRow(id: string | null) {
    if (!id) return;
    focusId = id;
    await tick();
    rowEl(id)?.focus();
  }

  /** Puts the keyboard in the tree: on the open file, else the first row. False when there is no row. */
  export function focus(): boolean {
    const id = activeId && ids.includes(activeId) ? activeId : (ids[0] ?? null);
    void focusRow(id);
    return id !== null;
  }

  const canToggle = (r: UncRow) => r.kind === "repo" || r.kind === "checkout" || r.kind === "folder";
  function toggle(id: string, open?: boolean) {
    const next = new Set(collapsed);
    const want = open ?? next.has(id);
    if (want) next.delete(id);
    else next.add(id);
    collapsed = next;
  }

  function activate(r: UncRow) {
    if (canToggle(r)) toggle(r.id);
    else if (r.kind === "file") onopen(r.repo, r.checkout, r.file);
  }

  /** The roving stop follows the keyboard however it got to a row (a click, Tab, a programmatic focus). */
  function onfocusin(e: FocusEvent) {
    const id = (e.target as HTMLElement | null)?.dataset?.id;
    if (id && ids.includes(id)) focusId = id;
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    const i = Math.max(0, ids.indexOf(tabId ?? ""));
    const cur = rows[i];
    if (NAV_KEYS.includes(e.key)) {
      e.preventDefault();
      const to = navigate(rows.length, i, e.key as NavKey, 8);
      if (to >= 0) void focusRow(ids[to]);
    } else if (e.key === "ArrowRight" && cur && canToggle(cur)) {
      e.preventDefault();
      if (collapsed.has(cur.id)) toggle(cur.id, true);
      else if (rows[i + 1] && rows[i + 1].depth > cur.depth) void focusRow(ids[i + 1]);
    } else if (e.key === "ArrowLeft" && cur) {
      e.preventDefault();
      if (canToggle(cur) && !collapsed.has(cur.id)) toggle(cur.id, false);
      else {
        // Up to the enclosing row.
        for (let j = i - 1; j >= 0; j--) {
          if (rows[j].depth < cur.depth) {
            void focusRow(ids[j]);
            break;
          }
        }
      }
    } else if (e.key === "Enter" || e.key === " ") {
      if (!cur) return;
      e.preventDefault();
      activate(cur);
    }
  }
</script>

<section class="unc" aria-label="Uncommitted" aria-busy={loading}>
  <div class="head">
    <p class="pane-title">Uncommitted</p>
    <button type="button" class="refresh" onclick={onrefresh} aria-label="Read uncommitted changes again" title="Refresh">
      <svg viewBox="0 0 16 16" width="13" height="13" aria-hidden="true" class:spin={loading}>
        <path d="M13 8a5 5 0 1 1-1.6-3.7M13 2.5V5h-2.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
    </button>
  </div>
  <div class="scroll">
  <!-- Not tree rows: a tree holds only items. One polite region says what went wrong with the read. -->
  <div class="notes" role="status" aria-live="polite">
    {#if error && ticked > 0}<p class="note err">Couldn't read uncommitted changes: {error}</p>{/if}
  </div>
  {#if ticked === 0}
    <div class="state"><p class="state-title">No repository is shown</p><p class="state-body">Tick one or more in Repositories.</p></div>
  {:else if view === null}
    {#if !error}
      <div class="state" aria-hidden="true">
        {#each [82, 64, 74, 58, 70] as w, i (i)}<div class="skeleton" style:width="{w}%"></div>{/each}
      </div>
    {/if}
  {:else if view.repos.length === 0}
    <div class="state" class:stale={loading}>
      <p class="state-title">{UNCOMMITTED_EMPTY.title}</p>
      <p class="state-body">{UNCOMMITTED_EMPTY.body}</p>
      <p class="state-body">{UNCOMMITTED_UNBORN}</p>
    </div>
  {:else}
    <!-- svelte-ignore a11y_interactive_supports_focus -->
    <div class="tree" role="tree" aria-label="Uncommitted files" tabindex="-1" bind:this={treeEl} {onkeydown} {onfocusin} class:stale={loading}>
      {#each rows as r (r.id)}
        {#if r.kind === "repo"}
          {@const open = !collapsed.has(r.id)}
          {@const n = fileCount(r.repo)}
          <button
            class="row root"
            role="treeitem"
            aria-selected="false"
            aria-level={1}
            aria-expanded={open}
            data-id={r.id}
            tabindex={tabId === r.id ? 0 : -1}
            style:--c={colorVar(repoColor(r.repo.repo))}
            title="{repoName(r.repo.repo)}: {unreadable(r.repo) ? "couldn't read" : `${n} ${n === 1 ? 'file' : 'files'}`}"
            onclick={() => {
              focusId = r.id;
              toggle(r.id);
            }}
          >
            <svg class="chev" class:open viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
              <path d="M6 4.5 9.5 8 6 11.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            <span class="chip"><span class="dot"></span><span class="cname">{repoName(r.repo.repo)}</span></span>
            <span class="spacer"></span>
            {#if unreadable(r.repo)}
              <span class="meta err">couldn't read</span>
            {:else}
              <span class="meta num">{n} {n === 1 ? "file" : "files"}</span>
            {/if}
          </button>
        {:else if r.kind === "checkout"}
          {@const open = !collapsed.has(r.id)}
          {@const l = checkoutLabel(r.checkout)}
          <button
            class="row"
            role="treeitem"
            aria-selected="false"
            aria-level={2}
            aria-expanded={open}
            data-id={r.id}
            tabindex={tabId === r.id ? 0 : -1}
            style:padding-left="{pad(r.depth)}px"
            title={r.checkout.path}
            aria-label="{l.name}, {l.detail}"
            onclick={() => {
              focusId = r.id;
              toggle(r.id);
            }}
          >
            <svg class="chev" class:open viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
              <path d="M6 4.5 9.5 8 6 11.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            <svg class="branch" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
              <circle cx="5" cy="3.5" r="1.6" fill="none" stroke="currentColor" stroke-width="1.3" />
              <circle cx="5" cy="12.5" r="1.6" fill="none" stroke="currentColor" stroke-width="1.3" />
              <circle cx="11" cy="5.5" r="1.6" fill="none" stroke="currentColor" stroke-width="1.3" />
              <path d="M5 5.1v5.8M11 7.1c0 2.4-6 1.6-6 3.8" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
            </svg>
            <span class="name cko">{l.name}</span>
            <span class="detail">{l.detail}</span>
          </button>
        {:else if r.kind === "folder"}
          {@const open = !collapsed.has(r.id)}
          <button
            class="row"
            role="treeitem"
            aria-selected="false"
            aria-level={r.depth + 1}
            aria-expanded={open}
            data-id={r.id}
            tabindex={tabId === r.id ? 0 : -1}
            style:padding-left="{pad(r.depth)}px"
            title={r.node.rel}
            onclick={() => {
              focusId = r.id;
              toggle(r.id);
            }}
          >
            <svg class="chev" class:open viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
              <path d="M6 4.5 9.5 8 6 11.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            <img class="icon" src={iconFor(r.node.name, "folder", open, theme)} alt="" draggable="false" />
            <span class="name">{r.node.name}</span>
          </button>
        {:else if r.kind === "file"}
          {@const f = r.file}
          {@const nested = isNestedRepo(f)}
          {@const isActive = active === entryKey(r.repo, r.checkout.path, f)}
          {@const marker = stageMarker(f)}
          <button
            class="row file"
            class:selected={isActive}
            role="treeitem"
            aria-selected={isActive}
            aria-level={r.depth + 1}
            data-id={r.id}
            tabindex={tabId === r.id ? 0 : -1}
            style:padding-left="{pad(r.depth)}px"
            title="{f.path} · {describe(f)}"
            aria-label="{r.node.name}{nested ? '/' : ''}, {describe(f)}"
            onclick={() => {
              focusId = r.id;
              onopen(r.repo, r.checkout, f);
            }}
          >
            <span class="chev-gap" aria-hidden="true"></span>
            <img class="icon" src={iconFor(r.node.name, nested || f.submodule ? "folder" : "file", false, theme)} alt="" draggable="false" />
            <span class="name">{r.node.name}{nested ? "/" : ""}</span>
            {#if f.from}<span class="from" aria-hidden="true">← {f.from.split("/").pop()}</span>{/if}
            <span class="spacer"></span>
            {#if nested}
              <span class="marker" aria-hidden="true">{NESTED_REPO}</span>
            {:else}
              {#if f.submodule}<span class="marker" aria-hidden="true">submodule</span>{/if}
              <span class="marker m-{marker}" aria-hidden="true">{marker}</span>
            {/if}
            <span class="badge s-{f.status}" class:b-untracked={f.stage === "untracked"} class:b-conflict={f.stage === "conflicted"} aria-hidden="true">{uncommittedLetter(f)}</span>
          </button>
        {:else}
          <!-- "+N more" and a checkout that could not be read: rows of the tree, with nothing to open. -->
          <div
            class="row info"
            class:err={r.kind === "error"}
            role="treeitem"
            aria-selected="false"
            aria-level={r.depth + 1}
            data-id={r.id}
            tabindex={tabId === r.id ? 0 : -1}
            style:padding-left="{pad(r.depth) + 20}px"
            title={r.kind === "error" ? r.title : r.text}
          >
            <span class="name">{r.text}</span>
          </div>
        {/if}
      {/each}
    </div>
  {/if}
  </div>
</section>

<style>
  .unc {
    flex: 1 1 0;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  /* The header sits outside the scroller, so ↻ stays in view and never covers a focused row. */
  .scroll {
    flex: 1 1 0;
    min-height: 0;
    overflow: auto;
  }
  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px var(--pad) 2px;
  }
  .pane-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-small);
    font-weight: 600;
    color: var(--muted);
  }
  .refresh {
    flex: none;
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-control);
    color: var(--muted);
  }
  .refresh:hover {
    background: var(--hover);
    color: var(--text);
  }
  .spin {
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .refresh:focus-visible,
  .row:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: -2px;
  }
  .notes:empty {
    display: none;
  }
  .note {
    margin: 0;
    padding: 4px var(--pad);
    font-size: var(--fs-small);
    line-height: 1.5;
    color: var(--error-ink);
  }
  .state {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 24px var(--pad);
  }
  .state-title {
    font-weight: 600;
  }
  .state-body {
    max-width: 420px;
    font-size: var(--fs-small);
    line-height: 1.5;
    color: var(--muted);
  }
  .skeleton {
    align-self: stretch;
    height: 12px;
    margin: 8px 0;
    border-radius: 4px;
    background: var(--hover);
  }
  .tree {
    padding: 2px 0 16px;
  }
  .tree:focus {
    outline: none;
  }
  .stale {
    opacity: 0.6;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    height: var(--row-h);
    padding-right: 10px;
    overflow: hidden;
    white-space: nowrap;
    text-align: left;
    color: var(--text);
  }
  .row.root {
    padding-left: 12px;
    margin-top: 2px;
  }
  .row:hover:not(.info) {
    background: var(--hover);
  }
  .row.selected {
    background: var(--active);
  }
  .row.info {
    font-size: var(--fs-small);
    color: var(--muted);
  }
  .row.info.err {
    color: var(--error-ink);
  }
  .chev {
    flex: none;
    margin-right: -2px;
    color: var(--faint);
    transition: transform 120ms var(--ease);
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .chev-gap {
    flex: none;
    width: 14px;
  }
  .icon {
    flex: none;
    width: 16px;
    height: 16px;
  }
  .branch {
    flex: none;
    color: var(--muted);
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    height: 20px;
    padding: 0 7px;
    border-radius: var(--radius-chip);
    font-size: var(--fs-meta);
    font-weight: 500;
    color: var(--c);
    background: color-mix(in srgb, var(--c) 12%, transparent);
  }
  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--c);
  }
  .cname,
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cko {
    flex: none;
    max-width: 60%;
    font-weight: 500;
  }
  .detail {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: var(--fs-meta);
    color: var(--faint);
  }
  .meta {
    flex: none;
    font-size: var(--fs-meta);
    color: var(--faint);
  }
  .meta.err {
    color: var(--error-ink);
  }
  .from {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: var(--fs-meta);
    color: var(--faint);
  }
  .spacer {
    flex: 1;
    min-width: 4px;
  }
  .marker {
    flex: none;
    font-size: var(--fs-meta);
    color: var(--faint);
  }
  .marker.m-conflict {
    color: var(--negative);
  }
  .badge {
    flex: none;
    width: 16px;
    text-align: center;
    font-family: var(--font-mono);
    font-size: var(--fs-meta);
    font-weight: 600;
    color: var(--pending);
  }
  .badge.s-added,
  .badge.s-copied,
  .badge.b-untracked {
    color: var(--untracked);
  }
  .badge.s-deleted,
  .badge.b-conflict {
    color: var(--negative);
  }
  .badge.s-renamed,
  .badge.s-typeChanged {
    color: var(--muted);
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
    .chev {
      transition: none;
    }
  }
</style>
