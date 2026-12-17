# Open a table in seere

[seere](https://github.com/tokyo-rights-service/seere) is a separate, optional table viewer. Preview 5 keeps compatibility with seere builds that support version 1 of the two-way connection. nisaba now checks the format of each authenticated message more strictly. With a legacy viewer, only a saved path can be passed to the other application. The original cell position and import settings are lost.

## Send the original file

Start both apps or set the executable paths under **Settings → seere** in nisaba and the **nisaba** menu in seere. With a compatible pair, choose **Open in seere** to send a saved CSV, TSV or delimited TXT file and the current cell. To go the other way, use seere’s **nisaba** menu.

When seere opens a file that you sent from a separate window, nisaba returns to that window if its tab is still open. Each document remembers its last successful sender for this session. A new file from seere opens in the main window. If nisaba has unsaved edits, the main window asks before showing the edited tab and keeps your changes.

## Send unsaved content

For unsaved edits, choose **Save and open** to save first, **Send temp copy** to view a separate copy, or **Cancel** to keep editing. Use **Copy selection to seere** in the command palette to send just the selection. Copies are limited to 8 MiB of UTF-8. A selection sent from seere becomes a new unsaved TSV, which may be stored by local recovery. After a save, reload the file in a new tab in seere to see the new version alongside the previous view.

A copy from an Excel selection contains values only. Saving the new TSV leaves the workbook untouched. Copies can enter [local session recovery](Recovery.md) as plain text. The apps use a local connection for the transfer. A missing or incompatible viewer cannot receive selection copies.

Disable simple delimiters before opening the original in seere. Finish loading a large file first. When the file on disk has changed, check the versions and reopen a fresh copy to compare before saving.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
