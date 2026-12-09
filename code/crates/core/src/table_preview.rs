//! A bounded, read-only projection. Cells retain their original textual values.
#[derive(Debug, Default)]
pub struct TablePreview {
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
    pub malformed: bool,
}

impl TablePreview {
    pub fn parse(source: &str, delimiter: char) -> Self {
        const ROWS: usize = 200;
        const COLUMNS: usize = 24;
        const FIELD_BYTES: usize = 512;
        let mut result = Self::default();
        let mut row = Vec::new();
        let mut field = String::new();
        let mut chars = source.chars().peekable();
        let (mut quoted, mut closed, mut started) = (false, false, false);
        while let Some(ch) = chars.next() {
            let mut literal = ch;
            if quoted {
                if ch == '"' {
                    if chars.next_if_eq(&'"').is_some() {
                        literal = '"';
                    } else {
                        quoted = false;
                        closed = true;
                        continue;
                    }
                }
            } else if ch == delimiter || matches!(ch, '\n' | '\r') {
                if row.len() < COLUMNS {
                    row.push(std::mem::take(&mut field));
                } else {
                    result.truncated = true;
                    field.clear();
                }
                closed = false;
                started = false;
                if ch != delimiter {
                    if ch == '\r' {
                        chars.next_if_eq(&'\n');
                    }
                    result.rows.push(std::mem::take(&mut row));
                    if result.rows.len() == ROWS {
                        result.truncated |= chars.peek().is_some();
                        return result;
                    }
                }
                continue;
            } else if ch == '"' && !started {
                quoted = true;
                started = true;
                continue;
            } else if closed || ch == '"' {
                result.malformed = true;
            }
            started = true;
            if field.len() + literal.len_utf8() <= FIELD_BYTES {
                field.push(literal);
            } else {
                result.truncated = true;
            }
        }
        result.malformed |= quoted;
        if started || !row.is_empty() {
            if row.len() < COLUMNS {
                row.push(field);
            } else {
                result.truncated = true;
            }
            result.rows.push(row);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_empty_and_bounded_cells() {
        let table = TablePreview::parse("001,\"a,b\",\"two\nlines\",\"a\"\"b\",\r\n2,,", ',');
        assert_eq!(table.rows[0], ["001", "a,b", "two\nlines", "a\"b", ""]);
        assert_eq!(table.rows[1], ["2", "", ""]);
        assert!(!table.truncated && !table.malformed);
        assert!(TablePreview::parse("\"open", '\t').malformed);
        let full = TablePreview::parse(&"一\t2\n".repeat(201), '\t');
        assert_eq!(full.rows.len(), 200);
        assert!(full.truncated);
    }
}
