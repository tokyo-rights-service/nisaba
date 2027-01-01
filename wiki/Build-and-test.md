# Build and test nisaba

Use a Rust 2024 toolchain. On Windows and Linux, install the native build dependencies for GPUI 0.3. The development checks used Rust 1.100.1. Linux testing used X11, XKB, Fontconfig, FreeType, a Japanese font and a graphics driver. The desktop feature is optional so core tests can run without a display.

```sh
cargo test --locked
cargo run --locked --features desktop --bin nisaba
cargo run --locked --features desktop --bin nisaba -- notes.md data.tsv example.json
```

In a development shell, point `NISABA_STATE_DIR` at a fresh local directory to isolate test settings and recovery records from your usual profile. The editor supports [four display languages](Settings-and-shortcuts.md#change-the-display-language). Install fonts covering Japanese, Simplified Chinese and Korean to check the interface. The intended macOS modifier is Command where this guide shows Ctrl.

## macOS desktop

Install the Xcode command line tools including Swift and the macOS SDK. Cargo uses `xcrun` to compile the AppKit frontend in `src/macos`. Rust starts the Swift application and handles document operations through `Core.h` and `backend.rs`. Building the Rust library alone needs no Swift compiler.

Run the native integration test on a logged-in Mac. The debug build uses a temporary profile, opens test windows and closes them on success. It checks command registration, tabs, shared document windows, rectangular edits, Unicode, streamed CSV, Markdown tasks, JSON values, folder search, replacement, macros, shortcut import, save conflicts and recovery checkpoints.

```sh
cargo test --locked --all-targets --features desktop
cargo run --locked --features desktop --bin nisaba -- --nisaba-ui-test
sh tests/macos-shell.sh
```

The native preview reads compatible preferences from `display.json` on first use. It writes `swift-settings.json` and keeps its own `swift-recovery` directory in the profile. Save documents in the previous build before switching. The two interfaces do not share recovery sessions.

Use **⌘⌥1**, **⌘⌥2** and **⌘⌥3** for source, split and preview. Double-click a cell or JSON scalar to edit it. In Markdown, click a task checkbox to update its source. Use **⌘⇧J** or **⌘⇧K** to split, **F8** to switch panes and **View → Show Side by Side** to compare open documents. **⌘⌥N** opens the current document in another window. Command-click adds a caret and Option-drag selects a rectangle.

Use **⌘⇧F** for folder search, **⌘⇧M** for the macro library and **⌘,** for settings. The keyboard settings panel accepts Command and Option as the Mac equivalents of Ctrl and Alt in a shared shortcut file. Settings exports can include these bindings. Choose a compatible seere app in settings or use automatic detection, then choose a transfer in the File menu.

Files over 8 MiB use paged UTF-8 text. CSV and TSV retain the table pane. Large JSON and Markdown files open as text. You can pause loading and navigate within loaded content. The Rust search engine works across the loaded document. Each view keeps its own page and shares edits and undo history with the other views of that file.

## macOS distribution

Follow the [Apple Silicon packaging instructions](https://github.com/tokyo-rights-service/nisaba/blob/main/packaging/macos/README.md) to sign the app and DMG with Developer ID, submit to Apple for notarization and verify the result.

## Optional desktop integration

The [Windows installer](Installation.md#open-a-file-once-or-set-a-default-app) registers ten file extensions for **Open with** and **Default apps**. On macOS, the development app bundle declares its document types. The extra Explorer command and Finder service below are optional. Your default apps stay unchanged until you choose one.

- On Windows, run `./tools/windows-shell.ps1 Install -Executable ./builds/nisaba-windows-arm64-dev.exe -WhatIf` from PowerShell to preview registration. Replace the executable path with your own and omit `-WhatIf` to install. Use `Status`, `Update` or `Uninstall` with the same path. Uninstall before moving the executable. The program path cannot contain a percent sign. The [Explorer helper](https://github.com/tokyo-rights-service/nisaba/blob/main/tools/windows-shell.ps1) adds a command to open a file in nisaba and Open with entries for common text formats.
- On Apple Silicon with Python 3 and the Xcode command line tools, use `python3 tools/macos/shell.py bundle target/debug/nisaba ./nisaba.app` to make an ad hoc signed development app. In Finder, use **Open With** to open a file once. Use **Get Info → Open with → nisaba → Change All** to make nisaba the default for that type. For the separate service, run `python3 tools/macos/shell.py install /Applications/nisaba.app` with its actual path to add a command for opening files in nisaba under Finder’s Services menu. Repeat to update the service. Use `uninstall` with the same path before moving or deleting the app.

## Verify

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --features desktop -- -D warnings
cargo test --locked --all-targets --features desktop -- --include-ignored
cargo run --locked --release --example measure -- 250 index tsv
```

For the Linux GUI checks, install Xvfb, xauth, libXtst and Python 3. Build the desktop binary and run the tests from the repository root.

```sh
cargo build --locked --features desktop --bin nisaba
NISABA_TEST_CONTINUOUS=1 sh tests/xvfb.sh
```

The test starts a private X server and uses temporary documents and settings. Add `NISABA_TEST_LARGE=1000` to exercise crash recovery, resume, full byte comparison and scrolling in the large-file tests. Allow at least 2 GB of temporary disk space for that run.

Use `NISABA_TEST_OPEN_ONLY=1 sh tests/xvfb.sh` for launch and drop handling. [Windows concurrent launch checks](https://github.com/tokyo-rights-service/nisaba/blob/main/tests/windows-open.ps1) use temporary profiles. [Windows registration checks](https://github.com/tokyo-rights-service/nisaba/blob/main/tests/windows-shell.ps1) use in-memory keys. Run `sh tests/macos-shell.sh` to check the bundle and service with simulated Apple tools.

Use `NISABA_TEST_WINDOW_RECOVERY_ONLY=1 sh tests/xvfb.sh` to check repeated crashes, partial damage and manual checkpoints. Use `NISABA_TEST_PANES_ONLY=1 sh tests/xvfb.sh` to test split editing, shared undo, saving and window recovery in isolation. Set `NISABA_TEST_WINDOW_FORMATS_ONLY=1` to exercise the separate window's structured editing and splits. Add `NISABA_TEST_WINDOW_STREAM=1` for a 240 MB CSV edit during loading. The [Windows multi-window test](https://github.com/tokyo-rights-service/nisaba/blob/main/tests/windows-panes.ps1) checks both builds using a temporary session.

Run `NISABA_TEST_LANGUAGE_ONLY=1 sh tests/xvfb.sh` to test display language switching across windows.

For the two-window menu checks, run `NISABA_TEST_MENU_ONLY=1 sh tests/xvfb.sh`. Run `NISABA_TEST_DISPLAY_ONLY=1 sh tests/xvfb.sh` separately for the screen layout tests. The [Windows multi-window test](https://github.com/tokyo-rights-service/nisaba/blob/main/tests/windows-panes.ps1) accepts `-CheckDisplay` for the placement tests.

Run `NISABA_TEST_DETECT_ONLY=1 sh tests/xvfb.sh` to check CSV and TSV detection, cell editing, streaming and restoring a manual format choice.

Run `NISABA_TEST_VERTICAL_ONLY=1 sh tests/xvfb.sh` for vertical dragging, wheel input, independent panes, simultaneous scrollbars and controls in short windows. Run `NISABA_TEST_SCROLL_ONLY=1 sh tests/xvfb.sh` to check the visible thumb, dragging, track clicks, independent panes and hiding the bar after an edit.

Run `NISABA_TEST_RESIZE_ONLY=1 sh tests/xvfb.sh` to check independent pane widths, restored split ratios and editing the last column of a wide table. Run `NISABA_TEST_TAB_CLOSE_ONLY=1 sh tests/xvfb.sh` to check closing a background tab, canceling a discard and keeping unsaved notes when a window closes.

Run `NISABA_TEST_PAGING_ONLY=1 sh tests/xvfb.sh` for continuous scrolling and line jumps in large files. Add `NISABA_PAGING_ROWS=7500000` for a 240 MB sample. Run `cargo test --locked --features desktop --bin nisaba bridge:: -- --test-threads=1` to check local message authentication and validation.

Windows startup and session restoration checks use a Windows ARM64 PC with x64 emulation for the x64 build. Native x64 hardware, macOS and IME testing remain pending. [seere integration](Using-seere.md) requires a compatible viewer for two-way transfers.

## Windows desktop builds from WSL

GPUI 0.3 needs compiled D3D11 shaders. Without them a cross-compiled debug executable can run without displaying a window. The build checks for all 16 shader objects. Native Windows builds can use the Windows SDK shader compiler directly.

In WSL, use Python 3, LLVM-MinGW on PATH including the target-specific windres tools, Windows interoperability and the Rust Windows targets. Configure the corresponding Cargo linkers and C/C++ cross-compilers. The helper compiles the locked renderer’s HLSL using the Windows host’s D3DCompiler_47. Run it again after a GPUI upgrade.

```sh
sh tools/wsl-shaders.sh
export GPUI_SHADERS_DIR="$PWD/target/gpui-shaders"
export CARGO_TARGET_DIR="$PWD/target/windows"
cargo build --locked --features desktop --bin nisaba \
    --target aarch64-pc-windows-gnullvm --target x86_64-pc-windows-gnullvm
mkdir -p builds
cp target/windows/aarch64-pc-windows-gnullvm/debug/nisaba.exe builds/nisaba-windows-arm64-dev.exe
cp target/windows/x86_64-pc-windows-gnullvm/debug/nisaba.exe builds/nisaba-windows-x64-dev.exe
```

Run [the startup test](https://github.com/tokyo-rights-service/nisaba/blob/main/tests/windows-startup.ps1) in Windows PowerShell on a Windows ARM64 machine with x64 emulation. It uses isolated directories under the Windows temporary directory. It opens a synthetic folder and three text files, checks the window, closes the app, relaunches without arguments and verifies the text, CSV and TSV modes in the journal after both runs. Add `-CheckLanguages` to restart with each of the four saved display languages and check the window title and restored document modes.

## Package Windows installers

With the WSL environment above, the Rust documentation component (including COPYRIGHT-library.html) and NSIS 3 on PATH, run the [packaging script](https://github.com/tokyo-rights-service/nisaba/blob/main/packaging/windows/package.sh) from the repository root. It builds release binaries, collects license notices and writes unsigned installers with separate SHA-256 files under `builds/<version>/`.

```sh
export RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/nisaba"
bash packaging/windows/package.sh arm64
bash packaging/windows/package.sh x64
cd builds/0.1.0-preview.7
cat *.exe.sha256 > SHA256SUMS
sha256sum -c SHA256SUMS
```

Review the [artwork terms](https://github.com/tokyo-rights-service/nisaba/blob/main/ARTWORK.md) before distributing a build. The software and the brand artwork have separate terms.

To test [file registration](https://github.com/tokyo-rights-service/nisaba/blob/main/tests/windows-associations.ps1), use a fresh, disposable Windows account and 64-bit PowerShell. Run `.\tests\windows-associations.ps1 -Installer <path-to-setup.exe> -DisposableUser` from the repository root with the installer for that PC. This test runs the real installer and uninstaller and checks for conflicts, missing entries, changes to existing defaults and leftover registrations.

## Publish a release

For every release, including previews, update the [official download page](https://nisaba.rights.tokyo/) in the same release operation.

1. Prepare the version label, installer links for each CPU, release notes and SHA256SUMS in `site/index.html`, `site/en.html`, `site/zh-CN.html` and `site/ko.html`. Link directly to the new tag and its assets. Keep preview and stable downloads separate.
2. Publish the release assets on GitHub. As soon as they are available, deploy the updated site.
3. Check the live links in all four languages. Download each distinct installer from those links and verify its SHA-256 against the release checksums. If a link fails, fix the deployment or restore the previous working download links.

[Guide home](Home.md) · [Releases](https://github.com/tokyo-rights-service/nisaba/releases) · [Source](https://github.com/tokyo-rights-service/nisaba)
