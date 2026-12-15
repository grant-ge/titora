//! Structural edits to ordinary Word body paragraphs and their recovery against the source package.
use super::*;
mod table;
use quick_xml::events::BytesStart;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct ClauseFormat {
    properties: String,
    blocked: bool,
    preserve_on_delete: bool,
    number: Option<u32>,
    level: Option<usize>,
    label: Option<String>,
    unresolved: bool,
}

impl ClauseFormat {
    pub(super) fn observe(
        &mut self,
        depth: usize,
        parent: Option<&[u8]>,
        tag: &[u8],
        element: &BytesStart<'_>,
        reader: &NsReader<&[u8]>,
        empty: bool,
    ) -> io::Result<()> {
        // Paragraph marks can carry tracked insertions/deletions inside pPr/rPr.
        self.preserve_on_delete |= matches!(
            tag,
            b"bookmarkStart" | b"bookmarkEnd" | b"ins" | b"del" | b"moveFrom" | b"moveTo"
        );
        if depth == 2 && parent == Some(b"pPr") {
            match tag {
                b"sectPr" | b"pPrChange" => self.blocked = true,
                b"numPr" if !empty => self.properties.push_str("<w:numPr>"),
                b"pStyle" | b"keepNext" | b"keepLines" | b"widowControl" | b"spacing" | b"ind"
                | b"contextualSpacing" | b"jc" => self.copy_property(tag, element, reader)?,
                _ => {}
            }
        } else if depth == 3 && parent == Some(b"numPr") {
            match tag {
                b"ilvl" | b"numId" => {
                    let value = attribute(reader, element, b"val")?;
                    if tag == b"numId" {
                        self.number = value.and_then(|v| v.parse().ok());
                    } else {
                        self.level = value.and_then(|v| v.parse().ok());
                    }
                    self.copy_property(tag, element, reader)?;
                }
                _ => self.blocked = true,
            }
        }
        Ok(())
    }
    fn copy_property(
        &mut self,
        tag: &[u8],
        element: &BytesStart<'_>,
        reader: &NsReader<&[u8]>,
    ) -> io::Result<()> {
        let name = std::str::from_utf8(tag).map_err(invalid)?;
        let mut out = BytesStart::new(format!("w:{name}"));
        for a in element.attributes() {
            let a = a.map_err(invalid)?;
            let (ns, key) = reader.resolver().resolve_attribute(a.key);
            if word(&ns) {
                let key = format!("w:{}", std::str::from_utf8(key.as_ref()).map_err(invalid)?);
                out.push_attribute((key.as_str(), a.unescape_value().map_err(invalid)?.as_ref()));
            }
        }
        self.properties.push_str(&format!(
            "<{}/>",
            std::str::from_utf8(out.as_ref()).map_err(invalid)?
        ));
        Ok(())
    }
    pub(super) fn end_numbering(&mut self) {
        self.properties.push_str("</w:numPr>");
    }
}

