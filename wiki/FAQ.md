# Frequently asked questions

## Can I switch the interface to English?

Yes. Press **Ctrl+Shift+P**, type `app.preferences` and press **Enter**. Search for `language` and select **English**. The [display language](Settings-and-shortcuts.md#change-the-display-language) changes in every open window. If the language setting is missing, [update the app](Installation.md#update-or-remove) first.

## Why does the scrollbar change as I move through a large file?

The [vertical scrollbar](Files-and-windows.md#vertical-scrolling) tracks up to 128 KiB at a time. Keep scrolling toward either end to [reveal more of the file](Large-files.md#scroll-through-a-large-file). If scrolling stops, finish composing text, clear any selection and check whether loading is paused. **Ctrl+G** jumps to a line in the loaded text.

## Why is Save unavailable?

Finish the active cell or JSON edit. **Ctrl+Enter** applies it and **Escape** cancels it. Check for a pending dialog in another window. For a [large file](Large-files.md), wait for loading to finish. If the original has changed outside nisaba, keep that version and save your edits to a new file. Check the encoding if a character cannot be represented. See [safe saving](Files-and-windows.md#save-a-copy-safely).

## Why did a text file open as a table?

nisaba [checks for CSV or TSV](CSV-and-TSV.md#detect-tables-in-text-files) when opening a `.txt` file or a file without an extension. If you want plain text, press **Ctrl+Shift+P** and run `view.text`. Restored tabs keep your choice. Switching views leaves the file contents unchanged.

## Why do some columns or records look wrong?

Check the selected format. CSV uses commas and TSV uses tabs. A quoted field can contain a separator or span several lines. Check the source around the first unexpected row and review the [simple delimiter option](CSV-and-TSV.md#handle-missing-columns-and-irregular-rows). A shaded slash marks a field missing from a short row. Large files show complete records within the current range.

## Why is my JSON tree or Markdown preview missing?

Use **View → Document format** to select the right format, then **Split** to see the source beside the structured view. Files over 8 MiB open in [large-file mode](Large-files.md). There, Markdown and JSON use the source editor only.

## Why did Ctrl+W close just one pane?

**Ctrl+W** closes the focused secondary pane when the editor is split. In the primary pane it closes the active tab. To remove a split explicitly, press **Ctrl+Shift+U**. [Window commands](Files-and-windows.md#compare-and-edit-documents) work in both main and secondary windows.

## Where did my unsaved note go?

In the main window press **Ctrl+Shift+P**, enter `session.recovery` and check the document list. If a tab is marked **Recovered**, save it to a new file. The [recovery guide](Recovery.md) explains which changes can be restored and where to look for older records.

## Does nisaba edit Excel workbooks?

Open a text export such as CSV or TSV. A compatible version of [seere](Using-seere.md) can also send selected values as a new TSV. Save it under a new name. The workbook remains separate.

## What should I include in a bug report?

Include your nisaba version, Windows version, processor architecture, steps to reproduce and the expected result. Replace original content with a small synthetic example. Remove personal paths, document names, macro contents and any identifying details from screenshots. Keep local recovery records private.

[Guide home](Home.md) · [Source](https://github.com/tokyo-rights-service/nisaba) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases)
