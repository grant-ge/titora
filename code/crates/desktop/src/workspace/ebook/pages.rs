use super::*;
use pagination::{Content, Line, Metrics};

const EDGE: f32 = 40.;
const GUTTER: f32 = 12.;
const MARGIN: f32 = 24.;
const FRAME: f32 = 10.;

impl Reader {
    pub(super) fn current_row(&self) -> usize {
        self.record.row
    }
    pub(super) fn scrolling(&self) -> bool {
        !self.model.fixed_pages() && self.record.layout == Layout::Scroll
    }
    pub(super) fn rtl(&self) -> bool {
        self.model.fixed_pages() && self.record.right_to_left
    }
    fn columns(&self) -> usize {
        self.record
            .layout
            .columns(self.viewport.width.into(), self.record.size)
    }

    pub(super) fn layout_choices(&self, c: &Context<Self>) -> Div {
        let mut row = div().flex().items_center().flex_wrap().gap_1();
        for (id, mode, title) in [
            ("auto-pages", Layout::Auto, ui_format!("自动", "Auto")),
            (
                "single-page",
                Layout::Single,
                ui_format!("单页", "Single page"),
            ),
            (
                "double-pages",
                Layout::Double,
                ui_format!("双页", "Two pages"),
            ),
            (
                "scroll-pages",
                Layout::Scroll,
                ui_format!("连续滚动", "Scroll"),
            ),
        ] {
            if mode == Layout::Scroll && self.model.fixed_pages() {
                continue;
            }
            let active = mode == self.record.layout;
            row = row.child(
                self.button(id, title, c, move |s, _, c| {
                    s.record.layout = mode;
                    if s.scrolling() {
                        s.scroll.reset(s.model.rows.len());
                        s.scroll.scroll_to(ListOffset {
                            item_ix: s.record.row,
                            offset_in_item: px(0.),
                        });
                    }
                    s.schedule(c);
                    c.notify();
                })
                .when(active, |b| b.font_weight(FontWeight::BOLD).underline()),
            );
        }
        if self.model.fixed_pages() {
            let cover = self.record.cover_alone;
            row = row
                .child(self.button(
                    "pair-cover",
                    if cover {
                        ui_format!("封面单页", "Cover alone")
                    } else {
                        ui_format!("首页配对", "Pair first page")
                    },
                    c,
                    |s, _, c| {
                        s.record.cover_alone = !s.record.cover_alone;
                        s.schedule(c);
                        c.notify();
                    },
                ))
                .child(self.button(
                    "page-direction",
                    if self.rtl() {
                        ui_format!("从右向左", "Right to left")
                    } else {
                        ui_format!("从左向右", "Left to right")
                    },
                    c,
                    |s, _, c| {
                        s.record.right_to_left = !s.record.right_to_left;
                        s.schedule(c);
                        c.notify();
                    },
                ));
        }
        row
    }

    fn section(&self) -> std::ops::Range<usize> {
        let toc = &self.model.contents;
        let next = toc.partition_point(|(_, start)| *start <= self.record.row);
        let start = next.checked_sub(1).map_or(0, |i| toc[i].1);
        start..toc.get(next).map_or(self.model.rows.len(), |entry| entry.1)
    }

    pub(super) fn can_turn(&self, direction: i32) -> bool {
        if !self.scrolling() {
            return self.spread_target(direction).is_some();
        }
        if direction < 0 {
            let top = self.scroll.logical_scroll_top();
            top.item_ix > 0 || top.offset_in_item > px(0.)
        } else {
            self.scroll
                .bounds_for_item(self.model.rows.len() - 1)
                .is_none_or(|last| last.bottom() > self.scroll.viewport_bounds().bottom())
        }
    }

