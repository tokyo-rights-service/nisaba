// Shared application icon from the approved badge on the brand sheet.
pub fn application_badge() -> image::RgbaImage {
    let sheet = image::open("assets/nisaba.png")
        .expect("nisaba artwork")
        .into_rgba8();
    assert_eq!(
        sheet.dimensions(),
        (1254, 1254),
        "check the application badge bounds"
    );
    let mut badge = image::imageops::crop_imm(&sheet, 879, 664, 307, 303).to_image();
    for (x, y, pixel) in badge.enumerate_pixels_mut() {
        let dx = x.abs_diff(x.clamp(71, 235)) as f32;
        let dy = y.abs_diff(y.clamp(71, 231)) as f32;
        pixel[3] = (255. * (71. - dx.hypot(dy)).clamp(0., 1.)) as u8;
    }
    badge
}
