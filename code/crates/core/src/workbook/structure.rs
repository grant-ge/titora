//! Edit physical worksheet rows and columns in an immutable revision. Only publish the
//! new revision after all sheets and workbook-level references have been visited.
use super::{
    CellRange, SheetInfo, Workbook, attr, calc_chain, filter, formula, invalid, ns_is, spreadsheet,
    xml_text,
};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
};
use std::io::{self, Read};

impl Workbook {
    /// Insert one empty row above the top of the selected range.
    pub fn insert_row_above(&mut self, sheet: usize, selection: CellRange) -> io::Result<()> {
        self.change_structure(
            sheet,
            selection,
            AxisEdit::InsertRow(selection.top_left().0),
        )
    }

    /// Open a blank column at the left edge of the selection.
    pub fn insert_column_left(&mut self, sheet: usize, selection: CellRange) -> io::Result<()> {
        self.change_structure(
            sheet,
            selection,
            AxisEdit::InsertColumn(selection.top_left().1),
        )
    }

    /// Delete the physical rows in the selection, including hidden rows between its endpoints.
    pub fn delete_rows(&mut self, sheet: usize, selection: CellRange) -> io::Result<()> {
        self.change_structure(
            sheet,
            selection,
            AxisEdit::DeleteRows {
                first: selection.top_left().0,
                last: selection.bottom_right().0,
            },
        )
    }

    /// Delete complete selected columns in one undoable edit.
    pub fn delete_columns(&mut self, sheet: usize, selection: CellRange) -> io::Result<()> {
        self.change_structure(
            sheet,
            selection,
            AxisEdit::DeleteColumns {
                first: selection.top_left().1,
                last: selection.bottom_right().1,
            },
        )
    }

    pub(super) fn staged_structure(&self, work: &std::path::Path) -> io::Result<Self> {
        let mut staged = self.export_snapshot();
        if !self.edits.is_empty()
            || !self.sorts.is_empty()
            || !self.filters.is_empty()
            || !self.column_edits.is_empty()
            || !self.panes.is_empty()
        {
            let path = work.join("edits.xlsx");
            staged.save_as(&path)?;
            staged = Self::open(&path)?;
        }
        Ok(staged)
    }
    fn change_structure(
        &mut self,
        sheet: usize,
        selection: CellRange,
        edit: AxisEdit,
    ) -> io::Result<()> {
        if self.protected || self.load(sheet)?.protected {
            return Err(invalid(crate::i18n::tr(
                "工作表已受保护，无法修改工作表结构",
            )));
        }

        let work = tempfile::tempdir()?;
        let mut staged = self.staged_structure(work.path())?;
        let source = staged.package.clone();
        let mut output = source.clone();
        let result = work.path().join("structure.xlsx");
        let chain = calc_chain::part(&source)?;
        let relationships = source.relationships_name();
        let operation = StructureChange {
            sheets: &self.sheets,
            target: sheet,
            edit,
        };
        output.write_parts(&result, false, chain.as_deref(), |name, zip| {
            let index = self.sheets.iter().position(|s| s.part == name);
            let is_main = name == source.main_name();
            let shared = edit.deleting() && self.shared_part.as_deref() == Some(name);
            if !shared
                && index.is_none()
                && !is_main
                && !name.ends_with(".rels")
                && name != "[Content_Types].xml"
            {
                return Ok(None);
            }
            let mut xml = String::new();
            zip.by_name(name)?.read_to_string(&mut xml)?;
            if name.ends_with(".rels") {
                check_relationships(&xml)?;
            }
            let update = if shared {
                let edits = super::text::SharedEdits::new(&[], std::iter::empty(), true);
                Some(edits.append(&xml, &[])?)
            } else if is_main || index.is_some() {
                if index == Some(sheet) && matches!(edit, AxisEdit::DeleteColumns { .. }) {
                    // Clear only in the staged revision, before removing the criterion's field.
                    // This reuses the usual ownership rules for manual and imported row hides.
                    let removed = removed_filter_fields(&xml, edit)?;
                    if !removed.is_empty() {
                        for column in removed {
                            staged.set_text_filter(
                                sheet,
                                column,
                                filter::TextFilter::Clear,
                                false,
                            )?;
                        }
                        xml = staged.view_xml(sheet)?;
                    }
                    Some(operation.transform(&xml, index)?.unwrap_or(xml))
                } else {
                    operation.transform(&xml, index)?
                }
            } else if let Some(chain) = &chain
                && (name == relationships || name == "[Content_Types].xml")
            {
                Some(calc_chain::remove_reference(
                    &xml,
                    name == relationships,
                    chain,
                )?)
            } else {
                None
            };
            Ok(update.map(|xml| xml.into_bytes().into()))
        })?;
        let mut next = Self::open(&result)?;
        next.structural_base = true;
        next.load(sheet)?;
        self.commit_structure(sheet, selection, next);
        Ok(())
    }
}

