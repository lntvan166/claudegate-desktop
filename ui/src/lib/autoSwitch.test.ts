import { describe, expect, it } from "vitest";
import { KEY_QUIET_MS, NOTICE_MS, isIdle, noticeText, readHandoff, type IdleState } from "./autoSwitch";

const s = (over: Partial<IdleState> = {}): IdleState => ({
  overlayOpen: false,
  setupBusy: false,
  updateBusy: false,
  decideBusy: false,
  lastKeyAt: null,
  now: 100_000,
  ...over,
});

describe("auto switch", () => {
  it("is idle with nothing open, nothing in flight and no key pressed", () => {
    expect(isIdle(s())).toBe(true);
  });
  it("is not idle while a confirm, menu or popover is open", () => {
    expect(isIdle(s({ overlayOpen: true }))).toBe(false);
  });
  it("is not idle while setup, an update or a decision is in flight", () => {
    expect(isIdle(s({ setupBusy: true }))).toBe(false);
    expect(isIdle(s({ updateBusy: true }))).toBe(false);
    expect(isIdle(s({ decideBusy: true }))).toBe(false);
  });
  it("waits three quiet seconds after the last key", () => {
    expect(KEY_QUIET_MS).toBe(3_000);
    expect(isIdle(s({ lastKeyAt: 100_000 }))).toBe(false);
    expect(isIdle(s({ lastKeyAt: 100_000 - 2_999 }))).toBe(false);
    expect(isIdle(s({ lastKeyAt: 100_000 - 3_000 }))).toBe(true);
  });
  it("shows the notice for five seconds", () => {
    expect(NOTICE_MS).toBe(5_000);
    expect(noticeText("0.7.0")).toBe("Switching to 0.7.0…");
  });
  it("reads only a well-formed hand-off", () => {
    expect(readHandoff({ view: "gitlog", project: "/w/a" })).toEqual({ view: "gitlog", project: "/w/a" });
    expect(readHandoff({ view: "review", project: null })).toEqual({ view: "review", project: null });
    expect(readHandoff({ view: "review", project: "" })).toEqual({ view: "review", project: null });
    expect(readHandoff({ view: "settings" })).toBeNull();
    expect(readHandoff(null)).toBeNull();
    expect(readHandoff("review")).toBeNull();
  });
});
