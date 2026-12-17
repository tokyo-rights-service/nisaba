# Open a table in seere

[seere](https://github.com/tokyo-rights-service/seere) is a separate, optional table viewer. The public seere 0.1.5-preview.4 release lacks the two-way connection. With a legacy viewer, a saved path can be passed to the other application, without the original cell position or import settings. Full support requires a compatible build of seere.

## Send the original file

With a compatible pair, choose seere で開く in nisaba or nisaba → nisaba で開く in seere to open a saved CSV, TSV or delimited TXT file at its source cell. Start both apps or set the executable under 設定 → seere 連携 in nisaba and the nisaba menu in seere.

When seere opens a file that you sent from a separate window, nisaba returns to that window if its tab is still open. Each document remembers its last successful sender for this session. A new file from seere opens in the main window. If nisaba has unsaved edits, the main window asks before showing the edited tab and keeps your changes.

## Send unsaved content

For unsaved edits, choose 保存して開く to save first, 一時コピーを渡す to view a separate copy, or キャンセル to keep editing. Use 選択範囲を seere にコピー in the command palette to send just the selection. Copies are limited to 8 MiB of UTF-8. A selection sent from seere becomes a new unsaved TSV, which may be stored by local recovery. After a save, use 新しいタブで再読込 in seere to see the new version alongside the previous view.

A copy from an Excel selection contains values only. Saving the new TSV leaves the workbook untouched. Copies can enter [local session recovery](Recovery.md) as plain text. The apps use a local connection for the transfer. A missing or incompatible viewer cannot receive selection copies.

Disable simple delimiters before opening the original in seere. Finish loading a large file first. When the file on disk has changed, check the versions and reopen a fresh copy to compare before saving.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
