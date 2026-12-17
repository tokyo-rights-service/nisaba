# Work with large files

Files over 8 MiB and up to 1 GiB open progressively. This preview assumes UTF-8 with or without a BOM and rejects NUL, ESC and invalid UTF-8. CSV and TSV have a table pane. Large Markdown and JSON files open as plain text.

- Use Ctrl+Shift+J, F8 and Ctrl+End to compare the start and the end of the loaded text. Each pane and window navigates independently. All views share the same reader.
- Start editing as soon as the first block appears. Use **Pause** and **Resume** to control loading. Choose **Retry** after an error. Saving, including Save As, requires a complete read. Keep the original available and unchanged.
- Use Page Up / Page Down or **Previous** / **Next** to move between blocks of about 64 KiB. **First** and **Last** jump to the start and end of the loaded text. The footer shows byte offsets and counts for the current block (**Range**). Line numbering is document-wide. An ellipsis marks a partial line or a pending calculation. Selection, including Ctrl+A, stays within the visible block. The grid scrolls through complete records in that block. Use the source editor for records crossing a block boundary.
- The editor retains loaded text in memory. A first jump near the end can take time while the grid checks quoting and row numbers. Restarting revalidates the loaded prefix before the window is ready. An incomplete file restarts paused.

## Search and recovery

[Search](Search-and-macros.md) has narrower limits in large documents. For a single-line literal, search the document. For regular expressions or multiple lines, select a smaller region. Macro playback and column search require a fully loaded document of at most 8 MiB of decoded UTF-8 text.

Keep the original file available until you have saved a complete copy. If recovery cannot verify the original, it may be able to show only the changed fragments and byte ranges. See [Recovery](Recovery.md).

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
