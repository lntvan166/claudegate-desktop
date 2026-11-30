import { describe, expect, it } from "vitest";
import {
  UNSUPPORTED_TEXT,
  captureGuide,
  captureNotice,
  chipIsAction,
  needsPythonFix,
  platformOf,
  pythonFix,
  type CaptureView,
} from "./capture";

const v = (status: CaptureView["status"], extra: Partial<CaptureView> = {}): CaptureView => ({
  status,
  version: null,
  note: null,
  pythonMissing: false,
  takenOver: false,
  setupSupported: true,
  hook: null,
  ...extra,
});

const STATUSES: CaptureView["status"][] = ["vscode", "app", "not-set-up", "settings-unreadable", "python-missing"];

/** What each status × readOnly × setupSupported should come to. */
function expected(status: CaptureView["status"], readOnly: boolean, supported: boolean) {
  if (status === "vscode" || status === "app") return { kind: "done", action: "none" };
  if (status === "python-missing") return { kind: "python", action: "recheck" };
  if (status === "settings-unreadable") return { kind: "unreadable", action: "recheck" };
  if (readOnly) return { kind: "read-only", action: "none" };
  if (!supported) return { kind: "unsupported", action: "none" };
  return { kind: "setup", action: "setup" };
}

describe("captureGuide, captureNotice and chipIsAction over every status × readOnly × setupSupported", () => {
  for (const status of STATUSES) {
    for (const readOnly of [false, true]) {
      for (const setupSupported of [true, false]) {
        const view = v(status, { setupSupported, note: status === "settings-unreadable" ? "bad JSON" : null });
        const want = expected(status, readOnly, setupSupported);
        it(`${status}, readOnly=${readOnly}, setupSupported=${setupSupported}`, () => {
          const g = captureGuide(view, false, readOnly);
          expect({ kind: g.kind, action: g.action }).toEqual(want);
          expect(g.text.length).toBeGreaterThan(0);

          const n = captureNotice(view, readOnly);
          if (status === "vscode" || status === "app") expect(n).toBeNull();
          else expect(n).toEqual(g);

          expect(chipIsAction(view, readOnly)).toBe(want.action === "setup");
        });
      }
    }
  }

  it("Set up is offered only when not set up, writable and supported", () => {
    expect(captureGuide(v("not-set-up"), false, false).action).toBe("setup");
    expect(captureGuide(v("not-set-up"), false, true).text).toBe("Read-only mode is on. Turn it off to set up capture.");
    expect(captureGuide(v("not-set-up", { setupSupported: false }), false, false).text).toBe(UNSUPPORTED_TEXT);
  });

  it("names the unreadable reason", () => {
    expect(captureGuide(v("settings-unreadable", { note: "line 4" }), false, false).text).toContain("(line 4)");
  });

  it("a capturing state with a python3 warning is still done", () => {
    expect(captureGuide(v("app", { pythonMissing: true }), false, false).kind).toBe("done");
    expect(captureNotice(v("vscode", { pythonMissing: true }), false)).toBeNull();
  });
});

describe("before the first status read", () => {
  it("is checking, or failed with Check again", () => {
    expect(captureGuide(null, false, false)).toMatchObject({ kind: "checking", action: "none" });
    expect(captureGuide(null, true, false)).toMatchObject({ kind: "failed", action: "recheck" });
    expect(captureGuide(null, true, true)).toMatchObject({ kind: "failed", action: "recheck" });
  });
  it("shows no review notice (the chip reports a failed read)", () => {
    expect(captureNotice(null, false)).toBeNull();
    expect(captureNotice(null, true)).toBeNull();
  });
  it("the chip is no action without a status", () => {
    expect(chipIsAction(null, false)).toBe(false);
  });
});

describe("python3 fix", () => {
  it("detects the platform", () => {
    expect(platformOf("MacIntel")).toBe("mac");
    expect(platformOf("Linux x86_64")).toBe("linux");
    expect(platformOf("Win32")).toBe("other");
    expect(platformOf("")).toBe("other");
  });
  it("gives the exact command per platform", () => {
    expect(pythonFix("mac").command).toBe("xcode-select --install");
    expect(pythonFix("linux").command).toBe("sudo apt install python3");
    expect(pythonFix("other").command).toBeNull();
    for (const p of ["mac", "linux", "other"] as const) expect(pythonFix(p).text).toMatch(/check again/);
  });
});

describe("needsPythonFix", () => {
  it("is true for python-missing only, as a status or a guide", () => {
    for (const s of STATUSES) {
      expect(needsPythonFix(v(s))).toBe(s === "python-missing");
      expect(needsPythonFix(captureGuide(v(s), false, false))).toBe(s === "python-missing");
    }
    expect(needsPythonFix(null)).toBe(false);
    expect(needsPythonFix(captureGuide(null, true, false))).toBe(false);
  });
});
