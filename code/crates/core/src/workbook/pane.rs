//! Modify the primary window's pane and selection without reserializing the worksheet.
use super::{CellRange, FrozenPane, Workbook, attr, invalid, sparse, spreadsheet};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
};
use std::io;

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct PaneEdit {
    pub(super) rows: usize,
    pub(super) columns: usize,
    pub(super) selection: CellRange,
}

impl PaneEdit {
    pub(super) fn frozen(self) -> Option<FrozenPane> {
        (self.rows != 0 || self.columns != 0).then(|| FrozenPane {
            rows: self.rows,
            columns: self.columns,
            first_row: self.rows + 1,
            first_column: self.columns + 1,
        })
    }

    fn children(self, prefix: &str) -> String {
        let (r, c) = self.selection.top_left();
        let range = self.selection;
        let address = sparse::ref_at(c, r);
        let mut out = String::new();
        let mut selection_pane = String::new();
        if let Some(p) = self.frozen() {
            let active = match (
                self.columns > 0 && c > self.columns,
                self.rows > 0 && r > self.rows,
            ) {
                (true, true) => "bottomRight",
                (false, true) => "bottomLeft",
                (true, false) => "topRight",
                _ => "topLeft",
            };
            out.push_str(&format!("<{prefix}pane"));
            if p.columns > 0 {
                out.push_str(&format!(r#" xSplit="{}""#, p.columns));
            }
            if p.rows > 0 {
                out.push_str(&format!(r#" ySplit="{}""#, p.rows));
            }
            let first = sparse::ref_at(p.first_column, p.first_row);
            out.push_str(&format!(
                r#" topLeftCell="{first}" activePane="{active}" state="frozen"/>"#
            ));
            selection_pane = format!(r#" pane="{active}""#);
        }
        out.push_str(&format!(
            r#"<{prefix}selection{selection_pane} activeCell="{address}" sqref="{range}"/>"#
        ));
        out
    }
}

impl Workbook {
    /// Set the frozen band sizes in the primary worksheet view. Zero on both axes clears it.
    pub fn set_frozen_pane(
        &mut self,
        index: usize,
        rows: usize,
        columns: usize,
        selection: CellRange,
    ) -> io::Result<bool> {
        if rows >= Self::MAX_ROWS || columns >= Self::MAX_COLUMNS {
            return Err(invalid(crate::i18n::tr(
                "冻结区必须保留至少一行和一列可滚动单元格",
            )));
        }
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        let counts = |p: Option<FrozenPane>| p.map_or((0, 0), |p| (p.rows, p.columns));
        let original = self.load(index)?;
        let underlying_split = original.has_pane && original.frozen.is_none();
        let baseline_matches = counts(original.frozen) == (rows, columns) && !underlying_split;
        if counts(self.frozen_pane(index)?) == (rows, columns)
            && (!underlying_split || self.panes.contains_key(&index))
        {
            return Ok(false);
        }
        let edit = (!baseline_matches).then_some(PaneEdit {
            rows,
            columns,
            selection,
        });
        self.commit_pane(index, selection, edit);
        Ok(true)
    }
}

fn expand_empty(
    xml: &str,
    end: usize,
    element: &BytesStart<'_>,
    children: &str,
) -> io::Result<String> {
    let mut out = xml.to_owned();
    let tag = element.name();
    let tag = std::str::from_utf8(tag.as_ref()).map_err(invalid)?;
    out.replace_range(end - 2..end, &format!(">{children}</{tag}>"));
    Ok(out)
}

pub(super) fn rewrite(xml: &str, edit: PaneEdit) -> io::Result<String> {
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0;
    let mut root_prefix = String::new();
    let mut views = None;
    let mut primary = None;
    let mut removals = Vec::new();
    loop {
        let start = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let known = spreadsheet(&ns);
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let end = reader.buffer_position() as usize;
                let local = e.local_name();
                let name = if known { local.as_ref() } else { b"?" };
                match (depth, name) {
                    (0, b"worksheet") => root_prefix = sparse::prefix(&e)?,
                    (1, b"sheetViews") => {
                        let p = sparse::prefix(&e)?;
                        let view = format!(
                            r#"<{p}sheetView workbookViewId="0">{}</{p}sheetView>"#,
                            edit.children(&p)
                        );
                        if empty {
                            return expand_empty(xml, end, &e, &view);
                        }
                        views = Some((end, view));
                    }
                    (1, b"sheetPr" | b"dimension") => (),
                    (1, _) if known => {
                        let p = &root_prefix;
                        let mut out = xml.to_owned();
                        let children = edit.children(p);
                        let views = format!(
                            r#"<{p}sheetViews><{p}sheetView workbookViewId="0">{children}</{p}sheetView></{p}sheetViews>"#
                        );
                        out.insert_str(start, &views);
                        return Ok(out);
                    }
                    (2, b"sheetView")
                        if views.is_some()
                            && attr(&e, b"workbookViewId")?
                                .is_none_or(|v| v.parse::<u32>() == Ok(0)) =>
                    {
                        let children = edit.children(&sparse::prefix(&e)?);
                        if empty {
                            return expand_empty(xml, end, &e, &children);
                        }
                        primary = Some((end, children));
                    }
                    (3, b"pane" | b"selection") if primary.is_some() => {
                        if !empty {
                            reader.read_to_end(e.name()).map_err(invalid)?;
                        }
                        removals.push(start..reader.buffer_position() as usize);
                        continue;
                    }
                    _ => (),
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 2
                    && let Some((at, children)) = primary.take()
                {
                    let mut out = xml.to_owned();
                    for span in removals.into_iter().rev() {
                        out.replace_range(span, "");
                    }
                    out.insert_str(at, &children);
                    return Ok(out);
                }
                if depth == 1
                    && let Some((at, view)) = views.take()
                {
                    let mut out = xml.to_owned();
                    out.insert_str(at, &view);
                    return Ok(out);
                }
            }
            Event::Eof => return Err(invalid(crate::i18n::tr("工作表缺少窗格插入位置"))),
            _ => (),
        }
    }
}

/// Sheet views refer to a workbook window by index. Some minimal producers omit bookViews.
pub(super) fn ensure_book_view(xml: &str) -> io::Result<Option<String>> {
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0;
    let mut prefix = String::new();
    let mut book_views = None;
    loop {
        let at = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let known = spreadsheet(&ns);
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                match (depth, known, e.local_name().as_ref()) {
                    (0, true, b"workbook") => prefix = sparse::prefix(&e)?,
                    (1, true, b"bookViews") => {
                        let child = format!("<{}workbookView/>", sparse::prefix(&e)?);
                        let end = reader.buffer_position() as usize;
                        if empty {
                            return expand_empty(xml, end, &e, &child).map(Some);
                        }
                        book_views = Some((end, child));
                    }
                    (2, true, b"workbookView") if book_views.is_some() => return Ok(None),
                    (1, true, b"sheets") => {
                        let mut out = xml.to_owned();
                        out.insert_str(
                            at,
                            &format!(
                                "<{prefix}bookViews><{prefix}workbookView/></{prefix}bookViews>"
                            ),
                        );
                        return Ok(Some(out));
                    }
                    _ => (),
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 1
                    && let Some((at, child)) = book_views.take()
                {
                    let mut out = xml.to_owned();
                    out.insert_str(at, &child);
                    return Ok(Some(out));
                }
            }
            Event::Eof => return Err(invalid(crate::i18n::tr("工作簿缺少视图插入位置"))),
            _ => (),
        }
    }
}
