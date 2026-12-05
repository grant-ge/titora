//! Write inline strings and insert sparse cells in document order, retaining original XML outside touched tags.
use super::{CellValue, Edit, Sheet, Workbook, address, attr, formula, invalid, spreadsheet};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
};
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write,
    io,
};

struct Entry<'a> {
    addr: &'a str,
    column: usize,
    style: Option<usize>,
    value: &'a Edit,
}
type Row<'a> = VecDeque<Entry<'a>>;
type Rows<'a> = BTreeMap<usize, Row<'a>>;

pub(super) fn prefix(tag: &BytesStart<'_>) -> io::Result<String> {
    tag.name()
        .prefix()
        .map(|p| {
            std::str::from_utf8(p.as_ref())
                .map(|s| format!("{s}:"))
                .map_err(invalid)
        })
        .transpose()
        .map(Option::unwrap_or_default)
}
fn cells_before(out: &mut String, cells: &mut Row<'_>, before: usize, p: &str) {
    while let Some(e) = cells.pop_front_if(|e| e.column < before) {
        let (kind, content) = match e.value {
            Edit::Blank { .. } if e.style.is_none() => continue,
            Edit::Blank { .. } => ("", String::new()),
            Edit::Formula { expression } => (
                "",
                format!(
                    "<{p}f>{}</{p}f>",
                    quick_xml::escape::escape(super::formula::spelling(expression, true))
                ),
            ),
            Edit::Number(n) => ("", format!("<{p}v>{n}</{p}v>")),
            Edit::Text { text, .. } => (r#" t="inlineStr""#, super::text::plain(text, p, "is")),
        };
        write!(out, r#"<{p}c r="{}""#, e.addr).unwrap();
        if let Some(style) = e.style {
            write!(out, r#" s="{style}""#).unwrap();
        }
        write!(out, "{kind}>{content}</{p}c>").unwrap();
    }
}
fn rows_before(out: &mut String, rows: &mut Rows<'_>, before: usize, p: &str) {
    while rows.first_key_value().is_some_and(|(&n, _)| n < before) {
        let (n, mut cells) = rows.pop_first().unwrap();
        write!(out, r#"<{p}row r="{n}">"#).unwrap();
        cells_before(out, &mut cells, usize::MAX, p);
        write!(out, "</{p}row>").unwrap();
    }
}
pub(super) fn tag_with_attribute(
    e: &BytesStart<'_>,
    key: &str,
    value: Option<&str>,
    empty: bool,
) -> io::Result<String> {
    rewrite_tag(e, &[key], value.map(|v| (key, v)), empty)
}
pub(super) fn rewrite_tag<'a>(
    e: &BytesStart<'_>,
    remove: &[&str],
    add: impl IntoIterator<Item = (&'a str, &'a str)>,
    empty: bool,
) -> io::Result<String> {
    let mut tag = e.to_owned();
    tag.clear_attributes();
    for a in e.attributes() {
        let a = a.map_err(invalid)?;
        if !remove.iter().any(|key| a.key.as_ref() == key.as_bytes()) {
            let key = std::str::from_utf8(a.key.as_ref()).map_err(invalid)?;
            let value = a.unescape_value().map_err(invalid)?;
            tag.push_attribute((key, value.as_ref()));
        }
    }
    for attribute in add {
        tag.push_attribute(attribute);
    }
    Ok(format!(
        "<{}{}>",
        std::str::from_utf8(&tag).map_err(invalid)?,
        if empty { "/" } else { "" }
    ))
}
pub(super) fn column_letters(mut col: usize) -> String {
    let mut letters = Vec::new();
    while col > 0 {
        col -= 1;
        letters.push(b'A' + (col % 26) as u8);
        col /= 26;
    }
    letters.reverse();
    String::from_utf8(letters).unwrap()
}
pub(super) fn ref_at(col: usize, row: usize) -> String {
    format!("{}{row}", column_letters(col))
}

pub(super) fn insert(
    xml: &str,
    sheet: &Sheet,
    edits: &BTreeMap<String, Edit>,
) -> io::Result<Option<String>> {
    let entries = edits.iter().map(|(addr, edit)| {
        let style = sheet.styles.at(addr);
        (addr, edit, (style != 0).then_some(style))
    });
    write_cells(xml, sheet, entries, false)
}

pub(super) fn write_cells<'a>(
    xml: &str,
    sheet: &Sheet,
    edits: impl IntoIterator<Item = (&'a String, &'a Edit, Option<usize>)>,
    replace_values: bool,
) -> io::Result<Option<String>> {
    let mut rows = Rows::new();
    let mut lo = (usize::MAX, usize::MAX);
    let mut hi = (0, 0);
    let mut grows_extent = false;
    for (addr, value, style) in edits {
        let original = sheet.cells.get(addr);
        if !replace_values {
            match value {
                Edit::Blank { .. } if original.is_none() => continue,
                Edit::Text {
                    shared: Some(_), ..
                } => continue,
                Edit::Formula { .. }
                    if original.is_some_and(|c| matches!(c.value, CellValue::Formula { .. })) =>
                {
                    continue;
                }
                Edit::Number(_) if original.is_some_and(|c| c.value != CellValue::Blank) => {
                    continue;
                }
                _ => {}
            }
        }
        grows_extent |= original.is_none();
        let (col, row) = formula::coordinates(addr);
        rows.entry(row).or_default().push_back(Entry {
            addr,
            column: col,
            style,
            value,
        });
        lo = (lo.0.min(col), lo.1.min(row));
        hi = (hi.0.max(col), hi.1.max(row));
    }
    if rows.is_empty() {
        return Ok(None);
    }
    // Some producers leave the declared dimension at A1 even when stored cells extend beyond it.
    for addr in sheet.cells.keys() {
        let (col, row) = formula::coordinates(addr);
        lo = (lo.0.min(col), lo.1.min(row));
        hi = (hi.0.max(col), hi.1.max(row));
    }
    for cells in rows.values_mut() {
        cells.make_contiguous().sort_by_key(|c| c.column);
    }
    let mut out = String::with_capacity(xml.len());
    let mut r = NsReader::from_str(xml);
    let mut path = Vec::<Vec<u8>>::new();
    let mut row_cells = Row::new();
    let mut previous_row = 0;
    let mut previous_col = 0;
    let mut row_prefix = String::new();
    let mut data_prefix = String::new();
    loop {
        let start = r.buffer_position() as usize;
        let (ns, ev) = r.read_resolved_event().map_err(invalid)?;
        let valid = spreadsheet(&ns);
        let end = r.buffer_position() as usize;
        let raw = &xml[start..end];
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                let local = e.local_name();
                let tag = if valid { local.as_ref() } else { b"?" };
                let parent = path.last().map(Vec::as_slice);
                match (parent, tag) {
                    (Some(b"worksheet"), b"dimension") if grows_extent && path.len() == 1 => {
                        let bounds = attr(&e, b"ref")?
                            .ok_or_else(|| invalid(crate::i18n::tr("缺少已用范围")))?;
                        let (from, to) = bounds.split_once(':').unwrap_or((&bounds, &bounds));
                        for point in [from, to]
                            .into_iter()
                            .filter(|_| bounds != "A1" || !sheet.cells.is_empty())
                        {
                            let (row, col) = Workbook::cell_position(point)?;
                            lo = (lo.0.min(col), lo.1.min(row));
                            hi = (hi.0.max(col), hi.1.max(row));
                        }
                        let new_ref = format!("{}:{}", ref_at(lo.0, lo.1), ref_at(hi.0, hi.1));
                        out.push_str(&tag_with_attribute(&e, "ref", Some(&new_ref), empty)?);
                    }
                    (Some(b"worksheet"), b"sheetData") if path.len() == 1 => {
                        data_prefix = prefix(&e)?;
                        if empty {
                            out.push_str(raw.strip_suffix("/>").unwrap());
                            out.push('>');
                            rows_before(&mut out, &mut rows, usize::MAX, &data_prefix);
                            write!(out, "</{data_prefix}sheetData>").unwrap();
                        } else {
                            out.push_str(raw);
                        }
                    }
                    (Some(b"sheetData"), b"row") if path.len() == 2 => {
                        let n = attr(&e, b"r")?
                            .map(|s| s.parse::<usize>().map_err(invalid))
                            .transpose()?
                            .unwrap_or(previous_row + 1);
                        if n <= previous_row || n > Workbook::MAX_ROWS {
                            return Err(invalid(crate::i18n::tr("工作表行顺序无效")));
                        }
                        previous_row = n;
                        previous_col = 0;
                        row_prefix = prefix(&e)?;
                        rows_before(&mut out, &mut rows, n, &data_prefix);
                        row_cells = rows.remove(&n).unwrap_or_default();
                        let expand = empty && !row_cells.is_empty();
                        // spans is an optional optimization shared by blocks of 16 rows.
                        if expand
                            || (grows_extent
                                && e.try_get_attribute("spans").map_err(invalid)?.is_some())
                        {
                            out.push_str(&tag_with_attribute(&e, "spans", None, empty && !expand)?);
                        } else {
                            out.push_str(raw);
                        }
                        if expand {
                            cells_before(&mut out, &mut row_cells, usize::MAX, &row_prefix);
                            write!(out, "</{row_prefix}row>").unwrap();
                        }
                    }
                    (Some(b"row"), b"c") if path.len() == 3 && path[1] == b"sheetData" => {
                        let addr = address(
                            &attr(&e, b"r")?
                                .ok_or_else(|| invalid(crate::i18n::tr("缺少单元格坐标")))?,
                        )?;
                        let (col, row) = formula::coordinates(&addr);
                        if row != previous_row || col <= previous_col {
                            return Err(invalid(crate::i18n::tr("单元格顺序无效")));
                        }
                        previous_col = col;
                        cells_before(&mut out, &mut row_cells, col, &row_prefix);
                        if let Some(edit) = row_cells.pop_front_if(|e| e.column == col) {
                            let p = prefix(&e)?;
                            let original = sheet
                                .cells
                                .get(&addr)
                                .ok_or_else(|| invalid(crate::i18n::tr("找不到原单元格")))?;
                            let kind = matches!(edit.value, Edit::Text { .. })
                                .then_some(("t", "inlineStr"));
                            if replace_values {
                                let style = edit.style.map(|id| id.to_string());
                                let attributes =
                                    kind.into_iter().chain(style.as_deref().map(|s| ("s", s)));
                                out.push_str(&rewrite_tag(&e, &["t", "s"], attributes, false)?);
                            } else if matches!(edit.value, Edit::Number(_)) {
                                if empty {
                                    out.push_str(raw.strip_suffix("/>").unwrap());
                                    out.push('>');
                                } else {
                                    out.push_str(raw);
                                }
                            } else {
                                out.push_str(&tag_with_attribute(
                                    &e,
                                    "t",
                                    kind.map(|(_, v)| v),
                                    false,
                                )?);
                            }
                            let content = match edit.value {
                                Edit::Formula { expression } => format!(
                                    "<{p}f>{}</{p}f>",
                                    quick_xml::escape::escape(super::formula::spelling(
                                        expression, true
                                    ))
                                ),
                                Edit::Blank { .. } => String::new(),
                                Edit::Text { text, .. } => {
                                    let before = match &original.value {
                                        CellValue::Text(s) => s.as_str(),
                                        _ => "",
                                    };
                                    original.inline.render(before, text, &p, "is")
                                }
                                Edit::Number(n) => format!("<{p}v>{n}</{p}v>"),
                            };
                            if empty {
                                write!(out, "{content}</{p}c>").unwrap();
                            } else if replace_values {
                                out.push_str(&content);
                                copy_cell_remainder(&mut r, xml, &mut out)?;
                            } else {
                                r.read_to_end(e.name()).map_err(invalid)?;
                                let after = r.buffer_position() as usize;
                                let span = original.cache.clone().unwrap_or(end..end);
                                out.push_str(&xml[end..span.start]);
                                out.push_str(&content);
                                out.push_str(&xml[span.end..after]);
                            }
                            continue;
                        }
                        out.push_str(raw);
                    }
                    (Some(b"row"), b"extLst") if path.len() == 3 && path[1] == b"sheetData" => {
                        cells_before(&mut out, &mut row_cells, usize::MAX, &row_prefix);
                        out.push_str(raw);
                    }
                    _ => out.push_str(raw),
                }
                if !empty {
                    path.push(tag.to_vec());
                }
            }
            Event::End(_) => {
                match (path.len(), path.pop().as_deref()) {
                    (3, Some(b"row")) => {
                        cells_before(&mut out, &mut row_cells, usize::MAX, &row_prefix)
                    }
                    (2, Some(b"sheetData")) => {
                        rows_before(&mut out, &mut rows, usize::MAX, &data_prefix)
                    }
                    _ => {}
                }
                out.push_str(raw);
            }
            Event::Eof => break,
            _ => out.push_str(raw),
        }
    }
    if !rows.is_empty() {
        return Err(invalid(crate::i18n::tr("缺少工作表数据区域")));
    }
    Ok(Some(out))
}

// Keep any unrelated direct children and the original closing tag when replacing a
// sorted cell. An ordinary formula and its cache can be separated in the source.
fn copy_cell_remainder(
    reader: &mut NsReader<&[u8]>,
    xml: &str,
    out: &mut String,
) -> io::Result<()> {
    loop {
        let start = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let known = spreadsheet(&ns);
        let open = matches!(event, Event::Start(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let payload = known && matches!(e.local_name().as_ref(), b"f" | b"is" | b"v");
                if open {
                    reader.read_to_end(e.name()).map_err(invalid)?;
                }
                if payload {
                    continue;
                }
            }
            Event::End(_) => {
                out.push_str(&xml[start..reader.buffer_position() as usize]);
                return Ok(());
            }
            Event::Eof => return Err(invalid(crate::i18n::tr("缺少单元格结束标签"))),
            _ => {}
        }
        out.push_str(&xml[start..reader.buffer_position() as usize]);
    }
}
