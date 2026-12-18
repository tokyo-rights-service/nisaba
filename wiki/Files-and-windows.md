# Files, folders and windows

## Open a file

On Windows, right-click a file in File Explorer and choose **Open with → nisaba**. To open files of that type by double-clicking them, [choose nisaba as the default app](Installation.md#open-a-file-once-or-set-a-default-app).

Drop files and folders into either the main window or a separate window. Folders become roots in that window’s sidebar. Existing tabs keep unsaved edits. Starting nisaba again with the same settings directory sends paths to the main window over an authenticated local connection. Close an active dialog or finish composing text to let a pending request through.

Press **Ctrl+O** to open a file or **Ctrl+N** for a new note. When the format is ambiguous, open **View → Document format**. The file type determines which views are available. Selecting a format changes how nisaba interprets the current text.

## Standard menus

The main and secondary windows share six menus in the same order — **File**, **Edit**, **Search**, **View**, **Macro** and **Window**. Hover over an icon for its action and current shortcut. Press F10 to open the menus unless you assigned that key to a command. Navigate with the arrow keys, Enter and Escape. The command palette and settings are at the top right.

Ctrl+Shift+B toggles the toolbar for the current window. The menus remain available, including **View → Document format** for switching formats. The × at the right of the tab strip closes the focused split pane or the active tab, like Ctrl+W with the default bindings.

## Save a copy safely

- **Ctrl+S** saves changes to the current file. **Ctrl+Shift+S** (**Save as**) requires a new destination. Start preview testing with a disposable copy. Avoid editing the same file in another program while nisaba saves it. An external write between the last change check and the final replacement can be lost.
- For files up to 8 MiB, nisaba supports UTF-8, UTF-16LE/BE, CP932, EUC-JP and ISO-2022-JP input. If detection is ambiguous, choose the encoding used by the file's creator. Check the text before saving.
- Save As keeps the current encoding and byte order mark (BOM) by default. For edited ISO-2022-JP files or text that cannot round-trip through the current encoding, choose **File → Save as UTF-8 without BOM** or search for `file.utf8`. Choose a fresh destination and verify the result.
- Files over 8 MiB use [progressive loading](Large-files.md) and require UTF-8. When loading is incomplete, wait for it to finish before saving.

## Vertical scrolling

When content extends below a pane, drag the thumb on its right edge or click the track to jump. The bar disappears when everything fits. The folder tree’s resize handle sits just outside its scrollbar. In a short window with stacked panes, the outermost bar brings the lower pane into view.

The source editor and Markdown preview follow each other in split mode. Markdown estimates the height of paragraphs you haven’t viewed yet, so the thumb can change size as you scroll. Other document panes keep independent positions. In [large files](Large-files.md#scroll-through-a-large-file), the thumb covers the current range. Scrolling toward either end brings adjacent text or records into view automatically.

## Horizontal scrolling

A bar appears along the bottom of a view when its content extends past the right edge. Drag the thumb or click the track. Each pane scrolls independently. For example, you can inspect a long JSON value while keeping the beginning of the source line in view. The same controls work in separate windows, tab strips, the folder tree, search results and other lists.

Line numbers stay in place while the ruler moves with the text. Moving the caret or typing brings the insertion point back into view. Lists measure visible rows as you scroll, so the available horizontal range can change.

## Folders and tabs

Scrolling up or down in the folder tree keeps the same horizontal position. To move sideways, use **Shift** with the wheel or drag the horizontal scrollbar.

Open folders with Ctrl+Shift+O, drop files and folders into the window, or pass paths at launch. The sidebar is initially hidden until you add a folder or show it with Ctrl+B. Toggle the toolbar independently with Ctrl+Shift+B.

- Expand folders to load one level at a time. Use **Filter** to narrow the list of filenames in expanded folders. Escape clears the filter and returns to the document. The target icon reveals the active file. The refresh icon updates the listing.
- Click … on a row to create a file or folder, rename an item, duplicate the saved file, copy its full path, open its containing folder or move it to the trash. Press Escape to cancel. Close all tabs under an item before trashing it. On Linux, opening a folder uses `xdg-open` and trash requires `gio` and a supported volume. If trash is unavailable, the editor stops and reports the error.
- Use the star to add a folder to favorites. The × on a root removes it from the sidebar and leaves its files intact. Drag the sidebar’s right edge to adjust its width. Each window remembers its sidebar width. The divider replaces the − and ＋ buttons formerly at the bottom of the sidebar.
- Ctrl+P pins or unpins the active tab. Drag tabs to reorder within the pinned or unpinned group. Ctrl+Tab and Ctrl+Shift+Tab switch tabs. Ctrl+Shift+T reopens a closed file from disk during the current run. Discarded edits and untitled notes stay closed.
- Click **×** on a tab label to close that tab, including a pinned or background tab. If a discard prompt appears, check the filename before confirming. Choose **Back** to cancel and keep editing where you left off.

## Compare and edit documents

Use **Window** in the menu bar or the split icon at the right of the tabs. Ctrl+Shift+J splits the editor side by side and Ctrl+Shift+K stacks the panes. Drag the divider to resize them. Click the percentage to return to an even split. Switch tabs in the main pane to compare two documents. F8 switches panes and Ctrl+Shift+U removes the split.

Inside a tab, select **Split** to show the source beside a CSV or TSV table, Markdown preview or JSON tree. Drag the line between the two views. This divider moves independently of the divider between documents.

Ctrl+Shift+N opens another window at the current position, including for streamed documents. To start with a blank tab, choose **New note in separate window**. Each window has its own folder tree, favorites, tab order, pins and recently closed files. A new window starts with the originating window's folder layout. Use Ctrl+N or Ctrl+O to add tabs locally. In a separate window, F8 switches between split panes. With a single pane, F8 opens the current document in the main window. The **Window → Go to main window** command always takes you there.

Each view keeps its own cursor, selection and scroll position. All views of a document share edits, saves and undo history. Each window can show a Markdown preview, a JSON tree or an editable CSV/TSV table in its active tab. Its second pane stays on the source of the document you split, even as you switch tabs. Finish or cancel a field edit before working in another window. Streamed documents support source and table modes.

Find, replace, Grep, macros and the command palette (Ctrl+Shift+P) work in each window. Each keeps its own search terms, results and unsaved recording. Saved macros and shortcut assignments are shared. In a separate window, starting a tool from the second pane brings that document and selection into the tab pane. Clear rectangular or multiple selections first. Use the … menu beside a file or folder in any window to create, duplicate, rename, reveal or move items to the trash. To work with the current file, search for `file.actions` in the palette. A newly created file opens in that window. Renaming a file or folder updates its paths in all windows and keeps unsaved edits. Close all tabs for the affected files before moving them to the trash.

When a monitor is connected or removed, nisaba fits the windows to the available desktop. It also adjusts their size when the display scale changes. Minimized, maximized and full-screen windows are checked when they return to normal. Choose **Reset window positions** in settings to center the windows on their current displays. On X11, changes to Xft.dpi adjust window geometry. Restart to update the rendering scale.

Ctrl+W closes the focused split pane or tab. Other windows keep their own tabs. Closing the last tab in a separate window closes that window. Unsaved documents that would lose their last view return to the main window. Closing the main window ends the session. With recovery enabled, open windows and their tab layouts return on the next launch.

For optional Explorer and Finder registration from a source checkout, see [Build and test](Build-and-test.md#optional-desktop-integration).

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
