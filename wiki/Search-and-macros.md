# Search, replace and record macros

## Find, replace and Grep

- Press Ctrl+F to find or Ctrl+H to replace. Use Enter or Shift+Enter in the search field to move forward or back. F3 and Shift+F3 also work while the bar is open. Tab moves between fields. Escape returns to the editor.
- Use **Document** to search all text in the current tab. Use **Selection** for one continuous range or **Column** for a CSV or TSV column numbered from 1. Use **Replace one** to replace a selected match. **Replace all** asks you to confirm the count. One undo restores the entire edit.
- Use **Match case** to distinguish uppercase from lowercase. Enable **Whole word** to exclude matches inside longer words. **Regex** supports captures such as `$1` and `${name}`. Use `$$` for a literal dollar sign. The `\n \t` option interprets escaped line endings, tabs and backslashes in plain text and replacement values. **Regex** patterns use their own escape syntax.
- **Fold width**, **Fold kana** and **Normalize** compare width, kana and canonical variants without changing unrelated text. Enabling these options turns off regex mode and vice versa. **History** recalls recent searches and replacements for the current run. Choose **Clear history** to empty the list.
- Choose **All tabs** to search every tab in the current window in order, including unsaved changes. Ctrl+Shift+F opens Grep for saved files. Choose a folder, enter filename patterns such as `*.txt;*.md`, enable **Subfolders** to search nested folders, then press Enter or choose **Run**. Select a result to open its source in the same window. Neither mode writes across files.

The preview lists up to 2,000 matches. Partial searches disable replace-all. Wait for loading to finish before replacing. Grep skips files over 8 MiB and reports exclusions. Above 8 MiB of decoded text, document searches process single-line literals in chunks. For multiline and regex searches, select a smaller region. **Column** search requires a complete table of at most 8 MiB.

## Try a scoped replacement

Paste these two lines into a new note. Open **Ctrl+Shift+P** and run `view.csv`.

```csv
10,red,red
20,red,blue
```

1. Press **Ctrl+H**. Enter `red`, press **Tab**, and enter `gold`.
2. Choose **Column** and enter column **2**. Choose **Replace all** and verify that the count is **2** before confirming.
3. In the first row the second field becomes `gold`, while the third stays `red`. Press **Ctrl+Z** once to restore both rows.

## Macros

Open the macro panel with **Ctrl+Shift+M**. Press F6 to start recording, edit the document, then press F6 again to stop. Enter a name and press Enter to save. Save or discard a recording before closing its window. **Saved macros contain plain text**, including inserted or pasted text, search terms, replacement values and edited cell contents. The local library lives in `macros.json` in the application state directory.

- Choose **List** to select a saved macro. Set the number of runs and press F7. With **To end** enabled, playback repeats as long as each run leaves less text after the cursor. A pure insertion stops after one iteration in this mode.
- Use **Shortcut** before saving to choose Ctrl+1 through Ctrl+9. After saving, click the assigned key or **Shortcut** to change it. A shortcut or a named palette entry runs the macro once. **Delete** asks for confirmation before deleting a saved macro.
- Record text, arrow and line movements, selections with Shift, document and column searches, replacements and confirmed CSV or TSV cell edits. A table step uses a relative record number and a fixed column. Use the keyboard to position the cursor in the source while recording.
- Press Escape to stop playback. Switching tabs also stops the run. Finished commands remain in the original document. Ctrl+Z undoes the entire run in one step. Playback never saves the document.
- This preview supports a single selection and fully loaded documents up to 8 MiB of UTF-8 text. A run stops at 100,000 commands or edits, or 64 MiB of accumulated insertions. File commands, Grep and other macros cannot be recorded.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
