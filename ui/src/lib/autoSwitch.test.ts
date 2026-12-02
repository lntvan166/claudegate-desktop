import { describe, expect, it } from "vitest";
import {
  ACTIVITY_QUIET_MS,
  DECISION_QUIET_MS,
  IDLE_OVERLAY_SELECTOR,
  MOVE_EVERY_MS,
  NOTICE_MS,
  activityDuringNotice,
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
    const parts = IDLE_OVERLAY_SELECTOR.split(", ");
    for (const sel of ['[role="menu"]', "[data-confirm]", '[role="dialog"]', '[role="alertdialog"]', '[role="listbox"]'])
      expect(parts).toContain(sel);
    // Expanded popups and comboboxes, not every expanded tree folder or pane toggle.
    expect(parts).toContain('[aria-haspopup][aria-expanded="true"]');
    expect(parts).toContain('[role="combobox"][aria-expanded="true"]');
    expect(parts).not.toContain('[aria-expanded="true"]');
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
  it("is not idle while Undo or Retry is on offer, or within 30 s of a decision", () => {
    expect(isIdle(s({ undoPending: true }))).toBe(false);
    expect(DECISION_QUIET_MS).toBe(30_000);
    expect(isIdle(s({ lastDecisionAt: NOW - 29_999 }))).toBe(false);
    expect(isIdle(s({ lastDecisionAt: NOW - 30_000 }))).toBe(true);
  });
  it("waits three quiet seconds after the last key, click, wheel or mouse move", () => {
    expect(ACTIVITY_QUIET_MS).toBe(3_000);
    expect(isIdle(s({ lastActivityAt: NOW }))).toBe(false);
    expect(isIdle(s({ lastActivityAt: NOW - 2_999 }))).toBe(false);
    expect(isIdle(s({ lastActivityAt: NOW - 3_000 }))).toBe(true);
  });
});

describe("auto switch: text fields", () => {
  it("counts inputs, textareas and contenteditable", () => {
    expect(isTextEntry({ tagName: "INPUT" })).toBe(true);
    expect(isTextEntry({ tagName: "textarea" })).toBe(true);
    expect(isTextEntry({ tagName: "DIV", isContentEditable: true })).toBe(true);
  });
  it("does not count Monaco's hidden input, buttons or nothing", () => {
    expect(isTextEntry({ tagName: "TEXTAREA", inMonaco: true })).toBe(false);
    expect(isTextEntry({ tagName: "DIV", isContentEditable: true, inMonaco: true })).toBe(false);
    expect(isTextEntry({ tagName: "BUTTON" })).toBe(false);
    expect(isTextEntry({ tagName: "BODY" })).toBe(false);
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
