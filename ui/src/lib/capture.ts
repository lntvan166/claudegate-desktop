// The Capture chip's words and choices. Mirrors src-tauri/src/capture.rs (`CaptureView`,
// `InstallView`); kept pure so every label and branch is tested.

export type CaptureStatus = "vscode" | "app" | "not-set-up" | "settings-unreadable" | "python-missing";

export type CaptureView = {
  status: CaptureStatus;
  /** The marker's version, for `app`. */
  version: string | null;
  /** Why, for `settings-unreadable`. */
  note: string | null;
  /** For `vscode`/`app`: python3 wasn't found from this app (a warning; capture may still work). */
  pythonMissing: boolean;
  /** For `vscode`: this app set capture up and the extension has since replaced the hook. */
  takenOver: boolean;
  /** Core can set capture up on this platform (unix only for now; `InstallError::Unsupported`). */
  setupSupported: boolean;
  /** For `vscode`/`app`: how the installed hook.py compares with the bundled one. */
  hook: HookView | null;
};

/** capture.rs `HookView`. */
export type HookView = {
  state: "upToDate" | "older" | "newer" | "different" | "missing";
  /** The installed hook.py's stamp; null when unstamped (the extension's copy), up to date or missing. */
  installed: string | null;
  /** The bundled hook's version, e.g. `v1.16.1`. */
  bundled: string;
  /** ~/.claudegate/audit.py is missing or differs from this app's copy: outdated even with hook.py current. */
  auditStale: boolean;
};

/** capture.rs `HookReplacedView`: what Update hook did. */
export type HookReplacedView = {
  hook: string;
  /** The previous hook.py's copy; null when there was none (or hook.py was already current). */
  backup: string | null;
  /** The previous audit.py's copy; null when none was replaced. */
  auditBackup: string | null;
  /** What was there before (`from.auditStale`: audit.py was brought up to date). */
  from: HookView;
  to: string;
  /** The marker was beside the extension's unstamped hook: this app now keeps the hook up to date. */
  appOwnsNow: boolean;
  /** The status read right after the update. */
  capture: CaptureView;
};

export type InstallView = {
  settings: string;
  backup: string | null;
  created: string[];
  version: string;
  /** Setup worked, but something needs attention: shown as a warning. */
  note: string | null;
  /** hook.py was a leftover (the extension's, or an earlier setup's) and was reused. */
  adopted: boolean;
  /** The status read right after setup. */
  capture: CaptureView;
};

/** The plan's exact copy; it names both files setup changes. */
export const CONFIRM_TEXT =
  "Set up capture? This writes hook.py, hook.sh, audit.py and audit.sh to ~/.claudegate, and adds the ClaudeGate hooks to ~/.claude/settings.json (a backup is kept).";

const LABELS: Record<CaptureStatus, string> = {
  // Who registered the hook is the popover's "Registered by" line, not the chip's: after Update
  // hook, "(VS Code)" read as "the update didn't take".
  vscode: "Capturing",
  app: "Capturing",
  "not-set-up": "Not capturing — Set up",
  "settings-unreadable": "Capture: settings unreadable",
  "python-missing": "Capture: python3 not found",
};

/** Shown in place of the Set up action when `setupUnsupported()` is true. */
export const UNSUPPORTED_TEXT = "Setup isn't supported on this platform yet.";

/** `failed`: the status could not be read at all (shown instead of "checking…" forever).
 *  `readOnly` (or core saying setup isn't supported here): setup is off the table, so a
 *  not-set-up chip must not offer "Set up". */
export function chipLabel(v: CaptureView | null, failed = false, readOnly = false): string {
  if (!v) return failed ? "Capture: couldn't check" : "Capture: checking…";
  if (v.status === "not-set-up" && (readOnly || !v.setupSupported)) return "Not capturing";
  const label = LABELS[v.status] ?? "Capture: unknown";
  // The Update hook button lives in the popover; say so on the chip, or nobody finds it.
  return hookOutdated(v) && !readOnly ? `${label} · update hook` : label;
}

