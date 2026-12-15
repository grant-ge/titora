//! Literal, paragraph-local matches measured in UTF-8 byte offsets across formatting runs.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordMatch {
    pub paragraph: usize,
    pub range: Range<usize>,
    pub editable: bool,
}

#[derive(Clone)]
pub struct WordFindIndex {
    paragraphs: Arc<[(Arc<String>, bool)]>,
    owner: Arc<()>,
    version: u64,
}

struct FoundParagraph {
    paragraph: usize,
    first: usize,
    count: usize,
}

/// The search index stores one count per matching paragraph, even for very frequent words.
pub struct WordMatches {
    index: WordFindIndex,
    rows: Vec<FoundParagraph>,
    needle: String,
    count: usize,
}

impl WordMatches {
    pub fn query(&self) -> &str {
        &self.needle
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    fn in_paragraph(&self, paragraph: usize) -> impl Iterator<Item = WordMatch> + '_ {
        let (text, editable) = &self.index.paragraphs[paragraph];
        let editable = *editable && !self.needle.contains('\u{fffc}');
        text.match_indices(&self.needle)
            .map(move |(start, found)| WordMatch {
                paragraph,
                range: start..start + found.len(),
                editable,
            })
    }
    pub fn get(&self, index: usize) -> Option<WordMatch> {
        let row = self
            .rows
            .get(self.rows.partition_point(|r| r.first + r.count <= index))?;
        self.in_paragraph(row.paragraph).nth(index - row.first)
    }
    pub fn at_or_after(&self, paragraph: usize, offset: usize) -> Option<usize> {
        let i = self.rows.partition_point(|r| r.paragraph < paragraph);
        let row = self.rows.get(i)?;
        if row.paragraph != paragraph {
            return Some(row.first);
        }
        self.in_paragraph(paragraph)
            .position(|h| h.range.start >= offset)
            .map(|n| row.first + n)
            .or_else(|| self.rows.get(i + 1).map(|next| next.first))
    }
}

impl WordFindIndex {
    pub fn comparison_text(&self, paragraph: usize) -> Option<&str> {
        self.paragraphs.get(paragraph).map(|p| p.0.as_str())
    }
    pub(crate) fn texts(&self) -> impl Iterator<Item = &str> {
        self.paragraphs.iter().map(|(text, _)| text.as_str())
    }

    pub fn matches(&self, needle: &str, cancelled: impl Fn() -> bool) -> io::Result<WordMatches> {
        let mut result = WordMatches {
            index: self.clone(),
            rows: vec![],
            needle: needle.into(),
            count: 0,
        };
        if needle.is_empty() {
            return Ok(result);
        }
        for (paragraph, (text, _)) in self.paragraphs.iter().enumerate() {
            if cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("查找已取消"),
                ));
            }
            let count = text.matches(needle).count();
            if count > 0 {
                result.rows.push(FoundParagraph {
                    paragraph,
                    first: result.count,
                    count,
                });
                result.count += count;
            }
        }
        Ok(result)
    }
}

struct EditChange {
    paragraph: usize,
    before: Option<WordEdit>,
    after: WordEdit,
}

/// One reversible document operation, including original formatting-run boundaries.
pub struct WordReplacement {
    owner: Arc<()>,
    changes: Vec<EditChange>,
    pub count: usize,
    pub skipped: usize,
}

