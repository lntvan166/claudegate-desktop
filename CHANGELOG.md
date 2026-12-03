# Changelog

All notable user-visible changes to ClaudeGate Desktop are listed here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.2] - 2026-12-03

### Added

- **A git mark on every Review row.** Each file in Pending, Accepted and Rejected shows whether the file on disk is committed: `✓` committed, `●` modified or staged but not committed, `U` new and not tracked, `D` deleted and not committed. A collapsed folder shows `●` when anything under it is uncommitted. The tooltip and the screen-reader label say it in words. The marks come from a read-only `git status` per repository (worktrees and nested repositories included), after the list has loaded, and refresh at most every 2 seconds, on ↻ and when the window regains focus. A file git is told to ignore changes to (skip-worktree, assume-unchanged) gets no mark.
- **A ↻ button in Review** reloads the project and its marks.

## [0.6.1] - 2026-12-02

### Added

- **The app switches to a newer `.deb` installed outside it.** After you install a newer version with `apt` (or the copied command), the running window notices the next time you focus it, shows "Switching to <version>…" with **Not now**, and restarts into the new version on the same view and project. It waits while you are working: any key, click or scroll in the last few seconds, an open dialog or picker, text in a field, a selection in the diff, an Undo still on offer, or a decision in progress. It only switches to a fully installed, strictly newer version, and never tries the same version twice.

## [0.6.0] - 2026-11-30

### Added

- **Uncommitted view in Git log.** A **Commits | Uncommitted N** switch lists every ticked repository, and each of its checkouts and worktrees, that has uncommitted files: staged, unstaged, untracked, conflicted, submodules and nested repositories. Select a file to see its diff (HEAD ↔ index for staged, index ↔ disk for unstaged, empty ↔ disk for new files). It is read only: it never stages, discards, commits or locks the index. It reads when you switch to it, press ↻, or come back to the window (at most every 5 seconds, and gently while the commit list is loading).

## [0.5.0] - 2026-11-30

### Added

- **One-click updates for `.deb` installs.** The Update chip now offers **Install and restart** on a `.deb` install too. The app downloads the new package from the GitHub release, checks its signature against the same key the updater uses (the signature must name this exact file and version), then installs it with `pkexec apt-get`. GNOME asks for your password. Cancelling changes nothing. After the install the app checks the installed version and restarts into it. The copyable command is still there under "Or copy the command".

## [0.4.1] - 2026-11-30

### Fixed

- **Setting up capture is now an obvious first step.** Without the VS Code extension, the only way in was a small header item that looked like status text, so new users missed it. The empty projects rail now shows two steps: **Set up capture**, then **Add a project**. A project opened while capture is off shows "Claude's edits aren't being captured." with a **Set up capture** button. The header item looks like a button when it offers setup.
- **python3 missing now says what to do.** The app shows the command for your system (`xcode-select --install` on macOS, `sudo apt install python3` as the Linux example) and a **Check again** button.
- **The setup confirmation names every file it writes:** `hook.py`, `hook.sh`, `audit.py` and `audit.sh` in `~/.claudegate`, plus the hook entries in `~/.claude/settings.json`.

## [0.4.0] - 2026-11-27

### Added