impl WordParagraph {
    pub(crate) fn unresolved_list(&self) -> bool {
        self.clause.unresolved
    }
    pub fn list_label(&self) -> Option<&str> {
        self.clause.label.as_deref()
    }
    fn sibling_xml(&self, blank: bool) -> String {
        let ns = if self.strict {
            "http://purl.oclc.org/ooxml/wordprocessingml/main"
        } else {
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        };
        let properties = if blank {
            r#"<w:numPr><w:numId w:val="0"/></w:numPr>"#
        } else {
            &self.clause.properties
        };
        format!(r#"<w:p xmlns:w="{ns}"><w:pPr>{properties}</w:pPr><w:r><w:t></w:t></w:r></w:p>"#)
    }
}

// Each generated paragraph belongs to a position in the immutable package. An
// inserted clause can therefore survive deletion of the paragraph it came from.
#[derive(Clone, Copy, PartialEq)]
enum Origin {
    Original(usize),
    Sibling(usize),
    Blank(usize),
    Row(usize),
}
impl Origin {
    fn base(self) -> usize {
        match self {
            Self::Original(i) | Self::Sibling(i) | Self::Blank(i) | Self::Row(i) => i,
        }
    }
    fn sibling(self) -> Self {
        match self {
            Self::Blank(i) => Self::Blank(i),
            other => Self::Sibling(other.base()),
        }
    }
}

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct ClauseSlot {
    removed: bool,
    // true denotes an unnumbered writing paragraph, false an inherited clause.
    blanks: Vec<bool>,
}

#[derive(Default)]
pub(super) struct ClauseEdits {
    origins: Vec<Origin>,
    pub(super) slots: BTreeMap<usize, ClauseSlot>,
    pub(super) row_anchors: Vec<usize>,
    pub(super) deleted_rows: BTreeSet<usize>,
    pub(super) empty_tables: BTreeSet<usize>,
    typing: Option<(usize, u64)>,
    undo: Vec<Change>,
    redo: Vec<Change>,
}

struct Fragment {
    xml: String,
    origin: Origin,
    edits: ParagraphEdits,
}
struct Splice {
    index: usize,
    offset: usize,
    remove: bool,
    add: Option<Fragment>,
    deletion: bool,
}
struct ParagraphText {
    index: usize,
    expected: Option<WordEdit>,
    restore: Option<WordEdit>,
}

enum Change {
    Inline(inline::Change),
    Text(ParagraphText),
    Picture(pictures::PictureChange),
    Paragraph(Splice),
    Row(table::RowChange),
}
impl Change {
    fn info(&self) -> (usize, &'static str) {
        match self {
            Self::Inline(s) => (s.index, crate::i18n::tr("文字格式或修订")),
            Self::Text(s) => (s.index, crate::i18n::tr("段落文字")),
            Self::Picture(s) => (s.paragraph, crate::i18n::tr("替换图片")),
            Self::Paragraph(s) => (
                s.index,
                if s.deletion {
                    crate::i18n::tr("删除段落")
                } else {
                    crate::i18n::tr("插入段落")
                },
            ),
            Self::Row(s) => (
                s.index,
                if s.deletion {
                    crate::i18n::tr("删除表格行")
                } else {
                    crate::i18n::tr("插入表格行")
                },
            ),
        }
    }
}
#[derive(Default, Clone)]
struct ParagraphEdits {
    inline: Option<Vec<inline::Operation>>,
    text: Option<WordEdit>,
    style: Option<Option<String>>,
    alignment: Option<Option<Alignment>>,
}

fn move_edits<T>(map: &mut BTreeMap<usize, T>, at: usize, insert: bool, count: usize) {
    for (i, v) in map.split_off(&at) {
        map.insert(if insert { i + count } else { i - count }, v);
    }
}

impl WordDocument {
    pub(super) fn refresh_list_labels(&mut self) {
        if let Some((lists, _)) = &mut self.list_definitions {
            lists.reset();
        }
        for (i, p) in self.paragraphs.iter_mut().enumerate() {
            let style = self
                .style_edits
                .get(&i)
                .map_or(p.style.as_deref(), |v| v.as_deref())
                .or_else(|| self.styles.default_id())
                .unwrap_or("");
            let inherited = self
                .list_definitions
                .as_ref()
                .and_then(|(_, styles)| styles.inherited(style).ok())
                .unwrap_or_default();
            let num = p.clause.number.or(inherited.num).filter(|id| *id != 0);
            p.clause.label = num.and_then(|id| {
                self.list_definitions
                    .as_mut()?
                    .0
                    .next_marker(id, p.clause.level.or(inherited.level).unwrap_or(0))
                    .ok()?
                    .2
            });
            p.clause.unresolved = num.is_some() && p.clause.label.is_none();
        }
    }
    pub fn can_insert_clause_after(&self, i: usize) -> bool {
        self.can_style(i)
            && !self.inline.get(&i).is_some_and(|ops| {
                ops.iter()
                    .any(|op| matches!(op, inline::Operation::Resolve(_)))
            })
            && self.paragraphs[i].cell.is_none()
            && !self.paragraphs[i].clause.blocked
    }
    pub fn can_delete_clause(&self, i: usize) -> bool {
        self.can_insert_clause_after(i)
            && !self.paragraphs[i].clause.preserve_on_delete
            && self.paragraphs[i].images.is_empty()
    }
    pub fn clause_undo_info(&self) -> Option<(usize, &'static str)> {
        self.clauses.undo.last().map(Change::info)
    }
    pub fn clause_redo_info(&self) -> Option<(usize, &'static str)> {
        self.clauses.redo.last().map(Change::info)
    }
    /// Paragraph range replaced by the most recent successful change, for GUI selections.
    pub fn changed_paragraph_range(&self, was_undo: bool) -> Option<(usize, usize, usize)> {
        let inverse = if was_undo {
            self.clauses.redo.last()?
        } else {
            self.clauses.undo.last()?
        };
        Some(match inverse {
            Change::Text(s) => (s.index, 0, 0),
            Change::Inline(s) => (s.index, 0, 0),
            Change::Picture(s) => (s.paragraph, 0, 0),
            Change::Paragraph(s) => (s.index, usize::from(s.add.is_some()), usize::from(s.remove)),
            Change::Row(s) => {
                let (removed, added) = s.lengths();
                (s.index, added, removed)
            }
        })
    }
    pub fn can_undo_clause(&self) -> bool {
        !self.clauses.undo.is_empty()
    }
    pub fn can_redo_clause(&self) -> bool {
        !self.clauses.redo.is_empty()
    }

