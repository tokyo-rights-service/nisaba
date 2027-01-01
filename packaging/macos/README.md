# Apple Silicon distribution

Run from the repository root on a Mac with Xcode command line tools, Python 3.9+
and a Rust toolchain with the aarch64-apple-darwin target and Rust documentation.
Cargo compiles the Swift AppKit application with the active Xcode toolchain. It includes document associations,
the app icon and third-party notices. The optional development Finder service
is separate.

Choose the full Developer ID Application name from
`security find-identity -v -p codesigning`. Use an existing notarytool Keychain
profile for the same team or create one with `xcrun notarytool store-credentials`.
Keep credentials in Keychain. Replace the two example values below.

```sh
export NISABA_APP_IDENTITY='Developer ID Application: Name (TEAMID)'
export NISABA_NOTARY_PROFILE='profile-name'
bash packaging/macos/package.sh --sign "$NISABA_APP_IDENTITY"
```

For a packaging-only revision of an existing release, set `export NISABA_MAC_REVISION=2` before building and use the resulting `-r2.dmg` filename below.

The first step builds and signs the app and disk image. It refuses to overwrite
an existing image or checksum. The next step submits the signed DMG to Apple.

```sh
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
file="nisaba-$version-macos-arm64.dmg"
bash packaging/macos/notarize.sh "builds/$file"
```

If the wait is interrupted, pass the printed submission UUID as a second
argument to `notarize.sh` with the same image. For a rejection, inspect
`xcrun notarytool log "$uuid" --keychain-profile "$NISABA_NOTARY_PROFILE"`.

After acceptance the script staples and validates the ticket, checks Gatekeeper
for the DMG and mounted app, then writes `builds/$file.sha256`. Verify with
`(cd builds && shasum -a 256 -c "$file.sha256")`. Test dragging nisaba to
Applications and opening it on a clean Mac before publishing both files.
Neither script publishes a release.