    fn spread_target(&self, direction: i32) -> Option<(usize, usize)> {
        let columns = self.columns();
        if self.model.fixed_pages() {
            let cover = self.record.cover_alone;
            let first = spread_start(self.record.row, columns, cover);
            let step = if cover && first == 0 { 1 } else { columns };
            if direction < 0 {
                (first > 0).then_some((first.saturating_sub(columns), 0))
            } else {
                (first + step < self.model.rows.len()).then_some((first + step, 0))
            }
        } else if let Some(layout) = &self.pagination {
            if layout.busy {
                return None;
            }
            let first = spread_start(
                layout.page_at(self.record.row, self.record.offset),
                columns,
                false,
            );
            if direction < 0 && first == 0 {
                layout.section.start.checked_sub(1).map(|row| {
                    let p = &self.model.rows[row];
                    (row, p.text.len() + p.links.len() + 2)
                })
            } else {
                let next = if direction < 0 {
                    first.saturating_sub(columns)
                } else {
                    first + columns
                };
                layout
                    .pages
                    .get(next)
                    .and_then(|page| page.first())
                    .map(|l| (l.row, l.offset))
                    .or_else(|| {
                        (layout.section.end < self.model.rows.len())
                            .then_some((layout.section.end, 0))
                    })
            }
        } else {
            None
        }
    }

    pub(super) fn turn_spread(&mut self, direction: i32, w: &mut Window, c: &mut Context<Self>) {
        if let Some((row, offset)) = self.spread_target(direction) {
            self.jump_to(row, offset, false, w, c);
            self.chosen = None;
        }
        c.notify();
    }

    pub(super) fn selectable(
        row: usize,
        start: usize,
        value: &str,
        selection: Option<Selection>,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> Stateful<Div> {
        let end = start + value.len();
        let highlights = selection
            .and_then(|s| s.slice(row, end))
            .map(|range| range.start.max(start) - start..range.end.max(start) - start)
            .filter(|r| !r.is_empty())
            .map(|range| {
                (
                    range,
                    HighlightStyle {
                        background_color: Some(cx.theme().selection),
                        ..Default::default()
                    },
                )
            });
        let text = StyledText::new(value.to_owned()).with_highlights(highlights);
        let layout = text.layout().clone();
        let drag = layout.clone();
        let other = owner.clone();
        div()
            .id(("book-text", start))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |e, w, c| {
                let byte = layout.index_for_position(e.position).unwrap_or_else(|n| n) + start;
                let _ = owner.update(c, |s, c| {
                    s.chosen = Some(row);
                    s.selection = Some(Selection {
                        anchor: (row, byte),
                        end: (row, byte),
                    });
                    if !s.scrolling() {
                        s.record.row = row;
                        s.record.offset = byte + usize::from(s.model.rows[row].image.is_some());
                        s.schedule(c);
                    }
                    s.focus.focus(w);
                    c.notify();
                });
            })
            .on_mouse_move(move |e, _, c| {
                if e.dragging() {
                    let byte = drag.index_for_position(e.position).unwrap_or_else(|n| n) + start;
                    let _ = other.update(c, |s, c| {
                        if let Some(sel) = &mut s.selection {
                            sel.end = (row, byte);
                            s.chosen = Some(sel.anchor.min(sel.end).0);
                            c.notify();
                        }
                    });
                }
            })
            .child(text)
    }

