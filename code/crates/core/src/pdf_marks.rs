use serde::{Deserialize, Serialize};
use std::io;

/// Fractions of the visible, rotated crop box, measured from its top-left corner.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct PagePoint {
    pub x: f64,
    pub y: f64,
}
impl PagePoint {
    pub(crate) fn validate(self) -> io::Result<()> {
        if (0.0..=1.0).contains(&self.x) && (0.0..=1.0).contains(&self.y) {
            Ok(())
        } else {
            Err(io::Error::other(crate::i18n::tr("批注位置超出页面")))
        }
    }
}
#[derive(Debug, PartialEq, Deserialize)]
pub struct PdfAnnotation {
    pub highlight: bool,
    pub contents: String,
    pub locked: bool,
}
