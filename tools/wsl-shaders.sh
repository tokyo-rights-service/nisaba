#!/bin/sh
# Run from the repository root using WSL with LLVM-MinGW on PATH.
set -eu
unset C_INCLUDE_PATH CPATH LIBRARY_PATH
case "$(uname -m)" in
    aarch64) host=aarch64 ;;
    x86_64) host=x86_64 ;;
    *) echo "Unsupported WSL host architecture" >&2; exit 1 ;;
esac
out="$PWD/target/gpui-shaders"
mkdir -p "$out"
source_file=$(cargo metadata --locked --features desktop --format-version 1 \
    --filter-platform "$host-pc-windows-gnullvm" | python3 -c '
import json, sys
from pathlib import Path
pkg, = (p for p in json.load(sys.stdin)["packages"] if p["name"] == "gpui_renderer_d3d11")
print(Path(pkg["manifest_path"]).parent / "src" / "shaders.hlsl")
')
"$host-w64-mingw32-clang" -Wall -Wextra -Werror -municode tools/compile-shaders.c \
    -o target/compile-shaders.exe -ld3dcompiler_47
target/compile-shaders.exe "$(wslpath -w "$source_file")" "$(wslpath -w "$out")"
echo "Compiled Windows shaders in $out"
