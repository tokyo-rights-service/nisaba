# Edit text and check byte counts

Press **Ctrl+G** to jump to a physical line. In [large files](Large-files.md#go-to-a-line), choose any line in the text loaded so far. **Ctrl+Z** undoes an edit and **Ctrl+Shift+Z** redoes it. For scrolling through a large file or working with partial lines, see [Large files](Large-files.md).

## Read the margin and footer

The left margin shows physical line numbers and character counts. Click **Ln + chars** in the footer to cycle through per-line bytes, numbers only, hidden and the default. **Col ruler** cycles between display columns, encoded bytes and a hidden ruler. **Spaces off** toggles visible spaces, tabs, line endings and the end marker. Open **Display** or press Ctrl+, to select individual whitespace markers and cycle through a vertical guide at 40, 80 or 120 spaces. The editor writes preferences to `display.json` in the local state directory even when session recovery is disabled. Choose **Reset display** to restore only the display preferences.

The footer counts grapheme clusters and bytes in the current save encoding. The file total includes its BOM. A selection counts the line breaks inside it and excludes the BOM. Per-line counts exclude both. The caret uses one-based lines and columns with configurable tab stops (four columns by default). **Cannot encode** identifies text that cannot round-trip in the selected encoding.

A character can occupy different numbers of bytes in different encodings. For example, the character `麦` counts as one character. It takes three bytes in UTF-8 and two in CP932. A UTF-8 file containing only that character and a BOM uses six bytes. Selecting that character accounts for only three of those bytes.

## Editing multiple positions

- Alt+drag in the source pane to select a rectangle. Typing into a short line adds the missing spaces. A partial tab edit expands the affected tab. Copying alone leaves the text unchanged.
- Ctrl+click adds a caret. Ctrl+drag adds a selection. Ctrl+Alt+Up or Down adds a caret on the adjacent visual line. Escape returns to the primary caret.
- Type at every position or paste one line per selection in document order. When the number of clipboard lines differs from the number of selections, the editor asks before repeating the full clipboard at each position.
- Ctrl+Z reverses the entire edit. Extra selections are local to the current source page. Undo, switching tabs and moving to another page return to a single selection.

For repeated edits driven by a search or a sequence of commands, see [Search and macros](Search-and-macros.md).

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
