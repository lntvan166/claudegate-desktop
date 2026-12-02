<script lang="ts">
  import { popoverLeft } from "../lib/popover";
  import { onMount } from "svelte";
  import { checkUpdate, installUpdate, onUpdateProgress } from "../lib/api";
  import { writeClipboard } from "../lib/clipboard";
  import {
    FIRST_CHECK_MS,
    RECHECK_MS,
    busyLabel,
    chipLabel,
    isCancel,
    summary,
    type UpdateStage,
    type UpdateView,
  } from "../lib/update";

  /** Told whether an install is in flight (the auto-switch waits for it). */
  let { onbusy }: { onbusy?: (busy: boolean) => void } = $props();

  // Nothing shows until a newer release exists; a failed check (offline) stays silent.
  let update: UpdateView | null = $state(null);
  let open = $state(false);
  let busy = $state(false);
  let copied = $state(false);
  let error: string | null = $state(null);
  /** A dismissed password prompt: said plainly, not as an error. */
  let note: string | null = $state(null);
  /** Where a .deb install has got to, from the backend's progress events. */
  let stage: UpdateStage | null = $state(null);
  $effect(() => onbusy?.(busy));
  /** A .deb install shows its terminal command only on request. */
  let showCommand = $state(false);
  /** The command is shown: always for a copy that can't update itself, on request for a .deb. */
  const commandShown = $derived.by(() => {
    const u = update as UpdateView | null;
    return !!u?.command && (!u.canInstall || showCommand);
  });

  let wrap: HTMLDivElement | undefined = $state();
  let chip: HTMLButtonElement | undefined = $state();
  /** Set while open: the popover's left edge, so it stays inside a narrow window. */
  let popLeft: number | null = $state(null);
  const POP_WIDTH = 380;

  function place() {
    if (!chip || !wrap) return;
    popLeft = popoverLeft(chip.getBoundingClientRect(), wrap.getBoundingClientRect().left, POP_WIDTH, window.innerWidth);
  }
  $effect.pre(() => {
    if (open) place();
  });

  async function check() {
    try {
      update = await checkUpdate();
    } catch {
      // Offline, or GitHub unreachable: try again at the next interval.
    }
  }

  function close(refocus = true) {
    open = false;
    if (refocus) chip?.focus();
  }

  async function install() {
    busy = true;
    error = null;
    note = null;
    stage = null;
    try {
      await installUpdate(); // restarts the app on success
    } catch (e) {
      const msg = String(e);
      if (isCancel(msg)) note = msg;
      else error = msg;
      busy = false;
      stage = null;
    }
  }

  async function copy() {
    if (!update?.command) return;
    try {
      await writeClipboard(update.command);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch (e) {
      error = `Couldn't copy: ${e}`;
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  }

  function outside(e: PointerEvent) {
    if (open && !wrap?.contains(e.target as Node)) close(false);
  }

  onMount(() => {
    const first = setTimeout(() => void check(), FIRST_CHECK_MS);
    const every = setInterval(() => void check(), RECHECK_MS);
    let unlisten: (() => void) | undefined;
    let gone = false;
    void onUpdateProgress((p) => {
      if (busy) stage = p.stage;
    }).then((u) => (gone ? u() : (unlisten = u)));
    return () => {
      gone = true;
      unlisten?.();
      clearTimeout(first);
      clearInterval(every);
    };
  });
</script>

<svelte:window onpointerdown={outside} onresize={() => open && place()} />

{#if update}
  <div class="update" bind:this={wrap}>
    <button
      class="chip"
      class:open
      bind:this={chip}
      aria-haspopup="dialog"
      aria-expanded={open}
      title="A newer ClaudeGate is available"
      onclick={() => (open ? close() : ((open = true), (error = null), (note = null)))}
    >
      <span class="dot" aria-hidden="true"></span>
      <span class="chip-text">{chipLabel(update)}</span>
    </button>

    {#if open}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="pop" style:left={popLeft === null ? undefined : `${popLeft}px`} style:right={popLeft === null ? undefined : "auto"} role="dialog" aria-label="Update" data-confirm tabindex="-1" {onkeydown}>
        <p class="title">ClaudeGate {update.version}</p>
        <p class="body">{summary(update)}</p>
        {#if commandShown}
          <code class="cmd">{update.command}</code>
        {/if}
        {#if update.notes}
          <p class="notes">{update.notes}</p>
        {/if}
        {#if error}
          <p class="banner error" role="alert">{error}</p>
        {/if}
        {#if note}
          <p class="banner note" role="status">{note}</p>
        {/if}
        <div class="buttons">
          {#if update.canInstall}
            <button class="btn go" disabled={busy} aria-live="polite" onclick={() => void install()}>
              {busy ? busyLabel(stage) : "Install and restart"}
            </button>
            {#if commandShown}
              <button class="btn" disabled={busy} onclick={() => void copy()}>{copied ? "Copied" : "Copy command"}</button>
            {/if}
          {:else}
            <button class="btn go" onclick={() => void copy()}>{copied ? "Copied" : "Copy command"}</button>
          {/if}
          <button class="btn" disabled={busy} onclick={() => close()}>Later</button>
        </div>
        {#if update.canInstall && update.command && !showCommand}
          <button class="link" disabled={busy} onclick={() => (showCommand = true)}>Or copy the command</button>
        {/if}
      </div>
    {/if}
  </div>
{/if}

<style>
  .update {
    position: relative;
    min-width: 0;
  }
  .chip-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip {
    display: inline-flex;
    flex: none;
    max-width: 100%;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
    height: 24px;
    padding: 0 8px;
    border-radius: var(--radius-control);
    color: var(--primary);
    transition: background 120ms var(--ease);
  }
  .chip:hover,
  .chip.open {
    background: var(--hover);
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--primary);
  }
  .pop {
    position: absolute;
    z-index: 45;
    top: calc(100% + 6px);
    right: 0;
    width: 380px; /* POP_WIDTH */
    max-width: calc(100vw - 32px);
    padding: 14px 16px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    box-shadow: var(--menu-shadow);
    display: grid;
    gap: 10px;
    font-size: var(--fs-small);
  }
  .title {
    font-size: var(--fs-body);
    font-weight: 600;
    color: var(--text);
  }
  .body {
    line-height: 1.5;
    color: var(--text);
  }
  .notes {
    line-height: 1.5;
    color: var(--muted);
    white-space: pre-line;
    max-height: 160px;
    overflow: auto;
  }
  .cmd {
    display: block;
    padding: 8px 10px;
    border-radius: var(--radius-control);
    background: var(--hover);
    font-family: var(--font-mono);
    font-size: var(--fs-small);
    line-height: 1.45;
    overflow-wrap: anywhere;
    user-select: all;
  }
  .banner.error {
    padding: 8px 10px;
    border-radius: var(--radius-control);
    color: var(--error-ink);
    background: var(--error-bg);
    overflow-wrap: anywhere;
    white-space: pre-line; /* apt's last lines, one per line */
  }
  .banner.note {
    padding: 8px 10px;
    border-radius: var(--radius-control);
    color: var(--text);
    background: var(--hover);
  }
  .link {
    justify-self: start;
    padding: 0;
    color: var(--muted);
    font-size: var(--fs-small);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .link:hover:not(:disabled) {
    color: var(--text);
  }
  .link:disabled {
    opacity: 0.6;
  }
  .buttons {
    display: flex;
    gap: 6px;
  }
  .btn {
    height: 28px;
    padding: 0 12px;
    border: 1px solid var(--control-border);
    border-radius: var(--radius-control);
    font-weight: 600;
    white-space: nowrap;
    color: var(--text);
  }
  .btn:hover:not(:disabled) {
    background: var(--hover);
  }
  .btn.go {
    color: var(--on-primary);
    background: var(--primary);
    border-color: var(--primary);
  }
  .btn.go:hover:not(:disabled) {
    background: color-mix(in srgb, var(--primary) 88%, var(--text));
  }
  .btn:disabled {
    opacity: 0.6;
  }
</style>
