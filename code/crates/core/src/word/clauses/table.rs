//! Insert, remove and restore table rows as single structural edits.
use super::*;
use crate::word::rows::{TableRow, blank_row};

pub(super) struct RowChange {
    pub index: usize,
    focus_with_row: usize,
    focus_without_row: usize,
    pub(super) deletion: bool,
    original: bool,
    placeholder: Option<Arc<str>>,
    count: usize,
    base: usize,
    offset: usize,
    xml: Arc<str>,
    edits: Vec<ParagraphEdits>,
    insert: bool,
}

impl RowChange {
    pub(super) fn lengths(&self) -> (usize, usize) {
        let blank = usize::from(self.placeholder.is_some());
        if self.insert {
            (blank, self.count)
        } else {
            (self.count, blank)
        }
    }
}

impl WordDocument {
    fn table_row(&self, paragraph: usize) -> Option<&TableRow> {
        let cell = self.paragraphs.get(paragraph)?.cell?;
        // Blank rows are reconstructed from the base file before inline replay.
        // A changed template must not leak its formatting into an inserted row.
        if self.inline.keys().any(|&p| {
            self.paragraphs[p]
                .cell
                .is_some_and(|c| c.table == cell.table)
        }) {
            return None;
        }
        self.rows.rows.get(&(cell.table, cell.row))
    }
    pub fn can_insert_table_row_after(&self, paragraph: usize) -> bool {
        self.read_only.is_none() && self.table_row(paragraph).is_some()
    }
    pub fn insert_table_row_after(&mut self, paragraph: usize) -> io::Result<usize> {
        let row = self
            .table_row(paragraph)
            .filter(|_| self.read_only.is_none())
            .ok_or_else(|| {
                invalid(crate::i18n::tr(
                    "请选择普通表格行。合并单元格、修订、域和嵌套表格需保留原结构",
                ))
            })?;
        let index = row.paragraphs.end;
        let change = RowChange {
            index,
            focus_with_row: index,
            focus_without_row: paragraph,
            deletion: false,
            original: false,
            placeholder: None,
            count: row.paragraphs.len(),
            base: self.origin(index - 1).base(),
            offset: row.xml.end,
            xml: blank_row(&self.xml[row.xml.clone()])?.into(),
            edits: row
                .paragraphs
                .clone()
                .map(|i| ParagraphEdits {
                    inline: None,
                    style: self.style_edits.get(&i).cloned(),
                    alignment: self.alignments.get(&i).copied(),
                    text: None,
                })
                .collect(),
            insert: true,
        };
        self.commit_change(Change::Row(change))
    }

    pub fn can_delete_table_row(&self, paragraph: usize) -> bool {
        self.can_insert_table_row_after(paragraph)
            && self.paragraphs[paragraph]
                .cell
                .and_then(|c| self.rows.tables.get(&c.table))
                .is_some_and(|table| table.row_count > 1 || table.plain)
    }