export function capturing(v: CaptureView | null): boolean {
  return v?.status === "vscode" || v?.status === "app";
}

/** What the popover says about the state. */
export function detail(v: CaptureView, projectCount: number | null = null): string {
  switch (v.status) {
    case "vscode":
      if (v.takenOver) {
        return `The VS Code extension now manages the hook. This app set capture up first; the extension has since replaced its hook, and this app leaves it alone.${noProjects(projectCount)}`;
      }
      return `The ClaudeGate VS Code extension registered the hook, so Claude Code's edits are captured.${keeper(v)}${noProjects(projectCount)}`;
    case "app":
      return `This app registered the hook, so Claude Code's edits are captured.${keeper(v)}${noProjects(projectCount)}`;
    default:
      return explanation(v) ?? "";
  }
}

/** Who keeps hook.py current. A hook carrying this app's stamp is updated by the app at startup,
 *  whoever registered it; an unstamped one is the extension's, refreshed when VS Code starts. An
 *  outdated unstamped (or missing) hook gets no claim: that is the case where nobody is. */
function keeper(v: CaptureView): string {
  const h = v.hook;
  if (!h) return "";
  if (h.installed !== null && (h.state === "upToDate" || h.state === "older")) return " This app keeps hook.py up to date when it starts.";
  if (h.installed === null && h.state === "upToDate") return " The extension refreshes hook.py when VS Code starts.";
  return "";
}

/** The popover's "Registered by" line: who added the hook to ~/.claude/settings.json. */
export function registeredBy(v: CaptureView | null): string | null {
  if (v?.status === "app") return "Registered by: this app";
  if (v?.status === "vscode") return v.takenOver ? "Registered by: this app, then taken over by the VS Code extension" : "Registered by: VS Code extension";
  return null;
}

/** The hook only captures under registered project roots, so "capturing" with none is empty. */
const NO_PROJECTS = "Add a project to start capturing its edits.";
function noProjects(count: number | null): string {
  return count === 0 ? ` ${NO_PROJECTS}` : "";
}

/** The short explanation for a state that is not capturing; null while capturing. */
export function explanation(v: CaptureView | null): string | null {
  switch (v?.status) {
    case "not-set-up":
      return "Claude Code isn't running the ClaudeGate hook, so its edits in your projects aren't captured for review.";
    case "settings-unreadable":
      return `~/.claude/settings.json can't be read as plain JSON${v.note ? ` (${v.note})` : ""}. The app won't change it; fix the file, then check again.`;
    case "python-missing":
      return "The hook runs with python3, which wasn't found on this computer. Install Python 3, then check again.";
    default:
      return null;
  }
}

/** Core's `setupSupported` decides; the platform string is never consulted. */
export function canSetUp(v: CaptureView | null, readOnly: boolean): boolean {
  return v?.status === "not-set-up" && !readOnly && v.setupSupported;
}

/** Not set up, writes allowed, but this platform can't set up: say so instead of offering it. */
export function setupUnsupported(v: CaptureView | null, readOnly: boolean): boolean {
  return v?.status === "not-set-up" && !readOnly && !v.setupSupported;
}

export function canRecheck(v: CaptureView | null): boolean {
  return !!v && (!capturing(v) || v.pythonMissing);
}

/** The note next to "Capturing (…)" when this app could not find python3. */
export function pythonWarning(v: CaptureView | null): string | null {
  return capturing(v) && v?.pythonMissing
    ? "python3 wasn't found from this app; capture runs under Claude Code's environment, so it may still work"
    : null;
}

export type SetupResult = { tone: "success" | "warning"; text: string };

const ADOPTED = "The hook.py left by an earlier install was reused.";

export function setupResult(r: InstallView, projectCount: number | null = null): SetupResult {
  const res = baseSetupResult(r, projectCount);
  return r.adopted ? { ...res, text: `${res.text} ${ADOPTED}` } : res;
}

