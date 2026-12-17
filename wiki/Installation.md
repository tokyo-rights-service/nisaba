# Install the Windows preview

[Version 0.1.0-preview.4](https://github.com/tokyo-rights-service/nisaba/releases/tag/v0.1.0-preview.4) supports English, Japanese, Simplified Chinese and Korean in both the installer and the editor. Setup picks a language based on your Windows display language. You can [change the editor language](Settings-and-shortcuts.md#change-the-display-language) after installation.

**Both installers are unsigned.** Windows may warn about an unknown publisher or block installation. Keep Windows protections enabled. If your device policy blocks the app, skip this preview. Use trusted test data and keep backups. Editing and saving can overwrite files. Recovery is experimental.

## Choose the installer

Look for **System type** under **Settings → System → About**. Choose the installer for your PC's processor, even if it can run apps for another architecture.

| System type | Download |
| --- | --- |
| x64-based processor (Intel or AMD) | [Windows x64 setup](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.4/nisaba-0.1.0-preview.4-windows-x64-setup.exe) |
| ARM-based processor (Windows on Arm) | [Windows ARM64 setup](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.4/nisaba-0.1.0-preview.4-windows-arm64-setup.exe) |

Each installer checks the PC's native architecture. On Windows on Arm, choose ARM64 even if you can run x64 apps. See the [release notes](https://github.com/tokyo-rights-service/nisaba/releases/tag/v0.1.0-preview.4) for the checks performed on these installers.

Startup and session restoration were tested on Windows on Arm with the ARM64 build and the x64 build under emulation. Native x64 installation, macOS and Japanese IME testing are still pending.

## Check the download

1. Save the installer and [SHA256SUMS](https://github.com/tokyo-rights-service/nisaba/releases/download/v0.1.0-preview.4/SHA256SUMS) in the same folder.
2. In PowerShell, open that folder and run the command for the installer you chose.

```powershell
Get-FileHash -Algorithm SHA256 .\nisaba-0.1.0-preview.4-windows-x64-setup.exe
```

```powershell
Get-FileHash -Algorithm SHA256 .\nisaba-0.1.0-preview.4-windows-arm64-setup.exe
```

3. Compare the entire hash against the line for the same filename in `SHA256SUMS`. Uppercase and lowercase letters are equivalent. If the values differ, stop and download the files again from the same release. This comparison checks the file against the published checksum. The preview has no publisher signature.

## Install and start

Run setup as your normal Windows user. The app installs in `%LOCALAPPDATA%\Programs\nisaba`. Start **nisaba** from the Start menu and try the [sample CSV](Home.md#try-a-cell-edit).

The editor follows your Windows display language by default and falls back to English. To switch languages, press **Ctrl+Shift+P**, enter `app.preferences` and press **Enter**. Search for `language` in settings and choose your preferred language.

If setup reports a conflict, check for a previous installation, a changed program file or a shortcut with the same name in the Start menu. Back up anything you put in the program folder before removing an older installation.

The app also uses `%LOCALAPPDATA%\nisaba-dev` for local state, including any previous development sessions. By default it can store unsaved text and paths there in plain text. [Review recovery and privacy](Recovery.md) before opening documents.

## Update or remove

Updates are manual. Save your work to files, keep separate backups, and close all windows. Check [Releases](https://github.com/tokyo-rights-service/nisaba/releases) for a newer preview. Read its instructions, verify the checksum, and run the installer for your processor.

To uninstall, close the app and find **nisaba (arm64)** or **nisaba (x64)** under **Settings → Apps → Installed apps**. Choose **Uninstall**. The uninstaller leaves the separate state directory in place. Inspect it for documents you still need before removing any local state. To return to an earlier version, save your documents first and follow that release's installation instructions. Session records from newer builds may be incompatible.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
