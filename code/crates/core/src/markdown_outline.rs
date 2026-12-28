//! Source locations for the headings in one Markdown revision.
use crate::markdown_word::parser::{Node, Tree};
use std::{collections::HashMap, io};

#[derive(Debug, PartialEq, Eq)]
pub struct MarkdownHeading {
    pub title: String,
    pub anchor: String,
    /// ATX or Setext heading level, in the range 1–6.
    pub level: u8,
    /// Number of enclosing sections, including when the document skips a level.
    pub depth: usize,
    /// Zero-based source line, suitable for the editor cursor.
    pub row: u32,
}

pub struct MarkdownOutline {
    pub headings: Vec<MarkdownHeading>,
}

impl MarkdownOutline {
    pub fn parse(text: &str) -> io::Result<Self> {
        let tree = Tree::parse(text)?;
        Ok(Self::from_tree(&tree, text))
    }

    pub(crate) fn from_tree(tree: &Tree, text: &str) -> Self {
        let mut pending = vec![tree.root()];
        let mut source_lines = text.lines().enumerate().peekable();
        let mut levels = Vec::with_capacity(6);
        let mut headings = Vec::new();
        let mut slugs = HashMap::new();
        while let Some(node) = pending.pop() {
            match node.kind() {
                "heading" => {
                    let level = node.heading() as u8;
                    while levels.last().is_some_and(|last| *last >= level) {
                        levels.pop();
                    }
                    headings.push(MarkdownHeading {
                        title: heading_text(node),
                        anchor: unique_slug(node.heading_slug(), &mut slugs),
                        level,
                        depth: levels.len(),
                        row: heading_row(node, &mut source_lines),
                    });
                    levels.push(level);
                }
                "document" | "block_quote" | "list" | "item" | "tasklist" => {
                    let start = pending.len();
                    pending.extend(node.children());
                    pending[start..].reverse();
                }
                _ => {}
            }
        }
        Self { headings }
    }

    /// Resolve the percent-encoded fragment in a file URL.
    pub fn fragment_row(&self, fragment: &str) -> Option<u32> {
        let slug = percent_encoding::percent_decode_str(fragment)
            .decode_utf8()
            .ok()?;
        self.headings
            .iter()
            .find(|h| h.anchor == slug)
            .map(|h| h.row)
    }

    /// Find the last heading at or before the cursor, independently of its label.
    pub fn section_at(&self, row: u32) -> Option<usize> {
        self.headings
            .partition_point(|heading| heading.row <= row)
            .checked_sub(1)
    }
}

pub(crate) fn unique_slug(base: String, used: &mut HashMap<String, usize>) -> String {
    let mut suffix = used.get(&base).copied().unwrap_or(0);
    let slug = loop {
        let candidate = if suffix == 0 {
            base.clone()
        } else {
            format!("{base}-{suffix}")
        };
        suffix += 1;
        if !used.contains_key(&candidate) {
            break candidate;
        }
    };
    if slug != base {
        used.insert(slug.clone(), 1);
    }
    used.insert(base, suffix);
    slug
}

fn heading_row(
    node: Node<'_>,
    lines: &mut std::iter::Peekable<std::iter::Enumerate<std::str::Lines<'_>>>,
) -> u32 {
    let start = (node.line() - 1) as usize;
    // Only nonempty level 1/2 headings can be Setext. cmark-gfm 0.29
    // can return uninitialized string content for an empty ATX heading.
    if node.heading() > 2 || node.children().next().is_none() {
        return start as u32;
    }
    let content = node.block_content();
    // Setext nodes can include preceding link definitions in their source range.
    // The block's string content excludes the definitions and keeps physical newlines.
    if content.ends_with('\n') {
        let height = content.lines().count();
        let last = (node.end_line() - 1) as usize;
        let first = last.saturating_sub(1).max(start + height);
        while lines.next_if(|(row, _)| *row < first).is_some() {}
        let marker = if node.heading() == 1 { b'=' } else { b'-' };
        while let Some((row, line)) = lines.next_if(|(row, _)| *row <= last) {
            let underline = line.trim_start_matches([' ', '\t', '>']).trim_end();
            if !underline.is_empty() && underline.bytes().all(|b| b == marker) {
                return (row - height) as u32;
            }
        }
    }
    start as u32
}

fn heading_text(heading: Node<'_>) -> String {
    let mut text = String::new();
    let mut pending = vec![heading];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "linebreak" | "softbreak" => text.push(' '),
            "html_inline" => {}
            _ => text.push_str(node.text()),
        }
        let start = pending.len();
        pending.extend(node.children());
        pending[start..].reverse();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
