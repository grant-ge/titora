//! Source-coordinate presentation for an editable Markdown document.
use markdown::{ParseOptions, mdast::Node, to_mdast};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Face {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: bool,
}

#[derive(Clone, Debug)]
struct Span {
    bytes: Range<usize>,
    face: Face,
    // Both delimiters belong to the entire marked expression.
    expression: Option<Range<usize>>,
}

#[derive(Default)]
pub struct InlineLayout {
    spans: Vec<Span>,
}

pub struct Piece {
    pub bytes: Range<usize>,
    pub face: Face,
    pub delimiter: bool,
    pub hidden: bool,
}

impl InlineLayout {
    pub fn parse(source: &str) -> Result<Self, markdown::message::Message> {
        let root = to_mdast(source, &ParseOptions::gfm())?;
        let mut layout = Self::default();
        layout.collect(&root, source, Face::default());
        Ok(layout)
    }

    fn collect(&mut self, node: &Node, source: &str, mut face: Face) {
        let Some(pos) = node.position() else { return };
        let bytes = pos.start.offset..pos.end.offset;
        if matches!(node, Node::Link(_) | Node::LinkReference(_)) {
            face.link = true;
            let children = node.children().expect("links have phrasing children");
            // Use the parser's source positions, even for escaped brackets, titles and references.
            // Keep empty labels visible so the author can still find and edit the link.
            if let (Some(first), Some(last)) = (
                children.first().and_then(Node::position),
                children.last().and_then(Node::position),
            ) {
                let prefix = bytes.start..first.start.offset;
                let suffix = last.end.offset..bytes.end;
                if !prefix.is_empty() {
                    self.spans.push(Span {
                        bytes: prefix,
                        face,
                        expression: Some(bytes.clone()),
                    });
                }
                for child in children {
                    self.collect(child, source, face);
                }
                if !suffix.is_empty() {
                    self.spans.push(Span {
                        bytes: suffix,
                        face,
                        expression: Some(bytes),
                    });
                }
            }
            return;
        }
        let width = match node {
            Node::Strong(_) => {
                face.bold = true;
                2
            }
            Node::Emphasis(_) => {
                face.italic = true;
                1
            }
            Node::InlineCode(_) => {
                face.code = true;
                source[bytes.clone()]
                    .bytes()
                    .take_while(|b| *b == b'`')
                    .count()
            }
            Node::Delete(_) => {
                face.strike = true;
                source[bytes.clone()]
                    .bytes()
                    .take_while(|b| *b == b'~')
                    .count()
                    .min(2)
            }
            Node::Text(_) if face != Face::default() => {
                self.spans.push(Span {
                    bytes,
                    face,
                    expression: None,
                });
                return;
            }
            _ => 0,
        };
        if width > 0 && bytes.len() >= width * 2 {
            self.spans.push(Span {
                bytes: bytes.start..bytes.start + width,
                face,
                expression: Some(bytes.clone()),
            });
            if matches!(node, Node::InlineCode(_)) {
                self.spans.push(Span {
                    bytes: bytes.start + width..bytes.end - width,
                    face,
                    expression: None,
                });
            }
        }
        if let Some(children) = node.children() {
            for child in children {
                self.collect(child, source, face);
            }
        }
        if width > 0 && bytes.len() >= width * 2 {
            self.spans.push(Span {
                bytes: bytes.end - width..bytes.end,
                face,
                expression: Some(bytes),
            });
        }
    }

