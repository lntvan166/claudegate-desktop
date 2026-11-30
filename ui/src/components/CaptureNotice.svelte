<script lang="ts">
  import { tick } from "svelte";
  import { NOTICE_TITLE, platformOf, pythonFix, type CaptureGuide } from "../lib/capture";

  let {
    guide,
    onsetup,
    onrecheck,
    ondismiss,
  }: {
    /** `captureNotice()`: never a capturing state. */
    guide: CaptureGuide;
    /** Opens the header chip's Set up confirmation. */
    onsetup: () => void;
    onrecheck: () => Promise<void>;
    /** Hides the notice for the rest of this run. */
    ondismiss: () => void;
  } = $props();

  const fix = pythonFix(platformOf(typeof navigator === "undefined" ? "" : navigator.platform));
  let busy = $state(false);

  /** The notice and its focused button go; keep the keyboard in the review, on the selected tab. */
  async function dismiss() {
    ondismiss();
    await tick();
    document.querySelector<HTMLElement>('[role="tablist"] [role="tab"][aria-selected="true"]')?.focus();
  }

  async function recheck() {
    busy = true;
    try {
      await onrecheck();
    } finally {
      busy = false;
    }
  }
</script>

<div class="cn" role="status" data-capture-notice={guide.kind}>
  <svg class="icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
    <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.3" />
    <path d="M8 4.8v3.8" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
    <circle cx="8" cy="11" r="0.85" fill="currentColor" />
  </svg>
  <div class="text">
    <p class="title">{NOTICE_TITLE}</p>
    <p>{guide.text}</p>
    {#if guide.kind === "python"}
      <p>{fix.text}</p>
      {#if fix.command}<code class="cmd">{fix.command}</code>{/if}
    {/if}
  </div>
  <div class="acts">
    {#if guide.action === "setup"}
      <button class="btn go" onclick={onsetup}>Set up capture</button>
    {:else if guide.action === "recheck"}
      <button class="btn" disabled={busy} onclick={() => void recheck()}>{busy ? "Checking…" : "Check again"}</button>
    {/if}
    <button class="close" aria-label="Dismiss" title="Hide until the app restarts" onclick={() => void dismiss()}>
      <svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
        <path d="M4.5 4.5 11.5 11.5M11.5 4.5 4.5 11.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
      </svg>
    </button>
  </div>
</div>

<style>
  .cn {
    flex: none;
    display: flex;
    align-items: flex-start;
    gap: 10px;
    margin: 0 var(--pad) 10px;
    padding: 10px 10px 10px 12px;
    border-radius: var(--radius-control);
    border: 1px solid color-mix(in srgb, var(--warning-ink) 25%, transparent);
    background: var(--warning-bg);
    color: var(--warning-ink);
    font-size: var(--fs-small);
    line-height: 1.45;
    user-select: text;
    -webkit-user-select: text;
  }
  .icon {
    flex: none;
    margin-top: 2px;
  }
  .text {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 3px;
  }
  .title {
    font-weight: 600;
  }
  .cmd {
    justify-self: start;
    max-width: 100%;
    margin-top: 2px;
    padding: 3px 6px;
    border-radius: var(--radius-chip);
    background: var(--surface);
    border: 1px solid var(--border);
    font-family: var(--font-mono);
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .acts {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .btn {
    height: 28px;
    padding: 0 12px;
    border: 1px solid var(--control-border);
    border-radius: var(--radius-control);
    font-weight: 600;
    white-space: nowrap;
    color: var(--text);
    background: var(--surface);
    user-select: none;
  }
  .btn:hover:not(:disabled) {
    background: var(--hover);
  }
  .btn:disabled {
    opacity: 0.6;
  }
  .btn.go {
    color: var(--on-primary);
    background: var(--primary);
    border-color: var(--primary);
  }
  .btn.go:hover {
    background: color-mix(in srgb, var(--primary) 88%, var(--text));
  }
  .close {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-control);
    color: inherit;
  }
  .close:hover {
    background: color-mix(in srgb, var(--warning-ink) 12%, transparent);
  }
  @container review (max-width: 520px) {
    .cn {
      flex-wrap: wrap;
    }
    .acts {
      width: 100%;
      justify-content: flex-end;
    }
  }
</style>
