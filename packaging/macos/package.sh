#!/bin/bash
# Run from the repository root. Keep submission to Apple a separate step.
set -euo pipefail
if [[ $# != 2 || $1 != --sign || $2 != "Developer ID Application: "?* ]]; then
    echo "usage: bash packaging/macos/package.sh --sign 'Developer ID Application: Name (TEAMID)'" >&2
    exit 1
fi
identity=$2
target=aarch64-apple-darwin
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-preview\.[0-9]+)?$ ]]
revision=${NISABA_MAC_REVISION:-1}
[[ $revision =~ ^[1-9][0-9]*$ ]]
suffix=
if [[ $revision != 1 ]]; then suffix=-r$revision; fi
output=builds/nisaba-$version-macos-arm64$suffix.dmg
if [[ -e $output || -e $output.sha256 ]]; then
    echo "Move the existing $output and its checksum before rebuilding." >&2
    exit 1
fi

# GPUI compiles the embedded shaders at runtime with the system Metal framework.
features=desktop,gpui_platform/runtime_shaders
package=$(cargo pkgid --locked -p nisaba)
badge=$(cargo build --locked --release --target "$target" --features "$features" --bin nisaba \
    --message-format=json-render-diagnostics | python3 -c '
import json, sys
for item in map(json.loads, sys.stdin):
    if item["reason"] == "build-script-executed" and item["package_id"] == sys.argv[1]:
        print(item["out_dir"] + "/nisaba-badge.png")
' "$package")
[[ -s $badge ]] || { echo "Missing application badge" >&2; exit 1; }
# Without font-kit GPUI silently uses NoopTextSystem, even in a GUI build.
apple_features=$(cargo tree --locked --offline --target "$target" --features "$features" \
    --edges normal --invert gpui_platform_apple --depth 0 --format '{f}')
if [[ ,$apple_features, != *,font-kit,* ]]; then
    echo "Missing GPUI font-kit support. macOS would display no text." >&2
    exit 1
fi
binary=target/$target/release/nisaba
[[ $(lipo -archs "$binary") == arm64 ]]
mkdir -p builds
temp=$(mktemp -d builds/.macos.XXXXXXXX)
trap 'rm -rf "$temp"' EXIT
volume=$temp/volume
app=$volume/nisaba.app
resources=$app/Contents/Resources
iconset=$temp/nisaba.iconset
mkdir -p "$resources" "$app/Contents/MacOS" "$iconset"
install -m 755 "$binary" "$app/Contents/MacOS/nisaba"
cp LICENSE ARTWORK.md "$resources/"
python3 tools/notices.py "$target" --output "$resources/THIRD-PARTY-NOTICES.txt"
ln -s /Applications "$volume/Applications"

for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$badge" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$badge" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$resources/nisaba-badge.icns"
python3 -B - > "$app/Contents/Info.plist" <<'PY'
import plistlib
import sys
sys.path.insert(0, "tools/macos")
import shell

info = shell.app_info(shell.RELEASE_ID)
info["CFBundleIconFile"] = "nisaba-badge.icns"
plistlib.dump(info, sys.stdout.buffer)
PY
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign "$identity" --options runtime --timestamp "$app"
codesign --verify --strict --verbose=2 "$app"
image=$temp/nisaba.dmg
hdiutil create -volname nisaba -srcfolder "$volume" -fs HFS+ -format UDZO "$image"
codesign --sign "$identity" --timestamp "$image"
codesign --verify --strict --verbose=2 "$image"
hdiutil verify "$image"
mv "$image" "$output"
echo "Signed $output. Run packaging/macos/notarize.sh before distribution."
