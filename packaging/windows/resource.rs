use std::{env, fs, path::Path, process::Command};

pub fn embed(ico: &Path) {
    let dir = ico.parent().expect("icon output directory");
    // Keep paths to the build directory out of the resource script.
    let filename = ico.file_name().unwrap().to_str().unwrap();
    fs::write(dir.join("nisaba.rc"), format!("1 ICON \"{filename}\"\n"))
        .expect("write Windows icon resource script");

    let (tool, output, args) = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        (
            "rc.exe".to_owned(),
            "nisaba.res",
            &["/nologo", "/fo", "nisaba.res", "nisaba.rc"][..],
        )
    } else {
        // LLVM windres selects the COFF machine from the executable's target prefix.
        let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
        (
            format!("{arch}-w64-mingw32-windres"),
            "nisaba.o",
            &["-O", "coff", "nisaba.rc", "nisaba.o"][..],
        )
    };
    let status = Command::new(&tool)
        .current_dir(dir)
        .args(args)
        .status()
        .unwrap_or_else(|err| panic!("could not run {tool} to embed the Windows icon: {err}"));
    assert!(status.success(), "{tool} failed with {status}");
    println!(
        "cargo:rustc-link-arg-bin=nisaba={}",
        dir.join(output).display()
    );
}

// Use the approved application badge on the original brand sheet for both
// the executable and the installer. Source files remain unchanged.
pub fn icon(out: &Path) {
    use image::{
        ExtendedColorType,
        codecs::ico::{IcoEncoder, IcoFrame},
        imageops::{FilterType, crop_imm, resize},
    };
    let sheet = image::open("assets/nisaba.png")
        .expect("nisaba artwork")
        .into_rgba8();
    assert_eq!(
        sheet.dimensions(),
        (1254, 1254),
        "check the application badge bounds"
    );
    let mut badge = crop_imm(&sheet, 879, 664, 307, 303).to_image();
    for (x, y, pixel) in badge.enumerate_pixels_mut() {
        let dx = x.abs_diff(x.clamp(71, 235)) as f32;
        let dy = y.abs_diff(y.clamp(71, 231)) as f32;
        pixel[3] = (255. * (71. - dx.hypot(dy)).clamp(0., 1.)) as u8;
    }
    let mut frames = Vec::new();
    for side in [16, 24, 32, 48, 64, 128, 256] {
        let frame = resize(&badge, side, side, FilterType::Lanczos3);
        frames
            .push(IcoFrame::as_png(frame.as_raw(), side, side, ExtendedColorType::Rgba8).unwrap());
    }
    let ico = out.join("nisaba.ico");
    IcoEncoder::new(fs::File::create(&ico).unwrap())
        .encode_images(&frames)
        .unwrap();
    embed(&ico);
}
