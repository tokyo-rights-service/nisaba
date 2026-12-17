# Edit JSON values in a tree

Open a .json, .jsonc, .jsonl or .ndjson file. For pasted text, open **View → Document format** and choose the JSON variant. Use the toolbar to switch between **Source**, **Split** and **Tree**. Select a key in the source to reveal its node or click a tree row to select the original value. Arrow keys navigate the tree. Use **Copy path** to get the selected node’s path within the current record. Duplicate keys keep their original order and appear separately.

## Replace one value

Double-click a row or press Enter to edit its raw JSON value. Strings need double quotes. To change a scalar's type, explicitly select the destination type under **New type**. Press Ctrl+Enter to apply or Escape to cancel. Choose **Format** to indent the document or **Minify** to compact it. Each edit or formatting operation takes one Undo.

Try pasting this document into a new note, then run `view.json` in the command palette.

```json
{"id":"00123","price":1.00,"available":true}
```

Select `price` in the tree, press **Enter**, replace its contents with `2.50` and press **Ctrl+Enter**. Check the source. The ID should still be the string `"00123"`. To edit just the ID, keep the quotes around the new string. Press **Ctrl+Z** to undo each change.

Use the horizontal scrollbar to inspect long keys and values. For a key or scalar over 16 KiB, click its abbreviated label to select the original token in the source. Copying a path still gives you the complete path.

## Diagnose input

JSONC preserves comments and warns about trailing commas. JSONL and NDJSON keep one record per physical line. Use **Go to issue** to jump to a diagnostic. You can edit valid records while another line contains an error. Fix errors before compacting the whole file. Multiline formatting is disabled in these two modes.

The tree indexes up to 500,000 nodes. JSON files over 8 MiB use [plain-text mode](Large-files.md).

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
