# Work with large files

Files over 8 MiB and up to 1 GiB open progressively. This preview assumes UTF-8 with or without a BOM and rejects NUL, ESC and invalid UTF-8. CSV and TSV have a table pane. Large Markdown and JSON files open as plain text.

## Scroll through a large file

Start editing as soon as the first block appears. Scroll or move the cursor within about eight rows of either end of the current range. More text or table rows appear automatically in that direction. This replaces the **Previous** and **Next** buttons.

- The vertical scrollbar tracks the current range, which can grow to 128 KiB. The footer shows its byte offsets under **Range**. Use **Page Up** or **Page Down** to move by about 64 KiB.
- **First** and **Last** jump to the beginning and end of the loaded text. In the source editor, **Ctrl+Home** and **Ctrl+End** do the same.
- Each split pane and window scrolls independently. To compare the start and end of a file, press **Ctrl+Shift+J** to split the view, **F8** to switch panes and **Ctrl+End** in the source.
- The [CSV and TSV table](CSV-and-TSV.md) shows complete records in the current range. Use the source for a partial record or one too long to fit. A first jump near the end can take time while nisaba checks quoting and row numbers.

## Go to a line

Press **Ctrl+G** in the main pane of the main window or a separate window. Enter a physical line number starting at 1. Wrapped text still counts as one line. A quoted CSV field can span several lines, so a table row number may differ from the line number. An ellipsis in the source marks a partial line or a pending calculation.

You can jump anywhere in the text loaded so far. If the requested line is beyond it, wait for loading to progress or choose **Resume**, then try again.

## Edit and save

Selections, including **Ctrl+A**, stay within the current range. A source selection can hold the range in place. Finish composing text or clear multiple selections before scrolling across a boundary. If you scroll far enough to move the caret or selected table cell out of range, check its new position before typing.

Use **Pause** and **Resume** to control loading for all views. Choose **Retry** after an error. nisaba keeps the loaded text in memory. Saving, including **Save As**, requires a complete read. Keep the original available and unchanged. Restarting rechecks the loaded portion before the window is ready. An incomplete file restarts paused.

## Search and recovery

[Search](Search-and-macros.md) has narrower limits in large documents. For a single-line literal, search the document. For regular expressions or multiple lines, select a smaller region. Macro playback and column search require a fully loaded document of at most 8 MiB of decoded UTF-8 text.

Keep the original file available until you have saved a complete copy. If recovery cannot verify the original, it may be able to show only the changed fragments and byte ranges. See [Recovery](Recovery.md).

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
