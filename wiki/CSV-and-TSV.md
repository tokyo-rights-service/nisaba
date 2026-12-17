# Edit a CSV or TSV table

Open a CSV or TSV file with **Ctrl+O**. To work with pasted text, use **Ctrl+Shift+P** and run `view.csv` or `view.tsv`. The [sample CSV](Home.md#try-a-cell-edit) includes a padded ID and a quoted comma.

## Detect tables in text files

When you open a `.txt` file or a file without an extension, nisaba checks for CSV or TSV data. When the columns line up, nisaba opens the source alongside the table. Detection leaves the filename and contents intact.

The check uses up to 32 complete, nonblank records from the first 64 KiB of decoded text. It respects quoted fields and embedded line breaks. Single records, ambiguous separators and irregular data may open as plain text.

Use **View → Document format** to switch at any time. The command palette also accepts `view.text`, `view.csv` and `view.tsv`. Restored tabs keep their saved format. To run detection again, close the document in all windows and reopen it.

## Choose a view

| Label | Use it to |
| --- | --- |
| Source | Edit the original text directly |
| Split | Check a cell against its exact source, including quotes and separators |
| Table | Use the whole tab for the table |

The switch at the right of the toolbar changes the view within this tab. The split icon on the tab strip opens a [second source pane](Files-and-windows.md#compare-and-edit-documents). Each view uses the same text and undo history. In **Split**, drag the divider to give the table or source more room.

In **Split** and **Table**, a horizontal scrollbar appears below the table when the columns exceed the available width. Drag the thumb or click the track to move through columns without changing the selected cell. The headings move with the cells and the row numbers stay in place. The bar follows the table’s width as you resize the window. The source pane and the cell editor each have a [horizontal scrollbar](Files-and-windows.md#horizontal-scrolling) for long lines.

## Read column headings

In **Split** and **Table**, nisaba numbers columns from the left edge of the file. The first two headings are `1(A)` and `2(B)`. After `26(Z)` comes `27(AA)`. If you scroll horizontally until `27(AA)` is the first visible column, it still has number 27. Use **27** for a [column search](Search-and-macros.md).

Choose **Edit → Toggle table header** to use the first row as column names for this tab. That row remains part of the table and you can still edit it. For example, if the first row is `Name,,Type` and a later row has four fields, the headings are `Name`, `2(B)`, `Type` and `4(D)`. nisaba supplies labels for the blank second field and the missing fourth field without writing them into the file.

## Change a value

Click a cell to select its source text, including quotes. Use the arrow keys to move, Home or End to reach the first or last column, and the arrows below the table to page through columns. Press Enter or F2 to edit. Use Ctrl+Enter to apply a cell edit or Escape to cancel. While editing, Enter inserts a line break. Open the cell editor before cutting or pasting. Press **Escape** from the grid to return to the source. In table-only mode this brings back split view.

## Handle missing columns and irregular rows

- A slash on a shaded background marks a missing field. Applying an edit adds the required delimiters. Blank fields already present in the file stay blank.
- **Edit → Toggle simple delimiters** treats quotes as literal characters and each physical line as a record. It rejects new values containing delimiters or line breaks. This setting applies to the current tab and leaves the source unchanged.
- Column searches follow the current quote setting. Turn off **Simple delimiters** before using a compatible seere build or recording table steps. During macro recording a single click opens the cell editor.

An unclosed quote can hide later rows from the table. Inspect the source around the reported line. Only switch to simple delimiters if quotes are part of the data. For example, a CSV field containing `"Bread, rye"` normally occupies one column. In simple mode, the comma starts a new column.

The preview edits one cell at a time. In a [large file](Large-files.md#scroll-through-a-large-file), scroll up or down to bring more complete records into the table. Use the source editor if a record is too long to fit in the current range. To find values in a specific column, see [Search and macros](Search-and-macros.md).

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