- **Git log view.** A second view, switched from the header or with Ctrl+Shift+G: one merged log of the commits in every repository of the workspace, with a Repositories pane (ticks, profiles, ahead/behind counts from the last fetch) and filters for message, author (with **Me**), path, branch and date. Selecting a commit shows its changed files and a Monaco diff. Right-click a commit to copy its ID or message, or open it on GitHub, GitLab, Bitbucket or Azure DevOps. The view only reads; it never writes into a repository.
- **Combined Changes.** Select up to 100 commits with Ctrl-click, Shift-click or Shift+↑/↓, in any repositories, and review each file once with its net status. A three-way line merge takes the selected commits' changes out of the newest version. When it cannot, the file is marked ⚠ and the diff header names every unselected commit the diff includes.
- **File History.** Right-click a changed file or press `h` to list the commits that touched it, across renames.
- **Blame.** The line under the cursor in a Git log diff shows who last changed it, with a hover for details. It can be turned off.
- **Compare Branches.** A Compare mode in the Git log view compares two branches across repositories, with a branch picker that keeps recent pairs and favourites.
- **Not captured.** The project header says when Claude changed files through a shell command that the hook did not record, and lists each file with the command. Settings shows the last 7 days of capture counts. The app installs and repairs the extension's capture-audit hook for this.
- **`claudegate` command.** The `.deb` installs `claudegate [PATH]` to open the project that owns PATH, and `claudegate log [PATH]` to open the Git log view. Only one window ever runs; a second launch hands its path to it.
- **Workspace.** The rail lists the projects you added, in your order. **+ Add to workspace** opens a picker of known projects or adds a new folder. Pending work in projects outside the workspace is counted, never hidden.
- **Nested repos.** A registered repo inside another project shows as a scope of that project.
- **Update hook.** The Capture chip shows the installed hook's version and offers to update it to the bundled one, after a backup. A hook the app stamped is kept up to date at startup. Setup can adopt a leftover `hook.py` it can vouch for.
- The window remembers its size, position and maximised state.
- A filter for pending files, and "hide from review" on a row.
- Ctrl+Z (Cmd+Z) runs the result bar's Undo. Copy @ref takes the cursor line when nothing is selected. Open in editor lands on the diff's cursor.

### Changed

- The bundled capture hook is the extension's v1.18.0.
- The workspace replaces hidden projects. On first launch it is set to every listed project that was not hidden.

### Fixed

- Revert and reapply never lose a change across a parent project and a nested repo.
- A session write refuses a file on disk it cannot read, instead of overwriting it.
- The app falls back to native Wayland when XWayland refuses it.
- Narrow windows no longer clip column headers, popovers or the shortcut sheet.

## [0.3.0] - 2026-11-19

### Added

- **In-app updates.** An Update chip appears when a newer release is out. On macOS and the AppImage, "Install and restart" downloads the update, checks its signature and replaces the app. For a `.deb` install it shows an `apt install` command to copy.

## [0.2.0] - 2026-11-18

### Added

- **Decisions.** Accept, reject, revert, reapply and clear, per file, folder or project, with Undo. Reject restores the original and deletes a file Claude created. Bulk actions ask first and say what will be restored or deleted.
- **Read-only mode.** A switch that hides every decision and refuses those writes. Decisions also pause when a session or the settings file cannot be read, or was written by a newer ClaudeGate.
- **Backups.** The app copies a session file before it writes it and keeps the newest 50 per project.
- **Works next to VS Code.** The app takes the extension's session lock and merges what the extension and the hook wrote in between, so a capture made during a decision is kept.
- **Capture without VS Code.** The Capture chip says whether Claude Code is wired to the ClaudeGate hook. **Set up** installs the bundled hook and registers it in `~/.claude/settings.json`, with a backup and a check after the write.
- **Projects.** Add a folder so the hook captures there, and remove it again. The app keeps the exclude list for projects it added.
- **Settings.** A settings screen that falls back to the extension's settings, with per-project exclude and protected patterns.
- Copy a Claude `@reference` for the file or selection (Ctrl+Alt+C).
- Ctrl/Cmd+click and F12 open the file at that line in your editor.
- Dracula and Alucard themes, VS Code's TextMate highlighting and JetBrains Mono in diffs.
- Resizable Projects, Review and Diff columns; the Projects column collapses into a rail.
- A shortcut overlay and keyboard access to every action.
- Linux `.deb` and AppImage, and a macOS universal `.dmg`, built by the release workflow. The app has its own icon in the dock, window and tray.

## [0.1.0] - 2026-11-13

### Added

- First version: a read-only viewer for the ClaudeGate extension's session files.
- Project list, Pending, Accepted and Rejected tabs, and a file tree with icons.
- Monaco diffs, keyboard navigation, Open in editor and a pending count in the tray.
- The app reloads when a session file changes.

[Unreleased]: https://github.com/lntvan166/claudegate-desktop/compare/v0.6.2...HEAD
[0.6.2]: https://github.com/lntvan166/claudegate-desktop/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/lntvan166/claudegate-desktop/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/lntvan166/claudegate-desktop/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/lntvan166/claudegate-desktop/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/lntvan166/claudegate-desktop/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/lntvan166/claudegate-desktop/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/lntvan166/claudegate-desktop/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/lntvan166/claudegate-desktop/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/lntvan166/claudegate-desktop/tree/v0.1.0
