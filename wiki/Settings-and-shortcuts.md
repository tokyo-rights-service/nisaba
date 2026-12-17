# Settings and shortcuts

## Change the display language

Choose English, Japanese, Simplified Chinese or Korean.

1. Press **Ctrl+Shift+P**, enter `app.preferences` and press **Enter**. This command ID works in every language.
2. Under **General**, select **Display language**. If the menus are unfamiliar, search settings for `language`.
3. Choose **English**, **Japanese**, **Simplified Chinese** or **Korean**. The list shows each language in its own script. Changes apply to all open windows and persist after restarting.

![The Display language dialog lists Follow system, 日本語, English, 简体中文 and 한국어.](../site/screens/display-language.png)

**Follow system** is the default, including for existing profiles without a language preference. Unsupported system languages fall back to English. Choose **Reset** beside the language setting to return to **Follow system**. **Reset all** also restores that default. Native file dialogs follow the operating system. Notifications already on screen may keep their original language.

Switching languages preserves document contents, filenames, shortcut assignments and recorded macros. Settings exports include the language choice. Check **Display language** in the import preview before applying changes. Importing a shortcuts file alone leaves the display language unchanged.

## Change and transfer settings

Settings apply across windows. Use the gear at the top right of either window, search for `app.preferences` in the command palette, or choose **All settings** from **Display**. Search by category, name, description or ID. Click a value or use Up, Down and Enter. Each change is saved in `display.json` in the local state directory. Choose **Reset** beside one setting to restore its default. Choose **Reset all** to review a full reset and decide whether to include shortcuts. Open documents and saved macros stay intact.

- **Appearance** controls the theme, system/light/dark appearance, editor typeface and text size. **Edit** includes tab width, margin counts, ruler and guide. **Whitespace** controls individual markers.
- **General** and **File encoding** set the mode, encoding and line ending for new tabs. Existing tabs retain their document settings. **Document format** controls CSV and TSV column labels, the Markdown preview delay and JSON formatting.
- **Find & replace** controls search defaults and in-memory history. **Save & recover** controls recovery on the next launch, the checkpoint delay and window placement. Disabling recovery leaves previous records on disk.
- Choose **Export** and select a new JSON file. Turn on **Include shortcuts** to save key assignments in the same file. For shortcuts alone, use **Keyboard settings**. Exports omit local paths, window coordinates, history, documents, recovery data and macro bodies.
- Choose **Import** and review the proposed changes and skipped entries. Choose **Apply valid changes** to confirm or Escape to cancel. Use **Reload** to pick up changes made outside the running app.

## Command palette and keyboard shortcuts

Press **Ctrl+Shift+P** or click the terminal icon in the menu bar. Filter by a command name in any of the four languages, an English command ID, a saved macro name or a shortcut. Use the arrow keys and Enter, or click a command. The palette shows current bindings and explains when an action is unavailable. Press **Ctrl+G** to jump to a physical line, including any line already loaded in a [large file](Large-files.md#go-to-a-line). The intended macOS shortcuts are Command+Shift+P and Command+L. This preview ships for Windows.

Choose **Keyboard settings** in the palette. Select a command and press the desired combination. Check the old and new assignments before confirming. **Reassign** moves a conflicting key. Escape cancels the change. Use **Unbind** to remove a shortcut, **Restore default** for one command, or **Reset all** for the whole keymap. The source editor uses the new shortcuts immediately. Text fields retain their own selection and clipboard shortcuts.

The editor saves overrides in `keymap.json` in the state directory. Use **Export** to write the complete keymap to a new JSON file. **Import** previews the valid changes and counts skipped entries before applying them. A keymap includes stable IDs for macros. Names, recorded steps, paths and document content stay out of the export. Importing a binding requires the same macro to be present locally.

## Useful command IDs

Search for these IDs in the palette in any interface language.

| ID | Action |
| --- | --- |
| `file.saveAs` | Save under a new name |
| `view.display` | Configure the source margin, ruler and whitespace |
| `table.split` | Show CSV or TSV text beside the grid |
| `json.copyPath` | Copy the selected node's path |
| `markdown.preview` | Show the Markdown preview |
| `app.keyboard` | Change shortcuts |
| `session.recovery` | Inspect unsaved documents in the main window |

See [Recovery and local data](Recovery.md) for the state directory.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
