# Search, replace and record macros

## Find, replace and Grep

- Press Ctrl+F to find or Ctrl+H to replace. Use Enter or Shift+Enter in the search field to move forward or back. F3 and Shift+F3 also work while the bar is open. Tab moves between fields. Escape returns to the editor.
- Choose 文書 for the document, 選択内 for one contiguous selection or 指定列 for a one-based CSV or TSV column. Use 1件置換 to replace a selected match. 全置換 asks you to confirm the count. One undo restores the entire edit.
- 大小区別 enables case sensitivity. 単語 matches whole words. 正規表現 supports captures such as `$1` and `${name}`. Use `$$` for a literal dollar sign. The `\n \t` option interprets escaped line endings, tabs and backslashes in plain text and replacement values. Regex patterns use their own escape syntax.
- 全半角, かな and 合成 compare width, kana and canonical variants without changing unrelated text. Enabling these options turns off regex mode and vice versa. 履歴 recalls recent searches and replacements for the current run. 履歴を消去 clears the list.
- 全タブ searches the current window’s tabs in order, including unsaved changes. Ctrl+Shift+F opens Grep for saved files. Choose a folder, enter filename patterns such as `*.txt;*.md`, toggle 再帰 for subfolders, then press Enter or 実行. Select a result to open its source in the same window. Neither mode writes across files.

The preview lists up to 2,000 matches. Partial searches disable replace-all. Wait for loading to finish before replacing. Grep skips files over 8 MiB and reports exclusions. Above 8 MiB of decoded text, document searches process single-line literals in chunks. For multiline and regex searches, select a smaller region. Column search requires a complete table of at most 8 MiB.

## Try a scoped replacement

Paste these two lines into a new note. Open **Ctrl+Shift+P** and run `view.csv`.

```csv
10,red,red
20,red,blue
```

1. Press **Ctrl+H**. Enter `red`, press **Tab**, and enter `gold`.
2. Choose **指定列** and enter column **2**. Choose **全置換** and verify that the count is **2** before confirming.
3. In the first row the second field becomes `gold`, while the third stays `red`. Press **Ctrl+Z** once to restore both rows.

## Macros

Open マクロ with Ctrl+Shift+M. Press F6 to start recording, edit the document, then press F6 again to stop. Enter a name and press Enter to save. Save or discard a recording before closing its window. **Saved macros contain plain text**, including inserted or pasted text, search terms, replacement values and edited cell contents. The local library lives in `macros.json` in the application state directory.

- Choose 一覧 to select a saved macro. Set the number of runs and press F7. 末尾まで repeats while the remaining text after the cursor decreases. A pure insertion stops after one iteration in this mode.
- Use キー割当 before saving to choose Ctrl+1 through Ctrl+9. After saving, click the shortcut or キー割当 to customize it. A shortcut or a named palette entry runs the macro once. 削除 asks for confirmation before deleting a saved macro.
- Record text, arrow and line movements, selections with Shift, document and column searches, replacements and confirmed CSV or TSV cell edits. A table step uses a relative record number and a fixed column. Use the keyboard to position the cursor in the source while recording.
- Press Escape to stop playback. Switching tabs also stops the run. Finished commands remain in the original document. Ctrl+Z undoes the entire run in one step. Playback never saves the document.
- This preview supports a single selection and fully loaded documents up to 8 MiB of UTF-8 text. A run stops at 100,000 commands or edits, or 64 MiB of accumulated insertions. File commands, Grep and other macros cannot be recorded.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