    /// Visit marks intersecting these source bytes. Gaps are literal text.
    pub fn pieces(
        &self,
        bytes: Range<usize>,
        selection: Option<Range<usize>>,
    ) -> impl Iterator<Item = Piece> + '_ {
        let start = self.spans.partition_point(|s| s.bytes.end <= bytes.start);
        self.spans[start..]
            .iter()
            .take_while(move |s| s.bytes.start < bytes.end)
            .filter_map(move |span| {
                let part = span.bytes.start.max(bytes.start)..span.bytes.end.min(bytes.end);
                if part.is_empty() {
                    return None;
                }
                let hidden = span.expression.as_ref().is_some_and(|expr| {
                    !selection.as_ref().is_some_and(|s| {
                        if s.is_empty() {
                            expr.start <= s.start && s.start <= expr.end
                        } else {
                            s.start < expr.end && expr.start < s.end
                        }
                    })
                });
                Some(Piece {
                    bytes: part,
                    face: span.face,
                    delimiter: span.expression.is_some(),
                    hidden,
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn visible(doc: &str, caret: Option<Range<usize>>) -> String {
        let parsed = InlineLayout::parse(doc).unwrap();
        let mut text = doc.to_owned();
        let ranges: Vec<_> = parsed
            .pieces(0..doc.len(), caret)
            .filter(|p| p.hidden)
            .map(|p| p.bytes)
            .collect();
        for r in ranges.into_iter().rev() {
            text.replace_range(r, "");
        }
        text
    }
    #[test]
    fn nested_marks_keep_utf8_source_offsets_across_lines() {
        let s = "签约 **粗 *斜😀* 字**\n\n`A*B` ~~旧~~";
        assert_eq!(visible(s, None), "签约 粗 斜😀 字\n\nA*B 旧");
        let pos = s.find('😀').unwrap();
        assert_eq!(
            visible(s, Some(pos..pos)),
            "签约 **粗 *斜😀* 字**\n\nA*B 旧"
        );
        let p = InlineLayout::parse(s)
            .unwrap()
            .pieces(pos..pos + 4, None)
            .next()
            .unwrap();
        assert!(p.face.italic && p.face.bold && !p.hidden);
    }
    #[test]
    fn literal_examples_and_links_preserve_source() {
        let s =
            "\\*字\\* [**合同**](a_b_.md)\n\n```md\n**原文**\n```\n\n| 字段 |\n|---|\n| ``a`b`` |";
        assert_eq!(
            visible(s, None),
            s.replace("[**合同**](a_b_.md)", "合同")
                .replace("``a`b``", "a`b")
        );
    }
    #[test]
    fn relative_links_keep_exact_destinations_and_nested_label_faces() {
        let source = r#"😀 [**报价**与 \] 条款](../docs/a_(b).md#页 "说明") 后"#;
        assert_eq!(visible(source, None), r"😀 报价与 \] 条款 后");
        let start = source.find("报价").unwrap();
        let piece = InlineLayout::parse(source)
            .unwrap()
            .pieces(start..start + 3, None)
            .next()
            .unwrap();
        assert!(piece.face.link && piece.face.bold);
        let address = source.find("../docs").unwrap();
        assert_eq!(
            visible(source, Some(address..address + 7)),
            source.replace("**", "")
        );
        assert_eq!(visible(source, Some(start..start)), source);
    }

    #[test]
    fn resolved_references_autolinks_images_and_literals() {
        let source = "[合同][ref] / [ref][] / [ref] / [缺失] / [](a) / <https://x.test> / ![图](a.png) / `[例](x)`\n\n[ref]: ../合同.md";
        assert_eq!(
            visible(source, None),
            "合同 / ref / ref / [缺失] / [](a) / https://x.test / ![图](a.png) / [例](x)\n\n[ref]: ../合同.md"
        );
        let pos = source.find("合同").unwrap();
        assert!(visible(source, Some(pos..pos)).starts_with("[合同][ref] / ref / ref"));
    }

    #[test]
    fn selection_reveals_only_intersecting_expressions() {
        let s = "**甲** *乙* ~~丙~~";
        assert_eq!(
            visible(s, Some(2..s.find('乙').unwrap() + 3)),
            "**甲** *乙* 丙"
        );
        assert_eq!(visible("***嵌套***", None), "嵌套");
    }
}