    fn origin(&self, index: usize) -> Origin {
        self.clauses
            .origins
            .get(index)
            .copied()
            .unwrap_or(Origin::Original(index))
    }
    pub fn insert_clause_after(&mut self, anchor: usize) -> io::Result<usize> {
        if !self.can_insert_clause_after(anchor) {
            return Err(invalid(crate::i18n::tr(
                "请选择可编辑的普通正文段落。表格、受保护段落和分节符段落暂不支持插入段落",
            )));
        }
        let p = &self.paragraphs[anchor];
        self.commit_clause(Splice {
            index: anchor + 1,
            offset: p.span.end,
            remove: false,
            deletion: false,
            add: Some(Fragment {
                xml: p.sibling_xml(false),
                origin: self.origin(anchor).sibling(),
                edits: ParagraphEdits {
                    style: self.style_edits.get(&anchor).cloned(),
                    alignment: self.alignments.get(&anchor).copied(),
                    ..Default::default()
                },
            }),
        })
    }

    pub fn delete_clause(&mut self, index: usize) -> io::Result<usize> {
        if !self.can_delete_clause(index) {
            return Err(invalid(crate::i18n::tr(
                "请选择普通正文段落。表格、修订、书签端点、图片和分节符段落暂不支持整段删除",
            )));
        }
        let p = &self.paragraphs[index];
        // Leave a writable body when the remaining content consists only of
        // protected paragraphs, tables or section settings.
        let needs_blank =
            !(0..self.paragraphs.len()).any(|i| i != index && self.clause_focusable(i));
        let add = needs_blank.then(|| Fragment {
            xml: p.sibling_xml(true),
            origin: Origin::Blank(self.origin(index).base()),
            edits: Default::default(),
        });
        self.commit_clause(Splice {
            index,
            offset: p.span.start,
            remove: true,
            add,
            deletion: true,
        })
    }
    fn clause_focusable(&self, i: usize) -> bool {
        self.can_style(i)
            && !self.inline.get(&i).is_some_and(|ops| {
                ops.iter()
                    .any(|op| matches!(op, inline::Operation::Resolve(_)))
            })
            && self.paragraphs[i].cell.is_none()
            && self.paragraphs[i].editable()
    }
    fn commit_clause(&mut self, change: Splice) -> io::Result<usize> {
        self.commit_change(Change::Paragraph(change))
    }
    /// Coalesce typing in one editor. Both views use the same document history.
    pub fn set_paragraph_input(&mut self, index: usize, text: &str, editor: u64) -> io::Result<()> {
        if self.text(index) == Some(text) {
            return Ok(());
        }
        let previous = self.edits.get(&index).cloned();
        self.set_text(index, text)?;
        let current = self.edits.get(&index).cloned();
        if self.clauses.typing == Some((index, editor))
            && let Some(Change::Text(last)) = self.clauses.undo.last_mut()
            && last.expected == previous
        {
            last.expected = current;
            if last.expected == last.restore {
                self.clauses.undo.pop();
                self.finish_paragraph_input();
            }
        } else {
            self.clauses.undo.push(Change::Text(ParagraphText {
                index,
                expected: current,
                restore: previous,
            }));
            self.clauses.typing = Some((index, editor));
        }
        self.clauses.redo.clear();
        Ok(())
    }
    pub fn finish_paragraph_input(&mut self) {
        self.clauses.typing = None;
    }
    fn apply_change(&mut self, change: &Change) -> io::Result<(usize, Change)> {
        match change {
            Change::Inline(s) => self
                .apply_inline(s)
                .map(|(p, inverse)| (p, Change::Inline(inverse))),
            Change::Text(s) => {
                if self.edits.get(&s.index) != s.expected.as_ref()
                    || !self.paragraphs.get(s.index).is_some_and(|p| p.editable())
                {
                    return Err(invalid(crate::i18n::tr(
                        "此段文字已更改，无法重放之前的输入",
                    )));
                }
                if let Some(edit) = &s.restore {
                    self.edits.insert(s.index, edit.clone());
                } else {
                    self.edits.remove(&s.index);
                }
                self.text_version += 1;
                Ok((
                    s.index,
                    Change::Text(ParagraphText {
                        index: s.index,
                        expected: s.restore.clone(),
                        restore: s.expected.clone(),
                    }),
                ))
            }
            Change::Picture(s) => self.apply_picture(s).map(|(i, v)| (i, Change::Picture(v))),
            Change::Paragraph(s) => self
                .apply_splice(s)
                .map(|(i, inverse)| (i, Change::Paragraph(inverse))),
            Change::Row(s) => self
                .apply_row(s)
                .map(|(i, inverse)| (i, Change::Row(inverse))),
        }
    }
    pub(super) fn commit_picture(&mut self, picture: pictures::PictureChange) -> io::Result<usize> {
        self.commit_change(Change::Picture(picture))
    }
    pub(super) fn commit_inline(&mut self, change: inline::Change) -> io::Result<usize> {
        self.commit_change(Change::Inline(change))
    }
    fn commit_change(&mut self, change: Change) -> io::Result<usize> {
        let (focus, inverse) = self.apply_change(&change)?;
        self.finish_paragraph_input();
        self.clauses.undo.push(inverse);
        self.clauses.redo.clear();
        Ok(focus)
    }
    pub fn undo_clause(&mut self) -> io::Result<Option<usize>> {
        self.replay_clause(false)
    }
    pub fn redo_clause(&mut self) -> io::Result<Option<usize>> {
        self.replay_clause(true)
    }

