//! One active palette on the window's UI thread. The original colors also
//! identify roles shared by the chrome, editor and supplementary panes.
use gpui::Rgba;
use std::cell::Cell;

thread_local! {
    static PALETTE: Cell<(bool, bool)> = const { Cell::new((false, false)) };
}

pub fn activate(neutral: bool, dark: bool) {
    PALETTE.set((neutral, dark));
}

pub fn rgb(color: u32) -> Rgba {
    let palette = PALETTE.get();
    if palette == (false, false) {
        return gpui::rgb(color);
    }
    let (warm_dark, neutral_light, neutral_dark) = match color {
        // Window, document, controls and separators.
        0xfffefa => (0x202620, 0xfafafa, 0x202124),
        0xffffff => (0x252c25, 0xffffff, 0x25262a),
        0xf7f5ee | 0xf7f6ef => (0x2a312a, 0xf2f2f2, 0x2b2c30),
        0xf0ede4 => (0x333a32, 0xe9e9e9, 0x33353a),
        0xe1ded2 => (0x495346, 0xd8d8d8, 0x494c52),
        0xc4bfad => (0x63705d, 0xb9b9b9, 0x686c73),
        0x98784e => (0xd3c8ad, 0x777777, 0xcccccc),
        // Text, subdued labels and whitespace guides.
        0x352f27 | 0x422d22 => (0xf5f2e8, 0x242424, 0xf1f1f1),
        0x736e60 | 0x756e5f => (0xc7c9bb, 0x626262, 0xbec1c7),
        0x929b76 => (0x9ea988, 0x848484, 0x999da6),
        // Focus, cursor, accent text, secondary cursor and IME.
        0x586531 | 0x59672d | 0x67752e => (0xcada91, 0x255590, 0xa9ceff),
        0x803f21 | 0x9b4b22 => (0xffc694, 0x794129, 0xffc1aa),
        0xe3e9d2 | 0xe4ebd2 | 0xe6ebd6 | 0xe9ecd9 => (0x3a462e, 0xe4edf9, 0x303f57),
        0xdce6bc => (0x4a5c34, 0xc6defa, 0x30547f),
        // Search, zero-width match and highlighted backgrounds.
        0xffe6a3 => (0x795823, 0xffe4a9, 0x72511f),
        0xba7310 => (0xffd16e, 0x9a5c09, 0xffd38b),
        0xffefcb => (0x503e24, 0xffefd1, 0x4f3e29),
        _ => return gpui::rgb(color),
    };
    gpui::rgb(match palette {
        (false, false) => color,
        (false, true) => warm_dark,
        (true, false) => neutral_light,
        (true, true) => neutral_dark,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Rgba) -> f32 {
        let channel = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
    }

    #[test]
    fn palettes_keep_source_text_legible_over_selection_and_matches() {
        for neutral in [false, true] {
            for dark in [false, true] {
                activate(neutral, dark);
                assert_ne!(rgb(0xdce6bc), rgb(0xffe6a3));
                let text = luminance(rgb(0x422d22));
                for background in [0xfffefa, 0xffffff, 0xdce6bc, 0xffe6a3] {
                    let bg = luminance(rgb(background));
                    assert_eq!(text > bg, dark);
                    assert!((text.max(bg) + 0.05) / (text.min(bg) + 0.05) >= 4.5);
                }
            }
        }
        activate(false, false);
        assert_eq!(rgb(0x422d22), gpui::rgb(0x422d22));
        assert_eq!(rgb(0xfffefa), gpui::rgb(0xfffefa));
    }
}
