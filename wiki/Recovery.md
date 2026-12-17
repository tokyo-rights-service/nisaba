# Recover unsaved work and manage local data

**Back up your files separately.** Recovery can miss recent changes. Finish editing cells and JSON values, save to disk and verify the saved files before updating or uninstalling.

## Find an unsaved document

In the main window, click **Recovery** in the status bar or search for `session.recovery` in the command palette. The panel shows the startup report and all unsaved documents across windows. Each document appears once. Select a row to return to its tab. Choose **Back up now** to request a checkpoint and wait for **Recovery data updated** before interrupting the app. This leaves the original files untouched.

When launched without a path, nisaba asks the system to bring the last active window forward. Window layouts are backed up separately from individual tab entries. If a damaged entry cannot be isolated, nisaba keeps the journal intact and pauses recovery writes for that run. Save the documents you can open to files before quitting. Discarding changes in this protected state leaves the previous checkpoint on disk.

When closing the main window with unsaved work, choose **Keep work and quit** to keep it for the next launch, **Discard all and quit** to discard the current session, or **Back** to continue editing. In the main pane, Ctrl+W closes the current tab and asks before discarding edits. Apply or cancel a pending field edit before closing.

## What the editor keeps

Recovery is enabled by default. **Unsaved text and file paths are stored locally without encryption** in `recovery/session.v1` alongside the window settings. The app attempts a checkpoint after two idle seconds by default and at 30-second intervals during continuous input. A crash may lose edits made since the last successful checkpoint. The journal excludes IME pre-edit text, unapplied fields and undo history. If the original file has changed or disappeared, the app opens recovered edits in a detached tab marked **Recovered**. Save that tab to a new file.

For large files, recovery stores edits and the source position. If the original cannot be verified, the recovered note contains **only the changed fragments and byte ranges**. The app also preserves the original recovery record in a separate `damaged-*.v1` file. It remains on disk after you discard the session.

Each window remembers its sidebar width. Each tab keeps the divider position between the source and the table, Markdown preview or JSON tree. When an older session has no saved position, these views open at equal widths.

Recovery also stores folder paths, favorites, expansion state, the top row, toolbar visibility and pinned tabs. Discarding the session keeps the main window's folder and layout settings. Use local storage for recovery. A Windows test with the recovery directory on a WSL share failed to create the journal.

## Where to look

On Windows, open `%LOCALAPPDATA%\nisaba-dev` in File Explorer. The preview shares this state directory with earlier development builds. Its contents can include the following files.

| File | Contents |
| --- | --- |
| `window.json` | Window placement |
| `display.json` | Editor preferences |
| `keymap.json` | Keyboard overrides |
| `macros.json` | Macro names and recorded text |
| `recovery/session.v1` | Session data, paths and unsaved text |

The macOS source build uses `~/Library/Application Support/nisaba-dev`. On Linux the base is `$XDG_CONFIG_HOME`, falling back to `~/.config`. Set `NISABA_STATE_DIR` to choose a separate local test directory before launching.

Only one process can use a recovery directory at a time. The status bar reports if recovery is unavailable. Set `NISABA_RECOVERY=0` before launch to skip reading and writing recovery data for that run. Existing records stay on disk. Damaged records are retained separately as `damaged-*.v1` for manual inspection, including after the active session is discarded.

To change the next launch's recovery behavior, open the gear menu and choose **Save & recover**. Turning recovery off leaves prior records on disk. [Settings exports](Settings-and-shortcuts.md) exclude documents, recovery records and macro bodies.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
