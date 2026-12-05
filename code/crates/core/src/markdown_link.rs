//! Edit a single GFM link occurrence while preserving its label's inline Markdown.
use crate::{FormatEdit, markdown_format::normalize};
use markdown::{ParseOptions, mdast::Node, to_mdast};
use std::{io, ops::Range};

#[derive(Debug)]
pub struct MarkdownLink {
    range: Range<usize>,
    original: String,
    raw_label: String,
    label_range: Range<usize>,
    pub label: String,
    pub target: Option<String>,
    title: Option<String>,
}

fn parse(text: &str) -> io::Result<Node> {
    to_mdast(text, &ParseOptions::gfm()).map_err(|e| io::Error::other(e.to_string()))
}

fn span(node: &Node) -> Range<usize> {
    let pos = node.position().expect("GFM source position");
    pos.start.offset..pos.end.offset
}

fn nodes(root: &Node) -> impl Iterator<Item = &Node> {
    let mut pending = vec![root];
    std::iter::from_fn(move || {
        let node = pending.pop()?;
        if let Some(children) = node.children() {
            pending.extend(children.iter().rev());
        }
        Some(node)
    })
}

fn literal(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            result.push('\\');
        }
        result.push(c);
    }
    result
}

fn entities(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('\\', "\\\\")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn rewrite(source: &str, range: &Range<usize>, text: &str) -> String {
    let mut candidate = source.to_owned();
    candidate.replace_range(range.clone(), text);
    candidate
}

fn inline_at(root: &Node, range: Range<usize>) -> Option<&markdown::mdast::Link> {
    nodes(root).find_map(|node| match node {
        Node::Link(link) if span(node) == range => Some(link),
        _ => None,
    })
}

fn without_link(mut root: Node, at: Option<&Range<usize>>) -> Node {
    normalize(&mut root, &|node| {
        matches!(node, Node::Link(_) | Node::LinkReference(_))
            && at.is_some_and(|range| span(node) == *range)
    });
    root
}

/// When one style wraps the whole label, keep its delimiters outside the editing selection.
fn label_range(children: &[Node], start: usize, raw_len: usize) -> Range<usize> {
    let mut items = children;
    let mut result = 0..raw_len;
    while let [node] = items {
        if !matches!(node, Node::Strong(_) | Node::Emphasis(_) | Node::Delete(_)) {
            break;
        }
        items = node.children().map(Vec::as_slice).unwrap_or_default();
        if let (Some(first), Some(last)) = (items.first(), items.last()) {
            result = span(first).start - start..span(last).end - start;
        }
    }
    result
}

fn boundary() -> io::Error {
    io::Error::other(crate::i18n::tr(
        "请选择同一段落中的链接文字，避开代码和链接语法边界",
    ))
}

impl MarkdownLink {
    pub fn inspect(source: &str, selection: Range<usize>) -> io::Result<Self> {
        source.get(selection.clone()).ok_or_else(boundary)?;
        let root = parse(source)?;
        for node in nodes(&root).filter(|n| matches!(n, Node::Link(_) | Node::LinkReference(_))) {
            let range = span(node);
            if selection.start >= range.end
                || (!selection.is_empty() && selection.end <= range.start)
                || selection.end < range.start
            {
                continue;
            }
            if !(range.start <= selection.start && selection.end <= range.end) {
                return Err(boundary());
            }
            let (target, title) = match node {
                Node::Link(l) => (&l.url, &l.title),
                Node::LinkReference(r) => nodes(&root)
                    .find_map(|n| match n {
                        Node::Definition(d) if d.identifier == r.identifier => {
                            Some((&d.url, &d.title))
                        }
                        _ => None,
                    })
                    .ok_or_else(boundary)?,
                _ => unreachable!(),
            };
            let label = node.to_string();
            let raw_label = if source[range.clone()].starts_with('[') {
                let start = range.start + 1;
                let last = node
                    .children()
                    .and_then(|c| c.last())
                    .map_or(start, |n| span(n).end);
                let end = last
                    + source
                        .get(last..range.end)
                        .and_then(|s| s.find(']'))
                        .ok_or_else(boundary)?;
                source[start..end].to_owned()
            } else {
                literal(&label)
            };
            let label_range = if source[range.clone()].starts_with('[') {
                label_range(
                    node.children().map(Vec::as_slice).unwrap_or_default(),
                    range.start + 1,
                    raw_label.len(),
                )
            } else {
                0..raw_label.len()
            };
            return Ok(Self {
                label_range,
                original: source[range.clone()].into(),
                range,
                raw_label,
                label,
                target: Some(target.clone()),
                title: title.clone(),
            });
        }
        let mut candidates = vec![selection.clone()];
        // Opening a link next to a word may change CommonMark delimiter flanking.
        // Try enclosing fully selected style runs inside the label, innermost first.
        let styles: Vec<_> = nodes(&root)
            .filter(|node| matches!(node, Node::Strong(_) | Node::Emphasis(_) | Node::Delete(_)))
            .collect();
        for node in styles.into_iter().rev() {
            let children = node.children().expect("inline style children");
            if let (Some(first), Some(last)) = (children.first(), children.last()) {
                let inside = span(first).start..span(last).end;
                if candidates.last() == Some(&inside) {
                    candidates.push(span(node));
                }
            }
        }
        let original = without_link(root, None);
        for range in candidates {
            let raw = &source[range.clone()];
            let probe = format!(
                "[{}](<docone-link-probe>)",
                if raw.is_empty() {
                    crate::i18n::tr("链接文字")
                } else {
                    raw
                }
            );
            let tree = parse(&rewrite(source, &range, &probe))?;
            let link_span = range.start..range.start + probe.len();
            let Some(link) = inline_at(&tree, link_span.clone()) else {
                continue;
            };
            let label = if raw.is_empty() {
                String::new()
            } else {
                link.children.iter().map(ToString::to_string).collect()
            };
            let label_range = label_range(&link.children, range.start + 1, raw.len());
            if !raw.is_empty() && original != without_link(tree, Some(&link_span)) {
                continue;
            }
            return Ok(Self {
                original: raw.into(),
                range,
                raw_label: raw.into(),
                label_range,
                label,
                target: None,
                title: None,
            });
        }
        Err(boundary())
    }

    /// `None` removes the link while retaining the label as Markdown.
    pub fn edit(&self, source: &str, label: &str, target: Option<&str>) -> io::Result<FormatEdit> {
        if source.get(self.range.clone()) != Some(&self.original) {
            return Err(io::Error::other(crate::i18n::tr("链接所在的正文已更改")));
        }
        let target = target.map(str::trim);
        if target.is_some_and(|v| v.is_empty() || v.chars().any(char::is_control)) {
            return Err(io::Error::other(crate::i18n::tr("请输入有效的链接地址")));
        }
        let unchanged = label == self.label && !self.raw_label.is_empty();
        let label = if label.is_empty() && !unchanged {
            target.unwrap_or("")
        } else {
            label
        };
        let (raw, selected) = if unchanged {
            (self.raw_label.clone(), self.label_range.clone())
        } else {
            let inner = literal(label);
            let start = self.label_range.start;
            (
                rewrite(&self.raw_label, &self.label_range, &inner),
                start..start + inner.len(),
            )
        };
        let (text, selection) = if let Some(target) = target {
            let title = self
                .title
                .as_ref()
                .map(|t| format!(" \"{}\"", entities(t).replace('"', "&quot;")))
                .unwrap_or_default();
            let text = format!("[{raw}](<{}>{title})", entities(target));
            let parsed = parse(&rewrite(source, &self.range, &text))?;
            let link = inline_at(&parsed, self.range.start..self.range.start + text.len())
                .ok_or_else(boundary)?;
            if link.url != target
                || link.title != self.title
                || link
                    .children
                    .iter()
                    .map(ToString::to_string)
                    .collect::<String>()
                    != label
            {
                return Err(boundary());
            }
            (text, 1 + selected.start..1 + selected.end)
        } else {
            if self.target.is_none() {
                return Err(io::Error::other(crate::i18n::tr("当前位置没有链接")));
            }
            let old = without_link(parse(source)?, Some(&self.range));
            let mut raw = raw;
            let mut selected = selected;
            if without_link(parse(&rewrite(source, &self.range, &raw))?, None) != old {
                raw = literal(&self.label);
                selected = 0..raw.len();
                if without_link(parse(&rewrite(source, &self.range, &raw))?, None) != old {
                    return Err(io::Error::other(crate::i18n::tr(
                        "移除链接会改变正文排版，请调整链接文字",
                    )));
                }
            }
            (raw, selected)
        };
        Ok(FormatEdit {
            range: self.range.clone(),
            text,
            selection,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn change(s: &str, selected: &str, label: Option<&str>, target: Option<&str>) -> String {
        let start = s.find(selected).unwrap();
        let link = MarkdownLink::inspect(s, start..start + selected.len()).unwrap();
        let edit = link.edit(s, label.unwrap_or(&link.label), target).unwrap();
        rewrite(s, &edit.range, &edit.text)
    }
    #[test]
    fn relative_unicode_and_word_styles_survive_edit_and_removal() {
        let src = "前 **📄报价** 尾";
        let linked = change(src, "**📄报价**", None, Some("合同 A(2).pdf"));
        assert_eq!(linked, "前 [**📄报价**](<合同 A(2).pdf>) 尾");
        let updated = change(&linked, "报价", None, Some("https://example.org/?a=1&b=2"));
        assert_eq!(change(&updated, "报价", None, None), src);
        assert_eq!(
            change(&linked, "报价", Some("单据[2]"), Some("#明细")),
            r"前 [**单据\[2\]**](<#明细>) 尾"
        );
    }
    #[test]
    fn link_inside_intraword_bold_retains_bold_scope() {
        let md = "x**前📄报价**｜尾";
        let linked = change(md, "前📄报价", None, Some("a.pdf"));
        assert_eq!(linked, "x[**前📄报价**](<a.pdf>)｜尾");
        assert_eq!(change(&linked, "报价", None, None), md);
    }
    #[test]
    fn reference_edits_are_local_to_the_chosen_occurrence() {
        let s = "[甲][附]、[乙][附]\n\n[附]: old.pdf \"合同\"";
        assert_eq!(
            change(s, "乙", None, Some("new.pdf")),
            "[甲][附]、[乙](<new.pdf> \"合同\")\n\n[附]: old.pdf \"合同\""
        );
        assert_eq!(
            change(s, "甲", None, None),
            "甲、[乙][附]\n\n[附]: old.pdf \"合同\""
        );
    }
    #[test]
    fn removal_preserves_visible_text_and_block_semantics() {
        assert_eq!(change("[# 标题](file)", "标题", None, None), r"\# 标题");
        assert_eq!(
            change("<https://example.org/a>", "example", None, None),
            r"https\:\/\/example\.org\/a"
        );
        let text = "**已确认** 的条款";
        assert!(MarkdownLink::inspect(text, 1..text.find('的').unwrap()).is_err());
        let link = MarkdownLink::inspect("说明", 0..6).unwrap();
        assert!(link.edit("短", "说明", Some("a.pdf")).is_err());
    }
    #[test]
    fn caret_insertion_and_syntax_boundaries() {
        let link = MarkdownLink::inspect("📄尾", 4..4).unwrap();
        let edit = link.edit("📄尾", "链接", Some("r&copy;.pdf")).unwrap();
        assert_eq!(edit.text, "[链接](<r&amp;copy;.pdf>)");
        assert!(link.edit("📄尾", "链接", Some(" ")).is_err());
        for s in ["`code`", "![](code.png)", "[a](url)code"] {
            let pos = s.find("code").unwrap();
            if s.starts_with('[') {
                assert!(MarkdownLink::inspect(s, 1..s.len()).is_err());
            } else {
                assert!(MarkdownLink::inspect(s, pos..pos + 4).is_err());
            }
        }
    }
}
