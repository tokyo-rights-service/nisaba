# Edit and preview Markdown

Open a .md or .markdown file, or run `view.markdown` in the command palette. Choose **Source** for highlighted source, **Split** for a synchronized preview, **Preview** for reading or **Inline** to hide common formatting marks outside the active lines. The app remembers the layout per tab when recovery is enabled. Click a paragraph or a heading under **Outline** to select its source. Click a checkbox to toggle the task. Enter continues a list and ends an empty item.

## Try a task list

Paste this into a new note and run `view.markdown` with **Ctrl+Shift+P**. Choose **Split** to show the source beside the preview.

```markdown
# Saturday bake

- [ ] Weigh flour
- [ ] Shape two loaves
```

Click the first checkbox in the preview. The source now shows `- [x] Weigh flour`. Press **Ctrl+Z** to clear the check.

## Format text and paste tables

Use the formatting bar or search for markdown in the command palette. Ctrl+Shift+V opens **Paste as table** for CSV or TSV. Review the header and alignment, then choose **Paste**. Confirm any cell line breaks before converting them to HTML break tags. Escape cancels and one Undo reverts the insertion. Regular paste keeps the text unchanged. To copy a table, put the caret inside it and search for `markdown.copy` in the palette. Choose CSV or TSV and either displayed values or source markup.

## Preview limits

Scroll horizontally to read wide tables, code and outline entries. Individual code lines, table cells and outline entries over 64 KiB may show a shortened preview. Open the corresponding source to read the full text.

The preview never fetches images, opens links or executes HTML. It shows up to 20,000 blocks. Documents over 2 MiB and repeated slow parses switch to manual updates. Use **Refresh** for a single update or **Resume auto** to turn automatic updates back on. Editing existing Markdown tables in a grid is still in development.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
