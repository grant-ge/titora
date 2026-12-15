use super::*;
use titora_core::{RevisionKind, WordRevision};
actions!(titora_review, [ReviewWord]);

pub(super) struct Review {
    token: Arc<()>,
    revision: u64,
    result: Option<Result<Vec<WordRevision>, String>>,
    authors: Vec<String>,
    author: usize,
    kind: Option<RevisionKind>,
    matching: Vec<usize>,
    selected: usize,
}

impl Review {
    #[cfg(all(feature = "native-checks", target_os = "macos"))]
    pub(super) fn count(&self) -> usize {
        self.matching.len()
    }
    fn author(&self) -> Option<&str> {
        self.author
            .checked_sub(1)
            .map(|idx| self.authors[idx].as_str())
    }
    fn filter(&mut self) {
        if let Some(Ok(rows)) = &self.result {
            self.matching = rows
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    self.author().is_none_or(|a| item.author == a)
                        && self.kind.is_none_or(|k| item.kind == k)
                })
                .map(|(i, _)| i)
                .collect();
        }
        self.selected = 0;
    }
    pub(super) fn selected_paragraph(&self, revision: u64) -> Option<usize> {
        if self.revision != revision {
            return None;
        }
        self.current().map(|row| row.paragraph)
    }
    fn current(&self) -> Option<&WordRevision> {
        self.result
            .as_ref()?
            .as_ref()
            .ok()?
            .get(*self.matching.get(self.selected)?)
    }
}

fn short(value: &str, limit: usize) -> String {
    let mut chars = value.chars();
    let mut s = chars
        .by_ref()
        .take(limit)
        .collect::<String>()
        .replace(['\n', '\r', '\t'], " ");
    if chars.next().is_some() {
        s.push('…');
    }
    s
}
fn author(value: &str) -> String {
    if value.is_empty() {
        crate::tr("未署名").into()
    } else {
        short(value, 22)
    }
}

