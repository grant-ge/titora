use super::super::{Workbook, attr, invalid, spreadsheet, xml_text};
use quick_xml::{NsReader, events::Event};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    ops::RangeInclusive,
};

#[derive(Clone)]
pub(super) struct Area {
    pub rows: RangeInclusive<usize>,
    pub cols: RangeInclusive<usize>,
}
#[derive(Default)]
pub(super) struct Regions {
    pub areas: Vec<Area>,
    pub titles_r: Option<RangeInclusive<usize>>,
    pub titles_c: Option<RangeInclusive<usize>>,
}

fn bounds(a: usize, b: usize) -> io::Result<RangeInclusive<usize>> {
    if a == 0 || a > b {
        return Err(invalid(crate::i18n::tr("打印范围无效")));
    }
    Ok(a..=b)
}
impl Regions {
    pub fn includes(&self, row: usize, col: usize) -> bool {
        fn on_axis(
            position: usize,
            band: &RangeInclusive<usize>,
            titles: Option<&RangeInclusive<usize>>,
        ) -> bool {
            band.contains(&position)
                || titles
                    .is_some_and(|title| title.start() <= band.end() && title.contains(&position))
        }
        self.areas.iter().any(|a| {
            on_axis(row, &a.rows, self.titles_r.as_ref())
                && on_axis(col, &a.cols, self.titles_c.as_ref())
        })
    }

    pub fn read(xml: &str, sheet: &str, index: usize, use_area: bool) -> io::Result<Self> {
        let mut r = NsReader::from_str(xml);
        let mut result = Self::default();
        loop {
            let (ns, ev) = r.read_resolved_event().map_err(invalid)?;
            match ev {
                Event::Start(e)
                    if spreadsheet(&ns) && e.local_name().as_ref() == b"definedName" =>
                {
                    if attr(&e, b"localSheetId")?.as_deref() != Some(index.to_string().as_str()) {
                        continue;
                    }
                    let name = attr(&e, b"name")?.unwrap_or_default();
                    if !matches!(name.as_str(), "_xlnm.Print_Area" | "_xlnm.Print_Titles") {
                        continue;
                    }
                    if name == "_xlnm.Print_Area" && !use_area {
                        continue;
                    }
                    let expr = xml_text(&mut r, &e, false)?;
                    // Match the exact sheet qualifier before splitting areas; quoted names may contain commas or apostrophes.
                    let quoted = format!("'{}'!", sheet.replace('\'', "''"));
                    let plain = format!("{sheet}!");
                    let mut tail = expr.as_str();
                    loop {
                        let body = tail
                            .trim_start()
                            .strip_prefix(&quoted)
                            .or_else(|| tail.trim_start().strip_prefix(&plain))
                            .ok_or_else(|| {
                                invalid(crate::i18n::tr("打印范围应引用当前工作表中的固定地址"))
                            })?;
                        let (part, next) = body
                            .split_once(',')
                            .map_or((body, None), |(a, b)| (a, Some(b)));
                        let addr = part.trim().replace('$', "");
                        let (from, to) = addr.split_once(':').unwrap_or((&addr, &addr));
                        if name == "_xlnm.Print_Area" {
                            let (y, x) = Workbook::cell_position(from)?;
                            let (y2, x2) = Workbook::cell_position(to)?;
                            result.areas.push(Area {
                                rows: bounds(y, y2)?,
                                cols: bounds(x, x2)?,
                            });
                        } else if from.bytes().all(|c| c.is_ascii_digit()) {
                            let first = Workbook::cell_position(&format!("A{from}"))?.0;
                            let last = Workbook::cell_position(&format!("A{to}"))?.0;
                            result.titles_r = Some(bounds(first, last)?);
                        } else {
                            let first = Workbook::cell_position(&format!("{from}1"))?.1;
                            let last = Workbook::cell_position(&format!("{to}1"))?.1;
                            result.titles_c = Some(bounds(first, last)?);
                        }
                        if let Some(next) = next {
                            tail = next
                        } else {
                            break;
                        }
                    }
                }
                Event::Eof => return Ok(result),
                _ => {}
            }
        }
    }
}

