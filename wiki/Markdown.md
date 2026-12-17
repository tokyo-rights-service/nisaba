# Edit and preview Markdown

Open a .md or .markdown file, or run `view.markdown` in the command palette. Choose 原文 for highlighted source, 分割 for a synchronized preview, プレビュー for reading or インライン to hide common formatting marks outside the active lines. The app remembers the layout per tab when recovery is enabled. Click a paragraph or a heading under 目次 to select its source. Click a checkbox to toggle the task. Enter continues a list and ends an empty item.

## Try a task list

Paste this into a new note and run `view.markdown` with **Ctrl+Shift+P**. Choose **分割** to show the source beside the preview.

```markdown
# Saturday bake

- [ ] Weigh flour
- [ ] Shape two loaves
```

Click the first checkbox in the preview. The source now shows `- [x] Weigh flour`. Press **Ctrl+Z** to clear the check.

## Format text and paste tables

Use the formatting bar or search for markdown in the command palette. Ctrl+Shift+V opens 表として貼り付け for CSV or TSV. Review the header and alignment, then choose 貼り付け. Confirm any cell line breaks before converting them to HTML break tags. Escape cancels and one Undo reverts the insertion. Regular paste keeps the text unchanged. To copy a table, put the caret inside it and search for `markdown.copy` in the palette. Choose CSV or TSV and either displayed values or source markup.

## Preview limits

Scroll horizontally to read wide tables, code and outline entries. Individual code lines, table cells and outline entries over 64 KiB may show a shortened preview. Open the corresponding source to read the full text.

The preview never fetches images, opens links or executes HTML. It shows up to 20,000 blocks. Documents over 2 MiB and repeated slow parses switch to manual updates. Choose 更新 to refresh or 自動に戻す to resume automatic updates. Editing existing Markdown tables in a grid is still in development.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
