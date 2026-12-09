//! The preview and final export share one immutable PDF, including for page ranges.
use super::*;
use std::ops::RangeInclusive;
use titora_core::{
    CellRange, PdfDocument, PrintJob, SheetOrientation, SheetPrintArea, SheetPrintOptions,
    SheetPrintRevision, SheetPrintScope, SheetScaling, WordPrintRevision,
};

pub(super) struct Snapshot {
    pub doc: PdfDocument,
    pub(super) sheet: Option<SheetPrintScope>,
    _folder: tempfile::TempDir,
}
impl Snapshot {
    fn build(
        job: impl FnOnce(&Path) -> io::Result<(usize, Option<SheetPrintScope>)>,
    ) -> io::Result<Arc<Self>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preview.pdf");
        let (pages, sheet) = job(&path)?;
        let doc = PdfDocument::open(&path)?;
        if pages == 0 || pages != doc.page_count() {
            return Err(io::Error::other(crate::tr("排印页数与 PDF 页数不一致")));
        }
        Ok(Arc::new(Self {
            doc,
            sheet,
            _folder: folder,
        }))
    }
}

pub(super) enum Content {
    Word {
        revision: Arc<WordPrintRevision>,
        final_text: bool,
        include_comments: bool,
    },
    Sheet {
        revision: Arc<SheetPrintRevision>,
        options: SheetPrintOptions,
        selection: Option<CellRange>,
    },
    Markdown(Arc<titora_core::MarkdownPrintRevision<SharedString>>),
}
impl Content {
    fn job(&self, destination: &Path) -> PrintJob<(usize, Option<SheetPrintScope>)> {
        match self {
            Self::Word {
                revision,
                final_text,
                include_comments,
            } => {
                let job = revision.job_with_comments(*final_text, *include_comments);
                Arc::new(move |path, range, cancel| {
                    job(path, range, cancel).map(|pages| (pages, None))
                })
            }
            Self::Sheet {
                revision, options, ..
            } => {
                let revision = revision.clone();
                let options = *options;
                Arc::new(move |path, range, cancel| {
                    revision
                        .write(options, path, range, cancel)
                        .map(|(pages, scope)| (pages, Some(scope)))
                })
            }
            Self::Markdown(revision) => {
                let revision = revision.clone();
                let target = destination.to_owned();
                Arc::new(move |path, range, cancel| {
                    revision
                        .write(path, &target, range, cancel)
                        .map(|pages| (pages, None))
                })
            }
        }
    }
}

pub(super) struct Preview {
    source: PathBuf,
    content: Content,
    logical_path: PathBuf,
    layout: String,
    pub range: Entity<InputState>,
    _changes: Subscription,
    pub full: Option<Arc<Snapshot>>,
    pub displayed: Option<(Arc<Snapshot>, Entity<PdfViewer>, RangeInclusive<usize>)>,
    pub(super) destination: Option<PathBuf>,
    notice: String,
    return_focus: Option<FocusHandle>,
    first: FocusHandle,
    pub(super) mode: FocusHandle,
    pub(super) last: FocusHandle,
    pending: bool,
    saving: bool,
    pub error: String,
    pub settings: bool,
    cancel: Arc<AtomicBool>,
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Preview {
    fn selected(&self, c: &App) -> io::Result<RangeInclusive<usize>> {
        let count = self
            .full
            .as_ref()
            .ok_or_else(|| io::Error::other(crate::tr("正在排印…")))?
            .doc
            .page_count();
        let value = self.range.read(c).committed_value();
        if value.trim().is_empty() {
            return Ok(1..=count);
        }
        pdf_view::parse_page_range(&value, count)
    }
    pub(super) fn ready(&self, c: &App) -> bool {
        self.displayed.as_ref().is_some_and(|(_, v, r)| {
            self.selected(c).ok().as_ref() == Some(r) && v.read(c).bitmap_ready().unwrap_or(false)
        }) && !self.saving
            && !self.pending
            && !self.range.read(c).is_composing()
    }
}

impl Tab {
    pub(super) fn print_job(&self) -> io::Result<(&'static str, PrintJob)> {
        match (&self.doc, &self.grid) {
            (WorkspaceFile::Word(doc), _) => {
                Ok((crate::tr("正文排印"), doc.body_pdf_range_export()?))
            }
            (WorkspaceFile::Excel(book), Some(grid)) => Ok((
                crate::tr("工作表排印"),
                book.sheet_pdf_range_export(grid.sheet),
            )),
            _ => Err(io::Error::other(crate::tr("当前文档没有可排印的内容"))),
        }
    }
}

impl Workspace {
    pub(super) fn printable(&self, i: usize) -> bool {
        match (&self.tabs[i].doc, &self.tabs[i].grid) {
            (WorkspaceFile::Word(_) | WorkspaceFile::Markdown(_), _) => true,
            (WorkspaceFile::Excel(book), Some(grid)) => {
                book.sheets().get(grid.sheet).is_some_and(|s| !s.hidden)
            }
            _ => false,
        }
    }

