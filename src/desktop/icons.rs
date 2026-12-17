//! Shared chrome artwork. GPUI rasterizes the SVG masks at the window's
//! scale factor and applies the active palette at paint time.
use super::theme::rgb;
use gpui::{AnyElement, Image, ImageFormat, div, img, prelude::*, px, svg};
use std::sync::{Arc, LazyLock};

pub(crate) fn artwork() -> Arc<Image> {
    static ART: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../assets/nisaba-empty.png").to_vec(),
        ))
    });
    ART.clone()
}

pub(crate) fn badge(size: f32) -> AnyElement {
    // Reuse the empty editor artwork. The face spans the 630 px square
    // starting at x=307 on the original 1254 px transparent canvas.
    let scale = size / 630.;
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .rounded(px(size * 0.24))
        .bg(gpui::rgb(0xa4a360))
        .overflow_hidden()
        .child(
            img(artwork())
                .absolute()
                .left(px(-307. * scale))
                .size(px(1254. * scale)),
        )
        .into_any_element()
}

pub(crate) fn icon(name: &'static str, size: f32, color: u32) -> AnyElement {
    svg()
        .data(drawing(name).as_bytes())
        .flex_none()
        .size(px(size))
        .text_color(rgb(color))
        .into_any_element()
}

// Keep the markup static so repainting a large folder tree never requires
// assembling or reading SVG files. All controls use the same rounded stroke.
macro_rules! outline {
    ($($path:literal),+) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.85" stroke-linejoin="round" stroke-linecap="round"><path d=""#,
            $($path,)+
            r#""/></svg>"#
        )
    };
}

macro_rules! panel {
    ($path:literal) => {
        outline!(
            "M5 3.5H19Q22 3.5 22 6.5V17.5Q22 20.5 19 20.5H5Q2 20.5 2 17.5V6.5Q2 3.5 5 3.5Z",
            $path
        )
    };
}

