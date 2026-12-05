//! Manual row visibility inside and outside the worksheet's saved filter range.
use super::*;
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Band {
    first: usize,
    last: usize,
    hidden: bool,
}

#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Bands(Vec<Band>);

impl Bands {
    pub(super) fn get(&self, n: usize) -> Option<bool> {
        self.0
            .get(self.0.partition_point(|b| b.last < n))
            .filter(|b| b.first <= n)
            .map(|b| b.hidden)
    }
    pub(super) fn decode(raw: &str) -> io::Result<Self> {
        let mut bands = Vec::new();
        for item in raw.split_ascii_whitespace() {
            let (flag, range) = item
                .split_once(':')
                .ok_or_else(|| invalid(crate::i18n::tr("手动显隐记录无效")))?;
            let (a, b) = range
                .split_once('-')
                .ok_or_else(|| invalid(crate::i18n::tr("手动显隐范围无效")))?;
            let hidden = match flag {
                "h" => true,
                "v" => false,
                _ => return Err(invalid(crate::i18n::tr("未知的行显隐状态"))),
            };
            bands.push(Band {
                first: a.parse().map_err(invalid)?,
                last: b.parse().map_err(invalid)?,
                hidden,
            });
        }
        let result = Self(bands);
        result.validate(None)?;
        Ok(result)
    }

