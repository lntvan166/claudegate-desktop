<script lang="ts">
  import { popoverLeft } from "../lib/popover";
  import PythonFix from "./PythonFix.svelte";
  import { onMount, tick } from "svelte";
  import { captureStatus, setUpCapture, updateCaptureHook } from "../lib/api";
  import {
    CONFIRM_TEXT,
    canRecheck,
    canSetUp,
    canUpdateHook,
    hookLine,
    registeredBy,
    hookUpdateBlocked,
    hookUpdateResult,
    updateHookConfirm,
    capturing,
    UNSUPPORTED_TEXT,
    setupUnsupported,
    chipLabel,
    detail,
    pythonWarning,
    setupResult,
    chipIsAction,
    needsPythonFix,
    type CaptureView,
    type HookView,
    type SetupResult,
  } from "../lib/capture";

  let {
    readOnly,
    projectCount = null,
    onview,
  }: {
    readOnly: boolean;
    projectCount?: number | null;
    /** Each status read (and a failed one), and whether setup is running: the rail's first step and
     *  the review notice follow it. */
    onview?: (view: CaptureView | null, failed: boolean, busy: boolean) => void;
  } = $props();

  let view: CaptureView | null = $state(null);
  let open = $state(false);
  /** Which confirmation is showing: Set up, or Update hook. */
  let confirming: "setup" | "hook" | null = $state(null);
  /** The hook state the Update hook confirmation was asked about (a refresh can't swap its text). */
  let askedHook: HookView | null = $state(null);
  let busy = $state(false);
  let error: string | null = $state(null);
  /** The last status read failed (with no status yet, the chip says so instead of "checking…"). */
  let failed = $state(false);
  let result: SetupResult | null = $state(null);

  let wrap: HTMLDivElement | undefined = $state();
  let chip: HTMLButtonElement | undefined = $state();
  /** Set while open: the popover's left edge, so it stays inside a narrow window. */
  let popLeft: number | null = $state(null);
  const POP_WIDTH = 340;

  function place() {
    if (!chip || !wrap) return;
    popLeft = popoverLeft(chip.getBoundingClientRect(), wrap.getBoundingClientRect().left, POP_WIDTH, window.innerWidth);
  }
  $effect.pre(() => {
    if (open) place();
  });
  let pop: HTMLDivElement | undefined = $state();
  let cancelBtn: HTMLButtonElement | undefined = $state();

  const tone = $derived(!view ? "idle" : capturing(view) ? "ok" : "off");
  const action = $derived(chipIsAction(view, readOnly));
  $effect(() => {
    onview?.(view, failed, busy);
  });

  /** What opened the confirmation from outside the chip (the rail's or the notice's button):
   *  Cancel and Esc hand focus back to it while it is still on the page. */
  let opener: HTMLElement | null = null;

  /** The rail's and the review notice's Set up capture: the chip's own popover, straight to its
   *  confirmation, so there is one setup flow. */
  export async function openSetup() {
    if (!canSetUp(view, readOnly)) return;
    if (busy) return;
    opener = document.activeElement instanceof HTMLElement && !wrap?.contains(document.activeElement) ? document.activeElement : null;
    open = true;
    error = null;
    result = null;
    await tick();
    await ask("setup");
  }

  /** Check again from outside the popover (python3 installed, settings fixed); false when the read failed. */
  export async function recheck(): Promise<boolean> {
    result = null;
    return refresh(true);
  }

  async function refresh(recheck = false): Promise<boolean> {
    try {
      view = await captureStatus(recheck);
      failed = false;
      if (recheck) error = null;
      return true;
    } catch (e) {
      failed = true;
      error = `Couldn't read the capture status: ${e}`;
      return false;
    }
  }

  function toggle() {
    if (open) return close();
    opener = null;
    open = true;
    error = null;
    result = null;
    void refresh();
  }

  function close(refocus = true) {
    opener = null;
    open = false;
    confirming = null;
    if (refocus) chip?.focus();
  }

  async function ask(what: "setup" | "hook") {
    error = null;
    result = null;
    askedHook = view?.hook ?? null;
    confirming = what;
    await tick();
    cancelBtn?.focus();
  }

  async function cancelConfirm() {
    const was = confirming;
    if (was === "setup" && opener?.isConnected) {
      const back = opener;
      opener = null;
      close(false);
      back.focus();
      return;
    }
    opener = null;
    confirming = null;
    await tick();
    pop?.querySelector<HTMLButtonElement>(was === "hook" ? "[data-update-hook]" : "[data-setup]")?.focus();
  }

  async function confirmUpdateHook() {
    busy = true;
    error = null;
    try {
      const r = await updateCaptureHook();
      view = r.capture;
      result = hookUpdateResult(r);
      void refresh();
    } catch (e) {
      error = String(e);
      void refresh();
    } finally {
      busy = false;
      confirming = null;
    }
    await tick();
    (pop?.querySelector<HTMLButtonElement>("button:not(:disabled)") ?? chip)?.focus();
  }

  async function confirmSetUp() {
    opener = null;
    busy = true;
    error = null;
    try {
      const r = await setUpCapture();
      view = r.capture;
      result = setupResult(r, projectCount);
      void refresh();
    } catch (e) {
      error = String(e);
      void refresh();
    } finally {
      busy = false;
      confirming = null;
    }
    // The confirmation's buttons are gone: hand focus to the popover's first control, else the chip.
    await tick();
    (pop?.querySelector<HTMLButtonElement>("button:not(:disabled)") ?? chip)?.focus();
  }

  async function checkAgain() {
    busy = true;
    result = null;
    await refresh(true);
    busy = false;
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (confirming) void cancelConfirm();
      else close();
      return;
    }
    // While confirming, Tab stays on the two answers.
    if (e.key === "Tab" && confirming && pop) {
      const b = [...pop.querySelectorAll<HTMLButtonElement>("[data-answer]:not(:disabled)")];
      const i = b.indexOf(document.activeElement as HTMLButtonElement);
      if (b.length) {
        e.preventDefault();
        b[(i + (e.shiftKey ? b.length - 1 : 1)) % b.length].focus();
      }
    }
  }

  function outside(e: PointerEvent) {
    if (open && !wrap?.contains(e.target as Node)) close(false);
  }

  onMount(() => {
    void refresh();
    // Setup can happen elsewhere (VS Code, another window): read again when the window comes back.
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  });
</script>