function baseSetupResult(r: InstallView, projectCount: number | null): SetupResult {
  const backup = r.backup ? `Your previous settings are in ${r.backup}.` : "There was no settings.json before setup.";
  // The note already names the backup (core `concurrent_note`), so it is not repeated.
  if (r.note) return { tone: "warning", text: `Capture is set up, with a warning: ${r.note}` };
  if (!capturing(r.capture)) {
    return { tone: "warning", text: `Setup finished, but the status now reads “${chipLabel(r.capture)}”. ${backup}` };
  }
  return { tone: "success", text: `Capture is set up. ${backup}${noProjects(projectCount)}` };
}

/** Whether Update hook has something to bring up to the bundled version (capturing states only).
 *  A newer stamped hook is not outdated: replacing it would be a downgrade. */
export function hookOutdated(v: CaptureView | null): boolean {
  const h = capturing(v) ? v?.hook : undefined;
  if (!h) return false;
  return h.state === "older" || h.state === "different" || h.state === "missing" || (h.state === "upToDate" && h.auditStale);
}

/** Which hook.py is installed, in words. */
function installedHook(h: HookView): string {
  if (h.state === "missing") return "hook.py is missing";
  if (h.state === "upToDate") return h.bundled;
  if (h.state === "different" && h.installed === h.bundled) return `a modified copy of ${h.bundled}`;
  return h.installed ?? "VS Code extension's version";
}

/** The popover's hook line; null when no hook is registered. */
export function hookLine(v: CaptureView | null): string | null {
  if (!capturing(v) || !v?.hook) return null;
  const h = v.hook;
  if (h.state === "upToDate" && h.auditStale) return `Hook: ${h.installed ?? h.bundled}, but audit.py differs from this app's copy`;
  if (h.state === "upToDate") return h.installed ? `Hook: ${h.installed}, kept up to date by this app` : "Hook: VS Code extension's version";
  if (h.state === "newer") return `Hook: ${h.installed} is newer than this app's ${h.bundled}`;
  return `Hook: ${installedHook(h)} · this app has ${h.bundled}`;
}

/** Update hook… is offered: an outdated hook, writes allowed, and a platform core can write on. */
export function canUpdateHook(v: CaptureView | null, readOnly: boolean): boolean {
  return hookOutdated(v) && !readOnly && !!v?.setupSupported;
}

/** Shown instead of the button when read-only mode is what stands in the way. */
export function hookUpdateBlocked(v: CaptureView | null, readOnly: boolean): string | null {
  return hookOutdated(v) && readOnly ? "Read-only mode is on. Turn it off to update the hook." : null;
}

export function updateHookConfirm(h: HookView): string {
  if (h.state === "upToDate" && h.auditStale) {
    return `Write ~/.claudegate/audit.py with the version bundled in this app (${h.bundled})? hook.py, hook.sh, audit.sh and ~/.claude/settings.json are not changed. A current audit.py is backed up.`;
  }
  if (h.state === "missing") {
    return `Write ~/.claudegate/hook.py with the version bundled in this app (${h.bundled})? hook.sh and ~/.claude/settings.json are not changed. There is no current file to back up.`;
  }
  const tail = `with the version bundled in this app (${h.bundled})? hook.sh and ~/.claude/settings.json are not changed. The current file is backed up.`;
  if (h.state === "different" && h.installed === null) {
    return `Replace ~/.claudegate/hook.py (the VS Code extension's version, which may be newer than ${h.bundled}) ${tail}`;
  }
  if (h.state === "different" && h.installed === h.bundled) {
    return `Replace ~/.claudegate/hook.py, a modified copy of ${h.bundled}, ${tail}`;
  }
  return `Replace ~/.claudegate/hook.py ${tail}`;
}

const APP_OWNS_NOW = "This app will keep this hook up to date until the VS Code extension replaces it.";