    pub fn delete_table_row(&mut self, paragraph: usize) -> io::Result<usize> {
        if !self.can_delete_table_row(paragraph) {
            return Err(invalid(crate::i18n::tr("请选择可安全删除的普通表格行")));
        }
        let cell = self.paragraphs[paragraph].cell.unwrap();
        let row = &self.rows.rows[&(cell.table, cell.row)];
        let table = &self.rows.tables[&cell.table];
        let last = table.row_count == 1;
        let index = row.paragraphs.start;
        let count = row.paragraphs.len();
        let end = row.paragraphs.end;
        let bytes = if last { &table.xml } else { &row.xml };
        let focus = if last {
            index
        } else {
            // Prefer the same column in the following row, or the preceding row
            // at the end of the table. The target index is after deletion.
            table
                .paragraphs
                .clone()
                .filter(|p| !row.paragraphs.contains(p))
                .filter_map(|p| {
                    let c = self.paragraphs[p].cell?;
                    Some((
                        (
                            c.table != cell.table,
                            !self.can_style(p),
                            c.row.abs_diff(cell.row),
                            c.row < cell.row,
                            c.column.abs_diff(cell.column),
                            p,
                        ),
                        p,
                    ))
                })
                .min_by_key(|(key, _)| *key)
                .map(|(_, p)| if p >= end { p - count } else { p })
                .ok_or_else(|| invalid(crate::i18n::tr("相邻表格行没有可选择的段落")))?
        };
        self.commit_change(Change::Row(RowChange {
            index,
            count,
            base: self.origin(end - 1).base(),
            original: matches!(self.origin(end - 1), Origin::Original(_)),
            focus_with_row: paragraph,
            focus_without_row: focus,
            deletion: true,
            offset: bytes.start,
            xml: self.xml[bytes.clone()].into(),
            placeholder: last.then(|| self.paragraphs[end - 1].sibling_xml(true).into()),
            edits: vec![],
            insert: false,
        }))
    }

    pub(super) fn apply_row(&mut self, s: &RowChange) -> io::Result<(usize, RowChange)> {
        let i = s.index;
        let (removed, added) = s.lengths();
        let original_count = self.paragraphs.len();
        let blank = s.placeholder.as_deref().unwrap_or("");
        let (before, after) = if s.insert {
            (blank, s.xml.as_ref())
        } else {
            (s.xml.as_ref(), blank)
        };
        let end = s
            .offset
            .checked_add(before.len())
            .ok_or_else(|| invalid(crate::i18n::tr("表格位置无效")))?;
        if self.xml.get(s.offset..end) != Some(before) || i + removed > original_count {
            return Err(invalid(crate::i18n::tr("表格内容或位置已变化")));
        }
        let mut xml = self.xml.to_string();
        xml.replace_range(s.offset..end, after);
        self.replace_clause_body(xml)?;
        if self.clauses.origins.is_empty() {
            self.clauses.origins = (0..original_count).map(Origin::Original).collect();
        }
        let origins = if s.insert && s.original {
            (s.base + 1 - s.count..=s.base)
                .map(Origin::Original)
                .collect::<Vec<_>>()
        } else if s.insert {
            vec![Origin::Row(s.base); added]
        } else {
            vec![Origin::Original(s.base); added]
        };
        self.clauses.origins.splice(i..i + removed, origins);
        if s.original {
            if s.insert {
                self.clauses.deleted_rows.remove(&s.base);
            } else {
                self.clauses.deleted_rows.insert(s.base);
            }
        } else {
            let pos = self
                .clauses
                .row_anchors
                .partition_point(|base| *base < s.base);
            if s.insert {
                self.clauses.row_anchors.insert(pos, s.base);
            } else {
                self.clauses.row_anchors.remove(pos);
            }
        }
        if s.placeholder.is_some() {
            if s.insert {
                self.clauses.empty_tables.remove(&s.base);
            } else {
                self.clauses.empty_tables.insert(s.base);
            }
        }
        let edits = (i..i + removed)
            .map(|p| ParagraphEdits {
                inline: self.inline.remove(&p),
                text: self.edits.remove(&p),
                style: self.style_edits.remove(&p),
                alignment: self.alignments.remove(&p),
            })
            .collect();
        if added != removed {
            let delta = added.abs_diff(removed);
            move_edits(&mut self.inline, i, added > removed, delta);
            move_edits(&mut self.edits, i, added > removed, delta);
            move_edits(&mut self.style_edits, i, added > removed, delta);
            move_edits(&mut self.alignments, i, added > removed, delta);
        }
        for (n, edits) in s.edits.iter().enumerate() {
            if let Some(ops) = &edits.inline {
                self.inline.insert(i + n, ops.clone());
            }
            if let Some(text) = &edits.text {
                self.edits.insert(i + n, text.clone());
            }
            if let Some(style) = &edits.style {
                self.style_edits.insert(i + n, style.clone());
            }
            if let Some(align) = edits.alignment {
                self.alignments.insert(i + n, align);
            }
        }
        self.refresh_list_labels();
        Ok((
            if s.insert {
                s.focus_with_row
            } else {
                s.focus_without_row
            },
            RowChange {
                xml: s.xml.clone(),
                placeholder: s.placeholder.clone(),
                insert: !s.insert,
                edits,
                ..*s
            },
        ))
    }

