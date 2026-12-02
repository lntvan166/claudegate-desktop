import { describe, expect, it } from "vitest";
import {
  ACTIVITY_QUIET_MS,
  DECISION_QUIET_MS,
  IDLE_OVERLAY_SELECTOR,
  MOVE_EVERY_MS,
  NOTICE_MS,
  UNDO_HOLD_MS,
  activityDuringNotice,
  blocksIdle,
  failedText,
  isIdle,
  isTextEntry,
  moveDue,
  noticeText,
  readHandoff,
  type IdleState,
} from "./autoSwitch";

const NOW = 1_000_000;
const s = (over: Partial<IdleState> = {}): IdleState => ({
  overlayOpen: false,
  helpOpen: false,
  textFocus: false,
  selection: false,
  setupBusy: false,
  updateBusy: false,
  decideBusy: false,
  undoPending: false,
  lastDecisionAt: null,
  lastActivityAt: null,
  now: NOW,
  ...over,
});

describe("auto switch: idle", () => {
  it("is idle with nothing open, nothing in flight and no input", () => {
    expect(isIdle(s())).toBe(true);
  });
  it("is not idle while a menu, confirm, dialog, list or expanded control is open", () => {
    expect(isIdle(s({ overlayOpen: true }))).toBe(false);
    expect(IDLE_OVERLAY_SELECTOR).toBe(
      '[role="menu"], [data-confirm], [role="dialog"], [role="alertdialog"], [aria-haspopup][aria-expanded="true"], [role="combobox"][aria-expanded="true"]',
    );
    expect(blocksIdle({ role: "menu" })).toBe(true);
    expect(blocksIdle({ "data-confirm": "" })).toBe(true);
    expect(blocksIdle({ role: "dialog", "aria-label": "Profiles" })).toBe(true);
    expect(blocksIdle({ role: "alertdialog" })).toBe(true);
    // An open dropdown is caught by its trigger: a popup button or a combobox, expanded.
    expect(blocksIdle({ "aria-haspopup": "listbox", "aria-expanded": "true" })).toBe(true);
    expect(blocksIdle({ role: "combobox", "aria-expanded": "true" })).toBe(true);
    expect(blocksIdle({ "aria-haspopup": "dialog", "aria-expanded": "false" })).toBe(false);
  });
  it("is idle in the Git log with nothing open", () => {
    // What is always on screen there: the commit list and the repository list (listboxes), their
    // rows, an expanded section toggle and the closed Profiles trigger. None of it blocks.
    const gitlog: Record<string, string>[] = [
      { role: "listbox", "data-loglist": "" },
      { role: "listbox", "aria-label": "Repositories" },
      { role: "option", "aria-selected": "true" },
      { "aria-expanded": "true" },
      { "aria-haspopup": "dialog", "aria-expanded": "false" },
    ];
    expect(gitlog.some(blocksIdle)).toBe(false);
    expect(isIdle(s({ overlayOpen: gitlog.some(blocksIdle) }))).toBe(true);
  });
  it("is idle in the review with folders open", () => {
    expect(blocksIdle({ role: "treeitem", "aria-expanded": "true" })).toBe(false);
    expect(blocksIdle({ role: "tree" })).toBe(false);
  });
  it("is not idle while the shortcuts sheet is open", () => {
    expect(isIdle(s({ helpOpen: true }))).toBe(false);
  });
  it("is not idle while a text field has focus", () => {
    expect(isIdle(s({ textFocus: true }))).toBe(false);
  });
  it("is not idle while text is selected in the diff", () => {
    expect(isIdle(s({ selection: true }))).toBe(false);
  });
  it("is not idle while setup, an update or a decision is in flight", () => {
    expect(isIdle(s({ setupBusy: true }))).toBe(false);
    expect(isIdle(s({ updateBusy: true }))).toBe(false);
    expect(isIdle(s({ decideBusy: true }))).toBe(false);
  });
  it("is not idle within 30 s of a decision", () => {
    expect(DECISION_QUIET_MS).toBe(30_000);
    expect(isIdle(s({ lastDecisionAt: NOW - 29_999 }))).toBe(false);
    expect(isIdle(s({ lastDecisionAt: NOW - 30_000 }))).toBe(true);
  });
  it("holds back for an Undo or Retry only up to two minutes after the decision", () => {
    expect(UNDO_HOLD_MS).toBe(120_000);
    expect(isIdle(s({ undoPending: true, lastDecisionAt: NOW - 60_000 }))).toBe(false);
    expect(isIdle(s({ undoPending: true, lastDecisionAt: NOW - UNDO_HOLD_MS + 1 }))).toBe(false);
    expect(isIdle(s({ undoPending: true, lastDecisionAt: NOW - UNDO_HOLD_MS }))).toBe(true);
    expect(isIdle(s({ undoPending: true, lastDecisionAt: NOW - 10 * 60_000 }))).toBe(true);
    // No decision seen by this window (nothing to time it from): it does not hold the switch.
    expect(isIdle(s({ undoPending: true, lastDecisionAt: null }))).toBe(true);
  });
  it("waits three quiet seconds after the last key, click, wheel or mouse move", () => {
    expect(ACTIVITY_QUIET_MS).toBe(3_000);
    expect(isIdle(s({ lastActivityAt: NOW }))).toBe(false);
    expect(isIdle(s({ lastActivityAt: NOW - 2_999 }))).toBe(false);
    expect(isIdle(s({ lastActivityAt: NOW - 3_000 }))).toBe(true);
  });
});

