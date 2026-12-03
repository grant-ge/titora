//! Assign a text diff to the original formatting runs.
use similar::{DiffTag, TextDiff};

pub(crate) fn edit_runs<'a>(
    runs: impl ExactSizeIterator<Item = &'a str>,
    original: &str,
    new: &str,
) -> Vec<String> {
    let count = runs.len();
    let owners: Vec<_> = runs
        .enumerate()
        .flat_map(|(i, s)| s.chars().map(move |_| i))
        .collect();
    let chars: Vec<_> = new.chars().collect();
    let mut values = vec![String::new(); count];
    for op in TextDiff::from_chars(original, new).ops() {
        let (tag, old, updated) = op.as_tag_tuple();
        if tag == DiffTag::Equal {
            for (src, dest) in old.zip(updated) {
                values[owners[src]].push(chars[dest]);
            }
        } else if !updated.is_empty() {
            let owner = owners
                .get(old.start)
                .or(owners.last())
                .copied()
                .unwrap_or(0);
            values[owner].extend(&chars[updated]);
        }
    }
    values
}
