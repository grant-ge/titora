use super::*;
mod native_check;
use docone_core::{PdfHit, PdfMatches, PreparedPdfText};
use gpui_component::button::Button;
use std::ops::RangeInclusive;
pub(super) struct TextTools {
    pub(super) query: Entity<InputState>,
    pub(super) export_range: Entity<InputState>,
    pub(super) show_export: bool,
    export_cancel: Option<Arc<AtomicBool>>,
    pending: Option<(PathBuf, PreparedPdfText, String)>,
    pub(super) search_cancel: Option<Arc<AtomicBool>>,
    pub(super) results: Option<PdfMatches>,
    pub(super) selected: usize,
    pub(super) _search: Subscription,
}
impl TextTools {
    pub(super) fn new(
        document: &PdfDocument,
        window: &mut Window,
        cx: &mut Context<PdfViewer>,
    ) -> Self {
        let query = cx.new(|c| InputState::new(window, c).placeholder("搜索 PDF 文字"));
        let export_range = cx.new(|c| {
            InputState::new(window, c).default_value(format!("1-{}", document.page_count()))
        });
        let search = cx.subscribe(&query, |v, _, e: &InputEvent, c| match e {
            InputEvent::PressEnter { .. } => v.search(c),
            InputEvent::Change => {
                v.cancel_search();
                if v.text.results.take().is_some() {
                    v.invalidate(c);
                }
                v.message.clear();
                c.notify();
            }
            _ => {}
        });
        Self {
            query,
            export_range,
            show_export: false,
            export_cancel: None,
            pending: None,
            search_cancel: None,
            results: None,
            selected: 0,
            _search: search,
        }
    }
}
impl PdfViewer {
    pub(super) fn cancel_search(&mut self) {
        if let Some(cancel) = self.text.search_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }
    pub(super) fn highlight(&self) -> Option<&PdfHit> {
        self.text
            .results
            .as_ref()?
            .hits
            .get(self.text.selected)
            .filter(|h| h.page == self.page)
    }
    fn search(&mut self, c: &mut Context<Self>) {
        self.cancel_search();
        self.text.results = None;
        self.text.selected = 0;
        self.invalidate(c);
        let query = self.text.query.read(c).value().trim().to_owned();
        if query.is_empty() {
            self.message = "请输入搜索文字".into();
            return;
        }
        let document = self.document.clone();
        let token = Arc::new(AtomicBool::new(false));
        self.text.search_cancel = Some(token.clone());
        let check = token.clone();
        let task = c
            .background_executor()
            .spawn(async move { document.search(&query, 1000, || check.load(Ordering::Relaxed)) });
        self.message = "正在搜索…".into();
        c.spawn(async move |view, c| {
            let result = task.await;
            let _ = view.update(c, |v, c| {
                if token.load(Ordering::Relaxed) {
                    return;
                }
                v.text.search_cancel = None;
                match result {
                    Ok(found) => {
                        if let Some(h) = found.hits.first() {
                            v.page = h.page;
                            v.message.clear();
                        } else if found.pages_without_text == v.document.page_count() {
                            v.message = "文档没有可搜索的文字层".into();
                        } else {
                            v.message = "未找到匹配文字".into();
                        }
                        v.text.results = Some(found);
                        v.invalidate(c);
                    }
                    Err(e) => {
                        v.message = e.to_string();
                        c.notify();
                    }
                }
            });
        })
        .detach();
    }
    fn next_hit(&mut self, forward: bool, c: &mut Context<Self>) {
        let Some(result) = &self.text.results else {
            return;
        };
        let count = result.hits.len();
        if count == 0 {
            return;
        }
        self.text.selected = if forward {
            (self.text.selected + 1) % count
        } else {
            (self.text.selected + count - 1) % count
        };
        self.page = result.hits[self.text.selected].page;
        self.invalidate(c);
    }
    pub(super) fn page_range(&self, c: &App) -> io::Result<RangeInclusive<usize>> {
        let input = self.text.export_range.read(c).value();
        parse_page_range(&input, self.document.page_count())
    }
    fn export(&mut self, c: &mut Context<Self>) {
        let range = match self.page_range(c) {
            Ok(r) => r,
            Err(e) => {
                self.message = e.to_string();
                c.notify();
                return;
            }
        };
        let response = FileDialog::new()
            .add_filter("UTF-8 文本", &["txt"])
            .set_directory(self.document.path().parent().unwrap_or(Path::new(".")))
            .set_file_name(name(&self.document.path().with_extension("txt")))
            .save_file();
        dialogs::run(c, response, move |s, path, c| {
            if let Some(path) = path {
                s.prepare_txt(range, path.path().into(), c);
            }
        });
    }

