// Switching to a newer .deb installed outside the app (src-tauri/src/auto_switch.rs). The backend
// says whether there is a version to switch to; this decides when: only while the user is idle,
// after a short notice they can wave off.

/** How long "Switching to <ver>…" shows before the restart. */
export const NOTICE_MS = 5_000;
/** A key pressed within this long means the user is typing: not idle. */
export const KEY_QUIET_MS = 3_000;
/** While a switch waits for the user to go idle, how often idle is asked again. */
export const IDLE_RETRY_MS = 1_000;

/** The view the switch reopens on. */
export type SwitchView = "review" | "gitlog";
/** src-tauri/src/auto_switch.rs `Handoff`: what the previous process left for this one. */
export type Handoff = { view: SwitchView; project: string | null };

export type IdleState = {
  /** A confirmation, menu or popover is open on screen. */
  overlayOpen: boolean;
  /** Capture setup or a hook update is in flight. */
  setupBusy: boolean;
  /** An app update is being installed. */
  updateBusy: boolean;
  /** A decision (accept, reject, revert, reapply) is in flight. */
  decideBusy: boolean;
  /** When a key was last pressed (ms), or null for never. */
  lastKeyAt: number | null;
  now: number;
};

/** The user is idle: nothing open, nothing in flight, no key in the last `KEY_QUIET_MS`. */
export function isIdle(s: IdleState): boolean {
  if (s.overlayOpen || s.setupBusy || s.updateBusy || s.decideBusy) return false;
  return s.lastKeyAt === null || s.now - s.lastKeyAt >= KEY_QUIET_MS;
}

export const noticeText = (version: string) => `Switching to ${version}…`;

/** A hand-off as the backend sent it, or null when it is missing or not one. */
export function readHandoff(raw: unknown): Handoff | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  if (r.view !== "review" && r.view !== "gitlog") return null;
  return { view: r.view, project: typeof r.project === "string" && r.project ? r.project : null };
}
