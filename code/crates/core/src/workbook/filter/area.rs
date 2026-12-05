//! Worksheet AutoFilter ranges and their sheet-local Excel names.
use super::{CellRange, Edit, Layout, Workbook, attr, invalid, sparse, spreadsheet};
use quick_xml::{NsReader, events::Event};
use std::{borrow::Cow, io, ops::Range};

pub(super) fn validate_range(range: CellRange) -> io::Result<()> {
    if range.top_left().0 == range.bottom_right().0 {
        return Err(invalid(crate::i18n::tr(
            "请选择包含表头和至少一行明细的区域，例如 A1:D6",
        )));
    }
    Ok(())
}

impl Layout {
    fn area_element(&self, range: CellRange) -> io::Result<String> {
        if self.filter.is_some() {
            return Err(invalid(crate::i18n::tr("工作表已有筛选区域")));
        }
        if self.tables || self.default_hidden {
            return Err(invalid(crate::i18n::tr(
                "含结构化表或默认隐藏行的工作表暂不支持建立普通筛选区域",
            )));
        }
        let p = &self.root.as_ref().unwrap().prefix;
        Ok(format!(r#"<{p}autoFilter ref="{range}"/>"#))
    }
}

impl Edit {
    pub(in crate::workbook) fn changes_row_visibility(&self) -> bool {
        self.filter.is_some() || !self.rows.is_empty()
    }

    pub(super) fn base_xml<'a>(&self, xml: &'a str) -> io::Result<Cow<'a, str>> {
        let mut xml = if self.rows.is_empty() {
            Cow::Borrowed(xml)
        } else {
            Cow::Owned(self.rows.rewrite(xml)?)
        };
        if let Some(bands) = &self.table_manual {
            xml = Cow::Owned(bands.write_marker(&xml)?);
        }
        if let Some(range) = self.created_range {
            let layout = Layout::scan(&xml, false)?;
            let element = layout.area_element(range)?;
            xml.to_mut().insert_str(layout.area_insert, &element);
        }
        Ok(xml)
    }
}

impl Workbook {
    pub(super) fn filter_source(&self, index: usize) -> io::Result<String> {
        let xml = self.package.read_xml(&self.sheets[index].part)?;
        if let Some(edit) = self.filters.get(&index)
            && edit.created_range.is_some()
        {
            return Ok(edit.base_xml(&xml)?.into_owned());
        }
        Ok(xml)
    }

    /// The first physical row is the header. Creating the range leaves all rows as they are.
    pub fn create_filter_area(&mut self, index: usize, range: CellRange) -> io::Result<bool> {
        validate_range(range)?;
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        if let Some(existing) = self.visibility(index)?.filter {
            if existing == range {
                return Ok(false);
            }
            return Err(invalid(crate::ui_format!(
                "工作表已有筛选区域 {existing}",
                "Sheet already has filter range {existing}"
            )));
        }
        // Validate both OOXML parts before recording a single undoable command.
        let xml = self.package.read_xml(&self.sheets[index].part)?;
        Layout::scan(&xml, false)?.area_element(range)?;
        filter_name_patch(&self.main_xml, index, &self.sheets[index].name, range)?;
        let mut edit = self
            .filters
            .get(&index)
            .map_or_else(Edit::default, |e| e.as_ref().clone());
        edit.created_range = Some(range);
        self.commit_filter(index, range, edit);
        Ok(true)
    }
}

fn absolute((row, col): (usize, usize)) -> String {
    format!("${}${row}", sparse::column_letters(col))
}

pub(in crate::workbook) fn filter_name_patch(
    xml: &str,
    index: usize,
    sheet: &str,
    range: CellRange,
) -> io::Result<(Range<usize>, String)> {
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0;
    let mut names_at = None;
    let mut names_prefix = String::new();
    let mut empty_names = false;
    let mut root_prefix = String::new();
    let mut after = None;
    let mut previous_part = false;
    loop {
        let at = reader.buffer_position() as usize;
        let (ns, ev) = reader.read_resolved_event().map_err(invalid)?;
        let known = spreadsheet(&ns);
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                match (depth, known, e.local_name().as_ref()) {
                    (0, true, b"workbook") => root_prefix = sparse::prefix(&e)?,
                    (1, true, b"sheets" | b"functionGroups" | b"externalReferences") => {
                        if empty {
                            after = Some(reader.buffer_position() as usize);
                        } else {
                            previous_part = true;
                        }
                    }
                    (1, true, b"definedNames") => {
                        names_prefix = sparse::prefix(&e)?;
                        empty_names = empty;
                        names_at = Some(reader.buffer_position() as usize);
                        if empty {
                            break;
                        }
                    }
                    (2, true, b"definedName")
                        if names_at.is_some()
                            && attr(&e, b"name")?.is_some_and(|s| {
                                s.eq_ignore_ascii_case("_xlnm._FilterDatabase")
                            })
                            && attr(&e, b"localSheetId")?.and_then(|s| s.parse::<usize>().ok())
                                == Some(index) =>
                    {
                        return Err(invalid(crate::i18n::tr(
                            "工作簿已有此表的筛选名称，请先在 Excel 中核对此区域",
                        )));
                    }
                    _ => {}
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth -= 1;
                if names_at.is_some() && depth == 1 {
                    names_at = Some(at);
                    break;
                }
                if depth == 1 && previous_part {
                    after = Some(reader.buffer_position() as usize);
                    previous_part = false;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let p = if names_at.is_some() {
        &names_prefix
    } else {
        &root_prefix
    };
    let formula = format!(
        "'{}'!{}:{}",
        sheet.replace('\'', "''"),
        absolute(range.top_left()),
        absolute(range.bottom_right())
    );
    let value = quick_xml::escape::escape(formula);
    let name = format!(
        r#"<{p}definedName name="_xlnm._FilterDatabase" localSheetId="{index}" hidden="1">{value}</{p}definedName>"#
    );
    if let Some(at) = names_at {
        return if empty_names {
            Ok((at - 2..at, format!(">{name}</{p}definedNames>")))
        } else {
            Ok((at..at, name))
        };
    }
    let at = after.ok_or_else(|| invalid(crate::i18n::tr("工作簿缺少工作表目录")))?;
    Ok((at..at, format!("<{p}definedNames>{name}</{p}definedNames>")))
}
