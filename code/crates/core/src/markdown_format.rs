//! Toggle inline styles in source coordinates without rewriting unrelated Markdown.
use markdown::{ParseOptions, mdast::Node, to_mdast};
use std::{io, ops::Range};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InlineFormat {
    Bold,
    Italic,
}

pub struct FormatEdit {
    pub range: Range<usize>,
    pub text: String,
    /// Byte range within the replacement to select after applying it.
    pub selection: Range<usize>,
}

struct Block {
    range: Range<usize>,
    semantic: Node,
    marks: Vec<Range<usize>>,
}

fn span(node: &Node) -> Range<usize> {
    let pos = node.position().expect("parsed Markdown source position");
    pos.start.offset..pos.end.offset
}

fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn trim(source: &str, range: Range<usize>) -> Option<Range<usize>> {
    let text = source.get(range.clone())?;
    let start = range.start + text.len() - text.trim_start().len();
    let end = range.start + text.trim_end().len();
    (start < end).then_some(start..end)
}

impl InlineFormat {
    fn width(self) -> usize {
        if self == Self::Bold { 2 } else { 1 }
    }

    fn matches(self, node: &Node) -> bool {
        matches!(
            (self, node),
            (Self::Bold, Node::Strong(_)) | (Self::Italic, Node::Emphasis(_))
        )
    }

    fn blocks(self, source: &str, selection: &Range<usize>) -> io::Result<Vec<Block>> {
        let root =
            to_mdast(source, &ParseOptions::gfm()).map_err(|e| io::Error::other(e.to_string()))?;
        let mut pending = vec![&root];
        let mut blocks = Vec::new();
        while let Some(node) = pending.pop() {
            let range = span(node);
            if range.end <= selection.start || selection.end <= range.start {
                continue;
            }
            let Some(children) = node.children() else {
                continue;
            };
            if !matches!(
                node,
                Node::Heading(_) | Node::Paragraph(_) | Node::TableCell(_)
            ) {
                pending.extend(children.iter().rev());
                continue;
            }
            let (Some(first), Some(last)) = (children.first(), children.last()) else {
                continue;
            };
            let mut inline: Vec<_> = children.iter().collect();
            let mut marks = Vec::new();
            while let Some(child) = inline.pop() {
                if self.matches(child) {
                    marks.push(span(child));
                }
                if let Some(children) = child.children() {
                    inline.extend(children);
                }
            }
            let mut semantic = node.clone();
            normalize(&mut semantic, &|child| self.matches(child));
            blocks.push(Block {
                range: span(first).start..span(last).end,
                semantic,
                marks,
            });
        }
        Ok(blocks)
    }

    pub fn toggle(self, source: &str, selected: Range<usize>) -> io::Result<FormatEdit> {
        let invalid = || io::Error::other(crate::i18n::tr("请选择可设置格式的 Markdown 正文"));
        if source.get(selected.clone()).is_none_or(str::is_empty) {
            return Err(invalid());
        }
        let blocks = self.blocks(source, &selected)?;
        let mut targets = Vec::new();
        let width = self.width();
        for block in &blocks {
            let Some(range) = trim(
                source,
                block.range.start.max(selected.start)..block.range.end.min(selected.end),
            ) else {
                continue;
            };
            let marked = block
                .marks
                .iter()
                .filter(|m| **m == range || contains(&(m.start + width..m.end - width), &range))
                .min_by_key(|m| m.len());
            targets.push((block, range, marked));
        }
        if targets.is_empty() {
            return Err(invalid());
        }
        let remove = targets.iter().all(|(_, _, m)| m.is_some());
        for symbol in ["*", "_"] {
            let delimiter = symbol.repeat(width);
            let mut output = String::new();
            let mut offset = 0;
            let mut expected = Vec::new();
            let mut changed = None;
            for (block, range_original, marked) in &targets {
                let mut range = range_original.clone();
                let replacement = if remove {
                    let mark = marked.unwrap();
                    let inner = mark.start + width..mark.end - width;
                    if range == *mark {
                        range = inner.clone();
                    }
                    let marker = &source[mark.start..inner.start];
                    let left = &source[inner.start..range.start];
                    let right = &source[range.end..inner.end];
                    let (before, after) =
                        if left == right && matches!(left, "*" | "**" | "_" | "__" | "~~") {
                            (left.into(), right.into())
                        } else {
                            (keep_mark(left, marker), keep_mark(right, marker))
                        };
                    (mark.clone(), before, after)
                } else if marked.is_none() {
                    (range.clone(), delimiter.clone(), delimiter.clone())
                } else {
                    (range.clone(), String::new(), String::new())
                };
                let (replace, before, after) = replacement;
                changed.get_or_insert(replace.start);
                output.push_str(&source[offset..replace.start]);
                output.push_str(&before);
                let start = output.len();
                if remove || marked.is_none() {
                    // A mixed selection can already contain spans with this style.
                    // Drop their redundant delimiters before applying the new outer style.
                    let mut delimiters = Vec::new();
                    for mark in block.marks.iter().filter(|m| contains(&range, m)) {
                        delimiters.extend([mark.start, mark.end - width]);
                    }
                    delimiters.sort_unstable();
                    let mut cursor = range.start;
                    for at in delimiters {
                        output.push_str(&source[cursor..at]);
                        cursor = at + width;
                    }
                    output.push_str(&source[cursor..range.end]);
                } else {
                    output.push_str(&source[range]);
                }
                let coverage = if !remove && marked.is_some_and(|m| *m == *range_original) {
                    start + width..output.len() - width
                } else {
                    start..output.len()
                };
                expected.push((block, coverage));
                output.push_str(&after);
                offset = replace.end;
            }
            let start = changed.unwrap();
            let end = output.len();
            output.push_str(&source[offset..]);
            let selection = expected.first().unwrap().1.start..expected.last().unwrap().1.end;
            let updated = self.blocks(&output, &selection)?;
            if updated.len() != expected.len()
                || !updated.iter().zip(&expected).all(|(new, (old, r))| {
                    new.semantic == old.semantic
                        && if remove {
                            new.marks
                                .iter()
                                .all(|m| m.end - width <= r.start || r.end <= m.start + width)
                        } else {
                            new.marks
                                .iter()
                                .any(|m| contains(&(m.start + width..m.end - width), r))
                        }
                })
            {
                continue;
            }
            return Ok(FormatEdit {
                range: start..offset,
                text: output[start..end].to_owned(),
                selection: selection.start - start..selection.end - start,
            });
        }
        Err(io::Error::other(crate::i18n::tr(
            "此选区跨越 Markdown 语法边界，请选择正文文字",
        )))
    }
}

