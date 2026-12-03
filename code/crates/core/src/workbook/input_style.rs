//! Resolve the cell format applied to a destination before interpreting typed text.
use super::{attr, formula, invalid};
use quick_xml::events::BytesStart;
use std::{collections::BTreeMap, io, ops::RangeInclusive};

pub(super) fn index(e: &BytesStart<'_>, key: &[u8]) -> io::Result<Option<usize>> {
    attr(e, key)?
        .map(|s| s.parse().map_err(invalid))
        .transpose()
}
#[derive(Default)]
pub(super) struct SheetStyles {
    cells: BTreeMap<String, usize>,
    rows: BTreeMap<usize, usize>,
    columns: Vec<(RangeInclusive<usize>, usize)>,
}
impl SheetStyles {
    pub fn cell(&mut self, e: &BytesStart<'_>, addr: &str) -> io::Result<()> {
        if let Some(s) = index(e, b"s")? {
            self.cells.insert(addr.into(), s);
        }
        Ok(())
    }
    pub fn row(&mut self, e: &BytesStart<'_>, n: usize) -> io::Result<()> {
        if super::enabled(e, b"customFormat")?
            && let Some(s) = index(e, b"s")?
        {
            self.rows.insert(n, s);
        }
        Ok(())
    }
    pub fn column(&mut self, e: &BytesStart<'_>) -> io::Result<()> {
        if let Some(s) = index(e, b"style")?
            && let (Some(min), Some(max)) = (index(e, b"min")?, index(e, b"max")?)
        {
            self.columns.push((min..=max, s));
        }
        Ok(())
    }
    pub fn explicit(&self, addr: &str) -> Option<usize> {
        self.cells.get(addr).copied()
    }
    pub fn at(&self, addr: &str) -> usize {
        self.explicit(addr)
            .unwrap_or_else(|| self.inherited_at(addr))
    }
    pub fn inherited_at(&self, addr: &str) -> usize {
        let (c, r) = formula::coordinates(addr);
        self.rows
            .get(&r)
            .or_else(|| {
                self.columns
                    .iter()
                    .rev()
                    .find(|(range, _)| range.contains(&c))
                    .map(|(_, s)| s)
            })
            .copied()
            .unwrap_or(0)
    }
}