    fn prepare_txt(&mut self, range: RangeInclusive<usize>, path: PathBuf, c: &mut Context<Self>) {
        self.cancel_txt();
        let doc = self.document.clone();
        let token = Arc::new(AtomicBool::new(false));
        self.text.export_cancel = Some(token.clone());
        self.message = "正在检查并提取所选页的文字…".into();
        c.notify();
        let cancel = token.clone();
        let task = c.background_executor().spawn(async move {
            (
                doc.prepare_text_export(range, &path, || cancel.load(Ordering::Relaxed)),
                path,
            )
        });
        c.spawn(async move |view, c| {
            let (result, path) = task.await;
            let _ = view.update(c, |v, c| {
                if !v
                    .text
                    .export_cancel
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &token))
                {
                    return;
                }
                v.text.export_cancel = None;
                match result {
                    Ok(plan) => {
                        if let Some(note) = plan.review_note() {
                            v.text.pending = Some((path, plan, note));
                            v.message = "请核对缺少文字的页码。".into();
                        } else {
                            v.publish_txt(path, plan, c);
                        }
                    }
                    Err(error) => v.message = error.to_string(),
                }
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_txt(&mut self) {
        let extracting = self.text.export_cancel.is_some();
        if let Some(cancel) = self.text.export_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if self.text.pending.take().is_some() || extracting {
            self.message = "已取消文字导出".into();
        }
    }

    fn publish_txt(&mut self, path: PathBuf, plan: PreparedPdfText, c: &mut Context<Self>) {
        self.message = match plan.publish() {
            Ok(_) => {
                c.emit(PdfExported(path.clone()));
                format!("文字已导出到 {}", path.display())
            }
            Err(e) => format!("导出失败：{e}"),
        };
        c.notify();
    }

    fn confirm_txt(&mut self, c: &mut Context<Self>) {
        if let Some((path, plan, _)) = self.text.pending.take() {
            self.publish_txt(path, plan, c);
        }
    }

    pub(super) fn search_bar(&self, c: &Context<Self>) -> Div {
        let mut search = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(div().w(px(165.)).child(Input::new(&self.text.query)))
            .child(self.action("find", "搜索", c, Self::search));
        if self.text.search_cancel.is_some() {
            search = search.child(self.action("stop", "取消搜索", c, |v, c| {
                v.cancel_search();
                v.message = "搜索已取消".into();
                c.notify();
            }));
        }
        if let Some(result) = &self.text.results
            && !result.hits.is_empty()
        {
            search = search
                .child(format!(
                    "{} / {}{}",
                    self.text.selected + 1,
                    result.hits.len(),
                    if result.truncated { "+" } else { "" }
                ))
                .child(self.action("prev-hit", "上一处", c, |v, c| v.next_hit(false, c)))
                .child(self.action("next-hit", "下一处", c, |v, c| v.next_hit(true, c)));
        }
        search
    }
    pub(super) fn export_button(&self, mut nav: Div, c: &Context<Self>) -> Div {
        if self.document.allows_text_export() {
            nav = nav.child(self.action("txt-options", "导出文字…", c, |v, c| {
                v.cancel_txt();
                v.text.show_export = !v.text.show_export;
                if v.text.show_export {
                    v.show_pages = false;
                }
                c.notify();
            }));
        }
        nav
    }
    pub(super) fn export_panel(&self, mut panel: Div, c: &Context<Self>) -> Div {
        if !self.text.show_export {
            return panel;
        }
        if let Some((path, _, note)) = &self.text.pending {
            return panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id("txt-review-pages")
                            .max_h(px(100.))
                            .overflow_y_scroll()
                            .child(note.clone()),
                    )
                    .child(format!("保存到 {}", path.display()))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Button::new("txt-cancel").label("取消").on_click(c.listener(
                                |v, _, _, c| {
                                    v.cancel_txt();
                                    c.notify();
                                },
                            )))
                            .child(
                                Button::new("txt-confirm")
                                    .label("保留分页并导出")
                                    .on_click(c.listener(|v, _, _, c| v.confirm_txt(c))),
                            ),
                    ),
            );
        }
        if self.text.export_cancel.is_some() {
            return panel.child(self.action("txt-stop", "取消文字导出", c, |v, c| {
                v.cancel_txt();
                c.notify();
            }));
        }
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .child("导出页码")
                .child(div().w(px(95.)).child(Input::new(&self.text.export_range)))
                .child(self.action("txt", "保存 TXT…", c, Self::export)),
        );
        panel
    }
}

pub(in crate::workspace) fn parse_page_range(
    input: &str,
    pages: usize,
) -> io::Result<RangeInclusive<usize>> {
    let range = input.trim();
    let (a, b) = range.split_once('-').unwrap_or((range, range));
    let parse = |n: &str| {
        n.trim()
            .parse::<usize>()
            .map_err(|_| io::Error::other("请输入单页或连续页码，例如 2-5"))
    };
    let (a, b) = (parse(a)?, parse(b)?);
    if a == 0 || a > b || b > pages {
        return Err(io::Error::other(format!(
            "页码范围无效，请输入 1 至 {pages} 之间的连续页码"
        )));
    }
    Ok(a..=b)
}
