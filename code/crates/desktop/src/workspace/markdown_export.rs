use super::*;
use titora_core::{Document, MarkdownReferenceIssue};
use titora_core::{WordExportOptions, WordPaper, WordSpacing};

pub(super) enum Output {
    Word,
    #[cfg(any(windows, target_os = "macos"))]
    Preview,
    #[cfg(any(windows, target_os = "macos"))]
    Pdf(Option<tempfile::TempDir>),
}

struct Export {
    document: Document,
    source: SharedString,
    options: WordExportOptions,
    target: PathBuf,
    output: Output,
    editor: EntityId,
    revision: u64,
}
const REFERENCES_PER_PAGE: usize = 12;

pub(super) struct Review {
    job: Export,
    pub(super) issues: Vec<MarkdownReferenceIssue>,
    pub(super) proceed: FocusHandle,
    page: usize,
    pub(super) scroll: ScrollHandle,
}
impl Workspace {
    pub(super) fn word_export_panel(
        &self,
        index: usize,
        options: WordExportOptions,
        c: &Context<Self>,
    ) -> Div {
        let paper = match options.paper {
            WordPaper::A4 => crate::tr("纸张　A4"),
            WordPaper::Letter => crate::tr("纸张　Letter"),
        };
        let spacing = match options.spacing {
            WordSpacing::Standard => crate::tr("段落　标准"),
            WordSpacing::Compact => crate::tr("段落　紧凑"),
        };
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .px_3()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(c.theme().border)
            .child(self.button("word-paper", paper, c, move |s, _, c| {
                if let Some(opt) = &mut s.tabs[index].word_export {
                    opt.paper = match opt.paper {
                        WordPaper::A4 => WordPaper::Letter,
                        WordPaper::Letter => WordPaper::A4,
                    };
                }
                c.notify();
            }))
            .child(self.button(
                "word-margin",
                ui_format!("页边距　{} mm", "Margins　{} mm", options.margin_mm),
                c,
                move |s, _, c| {
                    if let Some(opt) = &mut s.tabs[index].word_export {
                        opt.margin_mm = match opt.margin_mm {
                            18 => 22,
                            22 => 25,
                            _ => 18,
                        };
                    }
                    c.notify();
                },
            ))
            .child(self.button("word-spacing", spacing, c, move |s, _, c| {
                if let Some(opt) = &mut s.tabs[index].word_export {
                    opt.spacing = match opt.spacing {
                        WordSpacing::Standard => WordSpacing::Compact,
                        WordSpacing::Compact => WordSpacing::Standard,
                    };
                }
                c.notify();
            }));
        if self.document_export_cancel.is_none() {
            #[cfg(any(windows, target_os = "macos"))]
            {
                row = row
                    .child(self.button(
                        "md-print-preview",
                        crate::tr("PDF 排印预览"),
                        c,
                        |s, w, c| s.open_paper(w, c),
                    ))
                    .child(self.button(
                        "md-print-save",
                        crate::tr("导出 PDF…"),
                        c,
                        |s, w, c| s.print_pdf(w, c),
                    ));
            }
            row = row.child(self.button(
                "word-export-save",
                crate::tr("导出 DOCX…"),
                c,
                move |s, w, c| s.start_word_export(index, options, w, c),
            ));
        }
        row.child(self.button(
            "word-export-close",
            crate::tr("返回编辑"),
            c,
            move |s, _, c| {
                s.tabs[index].word_export = None;
                c.notify();
            },
        ))
    }
    fn start_word_export(
        &mut self,
        index: usize,
        options: WordExportOptions,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.document_export_cancel.is_some() {
            return;
        }
        let tab = &self.tabs[index];
        let WorkspaceFile::Markdown(doc) = &tab.doc else {
            return;
        };
        let target = doc.path().with_extension("docx");
        let id = self.tabs[index].editor.entity_id();
        let response = FileDialog::new()
            .set_title(crate::tr("导出可编辑 Word 文档"))
            .set_directory(target.parent().unwrap_or(Path::new(".")))
            .set_file_name(name(&target))
            .add_filter(crate::tr("Word 文档"), &["docx"])
            .save_file();
        dialogs::run_in(w, c, response, move |s, path, w, c| {
            let Some(path) = path else { return };
            let Some(index) = s.tab_index(id) else { return };
            s.review_markdown_export(index, options, path.path().into(), Output::Word, w, c);
        });
    }

