#!/usr/bin/env python3
"""Build a local development .app and optionally install its Finder service."""

import argparse
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory


HERE = Path(__file__).resolve().parent
PROJECT = HERE.parents[1]
RELEASE_ID = "jp.tokyorightsservice.nisaba"
APP_ID = RELEASE_ID + ".dev"
SERVICE_ID = APP_ID + ".finder"
SERVICE_NAME = SERVICE_ID + ".service"


def bundle_info(identifier, executable):
    # macOS bundle versions use the numeric part of the Cargo version.
    version = next(line.split('"')[1] for line in (PROJECT / "Cargo.toml").read_text().splitlines()
                   if line.startswith("version = ")).split("-")[0]
    return {
        "CFBundleIdentifier": identifier,
        "CFBundleName": executable,
        "CFBundleExecutable": executable,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "CFBundleInfoDictionaryVersion": "6.0",
    }


def app_info(identifier=APP_ID):
    info = bundle_info(identifier, "nisaba")
    info["NSHighResolutionCapable"] = True
    info["CFBundleDocumentTypes"] = [
        {
            "CFBundleTypeName": name,
            "CFBundleTypeRole": role,
            "LSHandlerRank": "Alternate",
            "LSItemContentTypes": types,
        }
        for name, role, types in [
            ("Text", "Editor", ["public.plain-text", "public.log", "com.apple.log",
                                "public.json", "public.comma-separated-values-text",
                                "public.tab-separated-values-text"]),
            ("Folder", "Viewer", ["public.folder"]),
        ]
    ]
    # Some systems have no predefined UTI for these text extensions.
    info["UTImportedTypeDeclarations"] = [
        {
            "UTTypeIdentifier": identifier,
            "UTTypeConformsTo": ["public.plain-text"],
            "UTTypeTagSpecification": {"public.filename-extension": extensions},
        }
        for identifier, extensions in [
            ("net.daringfireball.markdown", ["md", "markdown"]),
            (identifier + ".jsonc", ["jsonc"]),
            (identifier + ".jsonl", ["jsonl"]),
            (identifier + ".ndjson", ["ndjson"]),
        ]
    ]
    info["CFBundleDocumentTypes"][0]["LSItemContentTypes"].extend(
        item["UTTypeIdentifier"] for item in info["UTImportedTypeDeclarations"]
    )
    return info


def service_info(app):
    info = bundle_info(SERVICE_ID, "NisabaFinder")
    info["LSBackgroundOnly"] = True
    info["NisabaApplicationURL"] = app.as_uri()
    info["NSServices"] = [{
        "NSMenuItem": {"default": "nisaba で開く"},
        "NSMessage": "openInNisaba",
        "NSPortName": SERVICE_ID,
        "NSRequiredContext": {"NSApplicationIdentifier": "com.apple.finder"},
        "NSSendFileTypes": ["public.data", "public.folder"],
    }]
    return info


def run(*args):
    subprocess.run(args, check=True)


def verify(bundle):
    run("/usr/bin/codesign", "--verify", "--strict", bundle)


def write_bundle(target, info, binary=None):
    if os.path.lexists(target):
        raise ValueError(f"Existing destination: {target}")
    with TemporaryDirectory(dir=target.parent) as tmp:
        stage = Path(tmp) / target.name
        contents = stage / "Contents"
        executable = contents / "MacOS" / info["CFBundleExecutable"]
        executable.parent.mkdir(parents=True)
        (contents / "Info.plist").write_bytes(plistlib.dumps(info))
        if binary is not None:
            run("/usr/bin/xcrun", "lipo", binary, "-verify_arch", "arm64")
            shutil.copyfile(binary, executable)
            executable.chmod(0o755)
            resources = contents / "Resources"
            resources.mkdir()
            for name in ("LICENSE", "ARTWORK.md"):
                shutil.copyfile(PROJECT / name, resources / name)
        else:
            run("/usr/bin/xcrun", "clang", "-arch", "arm64", "-fobjc-arc", "-framework",
                "AppKit", HERE / "finder.m", "-o", executable)
        run("/usr/bin/codesign", "--force", "--sign", "-", stage)
        verify(stage)
        stage.rename(target)


def manage_service(action, app):
    services = Path.home() / "Library" / "Services"
    target = services / SERVICE_NAME
    if services.parent.is_symlink() or services.is_symlink() or target.is_symlink():
        raise ValueError("Refusing a symbolic link in the service location")
    if action == "install":
        if app.is_symlink() or not (app / "Contents/MacOS/nisaba").is_file():
            raise ValueError("Expected the installed nisaba.app bundle")
        verify(app)
        info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        if info.get("CFBundleIdentifier") != APP_ID or info.get("CFBundleExecutable") != "nisaba":
            raise ValueError("Unexpected application identity")
    current = target.stat() if target.exists() else None
    if current:
        # Only replace or remove our own intact service for this app path.
        verify(target)
        info = plistlib.loads((target / "Contents/Info.plist").read_bytes())
        if (info.get("CFBundleIdentifier") != SERVICE_ID or
                info.get("NisabaApplicationURL") != app.as_uri()):
            raise ValueError("Service belongs to another installation")
        files = {"Contents", "Contents/MacOS", "Contents/Info.plist",
                 "Contents/MacOS/NisabaFinder", "Contents/_CodeSignature",
                 "Contents/_CodeSignature/CodeResources"}
        if any(p.is_symlink() or str(p.relative_to(target)) not in files
               for p in target.rglob("*")):
            raise ValueError("Unexpected files in the existing service")
    elif action == "uninstall":
        return
    services.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=services.parent) as tmp:
        staged = Path(tmp) / SERVICE_NAME
        if action == "install":
            write_bundle(staged, service_info(app))
        previous = Path(tmp) / "previous"
        if current:
            if not os.path.samestat(current, target.lstat()):
                raise ValueError("Service changed during installation")
            target.rename(previous)
        if action == "install":
            try:
                staged.rename(target)
            except OSError:
                if previous.exists():
                    previous.rename(target)
                raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    bundle = commands.add_parser("bundle")
    bundle.add_argument("binary", type=Path)
    for cmd in (bundle, commands.add_parser("install"), commands.add_parser("uninstall")):
        cmd.add_argument("app", type=Path)
    options = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Requires macOS and the Xcode command line tools")
    app = options.app.absolute()
    if app.suffix != ".app":
        parser.error("Expected a .app path")
    if options.command == "bundle":
        write_bundle(app, app_info(), options.binary.resolve(strict=True))
    else:
        manage_service(options.command, app)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, plistlib.InvalidFileException, subprocess.CalledProcessError) as exc:
        sys.exit(f"nisaba: {exc}")