    pub(super) fn open_paper(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active.filter(|&i| self.printable(i)) else {
            return;
        };
        let tab = &mut self.tabs[i];
        if self.paper.is_some() || tab.editor.read(c).is_composing() {
            return;
        }
        if matches!(tab.doc, WorkspaceFile::Markdown(_)) {
            let options = tab.word_export.unwrap_or_default();
            let path = tab.doc.path().with_extension("pdf");
            self.review_markdown_export(i, options, path, markdown_export::Output::Preview, w, c);
            return;
        }
        let prepared = (|| -> io::Result<(String, Content)> {
            tab.sync_editor(c)?;
            if let (WorkspaceFile::Excel(book), Some(grid)) = (&tab.doc, &tab.grid) {
                return Ok((
                    book.sheets()[grid.sheet].name.clone(),
                    Content::Sheet {
                        revision: book.sheet_print_revision(grid.sheet),
                        options: Default::default(),
                        selection: grid.range,
                    },
                ));
            }
            let WorkspaceFile::Word(doc) = &tab.doc else {
                return Err(io::Error::other(crate::tr("当前文档没有可排印的内容")));
            };
            Ok((
                if doc
                    .paragraphs()
                    .iter()
                    .any(|p| p.inline_picture_count() > 0)
                {
                    crate::tr("按文档分节与页边距排印 · 超出版心或单元格的行内图片等比缩小")
                } else {
                    crate::tr("按文档分节与页边距排印")
                }
                .into(),
                Content::Word {
                    revision: doc.word_print_revision()?,
                    final_text: false,
                    include_comments: false,
                },
            ))
        })();
        let (layout, content) = match prepared {
            Ok(x) => x,
            Err(e) => {
                self.status = e.to_string();
                c.notify();
                return;
            }
        };
        let source = tab.doc.path().to_owned();
        self.start_paper(source, layout, content, w, c);
    }