    fn replay_clause(&mut self, redo: bool) -> io::Result<Option<usize>> {
        self.finish_paragraph_input();
        let change = if redo {
            self.clauses.redo.pop()
        } else {
            self.clauses.undo.pop()
        };
        let Some(change) = change else {
            return Ok(None);
        };
        match self.apply_change(&change) {
            Ok((focus, inverse)) => {
                if redo {
                    self.clauses.undo.push(inverse)
                } else {
                    self.clauses.redo.push(inverse)
                };
                Ok(Some(focus))
            }
            Err(e) => {
                if redo {
                    self.clauses.redo.push(change)
                } else {
                    self.clauses.undo.push(change)
                };
                Err(e)
            }
        }
    }

    fn apply_splice(&mut self, s: &Splice) -> io::Result<(usize, Splice)> {
        let i = s.index;
        let range = if s.remove {
            self.paragraphs
                .get(i)
                .filter(|p| p.span.start == s.offset)
                .ok_or_else(|| invalid(crate::i18n::tr("段落位置已变化")))?
                .span
                .clone()
        } else {
            s.offset..s.offset
        };
        let old = s.remove.then(|| Fragment {
            xml: self.xml[range.clone()].to_owned(),
            origin: self.origin(i),
            edits: Default::default(),
        });
        let mut xml = self.xml.to_string();
        xml.replace_range(range, s.add.as_ref().map_or("", |f| f.xml.as_str()));
        let n = self.paragraphs.len();
        self.replace_clause_body(xml)?;
        if self.clauses.origins.is_empty() {
            self.clauses.origins = (0..n).map(Origin::Original).collect();
        }
        let removed = old.map(|mut f| {
            self.clauses.origins.remove(i);
            f.edits = ParagraphEdits {
                inline: self.inline.remove(&i),
                text: self.edits.remove(&i),
                style: self.style_edits.remove(&i),
                alignment: self.alignments.remove(&i),
            };
            f
        });
        if s.remove != s.add.is_some() {
            let insert = s.add.is_some();
            move_edits(&mut self.inline, i, insert, 1);
            move_edits(&mut self.edits, i, insert, 1);
            move_edits(&mut self.style_edits, i, insert, 1);
            move_edits(&mut self.alignments, i, insert, 1);
        }
        if let Some(f) = &s.add {
            self.clauses.origins.insert(i, f.origin);
            if let Some(ops) = &f.edits.inline {
                self.inline.insert(i, ops.clone());
            }
            if let Some(t) = &f.edits.text {
                self.edits.insert(i, t.clone());
            }
            if let Some(style) = &f.edits.style {
                self.style_edits.insert(i, style.clone());
            }
            if let Some(a) = f.edits.alignment {
                self.alignments.insert(i, a);
            }
        }
        let base = s
            .add
            .as_ref()
            .or(removed.as_ref())
            .expect("nonempty clause operation")
            .origin
            .base();
        let origins = &self.clauses.origins;
        let start = origins.partition_point(|o| o.base() < base);
        let end = origins.partition_point(|o| o.base() <= base);
        let mut slot = ClauseSlot {
            removed: true,
            blanks: vec![],
        };
        for o in &origins[start..end] {
            match o {
                Origin::Original(_) => slot.removed = false,
                Origin::Row(_) => unreachable!("body and table origins are distinct"),
                Origin::Blank(_) => slot.blanks.push(true),
                Origin::Sibling(_) => slot.blanks.push(false),
            }
        }
        if slot.removed || !slot.blanks.is_empty() {
            self.clauses.slots.insert(base, slot);
        } else {
            self.clauses.slots.remove(&base);
        }
        self.refresh_list_labels();
        let focus = if s.add.is_some() {
            i
        } else {
            let preferred = if s.deletion { i } else { i.saturating_sub(1) };
            (preferred..self.paragraphs.len())
                .chain((0..preferred).rev())
                .find(|&j| self.clause_focusable(j))
                .unwrap_or(preferred.min(self.paragraphs.len() - 1))
        };
        Ok((
            focus,
            Splice {
                index: i,
                offset: s.offset,
                remove: s.add.is_some(),
                add: removed,
                deletion: s.deletion,
            },
        ))
    }
    pub(super) fn replace_clause_body(&mut self, xml: String) -> io::Result<()> {
        let parsed = paragraphs(&xml, false, false, &|| Ok(()))?;
        self.text_changes = parsed.text_changes;
        self.xml = xml.into();
        self.paragraphs = parsed.paragraphs;
        self.sections = parsed.sections;
        self.grids = parsed.grids;
        self.rows = parsed.rows;
        // Structural changes alter paragraph indexes used by search and replacement history.
        self.identity = Arc::new(());
        self.text_version += 1;
        Ok(())
    }
    pub(super) fn restore_clauses(
        &mut self,
        legacy: BTreeSet<usize>,
        mut slots: BTreeMap<usize, ClauseSlot>,
    ) -> io::Result<()> {
        if !legacy.is_empty() && !slots.is_empty() {
            return Err(invalid(crate::i18n::tr("草稿段落结构重复")));
        }
        for (prior, at) in legacy.into_iter().enumerate() {
            let i = at
                .checked_sub(prior + 1)
                .ok_or_else(|| invalid(crate::i18n::tr("草稿中的新增段落位置无效")))?;
            slots.entry(i).or_default().blanks.push(false);
        }
        if slots.is_empty() {
            return Ok(());
        }
        let mut restored = 0;
        let mut xml = String::new();
        let mut copied = 0;
        let mut origins = Vec::with_capacity(self.paragraphs.len());
        for (i, p) in self.paragraphs.iter().enumerate() {
            let origin = self.origin(i);
            if let Origin::Original(base) = origin
                && let Some(slot) = slots.get(&base)
            {
                restored += 1;
                if slot.removed && !self.can_delete_clause(i)
                    || !slot.blanks.is_empty() && !self.can_insert_clause_after(i)
                {
                    return Err(invalid(crate::i18n::tr("草稿包含无法安全修改的段落")));
                }
                xml.push_str(&self.xml[copied..p.span.start]);
                if !slot.removed {
                    xml.push_str(&self.xml[p.span.clone()]);
                    origins.push(origin);
                }
                for &blank in &slot.blanks {
                    xml.push_str(&p.sibling_xml(blank));
                    origins.push(if blank {
                        Origin::Blank(base)
                    } else {
                        Origin::Sibling(base)
                    });
                }
                copied = p.span.end;
            } else {
                origins.push(origin);
            }
        }
        if origins.is_empty() || restored != slots.len() {
            return Err(invalid(crate::i18n::tr("草稿段落位置无效")));
        }
        xml.push_str(&self.xml[copied..]);
        self.replace_clause_body(xml)?;
        self.refresh_list_labels();
        self.clauses.origins = origins;
        self.clauses.slots = slots;
        Ok(())
    }
}
