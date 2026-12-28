//! Validated, ordered page ranges, using zero-based offsets at the FFI boundary.
//! Destinations on repeated pages refer to the first output occurrence.
use std::{io, ops::RangeInclusive};
#[repr(C)]
pub(crate) struct Span {
    pub start: usize,
    pub count: usize,
    pub offset: usize,
}
pub(crate) struct PagePlan {
    pub spans: Vec<Span>,
    pub count: usize,
}
impl PagePlan {
    pub fn new(ranges: &[RangeInclusive<usize>], pages: usize) -> io::Result<Self> {
        let invalid = || io::Error::other(crate::i18n::tr("无效的导出页码范围"));
        if ranges.is_empty() || ranges.len() > 128 {
            return Err(invalid());
        }
        let mut count = 0usize;
        let mut spans = Vec::with_capacity(ranges.len());
        for range in ranges {
            if range.is_empty() || *range.start() == 0 || *range.end() > pages {
                return Err(invalid());
            }
            let len = *range.end() - *range.start() + 1;
            spans.push(Span {
                start: *range.start() - 1,
                count: len,
                offset: count,
            });
            count = count.checked_add(len).ok_or_else(invalid)?;
            if ranges.len() > 1 && count > 100_000 {
                return Err(invalid());
            }
        }
        Ok(Self { spans, count })
    }
    #[cfg(any(windows, target_os = "linux", test))]
    pub fn pages(&self) -> impl Iterator<Item = usize> + '_ {
        self.spans
            .iter()
            .flat_map(|span| span.start + 1..=span.start + span.count)
    }
    #[cfg(any(windows, target_os = "linux", test))]
    pub fn destination(&self, page: usize) -> Option<usize> {
        self.spans
            .iter()
            .find(|s| page > s.start && page <= s.start + s.count)
            .map(|s| s.offset + (page - s.start))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_and_repeated_pages_map_to_first_copy() {
        let p = PagePlan::new(&[3..=3, 1..=1, 3..=4], 4).unwrap();
        assert_eq!(p.pages().collect::<Vec<_>>(), [3, 1, 3, 4]);
        assert_eq!(p.destination(3), Some(1));
        assert_eq!(p.destination(4), Some(4));
        assert_eq!(p.destination(2), None);
        assert!(PagePlan::new(&[1..=1, 1..=usize::MAX], usize::MAX).is_err());
        assert!(PagePlan::new(&[], 3).is_err());
        assert!(PagePlan::new(&vec![1..=1; 129], 3).is_err());
    }
}
