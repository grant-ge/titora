use super::*;
use titora_core::{MarkdownExportOptions, MarkdownListMode, MarkdownTableMode};
pub(super) struct Review {
    source: PathBuf,
    owner: Watcher,
    revision: u64,
    target: PathBuf,
    plan: titora_core::PreparedMarkdown,
    pub(super) notes: SharedString,
}

impl Workspace {
    pub(super) fn markdown_export_panel(
        &self,
        index: usize,
        options: &MarkdownExportOptions,
        c: &Context<Self>,
    ) -> Div {
        let list = match options.lists {
            MarkdownListMode::Preserve => crate::tr("列表　保留编号"),
            MarkdownListMode::Bullets => crate::tr("列表　统一圆点"),
        };
        let table = match options.tables {
            MarkdownTableMode::Pipe => crate::tr("表格　Markdown 表格"),
            MarkdownTableMode::Rows => crate::tr("表格　逐行字段"),
        };
        let parent = options
            .media_parent
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| crate::tr("随 Markdown 文件").into());
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .px_3()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(c.theme().border)
            .child(self.button("md-list", list, c, move |s, _, c| {
                if let Some(o) = &mut s.tabs[index].markdown_export {
                    o.lists = match o.lists {
                        MarkdownListMode::Preserve => MarkdownListMode::Bullets,
                        MarkdownListMode::Bullets => MarkdownListMode::Preserve,
                    };
                }
                c.notify();
            }))
            .child(self.button("md-table", table, c, move |s, _, c| {
                if let Some(o) = &mut s.tabs[index].markdown_export {
                    o.tables = match o.tables {
                        MarkdownTableMode::Pipe => MarkdownTableMode::Rows,
                        MarkdownTableMode::Rows => MarkdownTableMode::Pipe,
                    };
                }
                c.notify();
            }))
            .child(self.button(
                "md-media",
                ui_format!("图片目录　{parent}", "Image folder　{parent}"),
                c,
                move |s, _, c| {
                    let id = s.tabs[index].editor.entity_id();
                    let response = FileDialog::new()
                        .set_title(crate::tr("选择图片子目录的存放位置"))
                        .pick_folder();
                    dialogs::run(c, response, move |s, path, c| {
                        let Some(path) = path else { return };
                        let Some(index) = s.tab_index(id) else { return };
                        if let Some(o) = &mut s.tabs[index].markdown_export {
                            o.media_parent = Some(path.path().into());
                            c.notify();
                        }
                    });
                },
            ));
        if options.media_parent.is_some() {
            row = row.child(self.button(
                "md-media-reset",
                crate::tr("随文件存放"),
                c,
                move |s, _, c| {
                    if let Some(o) = &mut s.tabs[index].markdown_export {
                        o.media_parent = None;
                        c.notify();
                    }
                },
            ));
        }
        if self.document_export_cancel.is_none() {
            row = row.child(self.button(
                "md-export-save",
                crate::tr("导出 .md…"),
                c,
                move |s, _, c| s.start_markdown_export(index, c),
            ));
        }
        row.child(self.button(
            "md-export-close",
            crate::tr("返回编辑"),
            c,
            move |s, _, c| {
                s.tabs[index].markdown_export = None;
                c.notify();
            },
        ))
    }
    fn start_markdown_export(&mut self, index: usize, c: &mut Context<Self>) {
        if self.document_export_cancel.is_some() {
            return;
        }
        let target = self.tabs[index].doc.path().with_extension("md");
        let id = self.tabs[index].editor.entity_id();
        let response = FileDialog::new()
            .set_title(crate::tr("导出 Markdown"))
            .add_filter("Markdown", &["md"])
            .set_directory(target.parent().unwrap_or(Path::new(".")))
            .set_file_name(name(&target))
            .save_file();
        dialogs::run(c, response, move |s, path, c| {
            let Some(path) = path else { return };
            let Some(index) = s.tab_index(id) else { return };
            s.export_word_markdown_to(index, path.path().into(), c);
        });
    }

    pub(super) fn export_word_markdown_to(
        &mut self,
        index: usize,
        path: PathBuf,
        c: &mut Context<Self>,
    ) {
        if self.document_export_cancel.is_some() {
            return;
        }
        let tab = &mut self.tabs[index];
        if let Err(err) = tab.sync_editor(c) {
            self.status = ui_format!(
                "无法读取当前编辑内容：{err}",
                "Could not read current edits: {err}"
            );
            c.notify();
            return;
        }
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return;
        };
        let source = doc.path().to_owned();
        let owner = tab.watch.clone();
        let revision = tab.local_edits;
        let job = match doc.markdown_export() {
            Ok(job) => job,
            Err(err) => {
                self.status = err.to_string();
                c.notify();
                return;
            }
        };
        let options = tab.markdown_export.clone().unwrap_or_default();
        let token = Arc::new(AtomicBool::new(false));
        self.document_export_cancel = Some(token.clone());
        self.status = crate::tr("正在转换 Word 正文和图片…").into();
        c.notify();
        let check = token.clone();
        let task = c.background_executor().spawn(async move {
            let result = job
                .prepare(&path, &options, || check.load(Ordering::Relaxed))
                .map(|plan| {
                    let notes = plan.review_notes();
                    (plan, notes)
                });
            (path, result)
        });
        c.spawn(async move |view, c| {
            let (path, result) = task.await;
            let _ = view.update(c, |s, c| {
                let (plan, notes) = match result {
                    Ok(ready) => ready,
                    Err(err) => {
                        s.finish_document_export(&path, Err(err));
                        c.notify();
                        return;
                    }
                };
                if !notes.is_empty() && !token.load(Ordering::Relaxed) {
                    s.word_markdown_review = Some(Review {
                        source,
                        owner,
                        revision,
                        target: path,
                        plan,
                        notes: notes.into(),
                    });
                    s.status = crate::tr("请核对 Word 转 Markdown 的格式差异").into();
                } else {
                    s.publish_word_markdown(plan, path, token, c);
                }
                c.notify();
            });
        })
        .detach();
    }

    fn publish_word_markdown(
        &mut self,
        plan: titora_core::PreparedMarkdown,
        path: PathBuf,
        token: Arc<AtomicBool>,
        c: &mut Context<Self>,
    ) {
        let task = c
            .background_executor()
            .spawn(async move { (plan.publish(|| token.load(Ordering::Relaxed)), path) });
        c.spawn(async move |view, c| {
            let (result, path) = task.await;
            let _ = view.update(c, |s, c| {
                s.finish_document_export(&path, result);
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn answer_word_markdown(&mut self, accept: bool, c: &mut Context<Self>) {
        let Some(review) = self.word_markdown_review.take() else {
            return;
        };
        if accept
            && !self
                .tabs
                .iter()
                .any(|t| Arc::ptr_eq(&t.watch, &review.owner) && t.local_edits == review.revision)
        {
            self.document_export_cancel = None;
            self.status = crate::tr("原文版本或标签已改变，请重新导出并核对格式差异").into();
        } else if accept {
            if let Some(token) = self.document_export_cancel.clone() {
                self.status = crate::tr("正在写入 Markdown 及附件…").into();
                self.publish_word_markdown(review.plan, review.target, token, c);
            }
        } else {
            self.document_export_cancel = None;
            self.status = crate::tr("已取消 Markdown 导出").into();
        }
        c.notify();
    }

    pub(super) fn word_markdown_review_panel(&self, review: &Review, c: &Context<Self>) -> Div {
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(ui_format!(
                "导出前检查 · {} → {}",
                "Export review · {} → {}",
                name(&review.source),
                name(&review.target)
            ))
            .child(div().flex_1())
            .child(
                self.keyboard_button(
                    "word-markdown-back",
                    crate::tr("返回编辑"),
                    c,
                    |s, w, c| {
                        s.answer_word_markdown(false, c);
                        s.focus_document(w, c);
                    },
                )
                .tab_index(0),
            )
            .child(
                self.keyboard_button(
                    "word-markdown-accept",
                    crate::tr("继续导出"),
                    c,
                    |s, w, c| {
                        s.answer_word_markdown(true, c);
                        s.focus_document(w, c);
                    },
                )
                .tab_index(0),
            );
        div()
            .tab_group()
            .key_context("TitoraReference")
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(c.theme().border)
            .child(actions)
            .child(
                div()
                    .id("word-markdown-review-notes")
                    .max_h(px(150.))
                    .overflow_y_scroll()
                    .child(review.notes.clone()),
            )
    }
}