    pub(super) fn review_markdown_export(
        &mut self,
        index: usize,
        options: WordExportOptions,
        target: PathBuf,
        output: Output,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.document_export_cancel.is_some() {
            return;
        }
        let tab = &self.tabs[index];
        let WorkspaceFile::Markdown(doc) = &tab.doc else {
            return;
        };
        let job = Export {
            document: doc.clone(),
            source: tab.editor.read(c).committed_value(),
            options,
            target,
            output,
            editor: tab.editor.entity_id(),
            revision: tab.local_edits,
        };
        let token = Arc::new(AtomicBool::new(false));
        self.document_export_cancel = Some(token.clone());
        self.status = crate::tr("正在检查 Markdown 引用…").into();
        let task = c.background_executor().spawn(async move {
            let result = job
                .document
                .review_markdown_references(&job.source, || token.load(Ordering::Relaxed));
            (job, result)
        });
        c.spawn_in(w, async move |view, c| {
            let (job, result) = task.await;
            let _ = view.update_in(c, |s, w, c| {
                match result {
                    Err(e) => s.finish_document_export(&job.target, Err(e)),
                    Ok(_)
                        if s.document_export_cancel
                            .as_ref()
                            .is_none_or(|t| t.load(Ordering::Relaxed)) =>
                    {
                        s.document_export_cancel = None;
                        s.status = crate::tr("已取消文档导出").into();
                    }
                    #[cfg(any(windows, target_os = "macos"))]
                    Ok(_)
                        if matches!(job.output, Output::Preview)
                            && !s.current_print_source(&job) =>
                    {
                        s.document_export_cancel = None;
                        s.status = crate::tr("原文或活动标签已改变，请重新打开预览").into();
                    }
                    Ok(issues) if issues.is_empty() => s.write_markdown_export(job, w, c),
                    Ok(issues) => {
                        s.status = ui_format!(
                            "{} 处引用需要核对",
                            "{} references need review",
                            issues.len()
                        );
                        s.reference_review = Some(Review {
                            job,
                            issues,
                            proceed: c.focus_handle(),
                            page: 0,
                            scroll: ScrollHandle::new(),
                        });
                    }
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }

    pub(super) fn reference_panel(&self, review: &Review, c: &Context<Self>) -> Div {
        let hover = c.theme().muted;
        let ring = c.theme().primary;
        let mut rows = div()
            .id("markdown-reference-list")
            .track_scroll(&review.scroll)
            .max_h(px(150.))
            .overflow_y_scroll();
        for (i, issue) in review
            .issues
            .iter()
            .enumerate()
            .skip(review.page * REFERENCES_PER_PAGE)
            .take(REFERENCES_PER_PAGE)
        {
            let line = issue.line;
            rows = rows.child(
                div()
                    .id(("markdown-reference", i))
                    .tab_index(0)
                    .on_action(c.listener(move |s, _: &crate::ActivateControl, w, c| {
                        s.locate_reference(line, w, c)
                    }))
                    .focus(move |s| s.border_1().border_color(ring))
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(format!(
                        "{} · {issue}",
                        if issue.required {
                            crate::tr("需修复")
                        } else {
                            crate::tr("可保留")
                        }
                    ))
                    .on_click(c.listener(move |s, _, w, c| s.locate_reference(line, w, c))),
            );
        }
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(ui_format!(
                "导出前检查 · {} · {} 处",
                "Export review · {} · {} items",
                name(review.job.document.path()),
                review.issues.len()
            ))
            .child(div().flex_1())
            .when(review.issues.len() > REFERENCES_PER_PAGE, |mut bar| {
                let pages = review.issues.len().div_ceil(REFERENCES_PER_PAGE);
                if review.page > 0 {
                    bar = bar.child(
                        self.keyboard_button(
                            "reference-prev",
                            crate::tr("上一页"),
                            c,
                            |s, _, c| s.reference_page(-1, c),
                        )
                        .tab_index(0),
                    );
                }
                bar = bar.child(format!("{}/{}", review.page + 1, pages));
                if review.page + 1 < pages {
                    bar = bar.child(
                        self.keyboard_button(
                            "reference-next",
                            crate::tr("下一页"),
                            c,
                            |s, _, c| s.reference_page(1, c),
                        )
                        .tab_index(0),
                    );
                }
                bar
            })
            .child(
                self.keyboard_button("reference-back", crate::tr("返回编辑"), c, |s, w, c| {
                    s.reference_review = None;
                    s.document_export_cancel = None;
                    s.status = crate::tr("已返回编辑").into();
                    s.focus_document(w, c);
                    c.notify();
                })
                .tab_index(0)
                .focus(move |s| s.border_1().border_color(ring)),
            );
        if !review.issues.iter().any(|i| i.required) {
            actions = actions.child(
                self.keyboard_button(
                    "reference-continue",
                    crate::tr("保留链接并继续"),
                    c,
                    |s, w, c| {
                        s.focus_document(w, c);
                        s.continue_reference_export(w, c);
                    },
                )
                .track_focus(&review.proceed)
                .tab_index(0)
                .focus(move |s| s.border_1().border_color(ring)),
            );
        }
        div()
            .key_context("TitoraReference")
            .tab_group()
            .flex()
            .flex_col()
            .px_3()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(c.theme().border)
            .child(actions)
            .child(rows)
    }

    fn reference_page(&mut self, step: isize, c: &mut Context<Self>) {
        if let Some(review) = self.reference_review.as_mut() {
            review.page = review
                .page
                .saturating_add_signed(step)
                .min((review.issues.len() - 1) / REFERENCES_PER_PAGE);
            review.scroll.set_offset(point(px(0.), px(0.)));
            c.notify();
        }
    }

    pub(super) fn locate_reference(&mut self, line: u32, w: &mut Window, c: &mut Context<Self>) {
        let Some(review) = self.reference_review.take() else {
            return;
        };
        if let Some(i) = self.tabs.iter().position(|t| {
            t.editor.entity_id() == review.job.editor
                && t.doc.path() == review.job.document.path()
                && t.local_edits == review.job.revision
        }) {
            if self.tabs[i].editor.read(c).is_composing() {
                self.reference_review = Some(review);
                self.status = crate::tr("请先完成当前输入，再定位引用").into();
                c.notify();
                return;
            }
            self.select_document(i, w, c);
            self.narrow_preview = false;
            self.narrow_tree = false;
            self.focus_document(w, c);
            self.tabs[i].editor.update(c, |e, c| {
                e.set_cursor_position(
                    gpui_component::input::Position::new(line.saturating_sub(1), 0),
                    w,
                    c,
                )
            });
            self.save_session(c);
            self.status = ui_format!("已定位第 {line} 行", "Moved to line {line}");
        } else {
            self.status = crate::tr("原文已关闭或已更改，请重新检查引用").into();
        }
        self.document_export_cancel = None;
        c.notify();
    }

    pub(super) fn continue_reference_export(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self
            .reference_review
            .as_ref()
            .is_none_or(|r| r.issues.iter().any(|i| i.required))
        {
            return;
        }
        let review = self.reference_review.take().unwrap();
        if !self.tabs.iter().any(|tab| {
            tab.editor.entity_id() == review.job.editor
                && tab.local_edits == review.job.revision
                && tab.doc.path() == review.job.document.path()
        }) {
            self.document_export_cancel = None;
            self.status = crate::tr("原文已关闭或已更改，请重新检查引用").into();
            c.notify();
            return;
        }
        self.write_markdown_export(review.job, w, c);
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn current_print_source(&self, job: &Export) -> bool {
        !self.show_settings
            && self.quick_open.is_none()
            && self.link_panel.is_none()
            && self.paper.is_none()
            && self
                .active
                .and_then(|i| self.tabs.get(i))
                .is_some_and(|tab| {
                    tab.editor.entity_id() == job.editor
                        && tab.local_edits == job.revision
                        && tab.doc.path() == job.document.path()
                })
    }

    fn write_markdown_export(&mut self, job: Export, w: &mut Window, c: &mut Context<Self>) {
        #[cfg(any(windows, target_os = "macos"))]
        if matches!(job.output, Output::Preview) {
            self.document_export_cancel = None;
            if self.current_print_source(&job) {
                let paper = match job.options.paper {
                    WordPaper::A4 => "A4",
                    WordPaper::Letter => "Letter",
                };
                let spacing = match job.options.spacing {
                    WordSpacing::Standard => crate::tr("标准"),
                    WordSpacing::Compact => crate::tr("紧凑"),
                };
                let layout = ui_format!(
                    "{paper} · {} mm 页边距 · {spacing}段距",
                    "{paper} · {} mm margins · {spacing} spacing",
                    job.options.margin_mm
                );
                let revision = Arc::new(
                    job.document
                        .markdown_print_revision(job.source, job.options),
                );
                let source = job.document.path().to_owned();
                self.start_paper(
                    source,
                    layout,
                    print_preview::Content::Markdown(revision),
                    w,
                    c,
                );
            } else {
                self.status = crate::tr("原文或活动标签已改变，请重新打开预览").into();
            }
            c.notify();
            return;
        }
        let Some(token) = self.document_export_cancel.clone() else {
            return;
        };
        self.status = crate::tr("正在导出 Markdown…").into();
        let task = c.background_executor().spawn(async move {
            let cancel = || token.load(Ordering::Relaxed);
            let result = match &job.output {
                #[cfg(any(windows, target_os = "macos"))]
                Output::Preview => unreachable!(),
                Output::Word => job
                    .document
                    .export_docx_cancellable(&job.source, &job.target, job.options, cancel)
                    .map(|()| 0),
                #[cfg(any(windows, target_os = "macos"))]
                Output::Pdf(_) => {
                    job.document
                        .export_markdown_pdf(&job.source, &job.target, job.options, cancel)
                }
            };
            (job, result)
        });
        c.spawn(async move |view, c| {
            let (job, result) = task.await;
            let _ = view.update(c, |s, c| {
                match (job.output, result) {
                    #[cfg(any(windows, target_os = "macos"))]
                    (Output::Pdf(folder), Ok(pages)) => {
                        s.document_export_cancel = None;
                        if let Err(e) =
                            s.finish_pdf(crate::tr("Markdown 排印"), &job.target, folder, pages)
                        {
                            s.status = e.to_string();
                        }
                    }
                    (_, r) => s.finish_document_export(&job.target, r.map(|_| ())),
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }

    pub(super) fn finish_document_export(&mut self, path: &Path, result: io::Result<()>) {
        self.document_export_cancel = None;
        self.status = match result {
            Ok(()) => {
                if let Some(index) = &self.index {
                    index.file_created(path);
                }
                match self
                    .tree
                    .as_mut()
                    .map(|tree| tree.file_created(path))
                    .transpose()
                {
                    Ok(_) => ui_format!("已导出 {}", "Exported {}", path.display()),
                    Err(err) => ui_format!(
                        "已导出 {}，目录刷新失败：{err}",
                        "Exported {}, but the folder could not be refreshed: {err}",
                        path.display()
                    ),
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => err.to_string(),
            Err(err) => ui_format!("文档导出失败：{err}", "Document export failed: {err}"),
        };
    }
}
