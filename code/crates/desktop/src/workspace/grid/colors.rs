//! Keep workbook RGB colors readable against the current application theme.
use gpui::{Hsla, Rgba, rgb};

fn luminance(color: Hsla) -> f32 {
    let c = Rgba::from(color);
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

pub(super) fn contrasting(preferred: Hsla, surface: Hsla, minimum: f32) -> Hsla {
    let a = luminance(preferred);
    let b = luminance(surface);
    if (a.max(b) + 0.05) / (a.min(b) + 0.05) >= minimum {
        preferred
    } else if (b + 0.05) / 0.05 >= 1.05 / (b + 0.05) {
        rgb(0).into()
    } else {
        rgb(0xffffff).into()
    }
}

pub(super) fn cell_colors(
    fill: Option<u32>,
    ink: Option<u32>,
    paper: Hsla,
    text: Hsla,
) -> (Hsla, Hsla) {
    match (fill.map(|v| rgb(v).into()), ink.map(|v| rgb(v).into())) {
        (Some(bg), Some(fg)) => (bg, fg),
        (Some(bg), None) => (bg, contrasting(text, bg, 4.5)),
        (None, Some(fg)) => (contrasting(paper, fg, 4.5), fg),
        (None, None) => (paper, text),
    }
}
