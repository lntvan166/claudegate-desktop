// The app-update chip: what the header and its popover say about a newer release.
// Mirrors src-tauri/src/update.rs `UpdateView` (serde camelCase).

export type UpdateView = {
  version: string;
  current: string;
  notes: string | null;
  /** "Install and restart" works here: `installKind` is not "manual". */
  canInstall: boolean;
  /**
   * How it installs: the updater replaces the app (macOS, AppImage); "deb" downloads the package,
   * checks its signature and installs it through pkexec (a password prompt); "manual" (another
   * Linux copy) only offers `command`.
   */
  installKind: InstallKind;
  /** Outside macOS and the AppImage: the command that installs the new .deb (a fallback for "deb"). */
  command: string | null;
};

export type InstallKind = "updater" | "deb" | "manual";

/** src-tauri/src/update.rs `PROGRESS_EVENT`: where a .deb install has got to. */
export const PROGRESS_EVENT = "claudegate://update-progress";
export type UpdateStage = "downloading" | "password" | "installing";
export type UpdateProgress = { stage: UpdateStage };

/** The Install button's label while busy. */
export const busyLabel = (stage: UpdateStage | null) =>
  stage === "downloading" ? "Downloading…" : stage === "password" ? "Waiting for your password…" : "Installing…";

/**
 * The backend's message when the password prompt was dismissed ("Update cancelled", pkexec 126)
 * or pkexec refused ("Update cancelled or not authorized.", 127): nothing changed, so not an error.
 */
export const CANCELLED = "Update cancelled";
export const isCancel = (message: string) => message.startsWith(CANCELLED);

/** Check once shortly after start, then every six hours while the app stays open. */
export const FIRST_CHECK_MS = 5_000;
export const RECHECK_MS = 6 * 60 * 60 * 1000;

export const chipLabel = (u: UpdateView) => `Update ${u.version}`;

export const summary = (u: UpdateView) => {
  const head = `ClaudeGate ${u.version} is available (you have ${u.current}).`;
  if (u.installKind === "deb") return `${head} Installing asks for your password, then restarts the app.`;
  if (u.canInstall) return `${head} Installing restarts the app.`;
  return `${head} This copy can't update itself, so run this in a terminal to update it:`;
};
