//! Group repeated differences without retaining the paragraph text or deleted revisions.
use crate::WordCell;
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Location {
    Paragraph(usize),
    Cell(WordCell),
    After(usize),
    Section,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paragraph(p) => write!(f, "正文第 {p} 段"),
            Self::Cell(c) if c.column == 0 => write!(f, "表 {} 第 {} 行", c.table, c.row),
            Self::Cell(c) => write!(f, "表 {} 第 {} 行第 {} 个单元格", c.table, c.row, c.column),
            Self::After(0) => f.write_str(crate::i18n::tr("正文开头")),
            Self::After(p) => write!(f, "正文第 {p} 段之后"),
            Self::Section => f.write_str(crate::i18n::tr("文末分节设置")),
        }
    }
}

pub(super) struct Locations {
    first: Location,
    last: Location,
}
impl Locations {
    pub(super) fn record(list: &mut Vec<Self>, at: Location) {
        if let Some(range) = list.last_mut() {
            if range.last == at {
                return;
            }
            let adjacent = match (range.last, at) {
                (Location::Paragraph(a), Location::Paragraph(b)) => b == a + 1,
                (Location::Cell(a), Location::Cell(b)) => {
                    a.column > 0 && a.table == b.table && a.row == b.row && b.column == a.column + 1
                }
                _ => false,
            };
            if adjacent {
                range.last = at;
                return;
            }
        }
        list.push(Self {
            first: at,
            last: at,
        });
    }
}
impl fmt::Display for Locations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.first, self.last) {
            (Location::Paragraph(a), Location::Paragraph(b)) if a != b => {
                write!(f, "正文第 {a}–{b} 段")
            }
            (Location::Cell(a), Location::Cell(b)) if a != b => write!(
                f,
                "表 {} 第 {} 行第 {}–{} 个单元格",
                a.table, a.row, a.column, b.column
            ),
            _ => self.first.fmt(f),
        }
    }
}