    pub(super) fn start_paper(
        &mut self,
        source: PathBuf,
        layout: String,
        content: Content,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let range =
            c.new(|c| InputState::new(w, c).placeholder_label(|| crate::tr("全部页，如 2-5")));
        let id = range.entity_id();
        let changes = c.subscribe_in(&range, w, move |s, _, event, w, c| {
            if matches!(event, InputEvent::Change)
                && s.paper.as_ref().is_some_and(|p| p.range.entity_id() == id)
            {
                s.update_paper_range(w, c);
            }
        });
        let first = c.focus_handle().tab_index(0).tab_stop(true);
        let return_focus = if matches!(content, Content::Markdown(_)) {
            self.active.map(|i| self.tabs[i].editor.focus_handle(c))
        } else {
            w.focused(c)
        };
        first.focus(w);
        let logical_path = source.with_extension("pdf");
        let has_text_changes = matches!(&content, Content::Word { revision, .. } if revision.revision_notice().is_some());
        let layout = if matches!(&content, Content::Word { revision, .. } if revision.has_comments())
        {
            ui_format!("{layout} · 正文含批注", "{layout} · contains comments")
        } else {
            layout
        };
        self.paper = Some(Preview {
            content,
            logical_path,
            source,
            layout,
            range,
            _changes: changes,
            full: None,
            displayed: None,
            destination: None,
            notice: String::new(),
            return_focus,
            first,
            mode: c.focus_handle().tab_index(0).tab_stop(true),
            last: c.focus_handle().tab_index(0).tab_stop(true),
            pending: true,
            saving: false,
            error: String::new(),
            settings: has_text_changes,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        self.render_full_paper(w, c);
    }

    fn render_full_paper(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        p.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        p.cancel = cancel.clone();
        p.full = None;
        p.displayed = None;
        p.error.clear();
        if let Content::Word {
            revision,
            final_text: false,
            ..
        } = &p.content
            && revision.revision_notice().is_some()
        {
            p.pending = false;
            p.notice = crate::tr("请选择是否按最终正文排印").into();
            c.notify();
            return;
        }
        p.pending = true;
        let job = p.content.job(&p.logical_path);
        let token = cancel.clone();
        let task = c.background_executor().spawn(async move {
            Snapshot::build(|path| job(path, None, &|| cancel.load(Ordering::Relaxed)))
        });
        c.spawn_in(w, async move |view, c| {
            let result = task.await;
            let _ = view.update_in(c, |s, w, c| {
                let Some(p) = s.paper.as_mut().filter(|p| Arc::ptr_eq(&p.cancel, &token)) else {
                    return;
                };
                p.pending = false;
                match result {
                    Ok(data) => {
                        p.full = Some(data);
                        s.update_paper_range(w, c);
                    }
                    Err(e) => p.error = ui_format!("无法排印：{e}", "Could not prepare pages: {e}"),
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }

    fn update_paper_range(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        let Some(full) = p.full.clone() else { return };
        p.cancel.store(true, Ordering::Relaxed);
        p.cancel = Arc::new(AtomicBool::new(false));
        p.pending = false;
        p.error.clear();
        p.notice.clear();
        let selected = match p.selected(c) {
            Ok(r) => r,
            Err(e) => {
                p.error = e.to_string();
                p.displayed = None;
                c.notify();
                return;
            }
        };
        if p.displayed.as_ref().is_some_and(|(_, _, r)| *r == selected) {
            c.notify();
            return;
        }
        p.displayed = None;
        if selected == (1..=full.doc.page_count()) {
            let viewer = c.new(|c| PdfViewer::for_print(full.doc.clone(), w, c));
            c.observe(&viewer, |_, _, c| c.notify()).detach();
            p.displayed = Some((full, viewer, selected));
            c.notify();
            return;
        }
        let token = p.cancel.clone();
        p.pending = true;
        let range = selected.clone();
        let timer = c.background_executor().timer(Duration::from_millis(140));
        let aborted = token.clone();
        let job = p.content.job(&p.logical_path);
        let task = c.background_executor().spawn(async move {
            timer.await;
            if aborted.load(Ordering::Relaxed) {
                return Err(io::Error::other(crate::tr("已取消范围排印")));
            }
            Snapshot::build(|path| job(path, Some(range), &|| aborted.load(Ordering::Relaxed)))
        });
        c.spawn_in(w, async move |view, c| {
            let result = task.await;
            let _ = view.update_in(c, |s, w, c| {
                let Some(p) = s.paper.as_mut().filter(|p| Arc::ptr_eq(&p.cancel, &token)) else {
                    return;
                };
                p.pending = false;
                match result {
                    Ok(snap) => {
                        let viewer = c.new(|c| PdfViewer::for_print(snap.doc.clone(), w, c));
                        c.observe(&viewer, |_, _, c| c.notify()).detach();
                        p.displayed = Some((snap, viewer, selected));
                    }
                    Err(e) => p.error = e.to_string(),
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }

    pub(super) fn close_paper(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(p) = self.paper.take() {
            if let Some(focus) = &p.return_focus {
                focus.focus(w)
            } else {
                self.focus_document(w, c)
            }
        }
        c.notify();
    }

    fn paper_page(&mut self, next: bool, w: &mut Window, c: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        if w.viewport_size().width < px(800.) && p.settings {
            p.settings = false;
            p.mode.focus(w);
        }
        if let Some((_, view, _)) = &p.displayed {
            view.update(c, |v, c| {
                let page = if next {
                    v.page.saturating_add(1)
                } else {
                    v.page.saturating_sub(1)
                };
                v.show_page(page, c);
            });
        }
        c.notify();
    }

    pub(super) fn set_paper_target(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let Some(p) = &mut self.paper else {
            return false;
        };
        p.destination = Some(path.clone());
        if matches!(p.content, Content::Markdown(_)) && p.logical_path != path {
            p.logical_path = path;
            self.render_full_paper(w, c);
            return false;
        }
        c.notify();
        true
    }

    fn choose_paper_target(
        &mut self,
        export: bool,
        open: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(p) = &mut self.paper else { return };
        if p.saving || (export && !p.ready(c)) {
            return;
        }
        if !export || p.destination.is_none() {
            let filename = p
                .destination
                .clone()
                .unwrap_or_else(|| p.source.with_extension("pdf"));
            let owner = p.range.entity_id();
            let response = FileDialog::new()
                .set_title(crate::tr("导出预览中的 PDF"))
                .set_directory(filename.parent().unwrap_or(Path::new(".")))
                .set_file_name(name(&filename))
                .add_filter("PDF", &["pdf"])
                .save_file();
            dialogs::run_in(w, c, response, move |s, path, w, c| {
                let Some(path) = path else { return };
                if !s
                    .paper
                    .as_ref()
                    .is_some_and(|p| p.range.entity_id() == owner)
                {
                    return;
                }
                if s.set_paper_target(path.path().into(), w, c) && export {
                    s.export_paper(path.path().into(), None, open, c);
                }
            });
            return;
        }
        if export && let Some(path) = self.paper.as_ref().and_then(|p| p.destination.clone()) {
            self.export_paper(path, None, open, c);
        }
    }

    pub(super) fn export_paper(
        &mut self,
        path: PathBuf,
        external: Option<tempfile::TempDir>,
        open: bool,
        c: &mut Context<Self>,
    ) {
        let Some(p) = self.paper.as_mut().filter(|p| p.ready(c)) else {
            return;
        };
        let (snap, _, _) = p.displayed.as_ref().unwrap();
        let snapshot = snap.clone();
        let id = p.range.entity_id();
        let pages = snapshot.doc.page_count();
        p.saving = true;
        p.error.clear();
        let task = c.background_executor().spawn(async move {
            let result = snapshot.doc.clone().save_as(&path);
            (path, result)
        });
        c.spawn(async move |view, c| {
            let (path, result) = task.await;
            let _ = view.update(c, |s, c| {
                let result =
                    result.and_then(|()| s.finish_pdf(crate::tr("排印"), &path, external, pages));
                if open && result.is_ok() {
                    if let Err(e) = Self::open_printed_pdf(&path) {
                        s.status = ui_format!(
                            "PDF 已保存，打开查看器失败：{e}",
                            "PDF saved, but the viewer could not open: {e}"
                        );
                    }
                }
                if let Some(p) = s.paper.as_mut().filter(|p| p.range.entity_id() == id) {
                    p.saving = false;
                    if result.is_ok() {
                        p.notice = s.status.clone();
                    }
                    if result.is_ok() && p.destination.as_ref() == Some(&path) {
                        p.destination = None;
                    }
                }
                if let Err(e) = result {
                    let message = ui_format!("PDF 未导出：{e}", "PDF export failed: {e}");
                    if let Some(p) = s.paper.as_mut().filter(|p| p.range.entity_id() == id) {
                        p.error = message.clone();
                    }
                    s.status = message;
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }

    fn print_external(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self
            .paper
            .as_ref()
            .is_some_and(|p| matches!(p.content, Content::Markdown(_)))
        {
            self.choose_paper_target(true, true, w, c);
            return;
        }
        match tempfile::tempdir() {
            Ok(dir) => {
                let path = dir.path().join("print.pdf");
                self.export_paper(path, Some(dir), false, c);
            }
            Err(e) => {
                if let Some(p) = &mut self.paper {
                    p.error = e.to_string();
                }
                c.notify();
            }
        }
    }

    pub(super) fn change_sheet_options(
        &mut self,
        apply: impl FnOnce(&mut SheetPrintOptions),
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(p) = self.paper.as_mut() else { return };
        let Content::Sheet { options, .. } = &mut p.content else {
            return;
        };
        if p.saving {
            return;
        }
        let before = *options;
        apply(options);
        if *options != before {
            p.notice.clear();
            self.render_full_paper(w, c);
        }
    }

    fn sheet_choices<T: Copy + Eq + 'static>(
        &self,
        title: &'static str,
        current: T,
        choices: &[(T, String)],
        apply: fn(&mut SheetPrintOptions, T),
        c: &Context<Self>,
    ) -> Div {
        let mut row = div().flex().flex_wrap().gap_1();
        for (index, (value, label)) in choices.iter().enumerate() {
            let value = *value;
            let selected = current == value;
            row = row.child(
                self.keyboard_button((title, index), label.clone(), c, move |s, w, c| {
                    s.change_sheet_options(|options| apply(options, value), w, c);
                })
                .key_context("TitoraPrintButton")
                .border_color(if selected {
                    c.theme().primary
                } else {
                    c.theme().border
                })
                .when(selected, |b| {
                    b.bg(c.theme().secondary).font_weight(FontWeight::SEMIBOLD)
                }),
            );
        }
        div()
            .pb_2()
            .child(div().pb_1().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(row)
    }

    pub(super) fn print_layer(&self, p: &Preview, w: &Window, c: &Context<Self>) -> Stateful<Div> {
        let narrow = w.viewport_size().width < px(800.);
        let show_settings = !narrow || p.settings;
        let show_canvas = !narrow || !p.settings;
        let size = crate::settings::control_size(c);
        let button =
            |id, label: &'static str, action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                self.keyboard_button(id, label, c, action)
                    .key_context("TitoraPrintButton")
            };
        let command =
            |id: &'static str,
             label: &'static str,
             tone,
             enabled,
             action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                self.command_button(id, label, tone, enabled, c, action)
                    .key_context("TitoraPrintButton")
            };
        let mut header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .h(px(44.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(c.theme().border)
            .child(
                button("paper-back", crate::tr("返回编辑"), Self::close_paper)
                    .track_focus(&p.first),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} → PDF", name(&p.source))),
            );
        if narrow {
            header = header.child(
                button(
                    "paper-mode",
                    if p.settings {
                        crate::tr("预览")
                    } else if p
                        .full
                        .as_ref()
                        .and_then(|full| full.sheet.as_ref())
                        .is_some_and(|scope| !scope.clipped_ranges.is_empty())
                    {
                        crate::tr("设置 · 有文字裁切")
                    } else {
                        crate::tr("设置")
                    },
                    |s, _, c| {
                        if let Some(p) = &mut s.paper {
                            p.settings = !p.settings
                        }
                        c.notify();
                    },
                )
                .track_focus(&p.mode),
            );
        }
        let mut body = div().flex().flex_1().min_h_0();
        if show_canvas {
            let mut canvas = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .bg(c.theme().secondary);
            if let Some((snap, viewer, r)) = &p.displayed {
                let page = viewer.read(c).page;
                let pages = snap.doc.page_count();
                canvas = canvas
                    .child(div().flex_1().min_h_0().p_3().child(viewer.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .h(px(38.))
                            .gap_2()
                            .child(command(
                                "paper-prev",
                                crate::tr("上一页"),
                                Tone::Secondary,
                                page > 1,
                                |s, w, c| s.paper_page(false, w, c),
                            ))
                            .child(ui_format!(
                                "{} / {} · 原稿第 {} 页",
                                "{} / {} · Original page {}",
                                page,
                                pages,
                                r.start() + page - 1
                            ))
                            .child(command(
                                "paper-next",
                                crate::tr("下一页"),
                                Tone::Secondary,
                                page < pages,
                                |s, w, c| s.paper_page(true, w, c),
                            )),
                    );
            } else if p.pending {
                canvas = canvas
                    .items_center()
                    .justify_center()
                    .child(crate::tr("正在更新预览…"));
            }
            body = body.child(canvas);
        }
        if show_settings {
            let mut panel = div()
                .id("print-options")
                .overflow_y_scroll()
                .h_full()
                .px_4()
                .py_3()
                .flex_shrink_0()
                .when(narrow, |d| d.flex_1())
                .when(!narrow, |d| {
                    d.w(px(288.)).border_l_1().border_color(c.theme().border)
                })
                .when_some(
                    match &p.content {
                        Content::Word {
                            revision,
                            include_comments,
                            ..
                        } if revision.has_comments() => Some(*include_comments),
                        _ => None,
                    },
                    |panel, included| {
                        panel
                            .child(
                                div()
                                    .pb_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::tr("正文批注")),
                            )
                            .child(div().pb_2().child(if included {
                                crate::tr("文末列出批注、回复及行内图片，标明作者与原文位置")
                            } else {
                                crate::tr("仅导出正文，省略批注")
                            }))
                            .child(div().pb_2().child(button(
                                "word-comments",
                                if included {
                                    crate::tr("移除批注附录")
                                } else {
                                    crate::tr("附上批注")
                                },
                                |s, w, c| {
                                    let Some(p) = s.paper.as_mut() else { return };
                                    if let Content::Word {
                                        include_comments, ..
                                    } = &mut p.content
                                        && !p.saving
                                    {
                                        *include_comments = !*include_comments;
                                        if w.viewport_size().width < px(800.) {
                                            p.settings = false;
                                            p.mode.focus(w);
                                        }
                                        s.render_full_paper(w, c);
                                    }
                                },
                            )))
                    },
                )
                .when_some(
                    match &p.content {
                        Content::Word {
                            revision,
                            final_text,
                            ..
                        } => revision.revision_notice().map(|note| (note, *final_text)),
                        _ => None,
                    },
                    |panel, (note, final_text)| {
                        panel
                            .child(
                                div()
                                    .pb_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::tr("文字修订")),
                            )
                            .child(div().pb_2().child(note))
                            .child(div().pb_2().child(button(
                                "word-final-text",
                                if final_text {
                                    crate::tr("取消最终正文")
                                } else {
                                    crate::tr("按最终正文预览")
                                },
                                |s, w, c| {
                                    let Some(p) = s.paper.as_mut() else { return };
                                    if let Content::Word { final_text, .. } = &mut p.content
                                        && !p.saving
                                    {
                                        *final_text = !*final_text;
                                        p.notice = if *final_text {
                                            crate::tr("按最终正文排印").into()
                                        } else {
                                            String::new()
                                        };
                                        if *final_text && w.viewport_size().width < px(800.) {
                                            p.settings = false;
                                            p.mode.focus(w);
                                        }
                                        s.render_full_paper(w, c);
                                    }
                                },
                            )))
                    },
                )
                .when_some(
                    match &p.content {
                        Content::Sheet {
                            options, selection, ..
                        } => Some((*options, *selection)),
                        _ => None,
                    },
                    |panel, (options, selection)| {
                        let mut areas = vec![
                            (SheetPrintArea::Workbook, crate::tr("文件打印区域").into()),
                            (SheetPrintArea::UsedCells, crate::tr("整张工作表").into()),
                        ];
                        if let Some(range) = selection {
                            areas.push((
                                SheetPrintArea::Selection(range),
                                ui_format!("选区 {range}", "Selection {range}"),
                            ));
                        }
                        panel
                            .child(
                                div().pb_2().child(
                                    p.full
                                        .as_ref()
                                        .and_then(|full| full.sheet.as_ref())
                                        .map(|scope| scope.description.clone())
                                        .unwrap_or_else(|| {
                                            ui_format!("工作表 · {}", "Sheet · {}", p.layout)
                                        }),
                                ),
                            )
                            .when(
                                p.full
                                    .as_ref()
                                    .and_then(|full| full.sheet.as_ref())
                                    .is_some_and(|scope| scope.clipped_ranges.len() > 4),
                                |panel| {
                                    panel.child(div().pb_2().child(button(
                                        "sheet-copy-clipped",
                                        crate::tr("复制全部裁切位置"),
                                        |s, _, c| {
                                            if let Some(scope) = s
                                                .paper
                                                .as_ref()
                                                .and_then(|p| p.full.as_ref())
                                                .and_then(|full| full.sheet.as_ref())
                                            {
                                                c.write_to_clipboard(ClipboardItem::new_string(
                                                    scope.clipped_ranges.join("、"),
                                                ));
                                            }
                                        },
                                    )))
                                },
                            )
                            .child(self.sheet_choices(
                                crate::tr("本次排印的文字换行"),
                                options.wrap_text,
                                &[
                                    (false, crate::tr("跟随文件").into()),
                                    (true, crate::tr("按列宽换行").into()),
                                ],
                                |o, wrap| o.wrap_text = wrap,
                                c,
                            ))
                            .child(self.sheet_choices(
                                crate::tr("排印范围"),
                                options.area,
                                &areas,
                                |o, area| o.area = area,
                                c,
                            ))
                            .when(options.area == SheetPrintArea::UsedCells, |panel| {
                                panel.child(
                                    div()
                                        .pb_2()
                                        .text_color(c.theme().muted_foreground)
                                        .child(crate::tr("包含文件打印区域外的可见单元格。")),
                                )
                            })
                            .child(self.sheet_choices(
                                crate::tr("纸张方向"),
                                options.orientation,
                                &[
                                    (SheetOrientation::Workbook, crate::tr("跟随文件").into()),
                                    (SheetOrientation::Portrait, crate::tr("纵向").into()),
                                    (SheetOrientation::Landscape, crate::tr("横向").into()),
                                ],
                                |o, direction| o.orientation = direction,
                                c,
                            ))
                            .child(self.sheet_choices(
                                crate::tr("缩放"),
                                options.scaling,
                                &[
                                    (SheetScaling::Workbook, crate::tr("跟随文件").into()),
                                    (SheetScaling::ActualSize, "100%".into()),
                                    (SheetScaling::FitWidth, crate::tr("一页宽").into()),
                                ],
                                |o, scaling| o.scaling = scaling,
                                c,
                            ))
                    },
                )
                .child(
                    div()
                        .pb_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(crate::tr("页码范围")),
                )
                .child(Input::new(&p.range))
                .when(
                    matches!(p.content, Content::Markdown(_))
                        && p.full.as_ref().is_some_and(|full| {
                            p.selected(c)
                                .is_ok_and(|range| range != (1..=full.doc.page_count()))
                        }),
                    |panel| {
                        panel.child(
                            div()
                                .pt_1()
                                .text_color(c.theme().muted_foreground)
                                .child(crate::tr("选区外的标题链接仅保留文字。")),
                        )
                    },
                )
                .when(!matches!(p.content, Content::Sheet { .. }), |panel| {
                    panel
                        .child(
                            div()
                                .pt_4()
                                .pb_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(crate::tr("版式")),
                        )
                        .child(p.layout.clone())
                })
                .child(
                    div()
                        .pt_4()
                        .pb_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(crate::tr("输出位置")),
                );
            if let Some(path) = &p.destination {
                panel = panel.child(path.display().to_string());
            }
            body = body.child(panel.child(button(
                "paper-path",
                crate::tr("选择位置…"),
                |s, w, c| s.choose_paper_target(false, false, w, c),
            )));
        }
        let ready = p.ready(c);
        let feedback = if !p.error.is_empty() {
            p.error.clone()
        } else if let Some(error) = p
            .displayed
            .as_ref()
            .and_then(|(_, viewer, _)| viewer.read(c).bitmap_ready().err())
        {
            error.to_string()
        } else if p.saving {
            crate::tr("正在输出 PDF…").into()
        } else if p.pending {
            crate::tr("正在排印…").into()
        } else if p.notice.is_empty()
            && p.destination.is_some()
            && matches!(p.content, Content::Markdown(_))
        {
            crate::tr("已按输出位置更新链接，请确认后导出").into()
        } else {
            p.notice.clone()
        };
        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .min_h(px(44.))
            .py_1()
            .flex_shrink_0()
            .border_t_1()
            .border_color(c.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(p.error.is_empty(), |status| status.truncate())
                    .child(feedback),
            )
            .child(command(
                "paper-system",
                if matches!(p.content, Content::Markdown(_)) {
                    crate::tr("保存并打开…")
                } else {
                    crate::tr("用系统查看器打开")
                },
                Tone::Secondary,
                ready,
                |s, w, c| s.print_external(w, c),
            ))
            .child(
                command(
                    "paper-export",
                    crate::tr("导出 PDF…"),
                    Tone::Primary,
                    ready,
                    |s, w, c| s.choose_paper_target(true, false, w, c),
                )
                .track_focus(&p.last),
            );
        div()
            .id("print-layer")
            .absolute()
            .inset_0()
            .occlude()
            .tab_group()
            .key_context("TitoraPrint")
            .flex()
            .flex_col()
            .bg(c.theme().background)
            .text_color(c.theme().foreground)
            .font_family(font_family(self.settings.interface.font))
            .text_size(px(size))
            .line_height(px(size + 7.))
            .on_action(c.listener(|s, _: &crate::ClosePrintPreview, w, c| s.close_paper(w, c)))
            .on_action(c.listener(|s, _: &crate::PrintNext, w, c| s.paper_page(true, w, c)))
            .on_action(c.listener(|s, _: &crate::PrintPrevious, w, c| s.paper_page(false, w, c)))
            .on_action(c.listener(|s, _: &crate::PrintSettings, w, c| {
                if let Some(p) = &mut s.paper {
                    p.settings = true;
                    p.range.focus_handle(c).focus(w);
                    c.notify();
                }
            }))
            .on_action(c.listener(|s, _: &crate::NextFindField, w, _| {
                if let Some(p) = &s.paper
                    && p.last.is_focused(w)
                {
                    p.first.focus(w)
                } else {
                    w.focus_next()
                }
            }))
            .on_action(c.listener(|s, _: &crate::PrevFindField, w, _| {
                if let Some(p) = &s.paper
                    && p.first.is_focused(w)
                {
                    p.last.focus(w)
                } else {
                    w.focus_prev()
                }
            }))
            .on_action(c.listener(|s, _: &crate::QuitTitora, _, c| {
                if s.may_close(c) {
                    c.quit()
                }
            }))
            .on_drop(c.listener(|s, files: &ExternalPaths, w, c| s.open_files(files.paths(), w, c)))
            .child(header)
            .child(body)
            .child(footer)
    }
}
