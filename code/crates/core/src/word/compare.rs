//! Compare final body text using unique, ordered paragraph anchors. Indices only,
//! no duplicated paragraphs and no document-sized edit distance matrix.
use super::*;
use std::collections::HashMap;

#[derive(Debug, PartialEq, Eq)]
pub struct WordDifference {
    pub old: Range<usize>,
    pub new: Range<usize>,
    pub numeric: bool,
}

impl WordFindIndex {
    pub fn compare_body(
        &self,
        newer: &Self,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Vec<WordDifference>> {
        compare(self.texts(), newer.texts(), cancelled)
    }
}

fn compare<'a>(
    mut old: impl Iterator<Item = &'a str>,
    mut new: impl Iterator<Item = &'a str>,
    cancel: impl Fn() -> bool,
) -> io::Result<Vec<WordDifference>> {
    let check = || {
        if cancel() {
            Err(io::Error::from(io::ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    };
    let mut positions = HashMap::<&str, [Option<usize>; 2]>::new();
    let mut sides = [Vec::new(), Vec::new()];
    let mut bytes = 0usize;
    for (side, iter) in [&mut old as &mut dyn Iterator<Item = &'a str>, &mut new]
        .into_iter()
        .enumerate()
    {
        for (n, text) in iter.enumerate() {
            check()?;
            bytes = bytes.saturating_add(text.len());
            if n >= 100_000 || bytes > 32 << 20 {
                return Err(io::Error::other(crate::i18n::tr("正文过长，无法比较")));
            }
            let pos = &mut positions.entry(text).or_default()[side];
            *pos = Some(if pos.is_some() { usize::MAX } else { n });
            sides[side].push(text);
        }
    }
    let [a, b] = sides;
    let mut pairs = positions
        .into_values()
        .filter_map(|pair| match pair {
            [Some(x), Some(y)] if x != usize::MAX && y != usize::MAX => Some((x, y)),
            _ => None,
        })
        .collect::<Vec<_>>();
    pairs.sort_unstable();
    // Longest increasing subsequence of right-side positions.
    let mut tails = Vec::<usize>::new();
    let mut previous = Vec::new();
    for (i, &(_, y)) in pairs.iter().enumerate() {
        check()?;
        let k = tails.partition_point(|&j| pairs[j].1 < y);
        previous.push(k.checked_sub(1).map(|j| tails[j]));
        if k == tails.len() {
            tails.push(i)
        } else {
            tails[k] = i
        }
    }
    let mut anchors = vec![(a.len(), b.len())];
    let mut last = tails.last().copied();
    while let Some(i) = last {
        anchors.push(pairs[i]);
        last = previous[i];
    }
    let (mut x, mut y) = (0, 0);
    let mut changes = Vec::new();
    for (end_a, end_b) in anchors.into_iter().rev() {
        check()?;
        let (mut p, mut q) = (end_a, end_b);
        while x < p && y < q && a[x] == b[y] {
            x += 1;
            y += 1;
        }
        while x < p && y < q && a[p - 1] == b[q - 1] {
            p -= 1;
            q -= 1;
        }
        if x < p || y < q {
            let numeric = a[x..p]
                .iter()
                .chain(&b[y..q])
                .any(|s| s.contains(char::is_numeric));
            changes.push(WordDifference {
                old: x..p,
                new: y..q,
                numeric,
            });
        }
        (x, y) = (end_a + 1, end_b + 1);
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison_preserves_repeated_clauses_and_amounts() {
        let a = ["同意", "同意", "A", "总计 7,250.50", "B", "尾"];
        let b = ["Intro", "同意", "同意", "A", "总计 7,250.51", "B"];
        let changes = compare(a.into_iter(), b.into_iter(), || false).unwrap();
        assert_eq!(
            changes,
            vec![
                WordDifference {
                    old: 0..0,
                    new: 0..1,
                    numeric: false
                },
                WordDifference {
                    old: 3..4,
                    new: 4..5,
                    numeric: true
                },
                WordDifference {
                    old: 5..6,
                    new: 6..6,
                    numeric: false
                }
            ]
        );
        assert!(
            compare(a.into_iter(), a.into_iter(), || false)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            compare(a.into_iter(), b.into_iter(), || true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }
    #[test]
    fn repeated_paragraphs_are_bounded() {
        let a = std::iter::repeat_n("a", 80_000);
        let b = std::iter::repeat_n("b", 80_000);
        assert_eq!(compare(a, b, || false).unwrap().len(), 1);
    }
}