impl WordDocument {
    pub fn find_index(&self) -> WordFindIndex {
        WordFindIndex {
            owner: self.identity.clone(),
            version: self.text_version,
            paragraphs: self
                .paragraphs
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    (
                        self.edits
                            .get(&i)
                            .map(|e| Arc::new(e.text().to_owned()))
                            .unwrap_or_else(|| p.original.clone()),
                        self.read_only.is_none() && p.editable(),
                    )
                })
                .collect(),
        }
    }

    /// Validate every range and stage all changes before touching the working document.
    pub fn replace_matches(
        &mut self,
        hits: &[WordMatch],
        needle: &str,
        replacement: &str,
    ) -> io::Result<WordReplacement> {
        let mut operation = self.begin_replacement(needle, replacement)?;
        let mut last = None;
        for group in hits.chunk_by(|a, b| a.paragraph == b.paragraph) {
            if last.is_some_and(|p| group[0].paragraph <= p) {
                return Err(invalid(crate::i18n::tr("匹配顺序无效")));
            }
            last = Some(group[0].paragraph);
            let i = group[0].paragraph;
            let text = self
                .text(i)
                .ok_or_else(|| invalid(crate::i18n::tr("段落已变化，请重新查找")))?;
            let mut end = 0;
            for hit in group {
                if hit.range.start < end || text.get(hit.range.clone()) != Some(needle) {
                    return Err(invalid(crate::i18n::tr("正文已变化，请重新查找")));
                }
                end = hit.range.end;
            }
            self.stage_replacement(
                i,
                group.iter().map(|hit| hit.range.clone()),
                needle,
                replacement,
                &mut operation,
            )?;
        }
        self.replay_replacement(&operation, true)?;
        Ok(operation)
    }

    pub fn replace_all_matches(
        &mut self,
        matches: &WordMatches,
        replacement: &str,
    ) -> io::Result<WordReplacement> {
        if !Arc::ptr_eq(&self.identity, &matches.index.owner)
            || self.text_version != matches.index.version
        {
            return Err(invalid(crate::i18n::tr("正文已变化，请重新查找")));
        }
        let mut operation = self.begin_replacement(&matches.needle, replacement)?;
        for row in &matches.rows {
            let ranges = matches.in_paragraph(row.paragraph).map(|hit| hit.range);
            self.stage_replacement(
                row.paragraph,
                ranges,
                &matches.needle,
                replacement,
                &mut operation,
            )?;
        }
        self.replay_replacement(&operation, true)?;
        Ok(operation)
    }

    fn begin_replacement(&self, needle: &str, replacement: &str) -> io::Result<WordReplacement> {
        if let Some(reason) = self.read_only {
            return Err(invalid(reason));
        }
        if needle.is_empty()
            || replacement
                .chars()
                .any(|ch| ch < ' ' || matches!(ch, '\u{fffe}' | '\u{ffff}' | '\u{fffc}'))
        {
            return Err(invalid(crate::i18n::tr("请使用单段普通文字作为替换内容")));
        }
        Ok(WordReplacement {
            owner: self.identity.clone(),
            changes: Vec::new(),
            count: 0,
            skipped: 0,
        })
    }

    fn stage_replacement(
        &self,
        i: usize,
        ranges: impl Iterator<Item = Range<usize>>,
        needle: &str,
        replacement: &str,
        operation: &mut WordReplacement,
    ) -> io::Result<()> {
        let p = &self.paragraphs[i];
        if !p.editable() || needle.contains('\u{fffc}') {
            operation.skipped += ranges.count();
            return Ok(());
        }
        if needle == replacement {
            return Ok(());
        }
        let before = self.edits.get(&i);
        let old = if let Some(edit) = before {
            values(p, edit)?.into_owned()
        } else {
            p.nodes.iter().map(|n| n.text.clone()).collect()
        };
        let (runs, count) = replace_runs(p, &old, ranges, replacement)?;
        let after = WordEdit::Runs {
            text: assemble(p, &runs),
            runs,
        };
        operation.changes.push(EditChange {
            paragraph: i,
            before: before.cloned(),
            after,
        });
        operation.count += count;
        Ok(())
    }

    pub fn replay_replacement(
        &mut self,
        operation: &WordReplacement,
        forward: bool,
    ) -> io::Result<()> {
        if !Arc::ptr_eq(&self.identity, &operation.owner) {
            return Err(invalid(crate::i18n::tr("替换记录属于其他文档")));
        }
        if let Some(reason) = self.read_only {
            return Err(invalid(reason));
        }
        for change in &operation.changes {
            let expected = if forward {
                change.before.as_ref()
            } else {
                Some(&change.after)
            };
            if self.edits.get(&change.paragraph) != expected {
                return Err(invalid(crate::i18n::tr("段落已更改，无法重放替换操作")));
            }
        }
        for change in &operation.changes {
            if let Some(edit) = if forward {
                Some(&change.after)
            } else {
                change.before.as_ref()
            } {
                self.edits.insert(change.paragraph, edit.clone());
            } else {
                self.edits.remove(&change.paragraph);
            }
        }
        if !operation.changes.is_empty() {
            self.text_version += 1;
        }
        Ok(())
    }
}

pub(super) fn assemble(p: &WordParagraph, values: &[String]) -> String {
    let mut text = String::new();
    let mut original = 0;
    for (node, value) in p.nodes.iter().zip(values) {
        text.push_str(&p.original[original..node.offset]);
        text.push_str(value);
        original = node.offset + node.text.len();
    }
    text.push_str(&p.original[original..]);
    text
}

// Copy the unaffected slices verbatim. The first matched character supplies the
// formatting for the replacement even when equal text occurs again in another run.
fn replace_runs(
    p: &WordParagraph,
    old: &[String],
    ranges: impl Iterator<Item = Range<usize>>,
    replacement: &str,
) -> io::Result<(Vec<String>, usize)> {
    let mut result = Vec::with_capacity(old.len());
    let mut source_end = 0;
    let mut offset = 0;
    let mut count = 0;
    let mut hits = ranges.peekable();
    for (node, value) in p.nodes.iter().zip(old) {
        offset += node.offset - source_end;
        let end = offset + value.len();
        let mut written = offset;
        let mut out = String::new();
        while let Some(hit) = hits.peek() {
            if hit.start >= end {
                break;
            }
            if hit.start >= offset {
                out.push_str(&value[written - offset..hit.start - offset]);
                out.push_str(replacement);
            }
            written = hit.end.min(end);
            if hit.end > end {
                break;
            }
            hits.next();
            count += 1;
        }
        out.push_str(&value[written - offset..]);
        result.push(out);
        offset = end;
        source_end = node.offset + node.text.len();
    }
    if hits.next().is_some() {
        return Err(invalid(crate::i18n::tr("匹配包含不可修改的内容")));
    }
    Ok((result, count))
}
