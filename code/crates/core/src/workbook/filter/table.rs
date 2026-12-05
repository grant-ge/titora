//! Standard AutoFilters stored in separate Excel table parts.
use super::*;

#[derive(Clone)]
pub struct TableFilter {
    part: String,
    pub(super) manual: std::sync::Arc<BTreeSet<usize>>,
    pub name: String,
    pub range: CellRange,
    pub conditions: std::sync::Arc<[(Option<usize>, String)]>,
}

impl Workbook {
    pub(super) fn table_list(&mut self, index: usize) -> io::Result<&[TableFilter]> {
        let sheet = self.load(index)?;
        if sheet.tables.is_none() {
            let mut tables = Vec::new();
            if sheet.has_tables {
                let ids = Layout::scan(&self.filter_source(index)?, false)?.table_ids;
                let ids = ids.iter().map(|id| (id.as_str(), "table")).collect();
                let mut archive = zip::ZipArchive::new(self.package.open_snapshot()?)?;
                let targets =
                    self.package
                        .part_targets_from(&self.sheets[index].part, &mut archive, &ids)?;
                for part in targets.into_values() {
                    let layout =
                        Layout::scan_part(&self.package.read_xml(&part)?, false, b"table")?;
                    if layout.filter.is_none() {
                        continue;
                    }
                    let range = layout
                        .range
                        .ok_or_else(|| invalid(crate::i18n::tr("结构化表缺少有效的筛选区域")))?;
                    let bounds = layout.table_range.unwrap();
                    let (top, left) = range.top_left();
                    let (bottom, right) = range.bottom_right();
                    if !bounds.contains(top, left) || !bounds.contains(bottom, right) {
                        return Err(invalid(crate::i18n::tr("结构化表筛选区域超出表范围")));
                    }
                    tables.push(TableFilter {
                        manual: std::sync::Arc::new(
                            layout.manual.union(&layout.uncertain).copied().collect(),
                        ),
                        conditions: layout.table_conditions,
                        part,
                        range,
                        name: layout.table_name,
                    });
                }
            }
            self.current.as_mut().unwrap().1.tables = Some(tables);
        }
        Ok(self.current.as_ref().unwrap().1.tables.as_deref().unwrap())
    }

    pub fn table_filter_at(
        &mut self,
        index: usize,
        row: usize,
        column: usize,
    ) -> io::Result<Option<TableFilter>> {
        Ok(self
            .table_list(index)?
            .iter()
            .find(|t| t.range.contains(row, column))
            .cloned())
    }

    fn selected_table(&mut self, index: usize, range: CellRange) -> io::Result<TableFilter> {
        self.table_list(index)?
            .iter()
            .find(|t| t.range == range)
            .cloned()
            .ok_or_else(|| invalid(crate::i18n::tr("选择的结构化表筛选区域已变化")))
    }