fn drawing(name: &str) -> &'static str {
    match name {
        "file-plus-2" => outline!(
            "M7 2H14L20 8V19Q20 22 17 22H7Q4 22 4 19V5Q4 2 7 2ZM14 2V7Q14 8 15 8H20M12 11V18M8.5 14.5H15.5"
        ),
        "file-text" => outline!(
            "M7 2H14L20 8V19Q20 22 17 22H7Q4 22 4 19V5Q4 2 7 2ZM14 2V7Q14 8 15 8H20M8 12H16M8 16H14"
        ),
        "file-pen-line" | "pen-line" => {
            outline!("M4 16L17 3Q18 2 19 3L21 5Q22 6 21 7L8 20L3 21ZM15 5L19 9")
        }
        "folder-open" => outline!(
            "M2 17V6Q2 4 4 4H9L12 7H20Q22 7 22 9V10M2 17L5 11H22L19 19Q18.6 20 17 20H4Q2 20 2 17Z"
        ),
        "folder" => outline!("M4 4H9L12 7H20Q22 7 22 9V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4Z"),
        "folder-plus" => outline!(
            "M4 4H9L12 7H20Q22 7 22 9V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4ZM9 13H15M12 10V16"
        ),
        "folder-search" => {
            outline!("M2 19V5H9L12 8H22V12M16 15A5 5 0 1 1 6 15A5 5 0 1 1 16 15ZM15 19L19 22")
        }
        "save" | "save-all" => {
            outline!("M5 3H16L21 8V19Q21 21 19 21H5Q3 21 3 19V5Q3 3 5 3ZM8 3V9H15V3M7 21V14H17V21")
        }
        "undo-2" => outline!("M9 4L3 10L9 16M4 10H14Q21 10 21 16Q21 20 15 20"),
        "redo-2" => outline!("M15 4L21 10L15 16M20 10H10Q3 10 3 16Q3 20 9 20"),
        "search" => outline!("M17 10A7 7 0 1 1 3 10A7 7 0 1 1 17 10ZM15 15L21 21"),
        "replace" => outline!(
            "M3 10L6 3L9 10M4.5 7H7.5M15 13H18Q21 13 21 15Q21 17 18 17H15M18 17Q22 17 22 19Q22 21 18 21H15V13M13 5H19V9M11 19H5V15"
        ),
        "circle-dot" => {
            outline!("M21 12A9 9 0 1 1 3 12A9 9 0 1 1 21 12ZM15 12A3 3 0 1 1 9 12A3 3 0 1 1 15 12Z")
        }
        "play" => outline!("M6 4Q6 2 8 3L20 11Q21.5 12 20 13L8 21Q6 22 6 20Z"),
        "square" => outline!("M7 4H17Q20 4 20 7V17Q20 20 17 20H7Q4 20 4 17V7Q4 4 7 4Z"),
        "external-link" => {
            outline!("M10 5H5Q3 5 3 7V19Q3 21 5 21H17Q19 21 19 19V14M14 3H21V10M21 3L10 14")
        }
        "ellipsis" => outline!(
            "M5 11.4A.6 .6 0 1 1 5 12.6A.6 .6 0 1 1 5 11.4ZM12 11.4A.6 .6 0 1 1 12 12.6A.6 .6 0 1 1 12 11.4ZM19 11.4A.6 .6 0 1 1 19 12.6A.6 .6 0 1 1 19 11.4Z"
        ),
        "settings" => outline!(
            "M10 2H14L15 5L17 6L20 5L22 9L20 11V13L22 15L20 19L17 18L15 19L14 22H10L9 19L7 18L4 19L2 15L4 13V11L2 9L4 5L7 6L9 5ZM15.5 12A3.5 3.5 0 1 1 8.5 12A3.5 3.5 0 1 1 15.5 12Z"
        ),
        "square-terminal" => panel!("M6 9L9 12L6 15M12 15H17"),
        "table-2" => panel!("M2 9H22M2 15H22M9 9V20M15 9V20"),
        "columns-2" => panel!("M12 4V20"),
        "rows-2" => panel!("M2 12H22"),
        "panel-left" => panel!("M9 4V20M5 8H6M5 11H6"),
        "panel-top" => panel!("M2 9H22"),
        "app-window" => panel!("M2 9H22M6 6.5H7"),
        "braces" => outline!(
            "M9 3H7Q5 3 5 6V9Q5 12 2 12Q5 12 5 15V18Q5 21 7 21H9M15 3H17Q19 3 19 6V9Q19 12 22 12Q19 12 19 15V18Q19 21 17 21H15"
        ),
        "heading" => outline!("M3 4V20M14 4V20M3 12H14M17 12L20 10V20M18 20H22"),
        "task" => panel!("M6 12L10 16L18 8"),
        "bold" => outline!("M6 4H13A4 4 0 0 1 13 12H6ZM6 12H15A4 4 0 0 1 15 20H6ZM7 5V19"),
        "italic" => outline!("M10 4H20M4 20H14M15 4L9 20"),
        "strike" => outline!("M18 6Q16 3 11 4Q5 5 7 10M3 12H21M16 14Q20 18 14 20Q8 21 6 18"),
        "code" => outline!("M7 6L2 12L7 18M17 6L22 12L17 18M14 3L10 21"),
        "link" => {
            outline!("M10 8L14 4A4 4 0 0 1 20 10L16 14M8 10L4 14A4 4 0 0 0 10 20L14 16M8 16L16 8")
        }
        "image" => {
            panel!("M3 18L9 12L13 16L16 13L21 18M17 8A1.5 1.5 0 1 1 14 8A1.5 1.5 0 1 1 17 8")
        }
        "indent" => outline!("M3 4H21M3 20H21M12 9H21M12 15H21M4 9L7 12L4 15"),
        "outdent" => outline!("M3 4H21M3 20H21M12 9H21M12 15H21M7 9L4 12L7 15"),
        "check" => outline!("M4 12L9 17L20 6"),
        "plus" => outline!("M5 12H19M12 5V19"),
        "minus" => outline!("M5 12H19"),
        "x" => outline!("M6 6L18 18M6 18L18 6"),
        "menu" => outline!("M3 6H21M3 12H21M3 18H21"),
        "chevron-right" => outline!("M9 6L15 12L9 18"),
        "chevron-down" => outline!("M6 9L12 15L18 9"),
        "arrow-up" => outline!("M5 11L12 4L19 11M12 4V20"),
        "arrow-down" => outline!("M5 13L12 20L19 13M12 4V20"),
        "arrow-left" => outline!("M11 5L4 12L11 19M4 12H20"),
        "arrow-right" => outline!("M13 5L20 12L13 19M20 12H4"),
        "eye" => outline!("M2 12Q12 -3 22 12Q12 27 2 12ZM15 12A3 3 0 1 1 9 12A3 3 0 1 1 15 12Z"),
        "list-tree" => outline!("M4 3V19H11M4 7H11M14 4H21V10H14ZM14 16H21V22H14Z"),
        "copy" => outline!("M8 8H21V21H8ZM4 16H3V3H16V4"),
        "clipboard" => outline!("M7 5H4V21H20V5H17M8 3H16V7H8Z"),
        "scissors" => outline!(
            "M8 9L20 20M8 15L20 4M9 7A3 3 0 1 1 3 7A3 3 0 1 1 9 7ZM9 17A3 3 0 1 1 3 17A3 3 0 1 1 9 17Z"
        ),
        "history" => outline!("M3 5V11H9M4 10A9 9 0 1 1 5 17M12 8V13L16 15"),
        "pin" => outline!("M7 3H17L16 11L20 15H4L8 11ZM12 15V22"),
        "keyboard" => panel!("M6 9H7M11 9H12M16 9H17M7 15H17"),
        "refresh-cw" => outline!("M21 4V10H15M3 20V14H9M4 8Q11 -3 21 10M3 14Q13 27 20 16"),
        "locate" => outline!(
            "M19 12A7 7 0 1 1 5 12A7 7 0 1 1 19 12ZM12 2V5M12 19V22M2 12H5M19 12H22M11 12H13"
        ),
        "star" => outline!("M12 2L15 9L22 9L16.5 14L18 21L12 17L6 21L7.5 14L2 9L9 9Z"),
        "star-filled" => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="black" stroke="black" stroke-width="1.85" stroke-linejoin="round">
            <path d="M12 2L15 9L22 9L16.5 14L18 21L12 17L6 21L7.5 14L2 9L9 9Z"/></svg>"#
        }
        "wheat" => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -10 74 74" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M28 47Q41 27 54 14M34 39Q30 33 33 26Q39 32 34 39M40 30Q36 24 40 18Q46 24 40 30M47 22Q44 16 48 11Q52 17 47 22M53 16Q51 8 61 5Q61 13 53 16M51 20Q59 14 65 18Q60 24 51 20M45 28Q50 22 59 26Q52 32 45 28M38 37Q45 31 52 35Q46 41 38 37M22 14Q22 21 28 21Q22 21 22 28Q22 21 16 21Q22 21 22 14ZM13 33v5m-2.5-2.5h5"/></svg>"#
        }
        _ => panel!(""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_masks_render_visible_strokes() {
        let renderer = gpui::SvgRenderer::new(Arc::new(()));
        for name in [
            "file-plus-2",
            "folder-open",
            "save",
            "undo-2",
            "redo-2",
            "search",
            "replace",
            "circle-dot",
            "play",
            "square",
            "ellipsis",
            "settings",
            "square-terminal",
            "star-filled",
            "wheat",
            "table-2",
        ] {
            let mask = renderer
                .render_single_frame(drawing(name).as_bytes(), 1.)
                .unwrap();
            assert!(
                mask.as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 100),
                "{name} did not render"
            );
        }
    }
}
