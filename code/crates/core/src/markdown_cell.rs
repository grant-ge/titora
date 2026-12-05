//! Edit a GFM cell at its source position, retaining neighboring markup and table alignment.
use crate::FormatEdit;
use markdown::{
    ParseOptions,
    mdast::{AlignKind, Node, Table},
    to_mdast,
};
use std::{io, ops::Range};

#[derive(Clone, Debug)]
pub struct MarkdownCell {
    pub row: usize,
    pub column: usize,
    pub value: String,
    range: Range<usize>,
    table_line: usize,
    rows: usize,
    width: usize,
    alignment: Vec<AlignKind>,
    missing_leading_pipe: bool,
    missing_trailing_pipe: bool,
}

fn parse(source: &str) -> io::Result<Node> {
    to_mdast(source, &ParseOptions::gfm()).map_err(|e| io::Error::other(e.to_string()))
}

fn tables(root: &Node) -> impl Iterator<Item = &Table> {
    let mut pending = vec![root];
    std::iter::from_fn(move || {
        while let Some(node) = pending.pop() {
            if let Node::Table(t) = node {
                return Some(t);
            }
            if let Some(children) = node.children() {
                pending.extend(children.iter().rev());
            }
        }
        None
    })
}

impl MarkdownCell {
    pub fn at(source: &str, caret: usize) -> io::Result<Option<Self>> {
        if !source.is_char_boundary(caret) {
            return Ok(None);
        }
        let root = parse(source)?;
        for table in tables(&root) {
            for (row, entry) in table.children.iter().enumerate() {
                let Node::TableRow(block) = entry else {
                    continue;
                };
                let Some(pos) = &block.position else { continue };
                if !(pos.start.offset..=pos.end.offset).contains(&caret) {
                    continue;
                }
                for (col, child) in block.children.iter().enumerate() {
                    let Some(span) = child.position() else {
                        continue;
                    };
                    if caret >= span.start.offset
                        && (caret < span.end.offset
                            || (col + 1 == block.children.len() && caret == span.end.offset))
                    {
                        return Ok(Self::read(source, table, row, col));
                    }
                }
            }
        }
        Ok(None)
    }

    fn read(source: &str, table: &Table, row: usize, col: usize) -> Option<Self> {
        let Node::TableRow(block) = table.children.get(row)? else {
            return None;
        };
        let Node::TableCell(cell) = block.children.get(col)? else {
            return None;
        };
        let pos = cell.position.as_ref()?;
        let raw = source.get(pos.start.offset..pos.end.offset)?;
        let range = match (cell.children.first(), cell.children.last()) {
            (Some(first), Some(last)) => {
                first.position()?.start.offset..last.position()?.end.offset
            }
            _ => {
                let pre = raw.strip_prefix('|').map_or(0, |_| 1);
                let padding = raw[pre..]
                    .bytes()
                    .take_while(|&b| matches!(b, b' ' | b'\t'))
                    .count();
                let insert = pos.start.offset + pre + padding.div_ceil(2);
                insert..insert
            }
        };
        Some(Self {
            row: row + 1,
            column: col + 1,
            value: source.get(range.clone())?.to_string(),
            table_line: table.position.as_ref()?.start.line,
            rows: table.children.len(),
            width: block.children.len(),
            alignment: table.align.clone(),
            missing_leading_pipe: col == 0 && !source[pos.start.offset..range.start].contains('|'),
            missing_trailing_pipe: col + 1 == block.children.len()
                && !source[range.end..pos.end.offset].contains('|'),
            range,
        })
    }

    pub fn edit(&self, source: &str, input: &str) -> io::Result<FormatEdit> {
        if input.contains(['\r', '\n', '\0']) {
            return Err(io::Error::other(crate::i18n::tr(
                "单元格内容须为一行 Markdown",
            )));
        }
        if source.get(self.range.clone()) != Some(&self.value) {
            return Err(io::Error::other(crate::i18n::tr(
                "单元格已变化，请重新打开",
            )));
        }
        let mut escaped = String::new();
        let mut odd = false;
        for ch in input.trim_matches([' ', '\t']).chars() {
            if ch == '|' && !odd {
                escaped.push('\\');
            }
            escaped.push(ch);
            odd = ch == '\\' && !odd;
        }
        for explicit_edges in [false, true] {
            let mut text = String::new();
            if explicit_edges && self.missing_leading_pipe {
                text.push_str("| ");
            }
            let start = text.len();
            text.push_str(&escaped);
            let selection = start..text.len();
            if explicit_edges && self.missing_trailing_pipe {
                text.push_str(" |");
            } else if odd && source[self.range.end..].starts_with('|') {
                text.push(' ');
            }
            let mut revised = source.to_owned();
            revised.replace_range(self.range.clone(), &text);
            let root = parse(&revised)?;
            let valid = tables(&root)
                .filter(|t| {
                    t.position
                        .as_ref()
                        .is_some_and(|p| p.start.line == self.table_line)
                        && t.children.len() == self.rows
                        && t.align == self.alignment
                })
                .filter_map(|t| Self::read(&revised, t, self.row - 1, self.column - 1))
                .any(|cell| cell.width == self.width && cell.value == escaped);
            if valid {
                return Ok(FormatEdit {
                    range: self.range.clone(),
                    text,
                    selection,
                });
            }
        }
        Err(io::Error::other(crate::i18n::tr(
            "这段内容会改变表格结构，请调整单元格文字",
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn change(src: &str, key: &str, new: &str) -> String {
        let c = MarkdownCell::at(src, src.find(key).unwrap())
            .unwrap()
            .unwrap();
        let e = c.edit(src, new).unwrap();
        let mut result = src.to_string();
        result.replace_range(e.range, &e.text);
        result
    }
    #[test]
    fn nested_table_retains_markup_spacing_and_duplicate_neighbor() {
        let s = "> | 名称 |   报价   |\n> | :--- | ---: |\n> | **设备** |  `A\\|B`  |\n> | **设备** |  `A\\|B`  |\n";
        let value = "**签订** [条款](合同.md) A|B";
        assert_eq!(
            change(s, "`A", value),
            s.replacen("`A\\|B`", "**签订** [条款](合同.md) A\\|B", 1)
        );
        assert!(
            MarkdownCell::at(s, s.find("---:").unwrap())
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn supports_empty_cells_optional_edges_and_trailing_backslash() {
        let s = "甲 | 乙\n---|---\nA | B\n";
        assert_eq!(change(s, "A", ""), s.replace("A |", "|  |"));
        assert_eq!(change(s, "B", ""), s.replace(" B", "  |"));
        let s = "|甲|乙|\n|---|---|\n||B|\n";
        assert_eq!(change(s, "||B", "x|y"), s.replace("||B", "|x\\|y|B"));
        assert_eq!(change(s, "B", "目录\\"), s.replace("B|", "目录\\ |"));
    }
    #[test]
    fn ignores_fenced_examples_and_refuses_multiline_input() {
        let s = "```\n| X | Y |\n|---|---|\n```\n\n| A | B |\n|---|---|\n";
        assert!(MarkdownCell::at(s, s.find('X').unwrap()).unwrap().is_none());
        let c = MarkdownCell::at(s, s.find('B').unwrap()).unwrap().unwrap();
        assert!(c.edit(s, "x\ny").is_err());
        assert_eq!(c.edit(s, "`a\\|b`").unwrap().text, "`a\\|b`");
    }
}