    /// Sort the visible records of this specific table, retaining its header,
    /// totals and neighboring ranges. Cell transfers and the OOXML sort state
    /// are committed as one revision so undo and recovery agree with Excel.
    pub fn sort_table_details(
        &mut self,
        index: usize,
        range: CellRange,
        column: usize,
        descending: bool,
    ) -> io::Result<usize> {
        let table = self.selected_table(index, range)?;
        let xml = self.package.read_xml(&table.part)?;
        let layout = Layout::scan_part(&xml, false, b"table")?;
        let bounds = layout.table_range.unwrap();
        let (top, left) = bounds.top_left();
        let (bottom, right) = bounds.bottom_right();
        let root = layout.root.as_ref().unwrap();
        let mut reader = Reader::from_str(&xml[root.start..root.open_end]);
        let event = reader.read_event().map_err(invalid)?;
        let (Event::Start(tag) | Event::Empty(tag)) = event else {
            return Err(invalid(crate::i18n::tr("结构化表定义无效")));
        };
        if attr(&tag, b"tableType")?.is_some_and(|v| v != "worksheet")
            || attr(&tag, b"connectionId")?.is_some()
        {
            return Err(invalid(crate::i18n::tr(
                "结构化表关联外部数据，无法移动明细",
            )));
        }
        let totals = attr(&tag, b"totalsRowCount")?
            .map(|v| v.parse::<usize>().map_err(invalid))
            .transpose()?
            .unwrap_or(0);
        let last = bottom
            .checked_sub(totals)
            .ok_or_else(|| invalid(crate::i18n::tr("结构化表汇总行数无效")))?
            .min(range.bottom_right().0);
        if range.top_left() != (top, left)
            || range.bottom_right().1 != right
            || attr(&tag, b"headerRowCount")?.is_some_and(|v| v != "1")
        {
            return Err(invalid(crate::i18n::tr(
                "筛选区域未覆盖整条表记录，无法移动明细",
            )));
        }
        if last <= top {
            return Ok(0);
        }
        let scope = format!(
            "{}:{}",
            sparse::ref_at(left, top),
            sparse::ref_at(right, last)
        )
        .parse()?;
        let mut staged = self.export_snapshot();
        let moved = staged.sort_range(index, scope, column, descending, true)?;
        if moved == 0 {
            return Ok(0);
        }
        let data = format!(
            "{}:{}",
            sparse::ref_at(left, top + 1),
            sparse::ref_at(right, last)
        );
        let keys = format!(
            "{}:{}",
            sparse::ref_at(column, top + 1),
            sparse::ref_at(column, last)
        );
        let filter = layout.filter.as_ref().unwrap();
        let old = layout.table_sort.as_ref().or(layout.filter_sort.as_ref());
        // The previous sortState may declare its own prefix. Refer to a
        // namespace binding that survives replacement of the old element.
        let prefix = if layout.table_sort.is_none() && layout.filter_sort.is_some() {
            &filter.prefix
        } else {
            &root.prefix
        };
        let order = if descending { r#" descending="1""# } else { "" };
        let record = format!(
            r#"<{prefix}sortState ref="{data}"><{prefix}sortCondition{order} ref="{keys}"/></{prefix}sortState>"#
        );
        let patch = old.map_or(filter.end..filter.end, Node::span);
        let mut patches = vec![(patch, record)];
        if layout.table_sort.is_some()
            && let Some(n) = layout.filter_sort
        {
            patches.push((n.span(), String::new()));
        }
        let xml = apply_patches(&xml, patches)?;
        std::sync::Arc::make_mut(&mut staged.package.overlay)
            .insert(table.part, xml.into_bytes().into());
        let work = tempfile::tempdir()?;
        let path = work.path().join("sorted.xlsx");
        staged.save_as(&path)?;
        let mut next = Self::open(&path)?;
        next.structural_base = true;
        next.load(index)?;
        self.commit_structure(index, sparse::ref_at(column, top).parse()?, next);
        Ok(moved)
    }

    pub fn table_filter_options(
        &mut self,
        index: usize,
        range: CellRange,
        column: usize,
    ) -> io::Result<TextFilterOptions> {
        let t = self.selected_table(index, range)?;
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        let layout = Layout::scan_part(&self.package.read_xml(&t.part)?, true, b"table")?;
        self.column_options(index, column, range, &layout.columns)
    }

    pub fn set_table_filter(
        &mut self,
        index: usize,
        range: CellRange,
        column: usize,
        change: TextFilter,
        restore_unknown: bool,
    ) -> io::Result<bool> {
        let target = self.selected_table(index, range)?;
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        let sheet_xml = self.view_xml(index)?;
        let mut sheet = Layout::scan(&sheet_xml, false)?;
        if sheet.default_hidden {
            return Err(invalid(crate::i18n::tr(
                "工作表默认隐藏全部行，保留原表的筛选视图",
            )));
        }
        let table_xml = self.package.read_xml(&target.part)?;
        let mut layout = Layout::scan_part(&table_xml, true, b"table")?;
        let start = range.top_left().0 + 1;
        let last = range.bottom_right().0;
        if start > last {
            return Err(invalid(crate::i18n::tr("此结构化表没有明细行")));
        }
        let hidden: BTreeSet<_> = sheet
            .rows
            .range(start..=last)
            .filter(|(_, r)| r.hidden)
            .map(|(&r, _)| r)
            .collect();
        let mut other_hidden = BTreeSet::new();
        let mut other_manual = BTreeSet::new();
        let mut account = |other: Layout| -> io::Result<()> {
            let area = other
                .range
                .ok_or_else(|| invalid(crate::i18n::tr("其他筛选缺少有效范围")))?;
            let old = folded(&other.columns);
            for &r in &hidden {
                if r <= area.top_left().0 || r > area.bottom_right().0 {
                    continue;
                }
                if other.manual.contains(&r) {
                    other_manual.insert(r);
                }
                if other.excludes(r, &old, &self.current.as_ref().unwrap().1)? {
                    other_hidden.insert(r);
                }
            }
            Ok(())
        };
        if !hidden.is_empty() {
            let overlaps = |area: CellRange| {
                let first = start.max(area.top_left().0 + 1);
                let end = last.min(area.bottom_right().0);
                first <= end && hidden.range(first..=end).next().is_some()
            };
            if sheet.filter.is_some() && sheet.range.is_none() {
                return Err(invalid(crate::i18n::tr("工作表筛选缺少有效范围")));
            }
            if sheet.range.is_some_and(overlaps) {
                account(Layout::scan(&sheet_xml, true)?)?;
            }
            for other in self.current.as_ref().unwrap().1.tables.as_ref().unwrap() {
                if other.part != target.part && overlaps(other.range) {
                    account(Layout::scan_part(
                        &self.package.read_xml(&other.part)?,
                        true,
                        b"table",
                    )?)?;
                }
            }
        }
        for &r in &hidden {
            match sheet.table_manual.get(r) {
                Some(true) => {
                    layout.manual.insert(r);
                }
                Some(false) => {
                    layout.manual.remove(&r);
                    layout.uncertain.remove(&r);
                    layout.owned.insert(r);
                }
                None if other_manual.contains(&r) => {
                    layout.manual.insert(r);
                }
                None if other_hidden.contains(&r) => {
                    layout.owned.insert(r);
                }
                None => {}
            }
        }
        layout.rows = std::mem::take(&mut sheet.rows);
        let Some(edit) =
            self.criteria_change(index, column, change, restore_unknown, &layout, None)?
        else {
            return Ok(false);
        };
        let updated_table = rewrite_criteria(&table_xml, &edit, b"table")?;
        let desired: BTreeSet<_> = edit.hidden.union(&other_hidden).copied().collect();
        if desired == hidden && updated_table == table_xml {
            return Ok(false);
        }
        // Commit the related XML parts as one immutable revision, preserving the
        // original file identity and all pending changes for undo and draft recovery.
        let work = tempfile::tempdir()?;
        let staged = self.staged_structure(work.path())?;
        let part = &self.sheets[index].part;
        let staged_sheet = staged.package.read_xml(part)?;
        let base = if staged_sheet == sheet_xml {
            sheet.rows = layout.rows;
            sheet
        } else {
            // Cell edits may have changed the byte offsets of the original rows.
            Layout::scan(&staged_sheet, false)?
        };
        let mut patches = Vec::new();
        rows::patch_rows(
            &staged_sheet,
            base.sheet_data.as_ref().unwrap(),
            &base.rows,
            |n| (start..=last).contains(&n).then(|| desired.contains(&n)),
            desired.iter().copied().map(|n| (n, true)),
            &mut patches,
        )?;
        let out_sheet = apply_patches(&staged_sheet, patches)?;
        let mut package = staged.package;
        let path = work.path().join("table.xlsx");
        package.write_parts(&path, false, None, |name, _| {
            Ok(if name == part {
                Some(out_sheet.as_bytes().into())
            } else if name == target.part {
                Some(updated_table.as_bytes().into())
            } else {
                None
            })
        })?;
        let mut next = Self::open(&path)?;
        next.structural_base = true;
        next.load(index)?;
        self.commit_structure(index, edit.selection()?, next);
        Ok(true)
    }
}

impl Layout {
    pub(super) fn excludes(
        &self,
        row: usize,
        criteria: &Conditions,
        sheet: &super::super::Sheet,
    ) -> io::Result<bool> {
        if self.owned.contains(&row) {
            return Ok(true);
        }
        if let Some(both) = &self.both
            && (self.manual.contains(&row) || self.uncertain.contains(&row))
        {
            return Ok(both.contains(&row));
        }
        Ok(!matches_row(criteria, row, sheet, None, None)?)
    }
}
