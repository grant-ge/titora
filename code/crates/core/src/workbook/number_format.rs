//! Number formats shared by editing, the worksheet grid, and printed output.
use super::{attr, input_style::index, invalid, spreadsheet};
use quick_xml::{NsReader, events::Event};
use std::{collections::BTreeMap, io};

#[derive(Default)]
pub(super) struct NumberFormats {
    formats: BTreeMap<usize, String>,
    xfs: Vec<usize>,
}
impl NumberFormats {
    pub(super) fn read(xml: &str) -> io::Result<Self> {
        let mut r = NsReader::from_str(xml);
        let mut parents = Vec::<Vec<u8>>::new();
        let mut formats = BTreeMap::new();
        let mut xfs = Vec::new();
        loop {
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
                    match (parents.last().map(Vec::as_slice), tag) {
                        (Some(b"numFmts"), b"numFmt") => {
                            if let (Some(id), Some(code)) =
                                (index(&e, b"numFmtId")?, attr(&e, b"formatCode")?)
                            {
                                formats.insert(id, code);
                            }
                        }
                        (Some(b"cellXfs"), b"xf") => xfs.push(index(&e, b"numFmtId")?.unwrap_or(0)),
                        _ => {}
                    }
                    if open {
                        parents.push(tag.to_vec());
                    }
                }
                Event::End(_) => {
                    parents.pop();
                }
                Event::Eof => return Ok(Self { formats, xfs }),
                Event::DocType(_) => return Err(invalid(crate::i18n::tr("不支持 DTD"))),
                _ => {}
            }
        }
    }

    fn id(&self, style: usize) -> io::Result<usize> {
        if style == 0 && self.xfs.is_empty() {
            return Ok(0);
        }
        self.xfs
            .get(style)
            .copied()
            .ok_or_else(|| invalid(crate::i18n::tr("单元格样式索引无效")))
    }
    pub(super) fn is_text(&self, style: usize) -> bool {
        self.code(style).ok() == Some("@")
    }
    pub(super) fn number(&self, style: usize, value: f64) -> io::Result<String> {
        let code = self.code(style)?;
        format_number(code, value)
    }
    pub(super) fn parse_input(&self, style: usize, raw: &str) -> Option<f64> {
        if let Ok(n) = raw.parse::<f64>() {
            return n.is_finite().then_some(n);
        }
        let pattern = DecimalPattern::read(self.code(style).ok()?).ok()?;
        pattern.parse_input(raw)
    }
    fn code(&self, style: usize) -> io::Result<&str> {
        let id = self.id(style)?;
        Ok(match self.formats.get(&id) {
            Some(code) => code.as_str(),
            None => match id {
                0 => "General",
                1 => "0",
                2 => "0.00",
                3 => "#,##0",
                4 => "#,##0.00",
                9 => "0%",
                10 => "0.00%",
                49 => "@",
                _ => {
                    return Err(invalid(crate::ui_format!(
                        "暂不支持数字格式编号 {id}",
                        "Unsupported number format ID {id}"
                    )));
                }
            },
        })
    }
}

fn format_number(code: &str, value: f64) -> io::Result<String> {
    if !value.is_finite() {
        return Err(invalid(crate::i18n::tr("无法显示非有限数值")));
    }
    if code.eq_ignore_ascii_case("general") || code == "@" {
        return Ok(value.to_string());
    }
    Ok(DecimalPattern::read(code)?.format(value))
}

struct DecimalPattern {
    places: usize,
    currency: &'static str,
    grouped: bool,
    percent: bool,
}

