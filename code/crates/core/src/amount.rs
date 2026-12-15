//! Session evidence is only comparable after the user confirms the same CNY
//! total and tax basis. Never infer an exchange rate or round an input.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum AmountCheck {
    Stale,
    Pending,
    Equal,
    Difference(i64),
}

#[derive(Debug, Copy, Clone)]
pub struct AmountEvidence<'a> {
    pub raw: &'a str,
    pub current: bool,
    pub confirmed: bool,
}

fn cents(value: &str) -> Option<i64> {
    if value.len() > 128 {
        return None;
    }
    let value = value.trim();
    let value = value.strip_suffix('元').unwrap_or(value).trim_end();
    let value = value
        .strip_prefix(['¥', '￥'])
        .or_else(|| value.strip_prefix("CNY"))
        .unwrap_or(value)
        .trim_start();
    let negative = value.starts_with('-');
    let value = value.strip_prefix('-').unwrap_or(value);
    let (integer, fraction) = match value.split_once('.') {
        Some((integer, frac)) if matches!(frac.len(), 1 | 2) => (integer, frac),
        Some(_) => return None,
        None => (value, ""),
    };
    let mut whole = 0i64;
    let mut length = 0;
    for (i, group) in integer.split(',').enumerate() {
        if group.is_empty()
            || (i == 0 && integer.contains(',') && group.len() > 3)
            || (i != 0 && group.len() != 3)
        {
            return None;
        }
        length += group.len();
        if length > 15 {
            return None;
        }
        for ch in group.bytes() {
            if !ch.is_ascii_digit() {
                return None;
            }
            whole = whole * 10 + i64::from(ch - b'0');
        }
    }
    let mut total = whole * 100;
    for (ch, k) in fraction.bytes().zip([10, 1]) {
        if !ch.is_ascii_digit() {
            return None;
        }
        total += i64::from(ch - b'0') * k
    }
    Some(if negative { -total } else { total })
}

pub fn check_amounts(items: &[AmountEvidence<'_>]) -> AmountCheck {
    if items.iter().any(|v| !v.current) {
        return AmountCheck::Stale;
    }
    if items.len() < 2 || items.iter().any(|v| !v.confirmed) {
        return AmountCheck::Pending;
    }
    let mut lo = i64::MAX;
    let mut hi = i64::MIN;
    for item in items {
        let Some(value) = cents(item.raw) else {
            return AmountCheck::Pending;
        };
        lo = lo.min(value);
        hi = hi.max(value)
    }
    if hi == lo {
        AmountCheck::Equal
    } else {
        AmountCheck::Difference(hi - lo)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn currency_basis_and_freshness_precede_numeric_comparison() {
        let row = |raw| AmountEvidence {
            raw,
            current: true,
            confirmed: true,
        };
        let mut items = [row("128,000.00 元"), row("￥128000"), row("126000.0")];
        assert_eq!(check_amounts(&items), AmountCheck::Difference(200000));
        items[2].confirmed = false;
        assert_eq!(check_amounts(&items), AmountCheck::Pending);
        items[0].current = false;
        assert_eq!(check_amounts(&items), AmountCheck::Stale);
        assert_eq!(
            check_amounts(&[row("0.01"), row("-0.01")]),
            AmountCheck::Difference(2)
        );
        assert_eq!(
            check_amounts(&[row("1,200.00"), row("CNY 1200")]),
            AmountCheck::Equal
        );
        for bad in [
            "$10.00",
            "1,20",
            "001.005",
            "€1",
            "1万",
            "1.2.3",
            "4e6",
            "NaN",
            "9007199254740992",
        ] {
            assert_eq!(check_amounts(&[row(bad), row(bad)]), AmountCheck::Pending);
        }
    }
}
