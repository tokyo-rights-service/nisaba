#!/bin/sh
# Static packaging and installation tests. Even on macOS, never touch the
# user's Services directory or register a real .app with Launch Services.
set -eu
cd "$(dirname "$0")/.."
python3 -B - <<'PY'
import os
import plistlib
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, "tools/macos")
import shell


def simulate(*args):
    # The actual Apple toolchain and Finder require a Mac.
    if args[0] == "/usr/bin/xcrun" and args[1] == "clang":
        if fail_compile:
            raise OSError("simulated build failure")
        Path(args[-1]).write_bytes(b"synthetic service")
    elif args[0] == "/usr/bin/xcrun":
        assert args[1:] == ("lipo", binary, "-verify_arch", "arm64")
    else:
        assert args[0] == "/usr/bin/codesign"
        assert (args[-1] / "Contents/Info.plist").is_file()


def rejected(fn, *args):
    try:
        fn(*args)
    except (ValueError, OSError):
        return
    raise AssertionError(f"Unexpected success: {args}")


with TemporaryDirectory() as tmp:
    home = Path(tmp)
    os.environ["HOME"] = tmp
    assert Path.home() == home
    shell.run = simulate
    fail_compile = False
    binary = home / "test binary"
    binary.write_bytes(b"synthetic executable")
    app = home / "文 書 #&'%.app"
    shell.write_bundle(app, shell.app_info(), binary)
    rejected(shell.write_bundle, app, shell.app_info(), binary)
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    assert (app / "Contents/MacOS/nisaba").read_bytes() == binary.read_bytes()
    assert info["CFBundleExecutable"] == "nisaba"
    assert info["CFBundleIdentifier"] == "jp.tokyorightsservice.nisaba.dev"
    release = shell.app_info(shell.RELEASE_ID)
    assert release["CFBundleIdentifier"] == "jp.tokyorightsservice.nisaba"
    assert b"nisaba.dev" not in plistlib.dumps(release)
    assert shell.RELEASE_ID + ".jsonc" in release["CFBundleDocumentTypes"][0]["LSItemContentTypes"]
    documents = info["CFBundleDocumentTypes"]
    assert all(d["LSHandlerRank"] == "Alternate" for d in documents)
    roles = {t: d["CFBundleTypeRole"] for d in documents for t in d["LSItemContentTypes"]}
    assert roles["public.folder"] == "Viewer"
    for uti in ("public.plain-text", "public.log", "com.apple.log", "public.json",
                "public.tab-separated-values-text", "public.comma-separated-values-text"):
        assert roles[uti] == "Editor"
    imported = {}
    for item in info["UTImportedTypeDeclarations"]:
        assert "public.plain-text" in item["UTTypeConformsTo"]
        uti = item["UTTypeIdentifier"]
        assert roles[uti] == "Editor"
        for ext in item["UTTypeTagSpecification"]["public.filename-extension"]:
            imported[ext] = uti
    assert imported["md"] == imported["markdown"] == "net.daringfireball.markdown"
    for ext in ("jsonc", "jsonl", "ndjson"):
        assert imported[ext] == shell.APP_ID + "." + ext
    service = home / "Library/Services" / shell.SERVICE_NAME
    assert not service.exists()
    shell.manage_service("install", app)
    file = service / "Contents/Info.plist"
    original = file.read_bytes()
    meta = plistlib.loads(original)
    assert meta["NisabaApplicationURL"] == app.as_uri()
    spec, = meta["NSServices"]
    assert spec["NSRequiredContext"] == {"NSApplicationIdentifier": "com.apple.finder"}
    assert spec["NSSendFileTypes"] == ["public.data", "public.folder"]
    assert spec["NSPortName"] == meta["CFBundleIdentifier"]
    source = (shell.HERE / "finder.m").read_text()
    assert f'{spec["NSMessage"]}:' in source and info["CFBundleIdentifier"] in source
    assert "NSPasteboardURLReadingFileURLsOnlyKey" in source
    assert "openURLs:urls withApplicationAtURL:app" in source
    fail_compile = True
    rejected(shell.manage_service, "install", app)
    fail_compile = False
    shell.manage_service("install", app)
    rejected(shell.manage_service, "uninstall", home / "other.app")
    extra = service / "user.txt"
    extra.write_bytes(b"preserve")
    for action in ("install", "uninstall"):
        rejected(shell.manage_service, action, app)
    assert extra.read_bytes() == b"preserve" and file.read_bytes() == original
    extra.unlink()
    shell.manage_service("uninstall", app)
    shell.manage_service("uninstall", app)
    assert not service.exists() and app.is_dir()
    service.symlink_to(app, target_is_directory=True)
    for action in ("install", "uninstall"):
        rejected(shell.manage_service, action, app)
    assert service.is_symlink() and app.is_dir()
    print("macOS document roles, Finder plist, isolated install/update/remove and conflicts OK")
PY