describe("auto switch: text fields", () => {
  it("counts inputs, textareas and contenteditable holding text", () => {
    expect(isTextEntry({ tagName: "INPUT", hasText: true })).toBe(true);
    expect(isTextEntry({ tagName: "INPUT", type: "search", hasText: true })).toBe(true);
    expect(isTextEntry({ tagName: "textarea", hasText: true })).toBe(true);
    expect(isTextEntry({ tagName: "DIV", isContentEditable: true, hasText: true })).toBe(true);
  });
  it("does not count an empty field: the Git log puts the caret in its filter on open", () => {
    expect(isTextEntry({ tagName: "INPUT", type: "text", hasText: false })).toBe(false);
    expect(isTextEntry({ tagName: "TEXTAREA" })).toBe(false);
  });
  it("does not count Monaco's hidden input, checkboxes, buttons or nothing", () => {
    expect(isTextEntry({ tagName: "TEXTAREA", inMonaco: true, hasText: true })).toBe(false);
    expect(isTextEntry({ tagName: "DIV", isContentEditable: true, inMonaco: true, hasText: true })).toBe(false);
    expect(isTextEntry({ tagName: "INPUT", type: "checkbox", hasText: true })).toBe(false);
    expect(isTextEntry({ tagName: "BUTTON", hasText: true })).toBe(false);
    expect(isTextEntry({ tagName: "BODY", hasText: true })).toBe(false);
    expect(isTextEntry(null)).toBe(false);
  });
});

describe("auto switch: the notice", () => {
  it("shows for five seconds", () => {
    expect(NOTICE_MS).toBe(5_000);
    expect(noticeText("0.7.0")).toBe("Switching to 0.7.0…");
    expect(failedText("disk full")).toBe("Couldn't switch to the new version: disk full");
  });
  it("is cancelled by any input at or after it went up", () => {
    expect(activityDuringNotice(null, NOW)).toBe(false);
    expect(activityDuringNotice(NOW - 1, NOW)).toBe(false);
    expect(activityDuringNotice(NOW, NOW)).toBe(true);
    expect(activityDuringNotice(NOW + 4_000, NOW)).toBe(true);
  });
  it("records mouse moves at most every 250 ms", () => {
    expect(moveDue(null, NOW)).toBe(true);
    expect(moveDue(NOW - MOVE_EVERY_MS + 1, NOW)).toBe(false);
    expect(moveDue(NOW - MOVE_EVERY_MS, NOW)).toBe(true);
  });
});

describe("auto switch: hand-off", () => {
  it("reads only a well-formed hand-off", () => {
    expect(readHandoff({ view: "gitlog", project: "/w/a" })).toEqual({ view: "gitlog", project: "/w/a" });
    expect(readHandoff({ view: "review", project: null })).toEqual({ view: "review", project: null });
    expect(readHandoff({ view: "review", project: "" })).toEqual({ view: "review", project: null });
    expect(readHandoff({ view: "settings" })).toBeNull();
    expect(readHandoff(null)).toBeNull();
    expect(readHandoff("review")).toBeNull();
  });
});
