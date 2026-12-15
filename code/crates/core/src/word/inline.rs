//! Small, reversible changes to ordinary runs. The draft records typed operations,
//! never a user-supplied XML fragment. Unsupported structures fail before mutation.
use super::*;
use roxmltree::Node;
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum WordEmphasis {
    Bold,
    Underline,
    Italic,
    Red,
    Size14,
    Song,
}
impl WordEmphasis {
    fn property(self) -> (&'static str, &'static str) {
        match self {
            Self::Bold => ("b", "<w:b/>"),
            Self::Underline => ("u", "<w:u w:val=\"single\"/>"),
            Self::Italic => ("i", "<w:i/>"),
            Self::Red => ("color", "<w:color w:val=\"C00000\"/>"),
            Self::Size14 => ("sz", "<w:sz w:val=\"28\"/>"),
            Self::Song => (
                "rFonts",
                "<w:rFonts w:ascii=\"SimSun\" w:hAnsi=\"SimSun\" w:eastAsia=\"宋体\"/>",
            ),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum Operation {
    Format(Range<usize>, WordEmphasis, Option<Arc<[String]>>),
    Resolve(bool),
}
#[derive(Serialize, Deserialize)]
pub(super) struct Draft {
    pub edits: BTreeMap<usize, WordEdit>,
    pub operations: BTreeMap<usize, Vec<Operation>>,
}
pub(super) struct Change {
    pub index: usize,
    pub operation: Operation,
    pub expected: Arc<str>,
    pub replacement: Arc<str>,
    pub undo: bool,
    pub typing: Option<WordEdit>,
}
fn unsupported() -> io::Error {
    invalid(crate::i18n::tr("此操作仅支持单段普通文字或一组简单修订"))
}
fn tag<'a, 'b>(node: Node<'a, 'b>) -> &'b str {
    node.tag_name().name()
}
fn rewrite(xml: &str, strict: bool, op: &Operation) -> io::Result<String> {
    if xml.len() > 65536 || !xml.starts_with("<w:p") || xml.contains("xmlns") {
        return Err(unsupported());
    }
    let ns = if strict {
        "http://purl.oclc.org/ooxml/wordprocessingml/main"
    } else {
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    };
    let prefix = format!(
        r#"<root xmlns:w="{ns}" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml">"#
    );
    let wrapped = format!("{prefix}{xml}</root>");
    let parsed = roxmltree::Document::parse(&wrapped).map_err(invalid)?;
    let p = parsed
        .root_element()
        .first_element_child()
        .ok_or_else(unsupported)?;
    if tag(p) != "p"
        || p.descendants().any(|n| {
            n.is_element()
                && (n.tag_name().namespace() != Some(ns)
                    || matches!(
                        tag(n),
                        "rPrChange"
                            | "pPrChange"
                            | "moveFrom"
                            | "moveTo"
                            | "drawing"
                            | "object"
                            | "fldChar"
                            | "footnoteReference"
                            | "commentReference"
                            | "sdt"
                            | "hyperlink"
                            | "bookmarkStart"
                            | "bookmarkEnd"
                            | "commentRangeStart"
                            | "commentRangeEnd"
                    ))
        })
    {
        return Err(unsupported());
    }
    let mut patches = Vec::new();
    let text = |n: Node<'_, '_>| &wrapped[n.range()];
    let mut offset = 0;
    let mut run_index = 0;
    if let Operation::Format(_, _, Some(runs)) = op
        && (runs.iter().map(String::len).sum::<usize>() > 65536
            || runs.iter().any(|v| {
                v.chars()
                    .any(|ch| ch < ' ' || matches!(ch, '\u{fffe}' | '\u{ffff}'))
            }))
    {
        return Err(unsupported());
    }

    let mut group = vec![];
    for node in p.children().filter(|n| n.is_element()) {
        match tag(node) {
            "pPr" => {
                if node.descendants().any(|n| matches!(tag(n), "ins" | "del")) {
                    return Err(unsupported());
                }
            }
            "ins" | "del" if matches!(op, Operation::Resolve(_)) => group.push(node),
            "r" => {
                if let Operation::Format(range, style, edits) = op {
                    let mut children = node.children().filter(|n| n.is_element()).peekable();
                    let props = children.next_if(|n| tag(*n) == "rPr");
                    let t = children
                        .next()
                        .filter(|n| tag(*n) == "t")
                        .ok_or_else(unsupported)?;
                    if children.next().is_some()
                        || t.children().any(|c| !c.is_text())
                        || t.children().count() > 1
                        || t.attributes().any(|a| a.name() != "space")
                    {
                        return Err(unsupported());
                    }
                    let old = t.text().unwrap_or("");
                    let value = match edits {
                        Some(runs) => runs.get(run_index).ok_or_else(unsupported)?.as_str(),
                        None => old,
                    };
                    run_index += 1;
                    let end = offset + value.len();
                    let from = range.start.saturating_sub(offset).min(value.len());
                    let to = range.end.saturating_sub(offset).min(value.len());
                    offset = end;
                    if from >= to {
                        if value != old {
                            patches.push((
                                t.range(),
                                format!(
                                    r#"<w:t xml:space="preserve">{}</w:t>"#,
                                    partial_escape(value)
                                ),
                            ));
                        }
                        continue;
                    }
                    if !value.is_char_boundary(from) || !value.is_char_boundary(to) {
                        return Err(unsupported());
                    }
                    let start = props.unwrap_or(t).range().start;
                    let head = &wrapped[node.range().start..start];
                    let original = props.map(text).unwrap_or("");
                    let (key, property) = style.property();
                    let mut marked = String::from("<w:rPr>");
                    let order = [
                        "rStyle",
                        "rFonts",
                        "b",
                        "bCs",
                        "i",
                        "iCs",
                        "caps",
                        "smallCaps",
                        "strike",
                        "dstrike",
                        "outline",
                        "shadow",
                        "emboss",
                        "imprint",
                        "noProof",
                        "snapToGrid",
                        "vanish",
                        "webHidden",
                        "color",
                        "spacing",
                        "w",
                        "kern",
                        "position",
                        "sz",
                        "szCs",
                        "highlight",
                        "u",
                        "effect",
                        "bdr",
                        "shd",
                        "fitText",
                        "vertAlign",
                        "rtl",
                        "cs",
                        "em",
                        "lang",
                        "eastAsianLayout",
                        "specVanish",
                        "oMath",
                    ];
                    let rank = |s: &str| {
                        order
                            .iter()
                            .position(|item| *item == s)
                            .ok_or_else(unsupported)
                    };
                    let mut inserted = false;
                    if let Some(props) = props {
                        if props.attributes().len() != 0 {
                            return Err(unsupported());
                        }
                        for child in props.children().filter(|n| n.is_element()) {
                            if child.has_children() {
                                return Err(unsupported());
                            }
                            if !inserted && rank(tag(child))? >= rank(key)? {
                                marked.push_str(property);
                                inserted = true
                            }
                            if tag(child) != key {
                                marked.push_str(text(child))
                            }
                        }
                    }
                    if !inserted {
                        marked.push_str(property)
                    }
                    marked.push_str("</w:rPr>");
                    let mut replacement = String::new();
                    for (piece, properties) in [
                        (&value[..from], original),
                        (&value[from..to], marked.as_str()),
                        (&value[to..], original),
                    ] {
                        if !piece.is_empty() {
                            replacement.push_str(&format!(
                                "{head}{properties}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
                                partial_escape(piece)
                            ))
                        }
                    }
                    patches.push((node.range(), replacement));
                }
            }
            _ => return Err(unsupported()),
        }
    }
    match op {
        Operation::Format(range, _, runs)
            if range.is_empty()
                || patches.is_empty()
                || range.end > offset
                || runs.as_ref().is_some_and(|runs| runs.len() != run_index) =>
        {
            return Err(unsupported());
        }
        Operation::Resolve(accept) => {
            if group.is_empty() || group.len() > 2 {
                return Err(unsupported());
            }
            if group.len() == 2
                && (tag(group[0]) != "del"
                    || tag(group[1]) != "ins"
                    || group[0].next_sibling_element() != Some(group[1]))
            {
                return Err(unsupported());
            }
            for revision in group {
                let insertion = tag(revision) == "ins";
                let mut inner = String::new();
                for run in revision.children().filter(|n| n.is_element()) {
                    if tag(run) != "r" {
                        return Err(unsupported());
                    }
                    let mut segment = text(run).to_owned();
                    for child in run
                        .children()
                        .filter(|n| n.is_element())
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                    {
                        match tag(child) {
                            "rPr"
                                if !child
                                    .descendants()
                                    .any(|n| matches!(tag(n), "ins" | "del")) => {}
                            "br" | "cr" | "tab" if !child.has_children() => {}
                            "t" if insertion && !child.children().any(|n| !n.is_text()) => {}
                            "delText" if !insertion && !child.children().any(|n| !n.is_text()) => {
                                let src = text(child);
                                if !src.starts_with("<w:delText") || !src.ends_with("</w:delText>")
                                {
                                    return Err(unsupported());
                                }
                                let restored = src
                                    .replacen("<w:delText", "<w:t", 1)
                                    .replace("</w:delText>", "</w:t>");
                                segment.replace_range(
                                    child.range().start - run.range().start
                                        ..child.range().end - run.range().start,
                                    &restored,
                                );
                            }
                            _ => return Err(unsupported()),
                        }
                    }
                    inner.push_str(&segment);
                }
                if inner.is_empty() {
                    return Err(unsupported());
                }
                if insertion != *accept {
                    inner.clear()
                }
                patches.push((revision.range(), inner));
            }
        }
        _ => {}
    }
    let mut result = String::new();
    let mut pos = prefix.len();
    for (span, replacement) in patches {
        result.push_str(&wrapped[pos..span.start]);
        result.push_str(&replacement);
        pos = span.end;
    }
    result.push_str(&wrapped[pos..prefix.len() + xml.len()]);
    if result.len() > 65536 || result == xml {
        return Err(unsupported());
    }
    Ok(result)
}

impl WordDocument {
    pub fn format_selection(
        &mut self,
        index: usize,
        range: Range<usize>,
        style: WordEmphasis,
    ) -> io::Result<usize> {
        let p = self
            .paragraphs
            .get(index)
            .filter(|p| p.editable() && p.images.is_empty())
            .ok_or_else(unsupported)?;
        let value = self.text(index).ok_or_else(unsupported)?;
        if value.len() > 65536 || p.span.len() > 65536 {
            return Err(unsupported());
        }
        let boundary = |i| i == value.len() || value.grapheme_indices(true).any(|(j, _)| i == j);
        if range.is_empty() || !boundary(range.start) || !boundary(range.end) {
            return Err(unsupported());
        }
        let runs = self
            .edits
            .get(&index)
            .map(|edit| values(p, edit).map(|v| Arc::from(v.into_owned())))
            .transpose()?;
        self.inline_change(index, Operation::Format(range, style, runs))
    }
    pub fn resolve_revisions(&mut self, index: usize, accept: bool) -> io::Result<usize> {
        self.inline_change(index, Operation::Resolve(accept))
    }
    fn inline_change(&mut self, index: usize, operation: Operation) -> io::Result<usize> {
        if let Some(reason) = self.read_only {
            return Err(io::Error::other(reason));
        }
        if self.xml.len() > 512 * 1024 || self.inline.values().map(Vec::len).sum::<usize>() >= 64 {
            return Err(invalid(crate::i18n::tr("超出局部排版或修订处理上限")));
        }
        let typing = self.edits.get(&index).cloned();
        if typing.is_some() && matches!(operation, Operation::Resolve(_)) {
            return Err(unsupported());
        }
        let p = self.paragraphs.get(index).ok_or_else(unsupported)?;
        let xml = &self.xml[p.span.clone()];
        let replacement = rewrite(xml, p.strict, &operation)?.into();
        self.commit_inline(Change {
            index,
            operation,
            expected: xml.into(),
            replacement,
            typing,
            undo: false,
        })
    }

    pub(super) fn apply_inline(&mut self, change: &Change) -> io::Result<(usize, Change)> {
        let i = change.index;
        let range = self.paragraphs.get(i).ok_or_else(unsupported)?.span.clone();
        if self.read_only.is_some()
            || self.edits.get(&i)
                != if change.undo {
                    None
                } else {
                    change.typing.as_ref()
                }
            || &self.xml[range.clone()] != change.expected.as_ref()
            || (change.undo
                && self.inline.get(&i).and_then(|ops| ops.last()) != Some(&change.operation))
        {
            return Err(unsupported());
        }
        let mut xml = self.xml.to_string();
        xml.replace_range(range, &change.replacement);
        self.replace_clause_body(xml)?;
        self.refresh_list_labels();
        if change.undo
            && let Some(previous) = &change.typing
        {
            self.edits.insert(i, previous.clone());
        } else {
            self.edits.remove(&i);
        }
        let ops = self.inline.entry(i).or_default();
        if change.undo {
            ops.pop();
            if ops.is_empty() {
                self.inline.remove(&i);
            }
        } else {
            ops.push(change.operation.clone())
        }
        Ok((
            i,
            Change {
                index: i,
                operation: change.operation.clone(),
                expected: change.replacement.clone(),
                replacement: change.expected.clone(),
                typing: change.typing.clone(),
                undo: !change.undo,
            },
        ))
    }
    pub(super) fn restore_inline(
        &mut self,
        operations: BTreeMap<usize, Vec<Operation>>,
    ) -> io::Result<()> {
        if self.read_only.is_some()
            || operations.is_empty()
            || operations.values().map(Vec::len).sum::<usize>() > 64
        {
            return Err(unsupported());
        }
        let mut xml = String::new();
        let mut pos = 0;
        for (&i, ops) in &operations {
            let p = self.paragraphs.get(i).ok_or_else(unsupported)?;
            xml.push_str(&self.xml[pos..p.span.start]);
            let mut value = self.xml[p.span.clone()].to_string();
            for op in ops {
                value = rewrite(&value, p.strict, op)?
            }
            xml.push_str(&value);
            pos = p.span.end;
        }
        xml.push_str(&self.xml[pos..]);
        self.replace_clause_body(xml)?;
        self.refresh_list_labels();
        self.inline = operations;
        Ok(())
    }
}