<svelte:window onpointerdown={outside} onresize={() => open && place()} />

<div class="capture" bind:this={wrap}>
  <button
    class="chip"
    class:open
    class:action
    bind:this={chip}
    aria-haspopup="dialog"
    aria-expanded={open}
    aria-label={action ? "Not capturing — Set up capture" : undefined}
    title={action ? "Claude Code's edits aren't captured yet. Click to set up capture." : "Whether Claude Code's edits are captured for review"}
    onclick={toggle}
  >
    <span class="dot {tone}" aria-hidden="true"></span>
    <span class="chip-text">{chipLabel(view, failed, readOnly)}</span>
  </button>

  {#if open}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="pop" style:left={popLeft === null ? undefined : `${popLeft}px`} style:right={popLeft === null ? undefined : "auto"} role="dialog" aria-label="Capture" data-confirm tabindex="-1" bind:this={pop} {onkeydown}>
      {#if confirming === "hook" && askedHook}
        <p class="body strong">{updateHookConfirm(askedHook)}</p>
        <div class="buttons">
          <button class="btn go" data-answer disabled={busy} onclick={() => void confirmUpdateHook()}>
            {busy ? "Updating…" : "Update"}
          </button>
          <button class="btn" data-answer disabled={busy} bind:this={cancelBtn} onclick={() => void cancelConfirm()}>Cancel</button>
        </div>
      {:else if confirming === "setup"}
        <p class="body strong">{CONFIRM_TEXT}</p>
        <div class="buttons">
          <button class="btn go" data-answer disabled={busy} onclick={() => void confirmSetUp()}>
            {busy ? "Setting up…" : "Set up"}
          </button>
          <button class="btn" data-answer disabled={busy} bind:this={cancelBtn} onclick={() => void cancelConfirm()}>Cancel</button>
        </div>
      {:else if !view}
        <p class="title"><span class="dot {tone}" aria-hidden="true"></span>{chipLabel(view, failed)}</p>
        {#if error}
          <p class="banner error" role="alert">{error}</p>
          <div class="buttons">
            <button class="btn" disabled={busy} onclick={() => void checkAgain()}>Check again</button>
          </div>
        {:else}
          <p class="body muted">Reading ~/.claude/settings.json…</p>
        {/if}
      {:else}
        <p class="title"><span class="dot {tone}" aria-hidden="true"></span>{chipLabel(view, false, readOnly)}</p>
        <p class="body">{detail(view, projectCount)}</p>
        {#if needsPythonFix(view)}<PythonFix />{/if}
        {#if pythonWarning(view)}
          <p class="banner warning">{pythonWarning(view)}</p>
        {/if}
        {#if registeredBy(view)}
          <p class="body muted" data-registered-by>{registeredBy(view)}</p>
        {/if}
        {#if hookLine(view)}
          <p class="body muted" data-hook-line>{hookLine(view)}</p>
        {/if}
        {#if hookUpdateBlocked(view, readOnly)}
          <p class="body muted">{hookUpdateBlocked(view, readOnly)}</p>
        {/if}
        {#if view.status === "not-set-up" && readOnly}
          <p class="body muted">Read-only mode is on. Turn it off to set up capture.</p>
        {/if}
        {#if setupUnsupported(view, readOnly)}
          <p class="body muted">{UNSUPPORTED_TEXT}</p>
        {/if}
        {#if result}
          <p class="banner {result.tone}" role="status">{result.text}</p>
        {/if}
        {#if error}
          <p class="banner error" role="alert">{error}</p>
        {/if}
        {#if canSetUp(view, readOnly) || canUpdateHook(view, readOnly) || canRecheck(view)}
          <div class="buttons">
            {#if canSetUp(view, readOnly)}
              <button class="btn go" data-setup disabled={busy} onclick={() => void ask("setup")}>Set up…</button>
            {/if}
            {#if canUpdateHook(view, readOnly)}
              <button class="btn" data-update-hook disabled={busy} onclick={() => void ask("hook")}>Update hook…</button>
            {/if}
            {#if canRecheck(view)}
              <button class="btn" disabled={busy} onclick={() => void checkAgain()}>Check again</button>
            {/if}
          </div>
        {/if}
      {/if}
    </div>
  {/if}
</div>

<style>
  .capture {
    position: relative;
    min-width: 0;
  }
  /* A narrow window cuts the label before it pushes the header's other controls off the edge;
     the popover says it in full. */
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
    color: var(--muted);
    transition:
      color 120ms var(--ease),
      background 120ms var(--ease);
  }
  .chip:hover,
  .chip.open {
    color: var(--text);
    background: var(--hover);
  }
  /* Not set up and Set up is on offer: the chip is the action, so it looks like one. */
  .chip.action {
    color: var(--primary);
    border: 1px solid color-mix(in srgb, var(--primary) 55%, transparent);
    background: color-mix(in srgb, var(--primary) 8%, transparent);
    font-weight: 600;
  }
  .chip.action:hover,
  .chip.action.open {
    color: var(--on-primary);
    background: var(--primary);
    border-color: var(--primary);
  }
  .chip.action:hover .dot.off,
  .chip.action.open .dot.off {
    background: var(--on-primary);
  }
  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--faint);
  }
  .dot.ok {
    background: var(--positive);
  }
  .dot.off {
    background: var(--warning-ink);
  }

  .pop {
    position: absolute;
    z-index: 45;
    top: calc(100% + 6px);
    right: 0;
    width: 340px; /* POP_WIDTH */
    max-width: calc(100vw - 32px);
    padding: 14px 16px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    box-shadow: var(--menu-shadow);
    display: grid;
    gap: 10px;
    font-size: var(--fs-small);
    animation: pop 100ms var(--ease);
  }
  @keyframes pop {
    from {
      opacity: 0;
      transform: translateY(-2px);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .pop {
      animation: none;
    }
  }
  .title {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: var(--fs-body);
    font-weight: 600;
    color: var(--text);
  }
  .body {
    line-height: 1.5;
    color: var(--text);
  }
  .body.strong {
    font-weight: 500;
  }
  .body.muted {
    color: var(--muted);
  }
  .banner {
    padding: 8px 10px;
    border-radius: var(--radius-control);
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .banner.success {
    color: var(--positive);
    background: color-mix(in srgb, var(--positive) 12%, transparent);
  }
  .banner.warning {
    color: var(--warning-ink);
    background: var(--warning-bg);
  }
  .banner.error {
    color: var(--error-ink);
    background: var(--error-bg);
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
