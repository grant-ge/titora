use super::{attr, invalid, ordinary_only};
use quick_xml::events::BytesStart;
use serde::{Deserialize, Serialize};
use std::{fmt, io, str::FromStr};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Operator {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Operator {
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Equal => ("=", "equal"),
            Self::NotEqual => ("<>", "notEqual"),
            Self::Less => ("<", "lessThan"),
            Self::LessEqual => ("<=", "lessThanOrEqual"),
            Self::Greater => (">", "greaterThan"),
            Self::GreaterEqual => (">=", "greaterThanOrEqual"),
        }
    }
    // Match the longer spelling before its one-character prefix.
    const ALL: [Self; 6] = [
        Self::NotEqual,
        Self::LessEqual,
        Self::GreaterEqual,
        Self::Less,
        Self::Greater,
        Self::Equal,
    ];
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::workbook) struct Comparison {
    op: Operator,
    threshold: f64,
}

impl Comparison {
    fn new(op: Operator, raw: &str) -> io::Result<Self> {
        let threshold = raw
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| invalid(crate::i18n::tr("请输入有限数值，例如 >=7 或 >=7 && <10")))?;
        Ok(Self { op, threshold })
    }
    pub(in crate::workbook) fn read(e: &BytesStart<'_>) -> io::Result<Self> {
        if !e
            .attributes()
            .all(|a| a.is_ok_and(|a| matches!(a.key.as_ref(), b"operator" | b"val")))
        {
            return Err(ordinary_only());
        }
        let name = attr(e, b"operator")?;
        let op = Operator::ALL
            .into_iter()
            .find(|op| op.names().1 == name.as_deref().unwrap_or("equal"))
            .ok_or_else(ordinary_only)?;
        Self::new(op, &attr(e, b"val")?.ok_or_else(ordinary_only)?).map_err(|_| ordinary_only())
    }
    fn matches(&self, n: f64) -> bool {
        match self.op {
            Operator::Equal => n == self.threshold,
            Operator::NotEqual => n != self.threshold,
            Operator::Less => n < self.threshold,
            Operator::LessEqual => n <= self.threshold,
            Operator::Greater => n > self.threshold,
            Operator::GreaterEqual => n >= self.threshold,
        }
    }
}

impl FromStr for Comparison {
    type Err = io::Error;
    fn from_str(s: &str) -> io::Result<Self> {
        let s = s.trim();
        for op in Operator::ALL {
            if let Some(n) = s.strip_prefix(op.names().0) {
                return Self::new(op, n);
            }
        }
        Self::new(Operator::Equal, s)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::workbook) struct Numeric {
    pub and: bool,
    pub comparisons: Vec<Comparison>,
}

impl Numeric {
    pub fn valid(&self) -> bool {
        (1..=2).contains(&self.comparisons.len())
            && self.comparisons.iter().all(|c| c.threshold.is_finite())
    }
    pub fn matches(&self, n: f64) -> bool {
        if self.and {
            self.comparisons.iter().all(|c| c.matches(n))
        } else {
            self.comparisons.iter().any(|c| c.matches(n))
        }
    }
    pub fn xml(&self, prefix: &str) -> String {
        use std::fmt::Write;
        let and = if self.and { r#" and="1""# } else { "" };
        let mut s = format!("<{prefix}customFilters{and}>");
        for c in &self.comparisons {
            write!(
                s,
                r#"<{prefix}customFilter operator="{}" val="{}"/>"#,
                c.op.names().1,
                c.threshold
            )
            .unwrap();
        }
        write!(s, "</{prefix}customFilters>").unwrap();
        s
    }
}

impl FromStr for Numeric {
    type Err = io::Error;
    fn from_str(s: &str) -> io::Result<Self> {
        let and = s.contains("&&");
        let comparisons = s
            .split(if and { "&&" } else { "||" })
            .map(str::parse)
            .collect::<io::Result<Vec<_>>>()?;
        let result = Self { and, comparisons };
        if !result.valid() {
            return Err(invalid(crate::i18n::tr("一列最多可组合两个数值条件")));
        }
        Ok(result)
    }
}

impl fmt::Display for Numeric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, c) in self.comparisons.iter().enumerate() {
            if i > 0 {
                f.write_str(if self.and { " && " } else { " || " })?;
            }
            write!(f, "{}{}", c.op.names().0, c.threshold)?;
        }
        Ok(())
    }
}