impl DecimalPattern {
    fn read(code: &str) -> io::Result<Self> {
        // Only format recognized patterns; serial dates or accounting styles require different semantics.
        let mut pattern = code;
        let mut currency = "";
        for prefix in ["¥", "￥", "$", "€", "£"] {
            if let Some(tail) = pattern
                .strip_prefix('"')
                .and_then(|q| q.strip_prefix(prefix))
                .and_then(|q| q.strip_prefix('"'))
                .or_else(|| pattern.strip_prefix(prefix))
            {
                currency = prefix;
                pattern = tail;
                break;
            }
        }
        let percent = pattern.ends_with('%');
        let pattern = pattern.strip_suffix('%').unwrap_or(pattern);
        let (whole, fraction) = pattern.split_once('.').unwrap_or((pattern, ""));
        if !matches!(whole, "0" | "#,##0")
            || fraction.len() > 15
            || !fraction.bytes().all(|c| c == b'0')
        {
            return Err(invalid(crate::ui_format!(
                "暂不支持数字格式 {code}",
                "Unsupported number format {code}"
            )));
        }
        Ok(Self {
            places: fraction.len(),
            grouped: whole.contains(','),
            percent,
            currency,
        })
    }
    fn format(&self, value: f64) -> String {
        let digits = decimal_digits(value.abs(), self.places, self.percent);
        let (integer, decimal) = digits.split_at(digits.len() - self.places);
        let mut out = if value < 0. {
            "-".to_owned()
        } else {
            String::new()
        };
        out.push_str(self.currency);
        for (i, d) in integer.bytes().enumerate() {
            if self.grouped && i > 0 && (integer.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(d as char);
        }
        if !decimal.is_empty() {
            out.push('.');
            out.push_str(decimal);
        }
        if self.percent {
            out.push('%')
        }
        out
    }

    // A plain number is always the stored value. Decorations are interpreted only
    // when they match the destination format, including the currency and grouping.
    fn parse_input(&self, raw: &str) -> Option<f64> {
        let body = raw.trim_start_matches(['+', '-']);
        let sign = &raw[..raw.len() - body.len()];
        if sign.len() > 1 {
            return None;
        }
        let body = body.strip_prefix(self.currency).unwrap_or(body);
        let (body, exponent) = match body.strip_suffix('%') {
            Some(body) if self.percent => (body, "e-2"),
            Some(_) => return None,
            None => (body, ""),
        };
        let (whole, fraction) = body.split_once('.').unwrap_or((body, ""));
        if !fraction.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        if whole.contains(',') {
            if !self.grouped {
                return None;
            }
            for (i, group) in whole.split(',').enumerate() {
                let len = group.len();
                if !(1..=3).contains(&len)
                    || (i > 0 && len != 3)
                    || !group.bytes().all(|c| c.is_ascii_digit())
                {
                    return None;
                }
            }
        } else if !whole.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        if whole.is_empty() && fraction.is_empty() {
            return None;
        }
        let n: f64 = format!("{sign}{}.{fraction}{exponent}", whole.replace(',', ""))
            .parse()
            .ok()?;
        n.is_finite().then_some(n)
    }
}

// Round the stored decimal to the display precision, including midpoint ties away
// from zero. Rust's float formatting uses half-even and can change a printed cent.
fn decimal_digits(value: f64, places: usize, percent: bool) -> String {
    let source = value.to_string();
    let (whole, decimal) = source.split_once('.').unwrap_or((&source, ""));
    let mut digits = [whole.as_bytes(), decimal.as_bytes()].concat();
    let end = whole.len() + usize::from(percent) * 2 + places;
    let round = digits.get(end).is_some_and(|d| *d >= b'5');
    digits.resize(end, b'0');
    if round {
        let mut carry = true;
        for d in digits.iter_mut().rev() {
            if *d < b'9' {
                *d += 1;
                carry = false;
                break;
            }
            *d = b'0';
        }
        if carry {
            digits.insert(0, b'1');
        }
    }
    let redundant = digits
        .iter()
        .take(digits.len() - places - 1)
        .take_while(|d| **d == b'0')
        .count();
    String::from_utf8(digits[redundant..].to_vec()).expect("decimal digits are ASCII")
}
