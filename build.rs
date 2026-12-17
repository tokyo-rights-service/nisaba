#[cfg(feature = "desktop")]
#[path = "packaging/windows/resource.rs"]
mod windows_resource;

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var_os("CARGO_FEATURE_DESKTOP").is_none()
    {
        return;
    }
    println!("cargo:rerun-if-changed=packaging/windows/resource.rs");
    println!("cargo:rerun-if-changed=assets/nisaba.png");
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
