# Settings and shortcuts

Settings apply across windows. Use the gear at the top right of either window, search for `app.preferences` in the command palette, or choose すべての設定 from 表示設定. Search by category, name, description or ID. Click a value or use Up, Down and Enter. Each change is saved in `display.json` in the local state directory. Choose 既定 to reset one item. すべて初期化 previews a full reset and lets you include shortcuts. Open documents and saved macros stay intact.

- 外観・フォント controls the theme, system/light/dark appearance, editor typeface and text size. 編集 includes tab width, margin counts, ruler and guide. 空白記号 controls individual markers.
- 一般 and 文字コード・改行 set the mode, encoding and line ending for new tabs. Existing tabs retain their document settings. 文書形式 controls CSV and TSV column labels, the Markdown preview delay and JSON formatting.
- 検索・置換 controls search defaults and in-memory history. 保存・復元 controls recovery on the next launch, the checkpoint delay and window placement. Disabling recovery leaves previous records on disk.
- Choose エクスポート and select a new JSON file. Turn on キー割当も含める to include shortcuts. For shortcuts alone, use キーボード設定. Exports omit local paths, window coordinates, history, documents, recovery data and macro bodies.
- Choose インポート and review the proposed changes and skipped entries. Choose 有効な変更を適用 to confirm or Escape to cancel. Use 再読込 to pick up changes made outside the running app.

## Command palette and keyboard shortcuts

Press **Ctrl+Shift+P** or click the terminal icon in the menu bar. Filter by a Japanese command name, an English command ID, a saved macro name or a shortcut. Use the arrow keys and Enter, or click a command. The palette shows current bindings and explains when an action is unavailable. Press Ctrl+G to jump to a physical line in a regular document. The intended macOS shortcuts are Command+Shift+P and Command+L. This preview ships for Windows.

Choose キーボード設定 in the palette. Select a command and press the desired combination. Check the old and new assignments before confirming. 再割当 moves a conflicting key. Escape cancels the change. 解除 clears the selected binding, 既定に戻す restores that command and すべて初期化 restores the whole keymap. The source editor uses the new shortcuts immediately. Text fields retain their own selection and clipboard shortcuts.

The editor saves overrides in `keymap.json` in the state directory. Use エクスポート to write the complete keymap to a new JSON file. インポート previews the valid changes and counts skipped entries before applying them. A keymap includes stable IDs for macros. Names, recorded steps, paths and document content stay out of the export. Importing a binding requires the same macro to be present locally.

## Useful command IDs

Search for these IDs in the palette even when the menus are in Japanese.

| ID | Action |
| --- | --- |
| `file.saveAs` | Save under a new name |
| `view.display` | Configure the source margin, ruler and whitespace |
| `table.split` | Show CSV or TSV text beside the grid |
| `json.copyPath` | Copy the selected node's path |
| `markdown.preview` | Show the Markdown preview |
| `app.keyboard` | Change shortcuts |
| `session.recovery` | Inspect unsaved documents in the main window |

See [Recovery and local data](Recovery.md) for the state directory.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
