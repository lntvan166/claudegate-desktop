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

/** An Undo or Retry on offer holds the switch back for at most this long after the decision. */
export const UNDO_HOLD_MS = 2 * 60 * 1000;

/** One rule of `IDLE_OVERLAY_SELECTOR`: attribute name to required value, or `true` for "present". */
type OverlayRule = Record<string, string | true>;

/**
 * Anything open on screen that the user may be in the middle of: menus, confirmations, dialogs,
 * and a popup trigger or combobox that is expanded (which is how every dropdown list here opens).
 * Wider than `viewSwitch.OVERLAY_SELECTOR`, for this test only. Never a bare `[role="listbox"]`
 * (the Git log's commit and repository lists are always-visible listboxes) nor a bare
 * `[aria-expanded="true"]` (every open folder in the file tree): either would mean never idle.
 */
export const IDLE_OVERLAY_RULES: OverlayRule[] = [
  { role: "menu" },
  { "data-confirm": true },
  { role: "dialog" },
  { role: "alertdialog" },
  { "aria-haspopup": true, "aria-expanded": "true" },
  { role: "combobox", "aria-expanded": "true" },
];

export const IDLE_OVERLAY_SELECTOR = IDLE_OVERLAY_RULES.map((r) =>
  Object.entries(r)
    .map(([k, v]) => (v === true ? `[${k}]` : `[${k}="${v}"]`))
    .join(""),
).join(", ");

/** Whether an element with these attributes matches `IDLE_OVERLAY_SELECTOR` (the same rules). */
export function blocksIdle(attrs: Record<string, string>): boolean {
  return IDLE_OVERLAY_RULES.some((r) => Object.entries(r).every(([k, v]) => k in attrs && (v === true || attrs[k] === v)));
}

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
  /** The result bar offers Undo or Retry (holds the switch for `UNDO_HOLD_MS` after the decision). */
  undoPending: boolean;
  /** When the last decision finished (ms), or null for none yet. */
  lastDecisionAt: number | null;
  /** When a key, click, wheel or mouse move last happened (ms), or null for never. */
  lastActivityAt: number | null;
  now: number;
};

const quiet = (at: number | null, now: number, ms: number) => at === null || now - at >= ms;

/**
 * The user is idle: nothing open, no text field or selection held, nothing in flight, no decision
 * in the last `DECISION_QUIET_MS` (nor an Undo or Retry still offered within `UNDO_HOLD_MS` of it),
 * and no input in the last `ACTIVITY_QUIET_MS`. An Undo older than that no longer holds the switch
 * back: it is rarely used, and the bar can stay up indefinitely.
 */
export function isIdle(s: IdleState): boolean {
  if (s.overlayOpen || s.helpOpen || s.textFocus || s.selection) return false;
  if (s.setupBusy || s.updateBusy || s.decideBusy) return false;
  if (s.undoPending && !quiet(s.lastDecisionAt, s.now, UNDO_HOLD_MS)) return false;
  return quiet(s.lastDecisionAt, s.now, DECISION_QUIET_MS) && quiet(s.lastActivityAt, s.now, ACTIVITY_QUIET_MS);
}

/** What `isTextEntry` needs of the focused element. */
export type FocusedEl = {
  tagName: string;
  /** An input's `type` ("text", "checkbox", …). */
  type?: string;
  isContentEditable?: boolean;
  inMonaco?: boolean;
  /** The field holds text (an input's or textarea's value, a contenteditable's content). */
  hasText?: boolean;
};

/** Input types that take no typing: a focused checkbox or button is not text entry. */
const NOT_TYPED = new Set(["button", "checkbox", "color", "file", "hidden", "image", "radio", "range", "reset", "submit"]);

/**
 * Focus sits in a field holding something the user typed: an input, a textarea or something
 * contenteditable, with text in it. An empty field only has the caret (the Git log puts it in its
 * repository filter on open) and keys there count anyway. Monaco's own hidden input (the diff's
 * keyboard target) never counts.
 */
export function isTextEntry(el: FocusedEl | null | undefined): boolean {
  if (!el || el.inMonaco || !el.hasText) return false;
  const tag = el.tagName.toUpperCase();
  if (tag === "INPUT") return !NOT_TYPED.has((el.type ?? "text").toLowerCase());
  return tag === "TEXTAREA" || !!el.isContentEditable;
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