impl Workspace {
    pub(super) fn open_review(&mut self, c: &mut Context<Self>) {
        let Some(i) = self.active else {
            return;
        };
        let tab = &mut self.tabs[i];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return;
        };
        let source = doc.review_source();
        let owner = tab.document_id();
        let token = Arc::new(());
        let weak = Arc::downgrade(&token);
        tab.review = Some(Review {
            token,
            revision: tab.local_edits,
            result: None,
            authors: vec![],
            author: 0,
            kind: None,
            matching: vec![],
            selected: 0,
        });
        let task = c.background_executor().spawn(async move {
            static SCANS: async_lock::Semaphore = async_lock::Semaphore::new(2);
            let _permit = SCANS.acquire().await;
            let result = source
                .revisions(|| weak.strong_count() == 0)
                .map_err(|e| e.to_string());
            (weak, result)
        });
        c.spawn(async move |s, c| {
            let (weak, result) = task.await;
            let _ = s.update(c, |s, c| {
                let Some(tab) = s.tabs.iter_mut().find(|t| t.document_id() == owner) else {
                    return;
                };
                let Some(review) = tab.review.as_mut() else {
                    return;
                };
                if !weak.ptr_eq(&Arc::downgrade(&review.token))
                    || review.revision != tab.local_edits
                {
                    return;
                }
                if let Ok(items) = &result {
                    review.authors = items
                        .iter()
                        .map(|item| item.author.clone())
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect();
                }
                review.result = Some(result);
                review.filter();
                if let Some(item) = review.current() {
                    let p = item.paragraph;
                    tab.scroll_to_word_paragraph(p);
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }

    pub(super) fn resolve_group(
        &mut self,
        p: usize,
        accept: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(i) = self.active else { return };
        let revision = self.tabs[i].local_edits;
        if self.tabs[i]
            .review
            .as_ref()
            .and_then(|r| r.selected_paragraph(revision))
            != Some(p)
        {
            return;
        }
        self.change_clause(word_alignment::ClauseChange::Resolve(p, accept), w, c);
        if self.tabs[i].local_edits != revision {
            self.open_review(c)
        }
    }
    pub(super) fn move_review(&mut self, cmd: &str, c: &mut Context<Self>) {
        let Some(i) = self.active else {
            return;
        };
        let tab = &mut self.tabs[i];
        if cmd == "close" {
            tab.review = None;
            c.notify();
            return;
        }
        let Some(r) = tab
            .review
            .as_mut()
            .filter(|r| r.revision == tab.local_edits)
        else {
            return;
        };
        let len = r.matching.len().max(1);
        match cmd {
            "prev" => r.selected = (r.selected + len - 1) % len,
            "next" => r.selected = (r.selected + 1) % len,
            "author" => {
                r.author = (r.author + 1) % (r.authors.len() + 1);
                r.filter();
            }
            "kind" => {
                r.kind = match r.kind {
                    None => Some(RevisionKind::Insert),
                    Some(RevisionKind::Insert) => Some(RevisionKind::Delete),
                    _ => None,
                };
                r.filter();
            }
            _ => {}
        }
        if let Some(item) = r.current() {
            let p = item.paragraph;
            tab.scroll_to_word_paragraph(p);
        }
        c.notify();
    }
    pub(super) fn review_panel(&self, index: usize, c: &Context<Self>) -> Option<Div> {
        let tab = &self.tabs[index];
        let r = tab.review.as_ref()?;
        let command = |cmd: &'static str, label: String| {
            content_tools::button(cmd, label)
                .on_click(c.listener(move |s, _, _, c| s.move_review(cmd, c)))
        };
        let mut bar = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_1()
            .child(command("close", crate::tr("收起").into()));
        let mut panel = div().px_2().py_1().bg(c.theme().sidebar).flex_shrink_0();
        if tab.local_edits != r.revision {
            return Some(panel.child(bar.child(crate::tr("审阅内容已过期，请重新打开"))));
        }
        let rows = match &r.result {
            None => return Some(panel.child(bar.child(crate::tr("正在读取文字修订…")))),
            Some(Err(error)) => return Some(panel.child(bar.child(error.clone()))),
            Some(Ok(rows)) if rows.is_empty() => {
                return Some(panel.child(bar.child(crate::tr("没有找到正文中的文字增删"))));
            }
            Some(Ok(rows)) => rows,
        };
        let kind = |k| match k {
            Some(RevisionKind::Insert) => ui_format!("插入", "Inserted"),
            Some(RevisionKind::Delete) => ui_format!("删除", "Deleted"),
            None => ui_format!("全部类型", "All types"),
        };
        bar = bar
            .child(command("kind", kind(r.kind)))
            .child(command(
                "author",
                r.author()
                    .map(author)
                    .unwrap_or_else(|| crate::tr("所有作者").into()),
            ))
            .child(command("prev", crate::tr("上一处").into()))
            .child(format!(
                "{} / {} · {}",
                if r.matching.is_empty() {
                    0
                } else {
                    r.selected + 1
                },
                r.matching.len(),
                rows.len()
            ))
            .child(command("next", crate::tr("下一处").into()))
            .child(crate::tr("仅列出正文文字增删"));
        if OFFICE.resolve
            && let Some(item) = r.current()
            && let WorkspaceFile::Word(doc) = &tab.doc
            && doc.read_only_reason().is_none()
        {
            let p = item.paragraph;
            for (id, label, accept) in [
                (
                    "accept-revision",
                    ui_format!("接受本段整组", "Accept paragraph group"),
                    true,
                ),
                (
                    "reject-revision",
                    ui_format!("拒绝本段整组", "Reject paragraph group"),
                    false,
                ),
            ] {
                let owner = tab.document_id();
                let revision = tab.local_edits;
                bar = bar.child(content_tools::button(id, label).on_click(c.listener(
                    move |s, _, w, c| {
                        let Some(t) = s.active.and_then(|i| s.tabs.get(i)) else {
                            return;
                        };
                        if t.document_id() != owner
                            || t.local_edits != revision
                            || t.review
                                .as_ref()
                                .and_then(Review::current)
                                .map(|item| item.paragraph)
                                != Some(p)
                        {
                            return;
                        }
                        s.resolve_group(p, accept, w, c);
                    },
                )));
            }
        }
        panel = panel.child(bar);
        if let Some(item) = r.current() {
            let start = rows.partition_point(|row| row.paragraph < item.paragraph);
            let details = rows[start..]
                .iter()
                .take_while(|row| row.paragraph == item.paragraph)
                .take(3)
                .map(|row| {
                    format!(
                        "{} · {}  {}",
                        author(&row.author),
                        kind(Some(row.kind)),
                        short(&row.text, 2048)
                    )
                })
                .collect::<Vec<_>>()
                .join("  /  ");
            let label = ui_format!(
                "第 {} 段 · {} · {}",
                "Paragraph {} · {} · {}",
                item.paragraph + 1,
                author(&item.author),
                kind(Some(item.kind))
            );
            panel = panel.child(
                div()
                    .id("review-text")
                    .h(px(53.))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .cursor_pointer()
                            .child(format!("{label}    {details}"))
                            .on_mouse_down(
                                MouseButton::Left,
                                c.listener(|s, _, _, c| s.move_review("reveal", c)),
                            ),
                    ),
            );
        }
        Some(panel)
    }
}