export function hookUpdateResult(r: HookReplacedView): SetupResult {
  const auditPrev = r.auditBackup ? ` The previous audit.py is in ${r.auditBackup}.` : "";
  const prev = (r.backup ? `The previous file is in ${r.backup}.` : "There was no previous file.") + auditPrev;
  if (r.capture.hook?.state !== "upToDate" || r.capture.hook.auditStale) {
    const now = hookLine(r.capture) ?? `“${chipLabel(r.capture)}”`;
    return { tone: "warning", text: `hook.py was written, but it now reads: ${now}. ${prev}` };
  }
  // A stamped hook is the startup update's to keep current, whoever registered it (and whether or
  // not this took it back from the extension, `appOwnsNow`), until the extension rewrites it.
  if (r.from.state === "upToDate") return { tone: "success", text: `audit.py is now this app's copy (${r.to}).${auditPrev}` };
  return { tone: "success", text: `hook.py is now ${r.to}. ${prev} ${APP_OWNS_NOW}` };
}

/** The header chip reads as an action (a small accent button) exactly when it offers Set up. */
export const chipIsAction = canSetUp;

export type Platform = "mac" | "linux" | "other";

/** `navigator.platform` (or a userAgent) to the three cases the python3 fix differs by. */
export function platformOf(p: string): Platform {
  if (/Mac|iPhone|iPad/i.test(p)) return "mac";
  if (/Linux|X11|BSD/i.test(p)) return "linux";
  return "other";
}

/** The next step for `python-missing`: what to run, then Check again. */
export type PythonFix = { text: string; command: string | null };

export function pythonFix(platform: Platform): PythonFix {
  switch (platform) {
    case "mac":
      return { text: "Install Apple's Command Line Tools, which include python3, then check again:", command: "xcode-select --install" };
    case "linux":
      return { text: "Install python3 with your distro's package manager, then check again. For example:", command: "sudo apt install python3" };
    default:
      return { text: "Install Python 3 from python.org, then check again.", command: null };
  }
}

/** What stands between the user and capture, and what they can do about it.
 *  `setup`: the Set up button. `recheck`: a Check again button (python3, settings, a failed read).
 *  `none`: nothing to press (read-only, unsupported, still checking, already capturing). */
export type CaptureGuide = {
  kind: "checking" | "failed" | "done" | "setup" | "read-only" | "unsupported" | "python" | "unreadable";
  text: string;
  action: "setup" | "recheck" | "none";
};

export function captureGuide(v: CaptureView | null, failed: boolean, readOnly: boolean): CaptureGuide {
  if (!v) {
    return failed
      ? { kind: "failed", text: "Couldn't read the capture status.", action: "recheck" }
      : { kind: "checking", text: "Checking whether Claude Code runs the hook…", action: "none" };
  }
  if (capturing(v)) return { kind: "done", text: "Claude Code runs the hook, so its edits are captured.", action: "none" };
  switch (v.status) {
    case "not-set-up":
      if (readOnly) return { kind: "read-only", text: "Read-only mode is on. Turn it off to set up capture.", action: "none" };
      if (!v.setupSupported) return { kind: "unsupported", text: UNSUPPORTED_TEXT, action: "none" };
      return { kind: "setup", text: "Install the hook Claude Code runs before each edit, so the edits show up here.", action: "setup" };
    case "python-missing":
      return { kind: "python", text: "The hook runs with python3, which wasn't found on this computer.", action: "recheck" };
    case "settings-unreadable":
      return { kind: "unreadable", text: explanation(v) ?? "", action: "recheck" };
    default:
      return { kind: "failed", text: "Capture is in a state this app doesn't know.", action: "recheck" };
  }
}

/** The review pane's notice for a project whose edits aren't being captured; null while capturing
 *  or before the first status read (a failed read is the chip's to report). */
export function captureNotice(v: CaptureView | null, readOnly: boolean): CaptureGuide | null {
  if (!v || capturing(v)) return null;
  return captureGuide(v, false, readOnly);
}

/** Whether to show the python3 fix: for a status (the chip's popover) or a guide (rail, notice). */
export function needsPythonFix(x: CaptureView | CaptureGuide | null): boolean {
  if (!x) return false;
  return "kind" in x ? x.kind === "python" : x.status === "python-missing";
}

export const NOTICE_TITLE = "Claude's edits aren't being captured.";
