"""Generate desktop notices from the locked, cached Cargo graph."""
import argparse
import html
import os
from pathlib import Path
import re
import subprocess

LICENSES = Path(__file__).resolve().parents[1] / "packaging/licenses"
MAC = "aarch64-apple-darwin"
TARGETS = (MAC, "aarch64-pc-windows-gnullvm", "x86_64-pc-windows-gnullvm")
# These crates do not ship their upstream license texts in the archive.
SUPPLEMENTS = {
    "accesskit-0.24.1": "accesskit.txt",
    "accesskit_consumer-0.38.0": "accesskit.txt",
    "accesskit_windows-0.34.0": "accesskit.txt",
    "lyon_geom-1.0.20": "lyon.txt",
    "lyon_path-1.0.19": "lyon.txt",
    "profiling-1.0.18": "profiling.txt",
    "profiling-procmacros-1.0.18": "profiling.txt",
    "seahash-4.1.0": "seahash.txt",
    "svg_fmt-0.4.5": "svg_fmt.txt",
    "taffy-0.16.1": "taffy.txt",
}
MAC_SUPPLEMENTS = {
    "accesskit_macos-0.26.3": "accesskit.txt",
    "pathfinder_geometry-0.5.1": "pathfinder.txt",
    "pathfinder_simd-0.5.7": "pathfinder.txt",
}
for line in (LICENSES / "apple-bindings.txt").read_text().splitlines():
    match = re.match(r"^(\S+) v([0-9.]+)  .*\bMIT\b", line)
    if match:
        MAC_SUPPLEMENTS[f"{match[1]}-{match[2]}"] = "apple-bindings.txt"

# Additional notices inside source files. Line numbers are inclusive.
SOURCE_NOTICES = {
    "color_quant-1.1.0": [("src/lib.rs", 1, 51)],
    "futures-channel-0.3.34": [("src/mpsc/queue.rs", 1, 26)],
    "image-0.25.10": [("src/codecs/jpeg/transform.rs", 1, 52)],
    "libm-0.2.16": [
        ("src/math/acos.rs", 2, 11),
        ("src/math/exp.rs", 2, 10),
        ("src/math/exp2.rs", 3, 25),
        ("src/math/cbrt.rs", 1, 5),
        ("src/math/k_tanf.rs", 2, 10),
    ],
    "schemars-1.2.3": [("src/_private/regex_syntax.rs", 3, 30)],
    "sha1_smol-1.0.1": [("src/simd.rs", 1, 26)],
}
DOCUMENT = re.compile(r"^(licen[sc]e|copying|notice|copyright|unlicense)", re.I)


def read(path):
    return path.read_text(encoding="utf-8")


def rust_notices():
    docs = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    docs /= "share/doc/rust"
    # The Rust distribution includes notices across targets, not just Windows.
    copyright_html = read(docs / "COPYRIGHT-library.html")
    body = copyright_html.split("<body>", 1)[-1]
    plain = html.unescape(re.sub(r"<[^>]+>", "", body))
    yield "Rust standard library (all targets)", re.sub(r"\n(?:[ \t]*\n)+", "\n\n", plain)
    for license_id in ("Apache-2.0", "LLVM-exception", "Unicode-3.0", "BSD-2-Clause", "MIT"):
        yield f"Rust / {license_id}", read(docs / "licenses" / f"{license_id}.txt")


def crate_notices(root):
    for path in sorted(root.iterdir()):
        if path.is_file() and DOCUMENT.match(path.name):
            yield path.name, read(path)
    if root.name in MAC_SUPPLEMENTS:
        path = LICENSES / MAC_SUPPLEMENTS[root.name]
        yield path.name, read(path)
    if root.name in SUPPLEMENTS:
        path = LICENSES / SUPPLEMENTS[root.name]
        yield path.name, read(path)
    if root.name == "regex-syntax-0.8.12":
        path = "src/unicode_tables/LICENSE-UNICODE"
        yield path, read(root / path)
    for path, start, end in SOURCE_NOTICES.get(root.name, []):
        lines = read(root / path).splitlines()
        yield path, "\n".join(lines[start - 1:end])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--extra", type=Path, action="append", default=[])
    args = parser.parse_args()
    registry = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/src"
    tree = subprocess.check_output([
        "cargo", "tree", "--locked", "--offline", "--target", args.target, "--features",
        "desktop,gpui_platform/runtime_shaders" if args.target == MAC else "desktop",
        "--edges", "normal", "--prefix", "none", "--format", "{p}|{l}",
    ], text=True)
    sections = {}
    index = []

    def add(source, text):
        if not text.strip():
            raise SystemExit(f"Empty notice for {source}")
        sections.setdefault(text.strip(), []).append(source)

    packages = {line.removesuffix(" (*)") for line in tree.splitlines()}
    reviewed = set(SUPPLEMENTS) | set(SOURCE_NOTICES) | {"regex-syntax-0.8.12"}
    if args.target == MAC:
        reviewed -= {"accesskit_windows-0.34.0", "sha1_smol-1.0.1"}
        reviewed.update(MAC_SUPPLEMENTS)
    for line in sorted(packages):
        package, license_id = line.split("|", 1)
        name, version = package.split()[:2]
        if name == "nisaba":
            continue
        key = f"{name}-{version[1:]}"
        roots = list(registry.glob(f"*/{key}"))
        if len(roots) != 1:
            raise SystemExit(f"Expected one Cargo source for {key}")
        reviewed.discard(key)
        notices = list(crate_notices(roots[0]))
        if not notices:
            raise SystemExit(f"Missing license for {key}. Review the upstream license before release.")
        index.append(f"{name} {version}  {license_id}  https://crates.io/crates/{name}/{version[1:]}")
        for path, text in notices:
            add(f"{name} {version} / {path}", text)
    if reviewed:
        raise SystemExit(f"Review outdated notices for: {', '.join(sorted(reviewed))}")
    for name, text in rust_notices():
        add(name, text)
    if args.target != MAC:
        for filename in ("LLVM.txt", "COPYING.MinGW-w64-runtime.txt", "COPYING.winpthreads.txt", "NSIS.txt"):
            add(filename, read(LICENSES / filename))
    for path in args.extra:
        add(path.name, read(path))

    compiler = subprocess.check_output(["rustc", "--version"], text=True).strip()
    header = (
        f"nisaba — third-party notices\n{args.target} / {compiler}\n\n"
        "This software is based in part on the work of the Independent JPEG Group.\n"
        "The nisaba artwork is excluded from the source code license. See ARTWORK.md."
    )
    output = [header, "\n".join(index)]
    for text, sources in sections.items():
        output.append("\n".join(sources) + "\n\n" + text)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n\n".join(output) + "\n", encoding="utf-8")
    print(f"{args.target}: {len(index)} packages, {len(sections)} distinct notices")


if __name__ == "__main__":
    main()