fn removed_filter_fields(xml: &str, edit: AxisEdit) -> io::Result<Vec<usize>> {
    let mut columns = Vec::new();
    let mut reader = NsReader::from_str(xml);
    let mut first = None;
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        match event {
            Event::Start(e) if spreadsheet(&ns) && e.local_name().as_ref() == b"autoFilter" => {
                let range = attr(&e, b"ref")?
                    .ok_or_else(|| invalid(crate::i18n::tr("筛选范围缺少地址")))?;
                first = Some(range.parse::<CellRange>()?.top_left().1);
            }
            Event::Start(e) | Event::Empty(e)
                if spreadsheet(&ns) && e.local_name().as_ref() == b"filterColumn" =>
            {
                let id = super::input_style::index(&e, b"colId")?
                    .ok_or_else(|| invalid(crate::i18n::tr("筛选列缺少索引")))?;
                let col = first
                    .and_then(|n: usize| n.checked_add(id))
                    .ok_or_else(|| invalid(crate::i18n::tr("筛选列地址无效")))?;
                if edit.map(col)?.is_none() {
                    columns.push(col);
                }
            }
            Event::End(e) if spreadsheet(&ns) && e.local_name().as_ref() == b"autoFilter" => {
                first = None
            }
            Event::Eof => return Ok(columns),
            _ => {}
        }
    }
}

