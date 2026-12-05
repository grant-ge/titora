//! Connect commentsExtended records to the last paragraph of each Word comment.
use super::{Package, content::CommentBody, invalid, xml};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

const EXTENDED: &str = "http://schemas.microsoft.com/office/2011/relationships/commentsExtended";

pub(super) struct Message {
    pub author: String,
    pub body: CommentBody,
    pub done: Option<bool>,
    // Zero identifies the root. Other numbers are replies in appendix order.
    pub parent: Option<usize>,
}

pub(super) struct Thread {
    pub root: String,
    pub messages: Vec<Message>,
}

struct Note {
    author: String,
    body: io::Result<CommentBody>,
    parent: Option<usize>,
    children: Vec<usize>,
    done: Option<bool>,
}

fn paragraph_id(value: &str) -> io::Result<u32> {
    if value.len() != 8 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid(crate::i18n::tr("批注段落标识无效")));
    }
    u32::from_str_radix(value, 16).map_err(invalid)
}

pub(super) fn read(
    package: &Package,
    comments: &str,
    references: &[String],
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Vec<Thread>> {
    let extended = package.named_related_xml_checked(EXTENDED, EXTENDED, check)?;
    let anchored: BTreeSet<_> = references.iter().map(String::as_str).collect();
    let mut notes = Vec::new();
    let mut ids = BTreeMap::new();
    let mut paragraphs = BTreeMap::new();
    xml::visit_comments(comments, |node| {
        check()?;
        if node.name != "comment" {
            return Ok(());
        }
        let id = node
            .attr("id")
            .ok_or_else(|| invalid(crate::i18n::tr("批注缺少编号")))?;
        if extended.is_none() && !anchored.contains(id) {
            return Ok(());
        }
        let index = notes.len();
        if ids.insert(id.to_owned(), index).is_some() {
            return Err(invalid(crate::i18n::tr("批注编号重复")));
        }
        let paragraph = if extended.is_some() {
            node.descendants()
                .filter(|n| n.name == "p")
                .last()
                .and_then(|p| p.attr("w14:paraId"))
                .map(paragraph_id)
                .transpose()?
        } else {
            None
        };
        if let Some(key) = paragraph
            && paragraphs.insert(key, index).is_some()
        {
            return Err(invalid(crate::i18n::tr(
                "多条批注使用相同的段落标识，无法确认回复归属",
            )));
        }
        // Unsupported content in a detached thread is never part of the appendix.
        let author = node.attr("author").unwrap_or("").to_owned();
        let body = CommentBody::read(node);
        notes.push(Note {
            author,
            body,
            parent: None,
            children: Vec::new(),
            done: None,
        });
        Ok(())
    })?;
    if let Some((_, metadata)) = extended {
        xml::visit(&metadata, "w15:commentsEx", |node| {
            check()?;
            if node.name != "w15:commentEx" {
                return Ok(());
            }
            let key = paragraph_id(
                node.attr("w15:paraId")
                    .ok_or_else(|| invalid(crate::i18n::tr("批注回复记录缺少段落标识")))?,
            )?;
            let index = *paragraphs
                .get(&key)
                .ok_or_else(|| invalid(crate::i18n::tr("批注回复记录找不到对应段落")))?;
            let note = &mut notes[index];
            if note.done.is_some() {
                return Err(invalid(crate::i18n::tr("批注状态记录重复")));
            }
            note.done = Some(match node.attr("w15:done").unwrap_or("0") {
                "0" | "false" | "off" => false,
                "1" | "true" | "on" => true,
                _ => return Err(invalid(crate::i18n::tr("批注解决状态无效"))),
            });
            if let Some(parent) = node.attr("w15:paraIdParent") {
                note.parent = Some(
                    *paragraphs
                        .get(&paragraph_id(parent)?)
                        .ok_or_else(|| invalid(crate::i18n::tr("批注回复找不到父批注")))?,
                );
            }
            Ok(())
        })?;
    }
    // Preserve sibling order from comments.xml, independently of metadata order.
    for child in 0..notes.len() {
        if let Some(parent) = notes[child].parent {
            notes[parent].children.push(child);
        }
    }

    let mut roots = Vec::new();
    for id in references {
        let index = *ids.get(id).ok_or_else(|| {
            invalid(crate::ui_format!(
                "找不到正文引用的批注 {id}",
                "Comment {id} referenced in the text is missing"
            ))
        })?;
        if notes[index].parent.is_none() {
            roots.push((id, index));
        }
    }
    let mut emitted = vec![false; notes.len()];
    let mut result = Vec::new();
    for (id, index) in roots {
        let mut messages = Vec::new();
        let mut pending = vec![(index, None)];
        while let Some((index, parent)) = pending.pop() {
            check()?;
            let note = &mut notes[index];
            let position = messages.len();
            pending.extend(
                note.children
                    .iter()
                    .rev()
                    .map(|&child| (child, Some(position))),
            );
            emitted[index] = true;
            messages.push(Message {
                parent,
                author: std::mem::take(&mut note.author),
                body: std::mem::replace(&mut note.body, Ok(CommentBody::default()))?,
                done: note
                    .done
                    .or_else(|| (!note.children.is_empty()).then_some(false)),
            });
        }
        result.push(Thread {
            root: id.clone(),
            messages,
        });
    }
    // A referenced reply whose root is detached or cyclic has no trustworthy anchor.
    if references.iter().any(|id| !emitted[ids[id]]) {
        return Err(invalid(crate::i18n::tr(
            "批注回复关系循环或父对话缺少正文引用",
        )));
    }
    Ok(result)
}
