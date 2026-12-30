# Desktop third-party notices

The [macOS package script](../macos/README.md) generates notices for `aarch64-apple-darwin` and includes them in the app. The pinned crate versions and upstream MIT license for Apple bindings are in [apple-bindings.txt](apple-bindings.txt).

## Windows

Run `python3 tools/notices.py aarch64-pc-windows-gnullvm --output builds/arm64/THIRD-PARTY-NOTICES.txt` from the repository root with the release toolchain. For x64 use `x86_64-pc-windows-gnullvm` and a separate output directory. The script reads the cached Cargo sources after the build and the toolchain's Rust documentation. It runs offline and requires Python 3.9 or newer. Include the resulting UTF-8 file alongside `LICENSE` and `ARTWORK.md`.

The index follows the locked normal Cargo dependency graph for the desktop feature, including proc macros. Each unique text is printed once with the names of all its sources. Rust's standard library notices cover all platforms. The toolchain and installer documents can also cover components outside the installed application.

## Supplemental crate texts

These crate archives omit their upstream license texts. Where the upstream offers a choice, the MIT text is supplied here. The revisions come from the packaged Cargo VCS information except where indicated. Files use LF line endings and omit trailing whitespace.

| Local file | Packages | Upstream source |
| --- | --- | --- |
| accesskit.txt | accesskit 0.24.1 | [MIT](https://github.com/AccessKit/accesskit/blob/a55d3e1a18bb9ef0e4bccc9083fb13c3e0ad8969/LICENSE-MIT) and [Chromium](https://github.com/AccessKit/accesskit/blob/a55d3e1a18bb9ef0e4bccc9083fb13c3e0ad8969/LICENSE.chromium), including source file attributions |
| accesskit.txt | accesskit_consumer 0.38.0, accesskit_windows 0.34.0, accesskit_macos 0.26.3 | [MIT](https://github.com/AccessKit/accesskit/blob/c88605b96d04431f9c3c792464a0f2f253480e94/LICENSE-MIT) and [Chromium](https://github.com/AccessKit/accesskit/blob/c88605b96d04431f9c3c792464a0f2f253480e94/LICENSE.chromium) |
| lyon.txt | lyon_geom 1.0.20, lyon_path 1.0.19 | [Geometry](https://github.com/nical/lyon/blob/db98d26a1a90076a7a894262dcb51117eef643c8/LICENSE-MIT) and [path](https://github.com/nical/lyon/blob/56219c95c658d4f39de7b190d98e57d5773ba241/LICENSE-MIT) |
| pathfinder.txt | pathfinder_geometry 0.5.1, pathfinder_simd 0.5.7 | [MIT](https://github.com/servo/pathfinder/blob/c1baff34ca00e0fa77d9f5ca015dbbdc0b5268c0/LICENSE-MIT) with attributions from both crates’ source headers |
| profiling.txt | profiling 1.0.18, profiling-procmacros 1.0.18 | [profiling](https://github.com/aclysma/profiling/blob/8271551172eb6fa4cba47369aedd93790c623df9/LICENSE-MIT) |
| seahash.txt | seahash 4.1.0 | [The direct follow-up commit adding the missing MIT text](https://gitlab.redox-os.org/redox-os/seahash/-/blob/3088c5c912b70b586d27bf553fbe964e025a2c89/LICENSE), with authors from Cargo.toml |
| svg_fmt.txt | svg_fmt 0.4.5 | [rust_debug](https://github.com/nical/rust_debug/blob/93f414cd572b5c2781df93dbdc068ed13443d05a/LICENSE) |
| taffy.txt | taffy 0.16.1 | [Taffy](https://github.com/DioxusLabs/taffy/blob/d0ab9cf7344d702d2d24774d31e5237bde989c14/LICENSE) |

## Runtime and installer

- [LLVM-MinGW 20261202](https://github.com/mstorsjo/llvm-mingw/releases/tag/20261202) supplies `LICENSE.TXT` (saved as `LLVM.txt`) and the two `COPYING.*.txt` documents from the target's `share/mingw32` directory. The ARM64 and x64 copies of those documents match.
- The [Ubuntu NSIS package](https://launchpad.net/ubuntu/+source/nsis/3.10-2ubuntu2) supplies `usr/share/doc/nsis/copyright` (saved as `NSIS.txt`).

When changing dependencies, check source-level and asset notices as well as the root license files. Update the pinned entries in the script and verify the runtime and installer documents against the toolchain used for distribution. Additional files can be included with repeated `--extra PATH` arguments.