/// Strip source offsets and unwrap only the inline nodes chosen by an edit.
pub(crate) fn normalize(node: &mut Node, unwrap: &impl Fn(&Node) -> bool) {
    node.position_set(None);
    let Some(children) = node.children_mut() else {
        return;
    };
    for mut child in std::mem::take(children) {
        let flatten = unwrap(&child);
        normalize(&mut child, unwrap);
        if flatten {
            for inline in std::mem::take(child.children_mut().unwrap()) {
                append_inline(children, inline);
            }
        } else {
            append_inline(children, child);
        }
    }
}

fn append_inline(children: &mut Vec<Node>, child: Node) {
    if let (Some(Node::Text(previous)), Node::Text(next)) = (children.last_mut(), &child) {
        previous.value.push_str(&next.value);
    } else {
        children.push(child);
    }
}

// CommonMark delimiters cannot open or close next to whitespace.
fn keep_mark(text: &str, marker: &str) -> String {
    let Some(range) = trim(text, 0..text.len()) else {
        return text.into();
    };
    format!(
        "{}{marker}{}{marker}{}",
        &text[..range.start],
        &text[range.clone()],
        &text[range.end..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn apply(text: &str, selected: &str, format: InlineFormat) -> String {
        let start = text.find(selected).unwrap();
        let edit = format.toggle(text, start..start + selected.len()).unwrap();
        let mut output = text.to_owned();
        output.replace_range(edit.range, &edit.text);
        output
    }

    #[test]
    fn unicode_styling_leaves_surrounding_source_intact() {
        use InlineFormat::*;
        let source = "x前📄报价｜尾";
        assert!(
            Bold.toggle(
                source,
                source.find('📄').unwrap()..source.find('｜').unwrap()
            )
            .is_err()
        );
        assert_eq!(apply(source, "前📄报价", Bold), "x**前📄报价**｜尾");
        assert_eq!(apply("前📄报价单", "报价", Bold), "前📄**报价**单");
        assert_eq!(apply("前📄**报价**单", "报价", Bold), "前📄报价单");
        assert_eq!(
            apply("**one two three**", "two", Bold),
            "**one** two **three**"
        );
        assert_eq!(apply("_first_", "_first_", Italic), "first");
        assert_eq!(apply("***报价***", "报价", Italic), "**报价**");
        assert_eq!(apply("***报价***", "报价", Bold), "*报价*");
    }

    #[test]
    fn mixed_selection_becomes_one_style_and_toggles_off_completely() {
        use InlineFormat::Bold;
        let whole = "**one** and **three**";
        let styled = apply(whole, whole, Bold);
        assert_eq!(styled, "**one and three**");
        assert_eq!(apply(&styled, "one and three", Bold), "one and three");
        assert_eq!(
            apply("**one**\n\ntwo", "**one**\n\ntwo", Bold),
            "**one**\n\n**two**"
        );
    }

    #[test]
    fn heading_list_link_and_literal_boundaries() {
        use InlineFormat::*;
        let text = "# 合同\n\n- 报价\n- 数量";
        assert_eq!(
            apply(text, text, Bold),
            "# **合同**\n\n- **报价**\n- **数量**"
        );
        assert_eq!(apply("[订单](a.pdf)", "订单", Italic), "[*订单*](a.pdf)");
        for (source, term) in [
            ("`literal`", "literal"),
            ("```\nfn main()\n```", "main"),
            ("[订单](a.pdf)", "a.pdf"),
            ("**[订单](a.pdf)**", "a.pdf"),
            ("**`literal`**", "iteral"),
        ] {
            let start = source.find(term).unwrap();
            assert!(Bold.toggle(source, start..start + term.len()).is_err());
        }
    }
}
