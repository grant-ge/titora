//! Change physical column visibility while preserving widths, styles and outline metadata.
use super::{CellRange, Workbook, attr, input_style::index, invalid, sparse, spreadsheet};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
};
use std::{collections::BTreeMap, io};

pub(super) type Columns = BTreeMap<usize, bool>;

impl Workbook {
    pub fn set_columns_hidden(
        &mut self,
        sheet: usize,
        selection: CellRange,
        hidden: bool,
    ) -> io::Result<bool> {
        if self.protected || self.load(sheet)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        let visible = self.visibility(sheet)?.columns;
        let first = selection.top_left().1;
        let last = selection.bottom_right().1;
        let existing = self.column_edits.get(&sheet);
        let changes: Vec<_> = (first..=last)
            .filter(|&col| visible.contains(col) == hidden)
            .map(|col| {
                // An edited boolean toggled again returns to its original XML definition.
                let differs_from_file = !existing.is_some_and(|m| m.contains_key(&col));
                (col, differs_from_file.then_some(hidden))
            })
            .collect();
        if changes.is_empty() {
            return Ok(false);
        }
        if hidden && changes.len() == visible.count_through(Self::MAX_COLUMNS) {
            return Err(invalid(crate::i18n::tr("请保留至少一列可见列")));
        }
        // Validate the entire change before making it available to the grid or history.
        let mut next = self.column_edits.get(&sheet).cloned().unwrap_or_default();
        for &(col, value) in &changes {
            match value {
                Some(hidden) => {
                    next.insert(col, hidden);
                }
                None => {
                    next.remove(&col);
                }
            }
        }
        if !next.is_empty() {
            rewrite(&self.package.read_xml(&self.sheets[sheet].part)?, &next)?;
        }
        self.commit_columns(sheet, selection, changes);
        Ok(true)
    }
}

fn append_run(
    out: &mut String,
    source: &BytesStart<'_>,
    first: usize,
    last: usize,
    hidden: Option<bool>,
    default_zero: bool,
) -> io::Result<()> {
    let mut tag = source.to_owned();
    tag.clear_attributes();
    let width = attr(source, b"width")?;
    let reset_width = hidden == Some(false)
        && width
            .as_ref()
            .map_or(default_zero, |w| w.parse::<f64>() == Ok(0.));
    for attr in source.attributes() {
        let attr = attr.map_err(invalid)?;
        match attr.key.as_ref() {
            b"min" | b"max" => continue,
            b"hidden" if hidden.is_some() => continue,
            b"width" | b"customWidth" if reset_width => continue,
            _ => tag.push_attribute(attr),
        }
    }
    tag.push_attribute(("min", first.to_string().as_str()));
    tag.push_attribute(("max", last.to_string().as_str()));
    if hidden == Some(true) {
        tag.push_attribute(("hidden", "1"));
    }
    if reset_width {
        // Fall back to the sheet default unless that would also be invisible.
        if default_zero {
            tag.push_attribute(("width", "8.43"));
            tag.push_attribute(("customWidth", "1"));
        }
    }
    out.push('<');
    out.push_str(std::str::from_utf8(&tag).map_err(invalid)?);
    out.push_str("/>");
    Ok(())
}

fn emit(
    out: &mut String,
    source: &BytesStart<'_>,
    edits: &Columns,
    first: usize,
    last: usize,
    default_zero: bool,
    existing: bool,
) -> io::Result<()> {
    let mut start = first;
    for (&col, &hidden) in edits.range(first..=last) {
        if col < start {
            continue;
        }
        if existing && start < col {
            append_run(out, source, start, col - 1, None, default_zero)?;
        }
        let mut end = col;
        while end < last && edits.get(&(end + 1)) == Some(&hidden) {
            end += 1;
        }
        append_run(out, source, col, end, Some(hidden), default_zero)?;
        start = end + 1;
    }
    if existing && start <= last {
        append_run(out, source, start, last, None, default_zero)?;
    }
    Ok(())
}