pub(super) struct Setup {
    pub paper: (f64, f64),
    pub margins: [f64; 4], // left, right, top, bottom, in points
    pub scale: f64,
    pub fit: Option<(usize, usize)>,
    pub across: bool,
    pub lines: bool,
    pub center_x: bool,
    pub center_y: bool,
    pub row_heights: BTreeMap<usize, f64>,
    pub col_widths: BTreeMap<usize, f64>,
    pub default_row: f64,
    pub default_col: f64,
    pub row_breaks: BTreeSet<usize>,
    pub col_breaks: BTreeSet<usize>,
    pub merges: Vec<Area>,
}
fn col_width(chars: f64) -> f64 {
    // OOXML stored width -> 96-dpi pixels, using Calibri 11's seven-pixel maximum digit width.
    (((256. * chars + 18.) / 256. * 7.).floor()) * 0.75
}
impl Setup {
    pub fn row_height(&self, row: usize, visibility: &super::super::SheetVisibility) -> f64 {
        if visibility.rows.contains(row) {
            self.row_heights
                .get(&row)
                .copied()
                .unwrap_or(self.default_row)
        } else {
            0.
        }
    }
    pub fn column_width(&self, col: usize, visibility: &super::super::SheetVisibility) -> f64 {
        if visibility.columns.contains(col) {
            self.col_widths
                .get(&col)
                .copied()
                .unwrap_or(self.default_col)
        } else {
            0.
        }
    }