fn check_relationships(xml: &str) -> io::Result<()> {
    let mut reader = NsReader::from_str(xml);
    loop {
        match reader.read_event().map_err(invalid)? {
            Event::Empty(e) | Event::Start(e) if e.local_name().as_ref() == b"Relationship" => {
                let kind = attr(&e, b"Type")?.unwrap_or_default();
                if matches!(
                    kind.rsplit('/').next().unwrap_or(""),
                    "drawing"
                        | "vmlDrawing"
                        | "comments"
                        | "table"
                        | "pivotTable"
                        | "pivotCacheDefinition"
                        | "externalLink"
                        | "chart"
                        | "slicer"
                        | "queryTable"
                        | "threadedComment"
                        | "connections"
                        | "vbaProject"
                ) || kind.contains("/digital-signature/")
                {
                    return Err(invalid(crate::ui_format!(
                        "工作簿含尚不能随工作表结构修改更新的关联（{}）",
                        "Workbook contains relationships that cannot follow structural changes ({})",
                        kind.rsplit('/').next().unwrap_or("")
                    )));
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum AxisEdit {
    InsertColumn(usize),
    InsertRow(usize),
    DeleteRows { first: usize, last: usize },
    DeleteColumns { first: usize, last: usize },
}

impl AxisEdit {
    pub(super) fn column(self) -> bool {
        matches!(self, Self::InsertColumn(_) | Self::DeleteColumns { .. })
    }
    fn limit(self) -> usize {
        if self.column() {
            Workbook::MAX_COLUMNS
        } else {
            Workbook::MAX_ROWS
        }
    }

    pub(super) fn first(self) -> usize {
        match self {
            Self::InsertColumn(at)
            | Self::InsertRow(at)
            | Self::DeleteRows { first: at, .. }
            | Self::DeleteColumns { first: at, .. } => at,
        }
    }

    pub(super) fn deleting(self) -> bool {
        matches!(self, Self::DeleteRows { .. } | Self::DeleteColumns { .. })
    }

    pub(super) fn map(self, n: usize) -> io::Result<Option<usize>> {
        if !(1..=self.limit()).contains(&n) {
            return Err(invalid(crate::i18n::tr("地址超出工作表范围")));
        }
        match self {
            Self::InsertColumn(at) | Self::InsertRow(at) if n >= at && n == self.limit() => {
                Err(invalid(crate::i18n::tr("插入后地址超出工作表范围")))
            }
            Self::InsertColumn(at) | Self::InsertRow(at) => Ok(Some(n + usize::from(n >= at))),
            Self::DeleteRows { first, last } | Self::DeleteColumns { first, last }
                if n >= first && n <= last =>
            {
                Ok(None)
            }
            Self::DeleteRows { first, last } | Self::DeleteColumns { first, last } if n > last => {
                Ok(Some(n - (last - first + 1)))
            }
            Self::DeleteRows { .. } | Self::DeleteColumns { .. } => Ok(Some(n)),
        }
    }

    pub(super) fn interval(self, a: usize, b: usize) -> io::Result<Option<(usize, usize)>> {
        if a > b {
            return Ok(self.interval(b, a)?.map(|(x, y)| (y, x)));
        }
        let start = self.map(a)?;
        let end = self.map(b)?;
        Ok(match (start, end) {
            (None, None) => None,
            (Some(x), None) => Some((x, self.first() - 1)),
            (None, Some(y)) => Some((self.first(), y)),
            (Some(x), Some(y)) => Some((x, y)),
        })
    }
}

struct StructureChange<'a> {
    sheets: &'a [SheetInfo],
    target: usize,
    edit: AxisEdit,
}

impl StructureChange<'_> {
    // Locate only the coordinate on the edited axis; absolute markers and the
    // orthogonal coordinate are copied verbatim. Print titles can span a complete axis.
    fn endpoint(
        &self,
        value: &str,
        axes: bool,
    ) -> io::Result<Option<(std::ops::Range<usize>, usize)>> {
        let raw = value.strip_prefix('$').unwrap_or(value);
        let n = raw.bytes().take_while(u8::is_ascii_alphabetic).count();
        let letters = &raw[..n];
        let row = raw[n..].strip_prefix('$').unwrap_or(&raw[n..]);
        let col_start = value.len() - raw.len();
        if axes && n == 0 {
            if raw != row {
                return Err(invalid(crate::i18n::tr("整行引用无效")));
            }
        } else if n == 0 {
            return Err(invalid(crate::i18n::tr("单元格缺少列号")));
        }
        let col = if n != 0 {
            let addr = super::address(&format!("{letters}1"))?;
            Some((col_start..col_start + n, formula::coordinates(&addr).0))
        } else {
            None
        };
        if axes && n != 0 && letters == raw {
            return Ok(if self.edit.column() { col } else { None });
        }
        if row.is_empty() || row.starts_with('0') || !row.bytes().all(|c| c.is_ascii_digit()) {
            return Err(invalid(crate::i18n::tr("无法调整工作表地址")));
        }
        let index = row.parse::<usize>().map_err(invalid)?;
        if index > Workbook::MAX_ROWS {
            return Err(invalid(crate::i18n::tr("工作表行号越界")));
        }
        Ok(if self.edit.column() {
            col
        } else {
            Some((value.len() - row.len()..value.len(), index))
        })
    }

    fn render_endpoint(&self, value: &str, span: std::ops::Range<usize>, index: usize) -> String {
        let mut text = value.to_owned();
        let replacement = if self.edit.column() {
            let mut letters = super::sparse::column_letters(index);
            if value[span.clone()].bytes().all(|c| c.is_ascii_lowercase()) {
                letters.make_ascii_lowercase();
            }
            letters
        } else {
            index.to_string()
        };
        text.replace_range(span, &replacement);
        text
    }
    fn area(&self, value: &str, axes: bool) -> io::Result<Option<String>> {
        let range = value.split_once(':');
        let (first, last) = range.unwrap_or((value, value));
        let a = self.endpoint(first, axes && range.is_some())?;
        let b = self.endpoint(last, axes && range.is_some())?;
        match (a, b) {
            (None, None) => Ok(Some(value.into())),
            (Some((p, a)), Some((q, b))) => Ok(self.edit.interval(a, b)?.map(|(a, b)| {
                let first = self.render_endpoint(first, p, a);
                if range.is_some() {
                    format!("{first}:{}", self.render_endpoint(last, q, b))
                } else {
                    first
                }
            })),
            _ => Err(invalid(crate::i18n::tr("工作表区域的行列格式不一致"))),
        }
    }
    fn view_area(&self, value: &str) -> io::Result<String> {
        if let Some(area) = self.area(value, false)? {
            return Ok(area);
        }
        value
            .split(':')
            .map(|v| {
                let (span, _) = self
                    .endpoint(v, false)?
                    .ok_or_else(|| invalid(crate::i18n::tr("视图坐标无效")))?;
                Ok(self.render_endpoint(v, span, self.edit.first()))
            })
            .collect::<io::Result<Vec<_>>>()
            .map(|v| v.join(":"))
    }

    fn defined_name(
        &self,
        value: &str,
        local: Option<String>,
        builtin: bool,
    ) -> io::Result<String> {
        // Split a union outside sheet qualifiers. Doubled apostrophes toggle twice.
        let mut quoted = false;
        let mut start = 0;
        let mut parts = vec![];
        for (i, ch) in value
            .char_indices()
            .chain(std::iter::once((value.len(), ',')))
        {
            if ch == '\'' {
                quoted = !quoted;
            }
            if quoted || ch != ',' {
                continue;
            }
            let part = &value[start..i];
            if part == "#REF!" {
                parts.push(part.to_owned());
                start = i + 1;
                continue;
            }
            let (prefix, area, sheet) = if let Some((name, area)) = part.rsplit_once('!') {
                let decoded = name
                    .strip_prefix('\'')
                    .and_then(|n| n.strip_suffix('\''))
                    .map(|n| n.replace("''", "'"))
                    .unwrap_or_else(|| name.into());
                let sheet = self
                    .sheets
                    .iter()
                    .position(|s| s.name.to_lowercase() == decoded.to_lowercase())
                    .ok_or_else(|| invalid(crate::i18n::tr("定义名称引用外部或未知工作表")))?;
                (&part[..name.len() + 1], area, sheet)
            } else {
                let sheet = local
                    .as_ref()
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&n| n < self.sheets.len())
                    .ok_or_else(|| {
                        invalid(crate::i18n::tr(
                            "暂不能随工作表结构修改更新此工作簿定义名称",
                        ))
                    })?;
                ("", part, sheet)
            };
            if sheet != self.target {
                let axes = area.contains(':');
                for endpoint in area.split(':') {
                    self.endpoint(endpoint, axes)?;
                }
                parts.push(part.to_owned());
            } else if let Some(area) = self.area(area, true)? {
                parts.push(format!("{prefix}{area}"));
            } else if !builtin {
                parts.push("#REF!".into());
            }
            start = i + 1;
        }
        if quoted {
            return Err(invalid(crate::i18n::tr("定义名称中的表名无效")));
        }
        Ok(parts.join(","))
    }

    fn transform(&self, xml: &str, sheet: Option<usize>) -> io::Result<Option<String>> {
        let mut reader = NsReader::from_str(xml);
        let mut out = String::new();
        let mut copied = 0;
        let mut previous_row = 0;
        let inserting_row = matches!(self.edit, AxisEdit::InsertRow(_));
        let mut inserted = !inserting_row;
        let mut filter_origin = None;
        let mut removed_filter_range = false;
        let mut default_zero_width = false;
        let mut collapsed_pane = None;
        let mut trimmed_containers = false;
        let at = self.edit.first();
        let target = sheet == Some(self.target);
        loop {
            let start = reader.buffer_position() as usize;
            let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
            let own = ns_is(&ns, filter::ROW_NS.as_bytes());
            let standard = spreadsheet(&ns);
            let empty = matches!(event, Event::Empty(_));
            let e = match event {
                Event::Start(e) | Event::Empty(e) => e,
                Event::End(e)
                    if target
                        && standard
                        && !inserted
                        && e.local_name().as_ref() == b"sheetData" =>
                {
                    let name = e.name();
                    let tag = std::str::from_utf8(name.as_ref()).map_err(invalid)?;
                    let prefix = tag.strip_suffix("sheetData").unwrap();
                    out.push_str(&xml[copied..start]);
                    out.push_str(&format!(r#"<{prefix}row r="{}"/>"#, at));
                    copied = start;
                    inserted = true;
                    continue;
                }
                Event::Eof => break,
                _ => continue,
            };
            let local = e.local_name();
            let tag = local.as_ref();
            if own && tag == b"rows" && target {
                let updated = self.attributes(&e, empty, None, |key, v| match key {
                    b"ref" => self.view_area(v),
                    b"owned" | b"manual" | b"uncertain" | b"both" if !self.edit.column() => v
                        .split_ascii_whitespace()
                        .map(|n| self.edit.map(n.parse().map_err(invalid)?))
                        .collect::<io::Result<Vec<_>>>()
                        .map(|v| {
                            v.into_iter()
                                .flatten()
                                .map(|n| n.to_string())
                                .collect::<Vec<_>>()
                                .join(" ")
                        }),
                    _ => Ok(v.into()),
                })?;
                if let Some(updated) = updated {
                    out.push_str(&xml[copied..start]);
                    out.push_str(&updated);
                    copied = reader.buffer_position() as usize;
                }
                continue;
            }
            if !standard {
                // Extension elements inside the worksheet/workbook may carry formulas or addresses.
                if !own {
                    return Err(invalid(crate::i18n::tr(
                        "此工作簿含尚不能随工作表结构修改更新的扩展节点",
                    )));
                }
                continue;
            }
            if target && matches!(self.edit, AxisEdit::InsertColumn(_)) && tag == b"sheetFormatPr" {
                default_zero_width =
                    attr(&e, b"defaultColWidth")?.is_some_and(|w| w.parse::<f64>() == Ok(0.));
            }
            if matches!(
                tag,
                b"conditionalFormatting"
                    | b"dataValidations"
                    | b"customSheetViews"
                    | b"customBookViews"
                    | b"rowBreaks"
                    | b"colBreaks"
                    | b"scenarios"
                    | b"protectedRanges"
                    | b"dataConsolidate"
                    | b"ignoredErrors"
                    | b"cellWatches"
                    | b"smartTags"
                    | b"oleObjects"
                    | b"controls"
                    | b"pivotCaches"
                    | b"webPublishItems"
            ) || tag == b"hyperlink" && attr(&e, b"location")?.is_some()
            {
                return Err(invalid(crate::ui_format!(
                    "工作表结构修改尚不支持更新 {}",
                    "Cannot update {} after a structural change",
                    String::from_utf8_lossy(tag)
                )));
            }
            if target && self.edit.deleting() {
                if tag == b"sheetView" {
                    collapsed_pane = None;
                }
                if tag == b"autoFilter"
                    && let Some(r) = attr(&e, b"ref")?
                {
                    if self.edit.column() {
                        removed_filter_range = self.area(&r, false)?.is_none();
                    }
                    let header = Workbook::cell_position(r.split(':').next().unwrap())?.0;
                    if !self.edit.column() && self.edit.map(header)?.is_none() {
                        return Err(invalid(crate::i18n::tr(
                            "选区包含筛选表头，请选择表头下方的明细行",
                        )));
                    }
                }
                if removed_filter_range
                    && (tag == b"autoFilter"
                        || tag == b"ext" && attr(&e, b"uri")?.as_deref() == Some(filter::EXT))
                    || self.edit.column() && tag == b"c" && {
                        let r = attr(&e, b"r")?
                            .ok_or_else(|| invalid(crate::i18n::tr("单元格缺少列地址")))?;
                        self.edit.map(Workbook::cell_position(&r)?.1)?.is_none()
                    }
                {
                    if !empty {
                        reader.read_to_end(e.name()).map_err(invalid)?;
                    }
                    out.push_str(&xml[copied..start]);
                    copied = reader.buffer_position() as usize;
                    continue;
                }
                if matches!(
                    tag,
                    b"mergeCell" | b"hyperlink" | b"sortState" | b"sortCondition"
                ) && let Some(r) = attr(&e, b"ref")?
                {
                    let area = self.area(&r, false)?;
                    let degenerate = tag == b"mergeCell"
                        && area
                            .as_deref()
                            .and_then(|r| r.split_once(':'))
                            .is_some_and(|(a, b)| a == b);
                    if area.is_none() || degenerate {
                        if !empty {
                            reader.read_to_end(e.name()).map_err(invalid)?;
                        }
                        out.push_str(&xml[copied..start]);
                        copied = reader.buffer_position() as usize;
                        trimmed_containers = true;
                        continue;
                    }
                }
            }
            let changed = if tag == b"f" || tag == b"definedName" {
                if tag == b"f"
                    && (attr(&e, b"t")?.is_some_and(|v| v != "normal")
                        || attr(&e, b"ref")?.is_some())
                {
                    return Err(invalid(crate::i18n::tr("组合公式暂不支持修改工作表结构")));
                }
                let open_end = reader.buffer_position() as usize;
                let body = xml_text(&mut reader, &e, empty)?;
                let next = if let Some(sheet) = sheet {
                    match self.edit {
                        AxisEdit::InsertColumn(_) => {
                            formula::insert_column(&body, sheet, self.sheets, self.target, at)?
                        }
                        AxisEdit::InsertRow(_) => {
                            formula::insert_row(&body, sheet, self.sheets, self.target, at)?
                        }
                        AxisEdit::DeleteRows { .. } | AxisEdit::DeleteColumns { .. } => {
                            formula::delete_references(
                                &body,
                                sheet,
                                self.sheets,
                                self.target,
                                self.edit,
                            )?
                        }
                    }
                } else {
                    let builtin = matches!(
                        attr(&e, b"name")?.as_deref(),
                        Some("_xlnm.Print_Area" | "_xlnm.Print_Titles" | "_xlnm._FilterDatabase")
                    );
                    self.defined_name(&body, attr(&e, b"localSheetId")?, builtin)?
                };
                if next.is_empty() && tag == b"definedName" {
                    Some(String::new())
                } else if next == body {
                    None
                } else {
                    Some(format!(
                        "{}{}</{}>",
                        &xml[start..open_end],
                        quick_xml::escape::escape(&next),
                        std::str::from_utf8(e.name().as_ref()).map_err(invalid)?
                    ))
                }
            } else if target && inserting_row && empty && tag == b"sheetData" {
                let prefix = super::sparse::prefix(&e)?;
                let end = reader.buffer_position() as usize;
                inserted = true;
                Some(format!(
                    r#"{}><{prefix}row r="{}"/></{prefix}sheetData>"#,
                    &xml[start..end - 2],
                    at
                ))
            } else if target && self.edit.column() && tag == b"col" {
                let definition =
                    super::columns::edit_definition(&mut reader, xml, &e, empty, self.edit)?;
                trimmed_containers |= definition.as_deref() == Some("");
                definition
            } else if target && self.edit.column() && tag == b"row" {
                // Optional hints for blocks of rows. Positions come from the cell addresses.
                if attr(&e, b"spans")?.is_some() {
                    Some(super::sparse::tag_with_attribute(&e, "spans", None, empty)?)
                } else {
                    None
                }
            } else if target && self.edit.column() && tag == b"filterColumn" {
                let first: usize =
                    filter_origin.ok_or_else(|| invalid(crate::i18n::tr("筛选列缺少筛选区域")))?;
                let id = super::input_style::index(&e, b"colId")?
                    .ok_or_else(|| invalid(crate::i18n::tr("筛选列缺少索引")))?;
                let col = first
                    .checked_add(id)
                    .ok_or_else(|| invalid(crate::i18n::tr("筛选列越界")))?;
                let Some(moved) = self.edit.map(col)? else {
                    // The staged filter clear can leave a column's button attributes in place.
                    // The header itself is now being deleted.
                    if !empty {
                        reader.read_to_end(e.name()).map_err(invalid)?;
                    }
                    out.push_str(&xml[copied..start]);
                    copied = reader.buffer_position() as usize;
                    continue;
                };
                let origin = self.edit.map(first)?.unwrap_or(at);
                let offset = moved
                    .checked_sub(origin)
                    .ok_or_else(|| invalid(crate::i18n::tr("筛选列越界")))?;
                if offset != id {
                    Some(super::sparse::tag_with_attribute(
                        &e,
                        "colId",
                        Some(&offset.to_string()),
                        empty,
                    )?)
                } else {
                    None
                }
            } else if target && tag == b"row" {
                previous_row = attr(&e, b"r")?
                    .map(|r| r.parse().map_err(invalid))
                    .transpose()?
                    .unwrap_or(previous_row + 1);
                let Some(shifted) = self.edit.map(previous_row)? else {
                    if !empty {
                        reader.read_to_end(e.name()).map_err(invalid)?;
                    }
                    out.push_str(&xml[copied..start]);
                    copied = reader.buffer_position() as usize;
                    continue;
                };
                if !inserted && previous_row >= at {
                    let prefix = super::sparse::prefix(&e)?;
                    out.push_str(&xml[copied..start]);
                    out.push_str(&format!(r#"<{prefix}row r="{}"/>"#, at));
                    copied = start;
                    inserted = true;
                }
                if shifted != previous_row {
                    Some(super::sparse::tag_with_attribute(
                        &e,
                        "r",
                        Some(&shifted.to_string()),
                        empty,
                    )?)
                } else {
                    None
                }
            } else if target
                && matches!(
                    tag,
                    b"c" | b"dimension"
                        | b"autoFilter"
                        | b"mergeCell"
                        | b"sortState"
                        | b"sortCondition"
                        | b"selection"
                        | b"sheetView"
                        | b"pane"
                        | b"hyperlink"
                )
            {
                if self.edit.column() && tag == b"autoFilter" {
                    let reference = attr(&e, b"ref")?
                        .ok_or_else(|| invalid(crate::i18n::tr("筛选区域缺少引用")))?;
                    filter_origin =
                        Some(Workbook::cell_position(reference.split(':').next().unwrap())?.1);
                }
                let split_key = if self.edit.column() {
                    b"xSplit"
                } else {
                    b"ySplit"
                };
                let frozen = tag == b"pane"
                    && matches!(
                        attr(&e, b"state")?.as_deref(),
                        Some("frozen" | "frozenSplit")
                    );
                let fixed_count = if frozen {
                    attr(&e, split_key)?
                        .map(|s| parse_frozen_count(&s))
                        .transpose()?
                        .unwrap_or(0)
                } else {
                    0
                };
                let remaining_count = if fixed_count == 0 {
                    0
                } else {
                    self.edit
                        .interval(1, fixed_count)?
                        .map_or(0, |(_, end)| end)
                };
                if frozen && fixed_count > 0 && remaining_count == 0 {
                    collapsed_pane = Some(
                        attr(
                            &e,
                            if self.edit.column() {
                                b"ySplit"
                            } else {
                                b"xSplit"
                            },
                        )?
                        .map(|s| parse_frozen_count(&s))
                        .transpose()?
                        .unwrap_or(0)
                            > 0,
                    );
                }
                let skip_pane = tag == b"pane" && collapsed_pane == Some(false);
                let skip_selection = tag == b"selection"
                    && collapsed_pane.is_some()
                    && match attr(&e, b"pane")?.as_deref() {
                        Some("topLeft") => true,
                        Some("bottomLeft") => self.edit.column(),
                        Some("topRight") => !self.edit.column(),
                        _ => false,
                    };
                if skip_pane || skip_selection {
                    if !empty {
                        reader.read_to_end(e.name()).map_err(invalid)?;
                    }
                    Some(String::new())
                } else {
                    let remove = match (tag, collapsed_pane) {
                        (b"selection", Some(false)) => Some(b"pane".as_slice()),
                        (b"pane", Some(true)) => Some(split_key.as_slice()),
                        _ => None,
                    };
                    self.attributes(&e, empty, remove, |key, v| match key {
                        b"r" if tag == b"c" => self.view_area(v),
                        b"ref" if tag == b"dimension" => {
                            Ok(self.area(v, false)?.unwrap_or_else(|| "A1".into()))
                        }
                        b"ref" | b"activeCell" => self.view_area(v),
                        b"topLeftCell"
                            if !self.edit.deleting()
                                && frozen
                                && {
                                    let (r, c) = Workbook::cell_position(v)?;
                                    if self.edit.column() { c } else { r }
                                } == fixed_count + 1
                                && at == fixed_count + 1 =>
                        {
                            Ok(v.into())
                        }
                        b"topLeftCell" => self.view_area(v),
                        b"sqref" => v
                            .split_ascii_whitespace()
                            .map(|r| self.view_area(r))
                            .collect::<io::Result<Vec<_>>>()
                            .map(|v| v.join(" ")),
                        key if frozen && key == split_key => Ok(remaining_count.to_string()),
                        b"activePane" | b"pane" if collapsed_pane.is_some() => Ok(match v {
                            "bottomRight" if self.edit.column() => "bottomLeft",
                            "topRight" if self.edit.column() => "topLeft",
                            "bottomLeft" if self.edit.column() => "bottomLeft",
                            "bottomRight" => "topRight",
                            "bottomLeft" => "topLeft",
                            other => other,
                        }
                        .into()),
                        _ => Ok(v.into()),
                    })?
                }
            } else {
                None
            };
            if let Some(changed) = changed {
                out.push_str(&xml[copied..start]);
                out.push_str(&changed);
                copied = reader.buffer_position() as usize;
            }
        }
        if default_zero_width {
            out.push_str(&xml[copied..]);
            // A zero default width would otherwise hide the newly inserted field.
            return super::columns::rewrite(&out, &std::collections::BTreeMap::from([(at, false)]))
                .map(Some);
        }
        if copied == 0 {
            Ok(None)
        } else {
            out.push_str(&xml[copied..]);
            if trimmed_containers {
                out = trim_containers(&out)?;
            }
            Ok(Some(out))
        }
    }

    fn attributes(
        &self,
        e: &BytesStart<'_>,
        empty: bool,
        remove: Option<&[u8]>,
        mut update: impl FnMut(&[u8], &str) -> io::Result<String>,
    ) -> io::Result<Option<String>> {
        let mut tag = e.to_owned();
        tag.clear_attributes();
        let mut changed = false;
        for a in e.attributes() {
            let a = a.map_err(invalid)?;
            if Some(a.key.as_ref()) == remove {
                changed = true;
                continue;
            }
            let old = a.unescape_value().map_err(invalid)?;
            let new = update(a.key.as_ref(), &old)?;
            changed |= new != old;
            tag.push_attribute((
                std::str::from_utf8(a.key.as_ref()).map_err(invalid)?,
                new.as_str(),
            ));
        }
        Ok(changed.then(|| {
            format!(
                "<{}{}>",
                String::from_utf8_lossy(&tag),
                if empty { "/" } else { "" }
            )
        }))
    }
}

fn parse_frozen_count(s: &str) -> io::Result<usize> {
    let n = s.parse::<f64>().map_err(invalid)?;
    if n.fract() != 0. || !(0. ..Workbook::MAX_ROWS as f64).contains(&n) {
        return Err(invalid(crate::i18n::tr("冻结行数无效")));
    }
    Ok(n as usize)
}

// Keep the optional merge count in sync and omit containers whose last child disappeared.
fn trim_containers(xml: &str) -> io::Result<String> {
    let mut reader = NsReader::from_str(xml);
    let mut patches = Vec::new();
    let mut container = None;
    loop {
        let start = reader.buffer_position() as usize;
        let (ns, ev) = reader.read_resolved_event().map_err(invalid)?;
        if !spreadsheet(&ns) && !matches!(ev, Event::Eof) {
            continue;
        }
        match ev {
            Event::Start(e)
                if matches!(
                    e.local_name().as_ref(),
                    b"mergeCells" | b"hyperlinks" | b"sortState" | b"cols"
                ) =>
            {
                container = Some((start, reader.buffer_position() as usize, e.into_owned(), 0));
            }
            Event::Start(e) | Event::Empty(e)
                if matches!(
                    e.local_name().as_ref(),
                    b"mergeCell" | b"hyperlink" | b"sortCondition" | b"col"
                ) =>
            {
                if let Some((_, _, _, n)) = &mut container {
                    *n += 1;
                }
            }
            Event::End(e)
                if container
                    .as_ref()
                    .is_some_and(|(_, _, tag, _)| tag.name() == e.name()) =>
            {
                let (open, end, tag, count) = container.take().unwrap();
                if count == 0 {
                    patches.push((open..reader.buffer_position() as usize, String::new()));
                } else if tag.local_name().as_ref() == b"mergeCells"
                    && attr(&tag, b"count")?.is_some()
                {
                    patches.push((
                        open..end,
                        super::sparse::tag_with_attribute(
                            &tag,
                            "count",
                            Some(&count.to_string()),
                            false,
                        )?,
                    ));
                }
            }
            Event::Eof => break,
            _ => (),
        }
    }
    let mut out = xml.to_owned();
    for (span, value) in patches.into_iter().rev() {
        out.replace_range(span, &value);
    }
    Ok(out)
}