pub(super) fn rewrite(xml: &str, edits: &Columns) -> io::Result<String> {
    if edits
        .keys()
        .any(|n| !(1..=Workbook::MAX_COLUMNS).contains(n))
    {
        return Err(invalid(crate::i18n::tr("列号超出工作表范围")));
    }
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0;
    let mut default_zero = false;
    let mut default_prefix = String::new();
    let mut container = None;
    let mut inside_cols = false;
    let mut prev = 0;
    let mut at = 0;
    let mut out = String::new();
    loop {
        let start = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let known = spreadsheet(&ns);
        let empty = matches!(event, Event::Empty(_));
        let end = reader.buffer_position() as usize;
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let local = e.local_name();
                let name = if known { local.as_ref() } else { b"?" };
                match (depth, name) {
                    (0, b"worksheet") => default_prefix = sparse::prefix(&e)?,
                    (1, b"sheetFormatPr") => {
                        default_zero = attr(&e, b"defaultColWidth")?
                            .is_some_and(|v| v.parse::<f64>() == Ok(0.))
                    }
                    (1, b"cols") if container.is_some() => {
                        return Err(invalid(crate::i18n::tr("工作表含重复列定义")));
                    }
                    (1, b"cols") => {
                        let p = sparse::prefix(&e)?;
                        if empty {
                            out.push_str(&xml[at..end - 2]);
                            out.push('>');
                            emit(
                                &mut out,
                                &BytesStart::new(format!("{p}col")),
                                edits,
                                1,
                                Workbook::MAX_COLUMNS,
                                default_zero,
                                false,
                            )?;
                            out.push_str(&format!("</{p}cols>"));
                            at = end;
                        }
                        inside_cols = !empty;
                        container = Some(p);
                    }
                    (2, b"col") if inside_cols => {
                        let first = index(&e, b"min")?.unwrap_or(0);
                        let last = index(&e, b"max")?.unwrap_or(0);
                        if first <= prev || last < first || last > Workbook::MAX_COLUMNS {
                            return Err(invalid(crate::i18n::tr("列定义顺序或范围无效")));
                        }
                        out.push_str(&xml[at..start]);
                        if first > prev + 1 {
                            let col =
                                BytesStart::new(format!("{}col", container.as_ref().unwrap()));
                            emit(
                                &mut out,
                                &col,
                                edits,
                                prev + 1,
                                first - 1,
                                default_zero,
                                false,
                            )?;
                        }
                        let finish = if empty {
                            end
                        } else {
                            reader.read_to_end(e.name()).map_err(invalid)?;
                            reader.buffer_position() as usize
                        };
                        if edits.range(first..=last).next().is_some() {
                            if !empty && !xml[end..finish].trim_start().starts_with("</") {
                                return Err(invalid(crate::i18n::tr(
                                    "所选列含扩展内容，无法改写列定义",
                                )));
                            }
                            emit(&mut out, &e, edits, first, last, default_zero, true)?;
                        } else {
                            out.push_str(&xml[start..finish]);
                        }
                        at = finish;
                        prev = last;
                        continue;
                    }
                    (1, b"sheetData") => {
                        if container.is_none() {
                            out.push_str(&xml[at..start]);
                            let p = &default_prefix;
                            out.push_str(&format!("<{p}cols>"));
                            emit(
                                &mut out,
                                &BytesStart::new(format!("{p}col")),
                                edits,
                                1,
                                Workbook::MAX_COLUMNS,
                                default_zero,
                                false,
                            )?;
                            out.push_str(&format!("</{p}cols>"));
                            at = start;
                        }
                        out.push_str(&xml[at..]);
                        return Ok(out);
                    }
                    _ => {}
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(e) => {
                depth -= 1;
                if depth == 1 && known && e.local_name().as_ref() == b"cols" {
                    inside_cols = false;
                    if prev == Workbook::MAX_COLUMNS {
                        continue;
                    }
                    let p = container
                        .as_ref()
                        .ok_or_else(|| invalid(crate::i18n::tr("缺少列定义")))?;
                    out.push_str(&xml[at..start]);
                    emit(
                        &mut out,
                        &BytesStart::new(format!("{p}col")),
                        edits,
                        prev + 1,
                        Workbook::MAX_COLUMNS,
                        default_zero,
                        false,
                    )?;
                    at = start;
                }
            }
            Event::Eof => return Err(invalid(crate::i18n::tr("缺少工作表数据"))),
            _ => {}
        }
    }
}

/// Split a width/style run around the new field. A uniform trailing run may
/// still end at XFD; a lone displaced XFD definition would lose its settings.
pub(super) fn edit_definition(
    reader: &mut NsReader<&[u8]>,
    xml: &str,
    e: &BytesStart<'_>,
    empty: bool,
    edit: super::structure::AxisEdit,
) -> io::Result<Option<String>> {
    let at = edit.first();
    let first = index(e, b"min")?.unwrap_or(0);
    let last = index(e, b"max")?.unwrap_or(0);
    if first == 0 || last < first || last > Workbook::MAX_COLUMNS {
        return Err(invalid(crate::i18n::tr("列定义范围无效")));
    }
    if last < at {
        Ok(None)
    } else {
        if !edit.deleting() && first.max(at) == Workbook::MAX_COLUMNS {
            return Err(invalid(crate::i18n::tr("插列会挤出 XFD 列的列设置")));
        }
        if !empty {
            let body = reader.read_to_end(e.name()).map_err(invalid)?;
            if !xml[body.start as usize..body.end as usize]
                .trim()
                .is_empty()
            {
                return Err(invalid(crate::i18n::tr("受影响的列定义含扩展内容")));
            }
        }
        let mut runs = String::new();
        if edit.deleting() {
            if let Some((start, end)) = edit.interval(first, last)? {
                append_run(&mut runs, e, start, end, None, false)?;
            }
            return Ok(Some(runs));
        }
        if first < at {
            append_run(&mut runs, e, first, at - 1, None, false)?;
        }
        append_run(
            &mut runs,
            e,
            first.max(at) + 1,
            (last + 1).min(Workbook::MAX_COLUMNS),
            None,
            false,
        )?;
        Ok(Some(runs))
    }
}
