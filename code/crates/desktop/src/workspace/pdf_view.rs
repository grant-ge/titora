use super::*;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod form;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) mod ocr;
mod outline;
mod page_order;
mod text;
mod thumbnails;
pub(super) use text::parse_page_range;
pub(super) struct PdfExported(pub PathBuf);
impl EventEmitter<PdfExported> for PdfViewer {}
use titora_core::{PdfDocument, PdfViewPosition};
mod editing;
pub(super) struct PdfChanged;
impl EventEmitter<PdfChanged> for PdfViewer {}

pub(super) struct PdfTab {
    pub view: Entity<PdfViewer>,
    pub page: usize,
    pub zoom: u8,
    pub _page_changes: Subscription,
    pub _edits: Subscription,
    pub _export: Subscription,
}
pub(super) struct PdfViewer {
    pub document: PdfDocument,
    pub page: usize,
    peer: Option<WeakEntity<PdfViewer>>,
    pub(super) scroll: ScrollHandle,
    scroll_page: usize,
    pending_scroll: Option<Point<Pixels>>,
    paper: bool,
    pub(super) budget: u64,
    editing: editing::Editing,
    text: text::TextTools,
    outline: outline::Outline,
    show_pages: bool,
    strip: thumbnails::Strip,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    form: Option<form::Form>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    ocr: ocr::Recognition,
    show_search: bool,
    move_target: Entity<InputState>,
    goto: Entity<InputState>,
    zoom: u8,
    image: Option<Arc<gpui::Image>>,
    generation: u64,
    requested: Option<u64>,
    render_cancel: Option<Arc<AtomicBool>>,
    bitmap_note: String,
    message: String,
    _jump: Subscription,
}
impl PdfViewer {
    pub(super) fn amount_candidate(
        &self,
        c: &App,
    ) -> Option<(String, Option<std::sync::Weak<()>>)> {
        if !self.show_search || !self.document.allows_text_export() {
            return None;
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some((raw, token)) = self.ocr.evidence(self.page) {
            return Some((raw, Some(token)));
        }
        self.highlight()?;
        Some((self.text.query.read(c).value().trim().to_owned(), None))
    }
    pub(super) fn pair(&mut self, peer: &Entity<Self>, c: &mut Context<Self>) {
        self.peer = Some(peer.downgrade());
        let owner = c.weak_entity();
        peer.update(c, |other, _| other.peer = Some(owner));
    }
    pub(super) fn position(&self) -> PdfViewPosition {
        let offset = self.pending_scroll.unwrap_or_else(|| self.scroll.offset());
        PdfViewPosition {
            page: self.page,
            zoom: self.zoom,
            offset: [offset.x.into(), offset.y.into()],
        }
    }
    pub(super) fn restore_position(&mut self, pos: PdfViewPosition, c: &mut Context<Self>) {
        self.page = pos.page.clamp(1, self.document.page_count());
        self.zoom = pos.zoom.clamp(1, 4);
        self.scroll_page = self.page;
        self.pending_scroll = pos
            .offset
            .iter()
            .all(|n| n.is_finite())
            .then(|| point(px(pos.offset[0].min(0.)), px(pos.offset[1].min(0.))));
        self.invalidate(c);
    }
    fn publish_edit(&self, pages_changed: bool, c: &mut Context<Self>) {
        let Some(peer) = self.peer.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        peer.update(c, |other, c| {
            let source = other.document.source_page(other.page).ok();
            if self.document.source_page(other.page).ok() != source {
                other.page = source
                    .and_then(|id| self.document.display_page(id))
                    .unwrap_or(1);
            }
            other.scroll_page = other.page;
            other.document = self.document.clone();
            if pages_changed {
                other.reset_navigation(c);
            }
            other.clear_annotation_state();
            other.message.clear();
            other.invalidate(c);
        });
    }
    pub fn saved(&mut self, document: PdfDocument, c: &mut Context<Self>) {
        self.document = document;
        self.reset_navigation(c);
        self.clear_annotation_state();
        self.message.clear();
        self.invalidate(c);
    }
    fn finish_edit(&mut self, result: io::Result<()>, c: &mut Context<Self>) {
        self.finish_change(result, false, c)
    }
    fn finish_change(
        &mut self,
        result: io::Result<()>,
        pages_changed: bool,
        c: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                self.clear_annotation_state();
                self.message.clear();
                self.invalidate(c);
                self.publish_edit(pages_changed, c);
                c.emit(PdfChanged);
            }
            Err(error) => {
                self.message = error.to_string();
                c.notify();
            }
        }
    }
    pub fn new(document: PdfDocument, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let goto = cx.new(|c| InputState::new(window, c).placeholder_label(|| crate::tr("页码")));
        let jump = cx.subscribe(&goto, |v, _, e: &InputEvent, c| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                v.jump(c)
            }
        });
        cx.on_release(|v, c| {
            v.cancel_render();
            v.strip.clear(c);
            v.cancel_txt();
            v.cancel_edits();
            v.cancel_search();
            if let Some(image) = v.image.take() {
                image.remove_asset(c);
            }
        })
        .detach();
        Self {
            peer: None,
            scroll: ScrollHandle::new(),
            scroll_page: 1,
            pending_scroll: None,
            paper: false,
            budget: 96 << 20,
            editing: editing::Editing::new(window, cx),
            outline: Default::default(),
            show_pages: false,
            strip: Default::default(),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            form: None,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            ocr: Default::default(),
            show_search: false,
            move_target: cx
                .new(|c| InputState::new(window, c).placeholder_label(|| crate::tr("目标页码"))),
            text: text::TextTools::new(&document, window, cx),
            document,
            page: 1,
            goto,
            zoom: 2,
            image: None,
            generation: 0,
            requested: None,
            render_cancel: None,
            bitmap_note: String::new(),
            message: String::new(),
            _jump: jump,
        }
    }
    pub(super) fn for_print(document: PdfDocument, w: &mut Window, c: &mut Context<Self>) -> Self {
        let mut viewer = Self::new(document, w, c);
        viewer.paper = true;
        viewer.ensure_render(c);
        viewer
    }
    pub(super) fn show_page(&mut self, page: usize, c: &mut Context<Self>) {
        if self.page != page && (1..=self.document.page_count()).contains(&page) {
            self.page = page;
            self.invalidate(c);
            self.ensure_render(c);
        }
    }
    #[cfg(feature = "native-checks")]
    pub(super) fn bitmap_png(&self) -> Option<&[u8]> {
        self.image.as_ref().map(|image| image.bytes.as_slice())
    }
    pub(super) fn set_budget(&mut self, bytes: u64, c: &mut Context<Self>) {
        let reduced = bytes < self.budget;
        self.budget = bytes;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if bytes == 0 {
            self.suspend_recognition();
        }
        if bytes < thumbnails::RESERVED * 2 {
            self.strip.clear(c);
        }
        if reduced && (self.image.is_some() || self.render_cancel.is_some()) {
            self.invalidate(c);
        }
    }
    fn cancel_render(&self) {
        if let Some(cancel) = &self.render_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
    fn invalidate(&mut self, cx: &mut Context<Self>) {
        self.cancel_render();
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        self.ocr.evict_stale(&self.document);
        if self.scroll_page != self.page {
            self.scroll_page = self.page;
            self.pending_scroll = Some(point(px(0.), px(0.)));
        } else if self.pending_scroll.is_none() {
            self.pending_scroll = Some(self.scroll.offset());
        }
        self.reset_drag();
        self.generation += 1;
        self.bitmap_note.clear();
        if let Some(image) = self.image.take() {
            image.remove_asset(cx);
        }
        cx.notify();
    }
    fn ensure_render(&mut self, cx: &mut Context<Self>) {
        if self.budget == 0
            || self.render_cancel.is_some()
            || self.requested == Some(self.generation)
        {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.render_cancel = Some(cancel.clone());
        let generation = self.generation;
        self.requested = Some(generation);
        let document = self.document.clone();
        let page = self.page;
        #[cfg(target_os = "macos")]
        let hit = self.highlight().copied();
        let budget =
            if OFFICE.thumbnails && self.show_pages && self.budget >= thumbnails::RESERVED * 2 {
                self.budget - thumbnails::RESERVED
            } else {
                self.budget
            };
        let edge = (usize::from(self.zoom) * 720).min(((budget / 4) as f64).sqrt() as usize);
        let queue = resources::raster_queue(cx);
        let task = cx.background_executor().spawn(async move {
            let _permit = queue.acquire().await;
            #[cfg(target_os = "macos")]
            {
                document.render_cancellable(page, edge, hit, &cancel)
            }
            #[cfg(any(windows, target_os = "linux"))]
            {
                document.render_cancellable(page, edge, cancel)
            }
        });
        cx.spawn(async move |view, c| {
            let result = task.await;
            let _ = view.update(c, |v, c| {
                v.render_cancel = None;
                if generation == v.generation {
                    match result {
                        Ok(bitmap) => {
                            if let Some(offset) = v.pending_scroll.take() {
                                v.scroll.set_offset(offset);
                            }
                            #[cfg(any(target_os = "macos", target_os = "linux"))]
                            if !bitmap.has_text {
                                v.bitmap_note = crate::tr("本页没有可搜索的文字层").into();
                            }
                            v.image = Some(Arc::new(gpui::Image::from_bytes(
                                gpui::ImageFormat::Png,
                                bitmap.png,
                            )));
                        }
                        Err(e) => v.bitmap_note = e.to_string(),
                    }
                } else if v.paper {
                    v.ensure_render(c);
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(super) fn bitmap_ready(&self) -> io::Result<bool> {
        if self.image.is_none() && !self.bitmap_note.is_empty() {
            return Err(io::Error::other(self.bitmap_note.clone()));
        }
        Ok(self.image.is_some())
    }
    pub(super) fn zoom_by(&mut self, step: i8, c: &mut Context<Self>) {
        self.zoom = self.zoom.saturating_add_signed(step).clamp(1, 4);
        self.invalidate(c);
    }
    pub(super) fn next_page(&mut self, c: &mut Context<Self>) {
        if self.page < self.document.page_count() {
            self.page += 1;
            self.invalidate(c);
        }
    }
    fn jump(&mut self, c: &mut Context<Self>) {
        let input = self.goto.read(c).value();
        match input.trim().parse::<usize>() {
            Ok(page) if (1..=self.document.page_count()).contains(&page) => {
                self.page = page;
                self.invalidate(c);
            }
            _ => {
                self.message = ui_format!(
                    "请输入 1 至 {} 的页码",
                    "Enter a page from 1 to {}",
                    self.document.page_count()
                );
                c.notify();
            }
        }
    }
    fn action(
        &self,
        id: &'static str,
        label: &'static str,
        c: &Context<Self>,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        controls::activate(
            controls::face(id, label, Tone::Secondary, true, c),
            c,
            move |v, _, c| f(v, c),
        )
        .key_context("TitoraCommand")
    }
    pub fn canvas(&mut self, comparison: bool, c: &mut Context<Self>) -> Stateful<Div> {
        self.ensure_render(c);
        let mut pane = div()
            .id((
                if comparison {
                    "pdf-compare-page"
                } else {
                    "pdf-read-page"
                },
                self.page,
            ))
            .size_full()
            .overflow_x_scroll()
            .overflow_y_scroll()
            .when(!comparison, |p| p.track_scroll(&self.scroll));
        if let Some(image) = &self.image {
            let width = if comparison {
                1.
            } else {
                f32::from(self.zoom) / 2.
            };
            let picture = div()
                .relative()
                .w_full()
                .child(img(image.clone()).w_full().h_auto());
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            let picture = if self.show_search
                && let Some([x, y, w, h]) = self.ocr.region(self.page)
            {
                picture.child(
                    div()
                        .absolute()
                        .left(relative(x))
                        .top(relative(y))
                        .w(relative(w))
                        .h(relative(h))
                        .bg(rgba(0xf8c64666)),
                )
            } else {
                picture
            };
            #[cfg(any(windows, target_os = "linux"))]
            let picture = {
                let mut picture = picture;
                if let Some(hit) = self.highlight() {
                    for &[x, y, w, h] in &hit.rectangles {
                        picture = picture.child(
                            div()
                                .absolute()
                                .left(relative(x))
                                .top(relative(y))
                                .w(relative(w))
                                .h(relative(h))
                                .bg(rgba(0xf8c64666)),
                        );
                    }
                }
                picture
            };
            pane = if comparison {
                pane.child(picture)
            } else {
                pane.child(self.page_image(picture, width, c))
            };
        } else if self.bitmap_note.is_empty() {
            pane = pane.child(crate::tr("正在读取页面…"));
        }
        if !self.bitmap_note.is_empty() {
            pane = pane.child(self.bitmap_note.clone());
        }
        pane
    }
}
impl Render for PdfViewer {
    fn render(&mut self, _: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        if self.paper {
            self.ensure_render(c);
            let canvas = div().size_full().flex().items_center().justify_center();
            return if let Some(image) = &self.image {
                canvas.child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            } else {
                canvas.child(if self.bitmap_note.is_empty() {
                    crate::tr("正在绘制页面…").to_owned()
                } else {
                    self.bitmap_note.clone()
                })
            };
        }
        let mut nav = div().flex().items_center().flex_wrap().gap_1();
        nav = nav.child(self.action("outline", crate::tr("目录"), c, Self::toggle_outline));
        if self.page > 1 {
            nav = nav.child(self.action("previous", crate::tr("上一页"), c, |v, c| {
                v.page -= 1;
                v.invalidate(c)
            }));
        }
        nav = nav.child(format!("{} / {}", self.page, self.document.page_count()));
        if self.page < self.document.page_count() {
            nav = nav.child(self.action("next", crate::tr("下一页"), c, Self::next_page));
        }
        nav = nav
            .child(div().w(px(68.)).child(Input::new(&self.goto)))
            .child(self.action("go", crate::tr("跳转"), c, Self::jump));
        if self.zoom > 1 {
            nav = nav.child(self.action("zoom-out", crate::tr("缩小"), c, |v, c| v.zoom_by(-1, c)));
        }
        nav = nav.child(format!("{}%", u16::from(self.zoom) * 50));
        if self.zoom < 4 {
            nav = nav.child(self.action("zoom-in", crate::tr("放大"), c, |v, c| v.zoom_by(1, c)));
        }
        self.ensure_render(c);
        if OFFICE.thumbnails {
            self.prepare_strip(c);
        }
        let mut panel = self.editing_panel(nav, c);
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if OFFICE.ocr && self.show_search {
            panel = panel.child(self.ocr_bar(c));
        }
        if OFFICE.thumbnails && self.show_pages && self.budget >= thumbnails::RESERVED * 2 {
            panel = panel.child(self.strip_view(c));
        }
        if self.outline.open {
            panel = panel.child(self.outline_panel(c));
        }
        panel = self.export_panel(panel, c);
        if !self.message.is_empty() {
            panel = panel.child(self.message.clone());
        }
        panel.child(div().flex_1().min_h_0().child(self.canvas(false, c)))
    }
}
