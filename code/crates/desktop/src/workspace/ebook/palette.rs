use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Palette {
    #[default]
    System,
    Ivory,
    Sage,
    Night,
}

impl Palette {
    fn pair(self) -> Option<(u32, u32)> {
        match self {
            Self::System => None,
            Self::Ivory => Some((0xf4eddb, 0x39332b)),
            Self::Sage => Some((0xdce8d6, 0x29392d)),
            Self::Night => Some((0x25292b, 0xdddcd5)),
        }
    }

    pub(super) fn colors(self, c: &App) -> (Hsla, Hsla) {
        self.pair().map_or(
            (c.theme().background, c.theme().foreground),
            |(paper, ink)| (rgb(paper).into(), rgb(ink).into()),
        )
    }

    pub(super) fn choices(reader: &Reader, c: &Context<Reader>) -> Div {
        let mut row = div().flex().flex_wrap().items_center().gap_1();
        for (id, palette, label) in [
            (
                "system-paper",
                Self::System,
                ui_format!("跟随系统", "System"),
            ),
            ("ivory-paper", Self::Ivory, ui_format!("暖纸", "Warm paper")),
            ("sage-paper", Self::Sage, ui_format!("豆沙绿", "Sage")),
            ("night-paper", Self::Night, ui_format!("夜读", "Night")),
        ] {
            let (paper, ink) = palette.colors(c);
            let title = if reader.record.palette == palette {
                format!("✓ {label}")
            } else {
                label
            };
            row = row.child(
                reader
                    .button(id, title, c, move |s, _, c| {
                        s.record.palette = palette;
                        s.schedule(c);
                        c.notify();
                    })
                    .bg(paper)
                    .text_color(ink),
            );
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::Palette;
    fn luminance(rgb: u32) -> f64 {
        [16, 8, 0]
            .into_iter()
            .zip([0.2126, 0.7152, 0.0722])
            .map(|(shift, weight)| {
                let value = ((rgb >> shift) & 255) as f64 / 255.;
                weight
                    * if value <= 0.04045 {
                        value / 12.92
                    } else {
                        ((value + 0.055) / 1.055).powf(2.4)
                    }
            })
            .sum()
    }

    #[test]
    fn paper_presets_meet_enhanced_text_contrast() {
        for palette in [Palette::Ivory, Palette::Sage, Palette::Night] {
            let (paper, ink) = palette.pair().unwrap();
            let (a, b) = (luminance(paper), luminance(ink));
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 7.);
        }
    }
}
