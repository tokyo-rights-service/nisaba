# nisaba

A local desktop editor for text, CSV, TSV, Markdown and JSON. Edit a cell in a table, tick a Markdown task or change a JSON value and see the change in the source. All views of a document share one undo history.

[Product site](https://nisaba.rights.tokyo/en) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Wiki and user guide](https://github.com/tokyo-rights-service/nisaba/wiki)

![nisaba showing a Japanese bakery's production plan in a TSV table](site/screens/standard-menu.png)

## Windows preview

[Version 0.1.0-preview.5](https://github.com/tokyo-rights-service/nisaba/releases/tag/v0.1.0-preview.5) includes continuous scrolling for large files and security fixes for local file transfers. Choose the installer for your processor. Setup uses your Windows display language when supported.

| Computer | Installer |
| --- | --- |
| 64-bit Windows on Intel or AMD | [Download x64](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.5/nisaba-0.1.0-preview.5-windows-x64-setup.exe) |
| Windows on Arm | [Download ARM64](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.5/nisaba-0.1.0-preview.5-windows-arm64-setup.exe) |

Both installers are **unsigned**. Windows may warn about an unknown publisher or block installation. Keep Windows protections enabled. Check the [SHA-256 checksums](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.5/SHA256SUMS), run setup, then start **nisaba** from the Start menu. Updates are manual. See [installation and removal](wiki/Installation.md) for the steps and tested platforms.

**Try the preview with disposable copies of non-sensitive files.** Saving can overwrite the original. Keep backups and avoid simultaneous writes from another program. Experimental [session recovery](wiki/Recovery.md) stores unsaved text and paths locally in plain text by default. Saved macros can also contain text you typed or pasted.

## New in preview 5

- **Scroll continuously through [large files](wiki/Large-files.md#scroll-through-a-large-file).** Scroll or move the cursor toward either end of the current range to reveal more text or CSV and TSV rows. Each split pane and window keeps its own position.
- **Jump to a line with [Ctrl+G](wiki/Large-files.md#go-to-a-line).** In the main pane of either window, enter a line number anywhere in the text loaded so far.
- **Keep folder names in view.** Scrolling vertically in the [folder sidebar](wiki/Files-and-windows.md#folders-and-tabs) now preserves its horizontal position.
- **Security fixes.** nisaba now uses a common API for OS-generated connection keys and applies stricter checks to incoming messages when opening files from another instance or exchanging data with [seere](wiki/Using-seere.md). Existing version 1 connections remain compatible.

## Display language and scrolling

- **Choose your display language.** The editor supports English, Japanese, Simplified Chinese and Korean. It follows your system language by default and uses English for unsupported languages. Open **Settings → General → Display language** to [change the language](wiki/Settings-and-shortcuts.md#change-the-display-language) in all windows. Your choice persists after restarting.
- **Scroll vertically in any pane.** Drag the [right-hand scrollbar](wiki/Files-and-windows.md#vertical-scrolling) or click its track to move through the source, tables, Markdown previews, JSON trees, folder lists, search results and dialogs. The bar appears when the content exceeds the available height.

## Working with files and panes

- Open a `.txt` file or a file without an extension. If nisaba [detects CSV or TSV](wiki/CSV-and-TSV.md#detect-tables-in-text-files), the table opens alongside the source. You can change the format under **View → Document format**.
- [Scroll horizontally](wiki/Files-and-windows.md#horizontal-scrolling) through long lines, wide Markdown tables, JSON trees, tabs and search results. Each pane scrolls independently in both the main window and separate windows.
- [Drag the right edge of the folder sidebar](wiki/Files-and-windows.md#folders-and-tabs) to resize it. This replaces the − and ＋ buttons at the bottom of the sidebar.

## Try a cell edit

1. Download [bakery.tsv](site/examples/bakery.tsv) with GitHub's **Download raw file** button. Open the copy with **Ctrl+O**. If prompted, choose UTF-8.
2. Select **Split** to show the source and table together. Find the walnut rolls in the third data row and double-click **24** in the second column.
3. Replace it with **28** and press **Ctrl+Enter** to apply. Check the same row in the source. **Ctrl+Z** restores the previous quantity.
4. Follow the [illustrated guide](https://nisaba.rights.tokyo/guide-en) to explore the walnut roll recipe as [Markdown](site/examples/recipe.md) or [JSON](site/examples/bread.json). Each sample is an independent file.

Open the command palette with **Ctrl+Shift+P**. Search by command name in any of the four languages or enter an ID such as `view.csv`, `json.format` or `app.preferences`. Hover over toolbar icons to see their names and current shortcuts.

## Explore the editor

| Task | Guide |
| --- | --- |
| Use folders, split panes or open another window | [Files and windows](wiki/Files-and-windows.md) |
| Check line counts and bytes or edit multiple positions | [Text editing](wiki/Text-editing.md) |
| Inspect quotes, missing fields and headers | [CSV and TSV](wiki/CSV-and-TSV.md) |
| Preview a note or edit a value in a tree | [Markdown](wiki/Markdown.md) · [JSON](wiki/JSON.md) |
| Find a match in one column, search a folder or replay an edit | [Search and macros](wiki/Search-and-macros.md) |
| Customize keys or move preferences between computers | [Settings and shortcuts](wiki/Settings-and-shortcuts.md) |

Files over 8 MiB and up to 1 GiB use [progressive loading](wiki/Large-files.md). This mode requires UTF-8, limits selections to the current range and opens Markdown and JSON as plain text. Saving requires a complete read.

The separate [seere](https://github.com/tokyo-rights-service/seere) table viewer is optional. Two-way transfers require a compatible seere build. See [compatibility and file transfers](wiki/Using-seere.md).

## Build from source

Use Rust with edition 2024 support. The desktop feature requires GPUI 0.3 and native graphics dependencies.

```sh
cargo test --locked
cargo run --locked --features desktop --bin nisaba
```

See [Build and test](wiki/Build-and-test.md) for GUI tests, Windows builds from WSL and optional shell integration.

## License

The code uses the [MIT license](LICENSE). The character, wordmark, icons and other brand artwork have [separate terms](ARTWORK.md), including in screenshots and installers. Dependencies retain their own licenses.
