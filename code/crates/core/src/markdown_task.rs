//! Locate the single GFM status byte without serializing its containing list.
use markdown::{ParseOptions, mdast::Node, to_mdast};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkdownTask {
    pub offset: usize,
    pub checked: bool,
}

impl MarkdownTask {
    /// The preview supplies the start offset and state of a parsed GFM list item.
    pub fn from_item(
        item_start: usize,
        bytes: impl Iterator<Item = u8>,
        checked: bool,
    ) -> Option<Self> {
        let mut bytes = bytes.enumerate().peekable();
        let mut digits = 0;
        while bytes.next_if(|(_, b)| b.is_ascii_digit()).is_some() {
            digits += 1;
            if digits > 9 {
                return None;
            }
        }
        match (digits, bytes.next()?.1) {
            (0, b'-' | b'*' | b'+') | (1..=9, b'.' | b')') => {}
            _ => return None,
        }
        if !bytes.next()?.1.is_ascii_whitespace() {
            return None;
        }
        let (_, bracket) = bytes.find(|(_, b)| !b.is_ascii_whitespace())?;
        let (offset, state) = bytes.next()?;
        if bracket != b'[' || bytes.next()?.1 != b']' {
            return None;
        }
        let value = match state {
            b'x' | b'X' => true,
            b' ' => false,
            _ => return None,
        };
        (value == checked).then_some(Self {
            offset: item_start + offset,
            checked,
        })
    }

    /// Keyboard commands operate on an actual parsed task on the caret's source line.
    pub fn on_line(source: &str, caret: usize) -> io::Result<Option<Self>> {
        let Some(before) = source.get(..caret) else {
            return Ok(None);
        };
        let start = before.rfind('\n').map_or(0, |i| i + 1);
        let end = source[caret..]
            .find('\n')
            .map_or(source.len(), |i| caret + i);
        let root =
            to_mdast(source, &ParseOptions::gfm()).map_err(|e| io::Error::other(e.to_string()))?;
        let mut nodes = vec![&root];
        while let Some(node) = nodes.pop() {
            let Some(pos) = node.position() else { continue };
            if pos.end.offset < start || pos.start.offset > end {
                continue;
            }
            if let Node::ListItem(item) = node
                && let Some(checked) = item.checked
                && let Some(task) = Self::from_item(
                    pos.start.offset,
                    source[pos.start.offset..].bytes(),
                    checked,
                )
                && (start..=end).contains(&task.offset)
            {
                return Ok(Some(task));
            }
            if let Some(children) = node.children() {
                nodes.extend(children.iter().rev());
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_quoted_ordered_task_changes_only_its_marker() {
        let original =
            "报价 😀\n\n> 1. [ ] 报价\n>    - [X] 附件\n>    - [ ] 附件\n\n\t- [ ] 示例\n";
        for (i, state) in original
            .match_indices("] ")
            .take(3)
            .zip([false, true, false])
        {
            let offset = i.0 - 1;
            let task = MarkdownTask::on_line(original, offset + 3)
                .unwrap()
                .unwrap();
            assert_eq!(
                task,
                MarkdownTask {
                    offset,
                    checked: state
                }
            );
            let mut updated = original.to_string();
            updated.replace_range(offset..offset + 1, if state { " " } else { "x" });
            assert_eq!(
                MarkdownTask::on_line(&updated, offset)
                    .unwrap()
                    .unwrap()
                    .checked,
                !state
            );
            assert_eq!(&updated[offset + 1..], &original[offset + 1..]);
        }
        assert!(
            MarkdownTask::on_line(original, original.find("示例").unwrap())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn task_marker_may_follow_the_list_bullet_on_the_next_line() {
        let md = "1.\n   [ ] 第一项";
        let mark = md.find('[').unwrap() + 1;
        assert_eq!(
            MarkdownTask::on_line(md, md.len()).unwrap().unwrap().offset,
            mark
        );
        assert!(MarkdownTask::on_line(md, 0).unwrap().is_none());
    }

    #[test]
    fn rejects_code_literals_escapes_and_stale_preview_state() {
        let md = "正常的 [x] 文字\n\n- \\[ ] 普通条目\n\n```md\n- [ ] 示例\n```\n\n- [x] 真任务";
        for text in ["文字", "普通条目", "示例"] {
            assert!(
                MarkdownTask::on_line(md, md.find(text).unwrap())
                    .unwrap()
                    .is_none()
            );
        }
        let i = md.rfind("- [x]").unwrap();
        assert!(MarkdownTask::from_item(i, md[i..].bytes(), false).is_none());
        assert!(
            MarkdownTask::on_line(md, md.len())
                .unwrap()
                .unwrap()
                .checked
        );
    }
}