    pub(super) fn write_marker(&self, xml: &str) -> io::Result<String> {
        let layout = Layout::scan(xml, false)?;
        if layout.table_manual == *self {
            return Ok(xml.to_owned());
        }
        let root = layout.root.as_ref().unwrap();
        let p = layout.extensions.as_ref().unwrap_or(root).prefix.as_str();
        let ranges = self
            .0
            .iter()
            .map(|b| {
                format!(
                    "{}:{}-{}",
                    if b.hidden { "h" } else { "v" },
                    b.first,
                    b.last
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        let extension = format!(
            r#"<{p}ext uri="{TABLE_MANUAL_EXT}"><bands xmlns="{ROW_NS}" ranges="{ranges}"/></{p}ext>"#
        );
        let patch = if let Some(node) = layout.manual_marker {
            (node.span(), extension)
        } else if let Some(node) = layout.extensions {
            node.child(xml, extension)
        } else {
            root.child(xml, format!("<{p}extLst>{extension}</{p}extLst>"))
        };
        apply_patches(xml, vec![patch])
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn memory(&self) -> usize {
        self.0.capacity() * std::mem::size_of::<Band>()
    }
    pub fn validate(&self, filter: Option<CellRange>) -> io::Result<()> {
        let mut previous = 0;
        for band in &self.0 {
            if band.first <= previous
                || band.last < band.first
                || band.last > Workbook::MAX_ROWS
                || filter
                    .is_some_and(|f| band.last > f.top_left().0 && band.first <= f.bottom_right().0)
            {
                return Err(invalid(crate::i18n::tr("行显隐草稿的行号或范围无效")));
            }
            previous = band.last;
        }
        Ok(())
    }

    // Updates arrive in ascending, disjoint ranges. Overlay them in one pass
    // so alternating manual and filtered rows do not repeatedly copy the bands.
    fn assign(&mut self, updates: Vec<Band>) {
        if updates.is_empty() {
            return;
        }
        let mut saved = std::mem::take(&mut self.0).into_iter();
        let mut next = saved.next();
        let mut push = |band: Band| {
            if let Some(prev) = self.0.last_mut()
                && prev.hidden == band.hidden
                && prev.last + 1 == band.first
            {
                prev.last = band.last;
            } else {
                self.0.push(band);
            }
        };
        for update in updates {
            while let Some(old) = next {
                if old.first > update.last {
                    break;
                }
                if old.last < update.first {
                    push(old);
                } else {
                    if old.first < update.first {
                        push(Band {
                            last: update.first - 1,
                            ..old
                        });
                    }
                    if old.last > update.last {
                        next = Some(Band {
                            first: update.last + 1,
                            ..old
                        });
                        break;
                    }
                }
                next = saved.next();
            }
            push(update);
        }
        for band in next.into_iter().chain(saved) {
            push(band);
        }
    }

    pub fn rewrite(&self, xml: &str) -> io::Result<String> {
        let layout = Layout::scan(xml, false)?;
        let missing = self
            .0
            .iter()
            .filter(|b| b.hidden != layout.default_hidden)
            .flat_map(|b| (b.first..=b.last).map(move |n| (n, b.hidden)));
        let desired = |n| {
            self.0
                .get(self.0.partition_point(|b| b.last < n))
                .filter(|b| b.first <= n)
                .map(|b| b.hidden)
        };
        let mut patches = Vec::new();
        patch_rows(
            xml,
            layout.sheet_data.as_ref().unwrap(),
            &layout.rows,
            desired,
            missing,
            &mut patches,
        )?;
        apply_patches(xml, patches)
    }
}

pub(super) fn patch_rows(
    xml: &str,
    data: &Node,
    rows: &BTreeMap<usize, Row>,
    desired: impl Fn(usize) -> Option<bool>,
    candidates: impl Iterator<Item = (usize, bool)>,
    patches: &mut Patches,
) -> io::Result<()> {
    let mut candidates = candidates.peekable();
    let mut missing_before = |limit| {
        let mut add = String::new();
        while let Some((n, hidden)) = candidates.next_if(|(n, _)| *n < limit) {
            if !rows.contains_key(&n) {
                write!(
                    add,
                    r#"<{}row r="{n}" hidden="{}"/>"#,
                    data.prefix,
                    u8::from(hidden)
                )
                .unwrap();
            }
        }
        add
    };
    for (&n, row) in rows {
        let addition = missing_before(n);
        if !addition.is_empty() {
            patches.push((row.tag.start..row.tag.start, addition));
        }
        let Some(hidden) = desired(n) else { continue };
        if row.hidden == hidden {
            continue;
        }
        let mut r = Reader::from_str(&xml[row.tag.clone()]);
        let ev = r.read_event().map_err(invalid)?;
        let empty = matches!(ev, Event::Empty(_));
        let (Event::Start(e) | Event::Empty(e)) = ev else {
            return Err(invalid(crate::i18n::tr("工作表行标签无效")));
        };
        let tag = if !hidden && row.zero_height {
            sparse::rewrite_tag(
                &e,
                &["hidden", "ht", "customHeight"],
                Some(("hidden", "0")),
                empty,
            )?
        } else {
            sparse::tag_with_attribute(
                &e,
                "hidden",
                if hidden { Some("1") } else { Some("0") },
                empty,
            )?
        };
        patches.push((row.tag.clone(), tag));
    }
    let addition = missing_before(usize::MAX);
    if !addition.is_empty() {
        patches.push(data.child(xml, addition));
    }
    Ok(())
}

impl CriteriaEdit {
    fn capture(layout: &Layout, sheet: &super::super::Sheet) -> io::Result<Self> {
        let range = layout.range.ok_or_else(ordinary_only)?;
        let column = layout
            .columns
            .first()
            .map_or(range.top_left().1, |(col, _)| *col);
        let criteria = folded(&layout.columns);
        let mut edit = Self {
            range,
            column,
            columns: layout.columns.clone(),
            manual: Default::default(),
            hidden: Default::default(),
            uncertain: Default::default(),
            both: Some(Default::default()),
        };
        for (&n, row) in layout
            .rows
            .range(range.top_left().0 + 1..=range.bottom_right().0)
        {
            if !row.hidden {
                continue;
            }
            edit.hidden.insert(n);
            let (manual, unknown) = layout.ownership(n, row, &criteria, sheet)?;
            if manual {
                edit.manual.insert(n);
            } else if unknown {
                edit.uncertain.insert(n);
            }
            if manual || unknown {
                let excluded = match &layout.both {
                    Some(both) => both.contains(&n),
                    None => !matches_row(&criteria, n, sheet, None, None)?,
                };
                if excluded {
                    edit.both.as_mut().unwrap().insert(n);
                }
            }
        }
        Ok(edit)
    }

    fn manual_rows(
        &mut self,
        first: usize,
        last: usize,
        hidden: bool,
        sheet: &super::super::Sheet,
    ) -> io::Result<bool> {
        if self.both.is_none() {
            let criteria = folded(&self.columns);
            let mut both = BTreeSet::new();
            for &n in self.manual.union(&self.uncertain) {
                if !matches_row(&criteria, n, sheet, None, None)? {
                    both.insert(n);
                }
            }
            self.both = Some(both);
        }
        let both = self.both.as_mut().unwrap();
        let mut changed = false;
        for n in first..=last {
            if hidden {
                if self.manual.insert(n) {
                    // A visible row keeps its current filter membership, even if a
                    // cell was edited since the filter was last applied.
                    if !self.uncertain.contains(&n)
                        && self.hidden.contains(&n)
                        && !self.columns.is_empty()
                    {
                        both.insert(n);
                    }
                    self.hidden.insert(n);
                    self.uncertain.remove(&n);
                    changed = true;
                }
            } else if self.manual.remove(&n) {
                if !both.remove(&n) {
                    self.hidden.remove(&n);
                }
                changed = true;
            } else if self.uncertain.remove(&n) {
                // An imported hidden flag is ambiguous. Explicitly showing it releases
                // manual ownership; an active exclusion lasts until the filter changes.
                if !both.remove(&n) {
                    self.hidden.remove(&n);
                }
                changed = true;
            }
        }
        Ok(changed)
    }
}

impl Layout {
    fn has_saved_hidden_rows(&self, first: usize, last: usize) -> bool {
        let mut next = first;
        for (&n, row) in self.rows.range(first..=last) {
            if row.hidden || (self.default_hidden && n > next) {
                return true;
            }
            next = n + 1;
        }
        self.default_hidden && next <= last
    }
}

impl Workbook {
    // Worksheet row flags record the last applied view. Inspect the table's
    // saved criteria only to disambiguate an already hidden row being shown.
    fn table_exclusions(
        &self,
        index: usize,
        layout: &Layout,
        first: usize,
        last: usize,
    ) -> io::Result<Vec<(usize, usize)>> {
        let mut excluded = Vec::new();
        if !layout.tables || !layout.has_saved_hidden_rows(first, last) {
            return Ok(excluded);
        }
        if layout.table_ids.is_empty() {
            return Err(invalid(crate::i18n::tr("无法识别工作表引用的结构化表")));
        }
        let ids = layout
            .table_ids
            .iter()
            .map(|id| (id.as_str(), "table"))
            .collect();
        let mut archive = zip::ZipArchive::new(self.package.open_snapshot()?)?;
        let targets =
            self.package
                .part_targets_from(&self.sheets[index].part, &mut archive, &ids)?;
        for part in targets.values() {
            let xml = self.package.read_xml(part)?;
            let table = Layout::scan_part(&xml, false, b"table")?;
            let bounds = table.table_range.unwrap();
            if bounds.bottom_right().0 < first
                || bounds.top_left().0 > last
                || table.filter.is_none()
            {
                continue;
            }
            let range = table
                .range
                .ok_or_else(|| invalid(crate::i18n::tr("结构化表筛选区域无效")))?;
            let (top, left) = range.top_left();
            let (bottom, right) = range.bottom_right();
            if top < bounds.top_left().0
                || left < bounds.top_left().1
                || bottom > bounds.bottom_right().0
                || right > bounds.bottom_right().1
            {
                return Err(invalid(crate::i18n::tr("结构化表筛选区域超出表范围")));
            }
            let start = first.max(top + 1);
            let end = last.min(bottom);
            if start > end || !layout.has_saved_hidden_rows(start, end) {
                continue;
            }
            let table = Layout::scan_part(&xml, true, b"table")?;
            let criteria = folded(&table.columns);
            let sheet = &self.current.as_ref().unwrap().1;
            let mut next = start;
            for (&n, row) in layout.rows.range(start..=end) {
                // An unstored row is blank in every table column. Test the first
                // row of an implicit span once, including on default-hidden sheets.
                if layout.default_hidden
                    && next < n
                    && !matches_row(&criteria, next, sheet, None, None)?
                {
                    excluded.push((next, n - 1));
                }
                if row.hidden && table.excludes(n, &criteria, sheet)? {
                    excluded.push((n, n));
                }
                next = n + 1;
            }
            if layout.default_hidden
                && next <= end
                && !matches_row(&criteria, next, sheet, None, None)?
            {
                excluded.push((next, end));
            }
        }
        excluded.sort_unstable();
        Ok(excluded)
    }

    /// Set manual visibility for the physical rows covered by an address or range.
    pub fn set_rows_hidden(
        &mut self,
        index: usize,
        selection: CellRange,
        hidden: bool,
    ) -> io::Result<bool> {
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        let first = selection.top_left().0;
        let last = selection.bottom_right().0;
        let view = self.visibility(index)?;
        let visible_count = |a, b| view.rows.count_through(b) - view.rows.count_through(a - 1);
        if hidden
            && visible_count(first, last) > 0
            && visible_count(first, last) == view.rows.count_through(Self::MAX_ROWS)
        {
            return Err(invalid(crate::i18n::tr("请保留至少一行可见行")));
        }
        let overlap = view.filter.and_then(|f| {
            let start = first.max(f.top_left().0 + 1);
            let end = last.min(f.bottom_right().0);
            (start <= end).then_some((start, end))
        });
        let xml = self.filter_source(index)?;
        let layout = Layout::scan(&xml, overlap.is_some())?;
        if layout.filter.is_some() && layout.range.is_none() {
            return Err(invalid(crate::i18n::tr(
                "无有效范围的筛选需保留原有的行状态",
            )));
        }
        let excluded = if hidden {
            Vec::new()
        } else {
            self.table_exclusions(index, &layout, first, last)?
        };
        let mut edit = self
            .filters
            .get(&index)
            .map_or_else(Edit::default, |e| e.as_ref().clone());
        let mut ownership_changed = false;
        if layout.tables {
            let mut manual = edit
                .table_manual
                .as_ref()
                .unwrap_or(&layout.table_manual)
                .clone();
            let before = manual.clone();
            for table in self.table_list(index)? {
                let start = first.max(table.range.top_left().0 + 1);
                let end = last.min(table.range.bottom_right().0);
                if start <= end
                    && (hidden
                        || manual
                            .0
                            .iter()
                            .any(|b| b.hidden && b.first <= end && b.last >= start)
                        || table.manual.range(start..=end).next().is_some())
                {
                    manual.assign(vec![Band {
                        first: start,
                        last: end,
                        hidden,
                    }]);
                }
            }
            if manual != before {
                edit.table_manual = Some(manual);
                ownership_changed = true;
            }
        }
        let mut updates = Vec::new();
        let mut filter_changed = false;
        let mut outside = |a, b| {
            if a <= b && visible_count(a, b) != if hidden { 0 } else { b - a + 1 } {
                updates.push(Band {
                    first: a,
                    last: b,
                    hidden,
                });
            }
        };
        let mut from = first;
        for (stop, end) in excluded
            .into_iter()
            .chain(std::iter::once((last + 1, last + 1)))
        {
            if from < stop {
                let to = stop - 1;
                if let Some((start, end)) = overlap
                    && from <= end
                    && to >= start
                {
                    let (start, end) = (start.max(from), end.min(to));
                    outside(from, start - 1);
                    outside(end + 1, to);
                    let sheet = &self.current.as_ref().unwrap().1;
                    let filter = match &mut edit.filter {
                        Some(filter) => filter,
                        None => edit.filter.insert(CriteriaEdit::capture(&layout, sheet)?),
                    };
                    filter_changed |= filter.manual_rows(start, end, hidden, sheet)?;
                } else {
                    outside(from, to);
                }
            }
            from = from.max(end + 1);
        }
        let changed = ownership_changed || filter_changed || !updates.is_empty();
        if changed {
            edit.rows.assign(updates);
            edit.validate()?;
            self.commit_filter(index, selection, edit);
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_of_disjoint_row_updates_preserves_existing_bands_and_gaps() {
        // Each coordinate may be absent, explicitly visible, or hidden.
        fn bands(mut code: usize) -> Vec<Band> {
            let mut result: Vec<Band> = Vec::new();
            for n in 1..=5 {
                let state = code % 3;
                code /= 3;
                if state == 0 {
                    continue;
                }
                let hidden = state == 2;
                if let Some(last) = result.last_mut()
                    && last.last + 1 == n
                    && last.hidden == hidden
                {
                    last.last = n;
                } else {
                    result.push(Band {
                        first: n,
                        last: n,
                        hidden,
                    });
                }
            }
            result
        }
        fn at(bands: &[Band], n: usize) -> Option<bool> {
            bands
                .iter()
                .find(|b| (b.first..=b.last).contains(&n))
                .map(|b| b.hidden)
        }
        let cases: Vec<_> = (0..3usize.pow(5)).map(bands).collect();
        for old in &cases {
            for updates in &cases {
                let mut result = Bands(old.clone());
                result.assign(updates.clone());
                result.validate(None).unwrap();
                for n in 1..=5 {
                    assert_eq!(at(&result.0, n), at(updates, n).or_else(|| at(old, n)));
                }
                assert!(
                    result
                        .0
                        .windows(2)
                        .all(|p| p[0].last + 1 != p[1].first || p[0].hidden != p[1].hidden)
                );
            }
        }
    }
}
