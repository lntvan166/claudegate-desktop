// Switching to a newer .deb installed outside the app (src-tauri/src/auto_switch.rs). The backend
// says whether there is a version to switch to; this decides when: only while the user is idle,
// after a short notice they can wave off.

/** How long "Switching to <ver>…" shows before the restart. */
export const NOTICE_MS = 5_000;
/** A key, click, wheel or mouse move within this long means the user is working: not idle. */
export const ACTIVITY_QUIET_MS = 3_000;
/** A decision within this long may still be undone; a restart would lose the in-memory Undo. */
export const DECISION_QUIET_MS = 30_000;
/** While a switch waits for the user to go idle, how often idle is asked again. */
export const IDLE_RETRY_MS = 1_000;
/** Mouse moves are recorded at most this often. */
export const MOVE_EVERY_MS = 250;

/**
 * Anything open on screen that the user may be in the middle of: menus, confirmations, dialogs,
 * dropdown lists, and a popup trigger or combobox that is expanded. Wider than
 * `viewSwitch.OVERLAY_SELECTOR`, for this test only. A bare `[aria-expanded="true"]` would also
 * match every open folder in the file tree and the rail's toggle, so nobody would ever be idle.
 */
export const IDLE_OVERLAY_SELECTOR = [
  '[role="menu"]',
  "[data-confirm]",
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[role="listbox"]',
  '[aria-haspopup][aria-expanded="true"]',
  '[role="combobox"][aria-expanded="true"]',
].join(", ");

/** The view the switch reopens on. */
export type SwitchView = "review" | "gitlog";
/** src-tauri/src/auto_switch.rs `Handoff`: what the previous process left for this one. */
export type Handoff = { view: SwitchView; project: string | null };

export type IdleState = {
  /** A menu, confirmation, dialog, list or expanded control is open on screen. */
  overlayOpen: boolean;
  /** The keyboard shortcuts sheet is open. */
  helpOpen: boolean;
  /** Focus is in a text field (`isTextEntry`). */
  textFocus: boolean;
  /** Text is selected in the diff (or anywhere on the page). */
  selection: boolean;
  /** Capture setup or a hook update is in flight. */
  setupBusy: boolean;
  /** An app update is being installed. */
  updateBusy: boolean;
  /** A decision (accept, reject, revert, reapply) is in flight. */
  decideBusy: boolean;
  /** The result bar offers Undo or Retry. */
  undoPending: boolean;
  /** When the last decision finished (ms), or null for none yet. */
  lastDecisionAt: number | null;
  /** When a key, click, wheel or mouse move last happened (ms), or null for never. */
  lastActivityAt: number | null;
  now: number;
};

const quiet = (at: number | null, now: number, ms: number) => at === null || now - at >= ms;

/**
 * The user is idle: nothing open, no text field or selection held, nothing in flight, no Undo on
 * offer or recent decision, and no input in the last `ACTIVITY_QUIET_MS`.
 */
export function isIdle(s: IdleState): boolean {
  if (s.overlayOpen || s.helpOpen || s.textFocus || s.selection) return false;
  if (s.setupBusy || s.updateBusy || s.decideBusy || s.undoPending) return false;
  return quiet(s.lastDecisionAt, s.now, DECISION_QUIET_MS) && quiet(s.lastActivityAt, s.now, ACTIVITY_QUIET_MS);
}

/** What `isTextEntry` needs of the focused element. */
export type FocusedEl = { tagName: string; isContentEditable?: boolean; inMonaco?: boolean };

/**
 * Focus sits in a field the user types into: an input, a textarea or something contenteditable.
 * Monaco's own hidden input (the diff's keyboard target) does not count; keys there count anyway.
 */
export function isTextEntry(el: FocusedEl | null | undefined): boolean {
  if (!el || el.inMonaco) return false;
  const tag = el.tagName.toUpperCase();
  return tag === "INPUT" || tag === "TEXTAREA" || !!el.isContentEditable;
}

/** Input since the notice went up: the switch must not go ahead. */
export function activityDuringNotice(lastActivityAt: number | null, noticeAt: number): boolean {
  return lastActivityAt !== null && lastActivityAt >= noticeAt;
}

/** A mouse move is recorded: none recorded yet, or the last at least `MOVE_EVERY_MS` ago. */
export function moveDue(lastMoveAt: number | null, now: number): boolean {
  return lastMoveAt === null || now - lastMoveAt >= MOVE_EVERY_MS;
}

export const noticeText = (version: string) => `Switching to ${version}…`;
export const failedText = (why: string) => `Couldn't switch to the new version: ${why}`;

/** A hand-off as the backend sent it, or null when it is missing or not one. */
export function readHandoff(raw: unknown): Handoff | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  if (r.view !== "review" && r.view !== "gitlog") return null;
  return { view: r.view, project: typeof r.project === "string" && r.project ? r.project : null };
}
