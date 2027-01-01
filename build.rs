#[cfg(feature = "desktop")]
#[path = "packaging/badge.rs"]
mod badge;
#[cfg(feature = "desktop")]
#[path = "packaging/windows/resource.rs"]
mod windows_resource;

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if !matches!(target.as_str(), "windows" | "macos")
        || env::var_os("CARGO_FEATURE_DESKTOP").is_none()
    {
        return;
    }
    println!("cargo:rerun-if-changed=packaging/badge.rs");
    println!("cargo:rerun-if-changed=assets/nisaba.png");
    if target == "macos" {
        swift_app();
        #[cfg(feature = "desktop")]
        badge::application_badge()
            .save(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("nisaba-badge.png"))
            .expect("write macOS application badge");
        return;
    }
    println!("cargo:rerun-if-changed=packaging/windows/resource.rs");
    #[cfg(feature = "desktop")]
    windows_resource::icon(&PathBuf::from(env::var_os("OUT_DIR").unwrap()));

    // gpui_renderer_d3d11 0.3 emits empty placeholders for debug cross builds.
    // Native Windows builds compile the shaders themselves with fxc.
    println!("cargo:rerun-if-env-changed=GPUI_SHADERS_DIR");
    let Some(dir) = env::var_os("GPUI_SHADERS_DIR") else {
        #[cfg(not(windows))]
        panic!(
            "Windows desktop cross builds require GPUI_SHADERS_DIR. See tools/wsl-shaders.sh and README.md."
        );
        #[cfg(windows)]
        return;
    };
    let dir = PathBuf::from(dir);
    assert!(
        dir.is_absolute(),
        "GPUI_SHADERS_DIR must be an absolute path"
    );
    for module in [
        "quad",
        "opaque_quad",
        "shadow",
        "path_tile",
        "underline",
        "monochrome_sprite",
        "subpixel_sprite",
        "polychrome_sprite",
    ] {
        for stage in ["vs", "ps"] {
            let path = dir.join(format!("{module}_{stage}.cso"));
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(
                bytes.starts_with(b"DXBC")
                    && bytes.len() >= 32
                    && bytes[24..28] == (bytes.len() as u32).to_le_bytes(),
                "Invalid D3D11 shader: {}",
                path.display()
            );
        }
    }
}

// Only desktop builds for macOS need Swift. Link the UI into the executable
// so the command-line build and the signed bundle use the same code.
fn swift_app() {
    use std::process::Command;
    let source = "src/macos";
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    println!("cargo:rerun-if-env-changed=SDKROOT");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        arch => panic!("Unsupported macOS architecture {arch}"),
    };
    let xcrun = |args: &[&str]| {
        let result = Command::new("xcrun")
            .args(args)
            .output()
            .expect("run xcrun");
        assert!(
            result.status.success(),
            "Install the Xcode command line tools"
        );
        PathBuf::from(String::from_utf8(result.stdout).unwrap().trim())
    };
    let sdk = xcrun(&["--sdk", "macosx", "--show-sdk-path"]);
    let swift = xcrun(&["--find", "swiftc"]);
    let mut sources: Vec<_> = fs::read_dir(source)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "swift"))
        .collect();
    sources.sort();
    let mut compiler = Command::new(&swift);
    if env::var("PROFILE").unwrap() == "debug" {
        compiler.args(["-D", "DEBUG", "-Onone"]);
        println!("cargo:rerun-if-changed=tests/macos-ui.swift");
        sources.push(PathBuf::from("tests/macos-ui.swift"));
    } else {
        compiler.arg("-O");
    }
    let status = compiler
        .args(["-parse-as-library", "-emit-library", "-static", "-target"])
        .arg(format!("{arch}-apple-macosx11.0"))
        .arg("-sdk")
        .arg(&sdk)
        .arg("-module-cache-path")
        .arg(out.join("swift-cache"))
        .arg("-import-objc-header")
        .arg("src/macos/Core.h")
        .args(sources)
        .arg("-o")
        .arg(out.join("libNisabaMac.a"))
        .status()
        .expect("run swiftc");
    assert!(status.success(), "Swift UI build failed");
    let runtime = swift
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/swift/macosx");
    for dir in [out, runtime, sdk.join("usr/lib/swift")] {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
    println!("cargo:rustc-link-lib=static=NisabaMac");
    println!("cargo:rustc-link-arg-bin=nisaba=-Wl,-rpath,/usr/lib/swift");
}