    pub fn read(
        xml: &str,
        options: super::SheetPrintOptions,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<Self> {
        let mut s = Self {
            paper: (612., 792.),
            margins: [50.4, 50.4, 54., 54.],
            scale: 1.,
            fit: None,
            across: false,
            lines: false,
            center_x: false,
            center_y: false,
            row_heights: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            default_row: 15.,
            default_col: 48.,
            row_breaks: BTreeSet::new(),
            col_breaks: BTreeSet::new(),
            merges: Vec::new(),
        };
        let mut r = NsReader::from_str(xml);
        let mut row_no = 0;
        let mut fit = false;
        let mut limits = (1, 1);
        let mut path = Vec::<Vec<u8>>::new();
        let mut next_check = 0;
        loop {
            let offset = r.buffer_position();
            if offset >= next_check {
                check()?;
                next_check = offset.saturating_add(32 * 1024);
            }
            let (ns, ev) = r.read_resolved_event().map_err(invalid)?;
            let open = matches!(ev, Event::Start(_));
            match ev {
                Event::Start(e) | Event::Empty(e) => {
                    let local = e.local_name();
                    let tag = if spreadsheet(&ns) {
                        local.as_ref()
                    } else {
                        b"?"
                    };
                    let val = |k: &[u8]| attr(&e, k);
                    let flag = |k: &[u8]| {
                        Ok::<_, io::Error>(matches!(val(k)?.as_deref(), Some("1" | "true")))
                    };
                    let int = |k: &[u8], d: usize| -> io::Result<usize> {
                        val(k)?
                            .map(|v| v.parse().map_err(invalid))
                            .transpose()
                            .map(|v| v.unwrap_or(d))
                    };
                    let num = |k: &[u8], d: f64| -> io::Result<f64> {
                        let n = val(k)?
                            .map(|v| v.parse::<f64>().map_err(invalid))
                            .transpose()?
                            .unwrap_or(d);
                        if !n.is_finite() || n < 0. {
                            return Err(invalid(crate::i18n::tr("工作表打印尺寸无效")));
                        }
                        Ok(n)
                    };
                    match (path.last().map(Vec::as_slice), tag) {
                        (Some(b"sheetPr"), b"pageSetUpPr") => fit = flag(b"fitToPage")?,
                        (Some(b"worksheet"), b"sheetFormatPr") => {
                            s.default_row = num(b"defaultRowHeight", 15.)?;
                            if val(b"defaultColWidth")?.is_some() {
                                s.default_col = col_width(num(b"defaultColWidth", 0.)?)
                            }
                            if flag(b"zeroHeight")? {
                                s.default_row = 0.;
                            }
                        }
                        (Some(b"worksheet"), b"pageSetup") => {
                            s.paper = match int(b"paperSize", 1)? {
                                0 | 1 => (612., 792.),
                                5 => (612., 1008.),
                                8 => (841.89, 1190.55),
                                9 => (595.28, 841.89),
                                11 => (419.53, 595.28),
                                n => {
                                    return Err(invalid(crate::ui_format!(
                                        "暂不支持纸张编号 {n}",
                                        "Unsupported paper size {n}"
                                    )));
                                }
                            };
                            if val(b"orientation")?.as_deref() == Some("landscape") {
                                s.paper = (s.paper.1, s.paper.0)
                            }
                            limits = (int(b"fitToWidth", 1)?, int(b"fitToHeight", 1)?);
                            s.scale = num(b"scale", 100.)? / 100.;
                            s.across = val(b"pageOrder")?.as_deref() == Some("overThenDown");
                        }
                        (Some(b"worksheet"), b"pageMargins") => {
                            for (i, k) in [b"left".as_slice(), b"right", b"top", b"bottom"]
                                .iter()
                                .enumerate()
                            {
                                s.margins[i] = 72. * num(k, s.margins[i] / 72.)?;
                            }
                        }
                        (Some(b"worksheet"), b"printOptions") => {
                            s.lines = flag(b"gridLines")?;
                            s.center_x = flag(b"horizontalCentered")?;
                            s.center_y = flag(b"verticalCentered")?;
                        }
                        (Some(b"cols"), b"col") => {
                            let lo = int(b"min", 0)?;
                            let hi = int(b"max", 0)?;
                            if lo == 0 || hi < lo || hi > 16384 {
                                return Err(invalid(crate::i18n::tr("列宽范围无效")));
                            }
                            let width = if flag(b"hidden")? {
                                0.
                            } else if val(b"width")?.is_some() {
                                col_width(num(b"width", 0.)?)
                            } else {
                                s.default_col
                            };
                            for c in lo..=hi {
                                s.col_widths.insert(c, width);
                            }
                        }
                        (Some(b"sheetData"), b"row") => {
                            row_no = int(b"r", row_no + 1)?;
                            if row_no > 0 {
                                let h = if flag(b"hidden")? {
                                    0.
                                } else {
                                    num(
                                        b"ht",
                                        if s.default_row == 0. {
                                            15.
                                        } else {
                                            s.default_row
                                        },
                                    )?
                                };
                                s.row_heights.insert(row_no, h);
                            }
                        }
                        (Some(b"rowBreaks"), b"brk") => {
                            s.row_breaks.insert(int(b"id", 0)?);
                        }
                        (Some(b"colBreaks"), b"brk") => {
                            s.col_breaks.insert(int(b"id", 0)?);
                        }
                        (Some(b"mergeCells"), b"mergeCell") => {
                            let addr = val(b"ref")?.unwrap_or_default();
                            let (a, b) = addr
                                .split_once(':')
                                .ok_or_else(|| invalid(crate::i18n::tr("无效的合并单元格")))?;
                            let (y, x) = Workbook::cell_position(a)?;
                            let (y2, x2) = Workbook::cell_position(b)?;
                            s.merges.push(Area {
                                rows: bounds(y, y2)?,
                                cols: bounds(x, x2)?,
                            });
                        }
                        _ => {}
                    }
                    if open {
                        path.push(tag.to_vec());
                    }
                }
                Event::End(_) => {
                    path.pop();
                }
                Event::Eof => break,
                _ => {}
            }
        }
        use super::{SheetOrientation, SheetScaling};
        let (width, height) = s.paper;
        if (options.orientation == SheetOrientation::Portrait && width > height)
            || (options.orientation == SheetOrientation::Landscape && height > width)
        {
            s.paper = (height, width);
        }
        match options.scaling {
            SheetScaling::Workbook => s.fit = fit.then_some(limits),
            SheetScaling::ActualSize => s.scale = 1.,
            SheetScaling::FitWidth => {
                s.fit = Some((1, 0));
                s.scale = 1.;
            }
        }
        if !(0.1..=4.).contains(&s.scale)
            || s.paper.0 <= s.margins[0] + s.margins[1]
            || s.paper.1 <= s.margins[2] + s.margins[3]
        {
            return Err(invalid(crate::i18n::tr("纸张、缩放或页边距无效")));
        }
        Ok(s)
    }
}
