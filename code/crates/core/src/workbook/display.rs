//! Resolve the screen and print representation without modifying the stored value.
use super::{CellValue, Workbook, invalid};
use std::io;

#[derive(Debug)]
pub struct CellDisplay {
    pub text: String,
    pub numeric: bool,
    /// Explicit workbook colors, stored as 24-bit RGB.
    pub fill: Option<u32>,
    pub foreground: Option<u32>,
    /// If present, the grid explains the fallback and printing stops before publishing.
    pub notice: Option<String>,
}

impl Workbook {
    pub fn display_cell(&mut self, index: usize, addr: &str) -> io::Result<CellDisplay> {
        self.display_cell_checked(index, addr, &|| Ok(()))
    }

    pub(super) fn display_cell_checked(
        &mut self,
        index: usize,
        addr: &str,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<CellDisplay> {
        let addr = super::address(addr)?;
        let (value, kind) = self.cell_checked(index, &addr, check)?;
        let style = self.current.as_ref().unwrap().1.styles.at(&addr);
        let paint = self
            .cell_styles
            .as_ref()
            .as_ref()
            .ok()
            .and_then(|styles| styles.paint(style).ok())
            .unwrap_or_default();
        let fill = paint.fill;
        // The workbook's ordinary black Text 1 is the automatic screen ink.
        let foreground = if paint.automatic_ink {
            None
        } else {
            paint.font.color
        };
        let numeric_cache = kind == Some(super::FormulaType::Numeric);
        let number = |n| match self.formats.number(style, n) {
            Ok(text) => CellDisplay {
                text,
                numeric: true,
                fill,
                foreground,
                notice: None,
            },
            Err(e) => CellDisplay {
                text: n.to_string(),
                numeric: true,
                fill,
                foreground,
                notice: Some(crate::ui_format!(
                    "{e}，当前显示原值",
                    "{e}. Showing original value."
                )),
            },
        };
        let text = match value {
            CellValue::Number(v) => return Ok(number(v)),
            CellValue::Formula {
                cached: Some(raw), ..
            } if numeric_cache && !raw.starts_with('#') => {
                return Ok(number(raw.parse().map_err(invalid)?));
            }
            CellValue::Blank => String::new(),
            CellValue::Boolean(b) => if b { "TRUE" } else { "FALSE" }.into(),
            CellValue::Text(s)
            | CellValue::Date(s)
            | CellValue::Error(s)
            | CellValue::Formula {
                cached: Some(s), ..
            } => s,
            CellValue::Formula { cached: None, .. } => {
                return Ok(CellDisplay {
                    text: crate::i18n::tr("待重算").into(),
                    numeric: false,
                    fill,
                    foreground,
                    notice: Some(crate::i18n::tr("公式待重算").into()),
                });
            }
        };
        Ok(CellDisplay {
            text,
            numeric: false,
            fill,
            foreground,
            notice: None,
        })
    }
}
