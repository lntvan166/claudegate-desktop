import { describe, expect, it } from "vitest";
import { busyLabel, chipLabel, isCancel, summary, type UpdateView } from "./update";

const u = (over: Partial<UpdateView> = {}): UpdateView => ({
  version: "0.3.0",
  current: "0.2.0",
  notes: null,
  canInstall: true,
  installKind: "updater",
  command: null,
  ...over,
});

describe("update chip", () => {
  it("names the new version", () => {
    expect(chipLabel(u())).toBe("Update 0.3.0");
  });
  it("says installing restarts when the app can replace itself", () => {
    expect(summary(u())).toBe("ClaudeGate 0.3.0 is available (you have 0.2.0). Installing restarts the app.");
  });
  it("points a copy that can't update itself at the command", () => {
    expect(summary(u({ canInstall: false, installKind: "manual", command: "curl …" }))).toBe(
      "ClaudeGate 0.3.0 is available (you have 0.2.0). This copy can't update itself, so run this in a terminal to update it:",
    );
  });
  it("tells a .deb install it will be asked for a password", () => {
    expect(summary(u({ installKind: "deb", command: "curl …" }))).toBe(
      "ClaudeGate 0.3.0 is available (you have 0.2.0). Installing asks for your password, then restarts the app.",
    );
  });
  it("labels each install stage", () => {
    expect(busyLabel("downloading")).toBe("Downloading…");
    expect(busyLabel("password")).toBe("Waiting for your password…");
    expect(busyLabel("installing")).toBe("Installing…");
    expect(busyLabel(null)).toBe("Installing…");
  });
  it("treats a dismissed password prompt as a cancel, not a failure", () => {
    expect(isCancel("Update cancelled")).toBe(true);
    expect(isCancel("Update cancelled or not authorized.")).toBe(true);
    expect(isCancel("Update cancelled or not authorized: no password prompt is available (polkit agent not running).")).toBe(true);
    expect(isCancel("The installed version doesn't match: expected 0.3.0, dpkg reports 0.2.0. The app was not restarted.")).toBe(false);
    expect(isCancel("Installing the update failed (exit 100):\nE: lock")).toBe(false);
  });
});
