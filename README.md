# nisaba

A local desktop editor for text, CSV, TSV, Markdown and JSON. Edit a cell in a table, tick a Markdown task or change a JSON value and see the change in the source. All views of a document share one undo history.

[Product site](https://nisaba.rights.tokyo/en) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Wiki and user guide](https://github.com/tokyo-rights-service/nisaba/wiki)

![nisaba showing a Japanese bakery's production plan in a TSV table](site/screens/standard-menu.png)

## Windows preview

[Version 0.1.0-preview.3](https://github.com/tokyo-rights-service/nisaba/releases/tag/v0.1.0-preview.3) has a **Japanese interface**. The [English guide](wiki/Home.md) explains the menu labels and shortcuts.

| Computer | Installer |
| --- | --- |
| 64-bit Windows on Intel or AMD | [Download x64](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.3/nisaba-0.1.0-preview.3-windows-x64-setup.exe) |
| Windows on Arm | [Download ARM64](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.3/nisaba-0.1.0-preview.3-windows-arm64-setup.exe) |

Both installers are **unsigned**. Windows may warn about an unknown publisher or block installation. Keep Windows protections enabled. Check the [SHA-256 checksums](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.3/SHA256SUMS), run setup, then start **nisaba** from the Start menu. Updates are manual. See [installation and removal](wiki/Installation.md) for the steps and tested platforms.

**Try the preview with disposable copies of non-sensitive files.** Saving can overwrite the original. Keep backups and avoid simultaneous writes from another program. Experimental [session recovery](wiki/Recovery.md) stores unsaved text and paths locally in plain text by default. Saved macros can also contain text you typed or pasted.

## New in preview 3

- Open a `.txt` file or a file without an extension. If nisaba [detects CSV or TSV](wiki/CSV-and-TSV.md#detect-tables-in-text-files), the table opens alongside the source. You can change the format under **表示 → 文書形式**.
- [Scroll horizontally](wiki/Files-and-windows.md#horizontal-scrolling) through long lines, wide Markdown tables, JSON trees, tabs and search results. Each pane scrolls independently in both the main window and separate windows.
- [Drag the right edge of the folder sidebar](wiki/Files-and-windows.md#folders-and-tabs) to resize it. This replaces the − and ＋ buttons at the bottom of the sidebar.

## Try a cell edit

1. Download [bakery.tsv](site/examples/bakery.tsv) with GitHub's **Download raw file** button. Open the copy with **Ctrl+O**. If prompted, choose UTF-8.
2. Select **分割** (split) to show the source and table together. In the row for くるみの丸パン (walnut rolls), double-click the quantity **24** in the second column.
3. Replace it with **28** and press **Ctrl+Enter** to apply. Check the same row in the source. **Ctrl+Z** restores the previous quantity.
4. Follow the [illustrated guide](https://nisaba.rights.tokyo/guide-en) to explore the walnut roll recipe as [Markdown](site/examples/recipe.md) or [JSON](site/examples/bread.json). Each sample is an independent file.

Open the command palette with **Ctrl+Shift+P**. Search for an English command ID such as `view.csv`, `json.format` or `app.preferences`. Hover over toolbar icons to see their names and current shortcuts.

## Explore the editor

| Task | Guide |
| --- | --- |
| Use folders, split panes or open another window | [Files and windows](wiki/Files-and-windows.md) |
| Check line counts and bytes or edit multiple positions | [Text editing](wiki/Text-editing.md) |
| Inspect quotes, missing fields and headers | [CSV and TSV](wiki/CSV-and-TSV.md) |
| Preview a note or edit a value in a tree | [Markdown](wiki/Markdown.md) · [JSON](wiki/JSON.md) |
| Find a match in one column, search a folder or replay an edit | [Search and macros](wiki/Search-and-macros.md) |
| Customize keys or move preferences between computers | [Settings and shortcuts](wiki/Settings-and-shortcuts.md) |

Files over 8 MiB and up to 1 GiB use [progressive loading](wiki/Large-files.md). This mode requires UTF-8, limits selections to the current block and opens Markdown and JSON as plain text. Saving requires a complete read.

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