    /// Rebuild table edits in source order before applying body clauses and final text edits.
    pub(in crate::word) fn restore_table_rows(
        &mut self,
        anchors: Vec<usize>,
        deleted: BTreeSet<usize>,
        empty: BTreeSet<usize>,
    ) -> io::Result<()> {
        if anchors.is_empty() && deleted.is_empty() && empty.is_empty() {
            return Ok(());
        }
        if self.read_only.is_some() || !anchors.is_sorted() {
            return Err(invalid(crate::i18n::tr("表格行草稿无效")));
        }
        let mut added = anchors.iter().copied().peekable();
        let mut xml = String::new();
        let mut origins = Vec::new();
        let (mut byte, mut paragraph) = (0, 0);
        let (mut removed_rows, mut removed_tables) = (0, 0);
        for (&id, table) in &self.rows.tables {
            let replaced = empty.range(table.paragraphs.clone()).next().copied();
            let mut remaining = table.row_count;
            for (_, row) in self.rows.rows.range((id, 0)..=(id, usize::MAX)) {
                let end = row.paragraphs.end;
                let base = end - 1;
                let remove = deleted.contains(&base);
                if remove {
                    removed_rows += 1;
                    remaining -= 1;
                }
                if replaced.is_some() {
                    continue;
                }
                if !remove && added.peek() != Some(&base) {
                    continue;
                }
                let copy = if remove { row.xml.start } else { row.xml.end };
                xml.push_str(&self.xml[byte..copy]);
                let until = if remove { row.paragraphs.start } else { end };
                origins.extend((paragraph..until).map(Origin::Original));
                if added.peek() == Some(&base) {
                    let blank = blank_row(&self.xml[row.xml.clone()])?;
                    while added.next_if_eq(&base).is_some() {
                        xml.try_reserve(blank.len()).map_err(invalid)?;
                        xml.push_str(&blank);
                        origins
                            .extend(std::iter::repeat_n(Origin::Row(base), row.paragraphs.len()));
                        remaining += 1;
                    }
                }
                byte = row.xml.end;
                paragraph = end;
            }
            if let Some(base) = replaced {
                if !table.plain || !deleted.contains(&base) || remaining != 0 {
                    return Err(invalid(crate::i18n::tr("草稿无法安全移除整张表格")));
                }
                xml.push_str(&self.xml[byte..table.xml.start]);
                xml.push_str(&self.paragraphs[base].sibling_xml(true));
                origins.extend((paragraph..table.paragraphs.start).map(Origin::Original));
                origins.push(Origin::Original(base));
                byte = table.xml.end;
                paragraph = table.paragraphs.end;
                removed_tables += 1;
            } else if remaining == 0 && table.row_count != 0 {
                return Err(invalid(crate::i18n::tr("草稿没有为最后一行保留输入位置")));
            }
        }
        if added.next().is_some() || removed_rows != deleted.len() || removed_tables != empty.len()
        {
            return Err(invalid(crate::i18n::tr("草稿包含无法重建的表格行")));
        }
        xml.push_str(&self.xml[byte..]);
        origins.extend((paragraph..self.paragraphs.len()).map(Origin::Original));
        self.replace_clause_body(xml)?;
        self.clauses.origins = origins;
        self.clauses.row_anchors = anchors;
        self.clauses.deleted_rows = deleted;
        self.clauses.empty_tables = empty;
        self.refresh_list_labels();
        Ok(())
    }
}
