# nisaba user guide

nisaba edits local text files and shows structured views of CSV, TSV, Markdown and JSON. This guide covers [Windows preview 0.1.0-preview.3](https://github.com/tokyo-rights-service/nisaba/releases/tag/v0.1.0-preview.3). Start with [installation and checksum verification](Installation.md).

**Use copies of trusted, non-sensitive files.** The editor can overwrite files. [Recovery](Recovery.md) can store unsaved text and paths locally in plain text. The preview uses unsigned installers and manual updates.

## New in preview 3

- [Open a text file as a table](CSV-and-TSV.md#detect-tables-in-text-files). nisaba detects CSV and TSV data in `.txt` files and files without an extension.
- [Scroll a pane horizontally](Files-and-windows.md#horizontal-scrolling). Drag the bar under long lines, Markdown tables, JSON trees, tab strips or search results. Other panes stay in place.
- [Resize the folder sidebar](Files-and-windows.md#folders-and-tabs) by dragging its right edge. The width buttons at the bottom are gone.

## Read the Japanese interface

| Menu | English | Useful shortcuts |
| --- | --- | --- |
| ファイル | File | **Ctrl+O** opens a file. **Ctrl+S** saves. **Ctrl+Shift+S** saves under a new name. |
| 編集 | Edit | **Ctrl+Z** undoes an edit. **Ctrl+Shift+Z** redoes it. |
| 検索 | Search | **Ctrl+F** finds. **Ctrl+H** replaces. **Ctrl+Shift+F** searches a folder. |
| 表示 | View | **Ctrl+B** shows the folder pane. **Ctrl+Shift+B** toggles the toolbar. |
| マクロ | Macro | **F6** starts or stops recording. **F7** plays a macro. |
| ウィンドウ | Window | **Ctrl+Shift+J** splits the editor. **Ctrl+Shift+N** opens another window. |

Press **Ctrl+Shift+P** and type an English command ID to find a command. For example, search for `app.preferences` to change settings. **F10** opens the menu bar unless you assigned it to another command. Use the arrow keys, **Enter** and **Escape** to navigate.

## Try a cell edit

Press **Ctrl+N** and paste this CSV into the new note.

```csv
id,item,quantity
00123,"Bread, rye",12
00124,Rolls,24
```

1. Press **Ctrl+Shift+P**, type `view.csv` and press **Enter**. Choose **分割** (split view).
2. Find the row with ID `00123`. The quoted comma in `"Bread, rye"` belongs to the item name. The quantity **12** should be in the third column.
3. Double-click **12**, replace it with **15**, and press **Ctrl+Enter** or choose **適用** (Apply). The original text now reads `00123,"Bread, rye",15`. The leading zeros and quotes are still there.
4. Press **Ctrl+Z** once to restore the original row. To keep a copy, press **Ctrl+Shift+S** and choose a new filename ending in `.csv`.

For more examples, use the **Download raw file** button on [bakery.tsv](https://github.com/tokyo-rights-service/nisaba/blob/main/site/examples/bakery.tsv), [recipe.md](https://github.com/tokyo-rights-service/nisaba/blob/main/site/examples/recipe.md) and [bread.json](https://github.com/tokyo-rights-service/nisaba/blob/main/site/examples/bread.json). These are three independent files describing the same bakery.

## Find a task

- [Open files, select an encoding and work across windows](Files-and-windows.md)
- [Count bytes, select a rectangle and add cursors](Text-editing.md)
- [Edit CSV and TSV cells, headers and uneven rows](CSV-and-TSV.md)
- [Preview Markdown, toggle tasks and paste tables](Markdown.md)
- [Edit JSON, JSONC, JSONL and NDJSON](JSON.md)
- [Find, replace, search folders and run macros](Search-and-macros.md)
- [Navigate a large document while it loads](Large-files.md)
- [Customize shortcuts and move your settings](Settings-and-shortcuts.md)
- [Find unsaved work and understand local recovery](Recovery.md)
- [Check compatibility with seere](Using-seere.md)
- [Troubleshoot common issues](FAQ.md)
- [Build the editor and run tests](Build-and-test.md)

[Product site](https://nisaba.rights.tokyo/en) · [Source repository](https://github.com/tokyo-rights-service/nisaba) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases)