    fn render_line(&mut self, line: &Line, c: &mut Context<Self>) -> Div {
        let (paper, ink) = self.record.palette.colors(c);
        let p = &self.model.rows[line.row];
        let mut block = div()
            .w_full()
            .mt(px(line.before))
            .h(px(line.height))
            .flex_shrink_0()
            .line_height(px(line.height))
            .text_size(px(
                f32::from(self.record.size) + if p.heading { 5. } else { 0. }
            ))
            .when(p.heading, |v| v.font_weight(FontWeight::SEMIBOLD))
            .when(self.record.highlights.contains(&line.row), |v| {
                v.bg(paper.blend(ink.opacity(0.15)))
            });
        match &line.content {
            Content::Text(range) => {
                block = block.whitespace_nowrap().child(Self::selectable(
                    line.row,
                    range.start,
                    &p.text[range.clone()],
                    self.selection,
                    c.weak_entity(),
                    c,
                ));
            }
            Content::Picture => {
                if let Some(key) = p.image.clone()
                    && let Some(image) = self.picture(&key, c)
                {
                    block = block.child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    );
                }
            }
            Content::Link(j) => {
                let (label, target) = &p.links[*j];
                if let Some(&to) = self.model.anchors.get(target) {
                    block = block.child(
                        self.button(
                            ("book-footnote", *j),
                            format!("↗ {label}"),
                            c,
                            move |s, w, c| s.jump(to, true, w, c),
                        )
                        .h_full()
                        .max_w_full()
                        .truncate(),
                    );
                }
            }
            Content::Empty => {}
        }
        block
    }

    pub(super) fn picture(&mut self, key: &str, c: &mut Context<Self>) -> Option<Arc<Image>> {
        if let Some((image, _)) = self.images.get(key) {
            self.image_order.retain(|k| k != key);
            self.image_order.push_back(key.into());
            return Some(image.clone());
        }
        if self.budget == 0
            || self.image_requests.contains_key(key)
            || self.missing_images.contains(key)
            || self.image_requests.len() >= 4
        {
            return None;
        }
        let model = self.model.clone();
        let name = key.to_owned();
        let queue = resources::raster_queue(c);
        let limit = self.budget / 4;
        let lifetime = Arc::new(());
        let owner = Arc::downgrade(&lifetime);
        let task = c.background_executor().spawn(async move {
            let _permit = queue.acquire().await;
            if owner.strong_count() == 0 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let bytes = model.picture(&name)?;
            let (image, w, h) = display_image(bytes, limit)?;
            Ok::<_, io::Error>((image, u64::from(w) * u64::from(h) * 4))
        });
        let name = key.to_owned();
        self.image_requests.insert(
            key.into(),
            c.spawn(async move |view, c| {
                let _lifetime = lifetime;
                let result = task.await;
                let _ = view.update(c, |s, c| {
                    s.image_requests.remove(&name);
                    match result {
                        Ok((image, cost)) => {
                            let mut total =
                                s.images.values().map(|(_, bytes)| bytes).sum::<u64>() + cost;
                            while total > s.budget || s.images.len() >= 48 {
                                let Some(oldest) = s.image_order.pop_front() else {
                                    break;
                                };
                                if let Some((old, bytes)) = s.images.remove(&oldest) {
                                    total -= bytes;
                                    old.remove_asset(c);
                                }
                            }
                            s.image_order.push_back(name.clone());
                            s.images.insert(name, (image, cost));
                        }
                        Err(_) => {
                            s.missing_images.insert(name);
                        }
                    }
                    c.notify();
                });
            }),
        );
        None
    }

    fn load_images(&mut self, rows: &[usize], c: &mut Context<Self>) {
        if self.budget == 0 {
            return;
        }
        self.page_requests.retain(|i, _| rows.contains(i));
        self.page_images.retain(|i, (image, _)| {
            if rows.contains(i) {
                true
            } else {
                image.clone().remove_asset(c);
                false
            }
        });
        for &i in rows {
            if self.page_requests.contains_key(&i) {
                continue;
            }
            let model = self.model.clone();
            let lifetime = Arc::new(());
            let cancelled = Arc::downgrade(&lifetime);
            let queue = resources::raster_queue(c);
            let limit = self.budget / 2;
            let task = c.background_executor().spawn(async move {
                let _permit = queue.acquire().await;
                let data = model.page_image_checked(i, &|| {
                    if cancelled.strong_count() == 0 {
                        Err(io::Error::from(io::ErrorKind::Interrupted))
                    } else {
                        Ok(())
                    }
                })?;
                let (image, width, height) = display_image(data, limit)?;
                Ok::<_, io::Error>((image, width as f32 / height.max(1) as f32))
            });
            self.page_requests.insert(
                i,
                c.spawn(async move |view, c| {
                    let _lifetime = lifetime;
                    let result = task.await;
                    let _ = view.update(c, |s, c| {
                        if s.page_requests.contains_key(&i) {
                            match result {
                                Ok(image) => {
                                    s.page_images.insert(i, image);
                                }
                                Err(e) => s.message = e.to_string(),
                            }
                            c.notify();
                        }
                    });
                }),
            );
        }
    }

    pub(super) fn render_spread(&mut self, w: &mut Window, c: &mut Context<Self>) -> (Div, String) {
        let (paper_color, ink) = self.record.palette.colors(c);
        let columns = self.columns();
        let area_width = f32::from(self.viewport.width);
        let area_height = f32::from(self.viewport.height);
        let fixed = self.model.fixed_pages();
        let gap = if fixed { 0. } else { GUTTER };
        let available = ((area_width - EDGE * 2. - gap * (columns - 1) as f32) / columns as f32)
            .floor()
            .max(1.);
        let page_height = (area_height - FRAME * 2.).floor().max(1.);
        let mut pages = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(gap));
        let pos = self.record.row;
        let mut progress = self.model.chapter(pos).to_owned();
        if area_width > 0. && area_height > 0. {
            if fixed {
                let first = spread_start(pos, columns, self.record.cover_alone);
                let count = self.model.rows.len();
                let end = if first == 0 && self.record.cover_alone {
                    1
                } else {
                    (first + columns).min(count)
                };
                let mut rows: Vec<_> = (first..end).collect();
                self.load_images(&rows, c);
                if self.rtl() {
                    rows.reverse();
                }
                // Fit the pair as one spread so both originals share a height and a seam.
                let ratios = rows
                    .iter()
                    .map(|i| self.page_images.get(i).map_or(0.72, |p| p.1))
                    .collect::<Vec<_>>();
                let height =
                    page_height.min((area_width - EDGE * 2.).max(1.) / ratios.iter().sum::<f32>());
                for (i, ratio) in rows.into_iter().zip(ratios) {
                    pages = pages.child(
                        div()
                            .w(px(height * ratio))
                            .h(px(height))
                            .bg(c.theme().background)
                            .when_some(self.page_images.get(&i), |v, (image, _)| {
                                v.child(
                                    img(image.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Contain),
                                )
                            }),
                    );
                }
                progress = if end == first + 1 {
                    ui_format!("第 {} / {} 页", "Page {} of {}", first + 1, count)
                } else {
                    ui_format!(
                        "第 {}–{} / {} 页",
                        "Pages {}–{} of {}",
                        first + 1,
                        end,
                        count
                    )
                };
            } else {
                let page_width = available.min(f32::from(self.record.width) + 2. * MARGIN + 2.);
                let inset = MARGIN
                    .min((page_width / 7.).floor())
                    .min((page_height / 8.).floor());
                let metrics = Metrics {
                    width: (page_width - 2. * inset).max(1.) as u32,
                    height: (page_height - 2. * inset).max(1.) as u32,
                    size: self.record.size,
                    leading: self.record.leading,
                    font: w.text_style().to_run(0).font,
                };
                let section = self.section();
                if self
                    .pagination
                    .as_ref()
                    .is_none_or(|p| p.metrics != metrics || p.section != section)
                {
                    self.pagination = Some(Pagination::new(metrics, section));
                }
                let pct = self.percent();
                let layout = self.pagination.as_mut().unwrap();
                layout.prepare(&self.model, pos, self.record.offset, columns, w);
                if layout.busy {
                    let reader = c.weak_entity();
                    w.on_next_frame(move |_, app| {
                        let _ = reader.update(app, |_, cx| cx.notify());
                    });
                    pages = pages.child(
                        div()
                            .text_sm()
                            .child(ui_format!("正在排版…", "Laying out pages…")),
                    );
                } else {
                    let first =
                        spread_start(layout.page_at(pos, self.record.offset), columns, false);
                    let end = (first + columns).min(layout.pages.len());
                    let visible = layout.pages[first..end].to_vec();
                    progress = if end == first + 1 {
                        ui_format!(
                            "{} · 章内第 {} 页 · {}%",
                            "{} · Chapter page {} · {}%",
                            progress,
                            first + 1,
                            pct
                        )
                    } else {
                        ui_format!(
                            "{} · 章内第 {}–{} 页 · {}%",
                            "{} · Chapter pages {}–{} · {}%",
                            progress,
                            first + 1,
                            end,
                            pct
                        )
                    };
                    for (idx, lines) in visible.iter().enumerate() {
                        let mut sheet = div()
                            .id(("book-sheet", first + idx))
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .w(px(page_width))
                            .h(px(page_height))
                            .p(px(inset))
                            .bg(paper_color)
                            .text_color(ink);
                        for (n, line) in lines.iter().enumerate() {
                            sheet = sheet
                                .child(div().id(("page-line", n)).child(self.render_line(line, c)));
                        }
                        pages = pages.child(sheet);
                    }
                }
            }
        }
        let edge = |left: bool| {
            use gpui_component::{Icon, IconName};

            let direction = if left != self.rtl() { -1 } else { 1 };
            let id = if left {
                "book-left-edge"
            } else {
                "book-right-edge"
            };
            let area = div().id(id).w(px(EDGE)).flex_shrink_0().h_full();
            if !self.can_turn(direction) {
                return area;
            }
            let icon = if left {
                IconName::ChevronLeft
            } else {
                IconName::ChevronRight
            };
            let button = div()
                .size(px(32.))
                .rounded_full()
                .bg(ink.opacity(0.14))
                .flex()
                .items_center()
                .justify_center()
                .when(!self.keyboard_tools, |v| {
                    v.invisible().group_hover(id, |v| v.visible())
                })
                .child(Icon::new(icon).size(px(20.)).text_color(ink));
            area.group(id)
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .child(button)
                .on_click(c.listener(move |s, _, w, c| s.turn_page(direction, w, c)))
        };
        let owner = c.weak_entity();
        let measured = self.viewport;
        let monitor = canvas(
            move |bounds, _, cx| {
                if measured != bounds.size {
                    let owner = owner.clone();
                    cx.defer(move |cx| {
                        let _ = owner.update(cx, |s, c| {
                            if s.viewport != bounds.size {
                                s.viewport = bounds.size;
                                c.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        (
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .bg(paper_color)
                .text_color(ink)
                .child(monitor)
                .child(edge(true))
                .child(pages)
                .child(edge(false)),
            progress,
        )
    }
}

// Keep the original encoded bytes when they fit. Large display copies are
// downsampled on a bounded worker; the book and export data remain unchanged.
fn display_image(data: Vec<u8>, limit: u64) -> io::Result<(Arc<Image>, u32, u32)> {
    let reader = image::ImageReader::new(std::io::Cursor::new(&data)).with_guessed_format()?;
    let (w, h) = reader.into_dimensions().map_err(io::Error::other)?;
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 || limit < 4 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if pixels <= limit / 4 {
        return Ok((image_bytes(data), w, h));
    }
    let ratio = ((limit / 4) as f64 / pixels as f64).sqrt();
    let width = ((w as f64 * ratio) as u32).max(1);
    let height = ((h as f64 * ratio) as u32).max(1);
    let scaled = image::load_from_memory(&data)
        .map_err(io::Error::other)?
        .thumbnail(width, height);
    let mut png = std::io::Cursor::new(Vec::new());
    scaled
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(io::Error::other)?;
    Ok((
        image_bytes(png.into_inner()),
        scaled.width(),
        scaled.height(),
    ))
}
fn image_bytes(data: Vec<u8>) -> Arc<Image> {
    let format = if data.starts_with(b"\x89PNG") {
        gpui::ImageFormat::Png
    } else {
        gpui::ImageFormat::Jpeg
    };
    Arc::new(Image::from_bytes(format, data))
}
