//! Per-pane navigation over the immutable projection owned by the opened document.
use super::*;
use titora_core::formats::Projection;

impl Workspace {
    fn format_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.command_button(id, label.into(), Tone::Secondary, true, cx, action)
            .key_context("TitoraCommand")
    }

    pub(super) fn format_preview(
        &self,
        index: usize,
        right: bool,
        cx: &Context<Self>,
    ) -> Option<(Div, Option<AnyElement>)> {
        let tab = self.tabs.get(index)?;
        let WorkspaceFile::Text(doc) = &tab.doc else {
            return None;
        };
        if let Some(info) = &tab.deferred {
            let bar = if let Some(error) = &info.error {
                div().child(error.clone()).child(self.format_button(
                    ("retry-load", index),
                    ui_format!("重试", "Retry"),
                    cx,
                    move |s, w, c| {
                        if let Some(d) = &mut s.tabs[index].deferred {
                            d.error = None;
                            d.load = None;
                        }
                        s.materialize(index, w, c);
                    },
                ))
            } else {
                div().child(ui_format!("正在读取 {}", "Opening {}", name(doc.path())))
            };
            return Some((bar, Some(div().into_any_element())));
        }
        let projection = doc.projection()?.clone();
        let pane = usize::from(right);
        let position = tab.format_views[pane];
        let id = tab.editor.entity_id();
        let button_id = move |action: &'static str| (action, pane);
        if let Projection::Book(_) = &*projection {
            let reader = tab.book.as_ref()?;
            // A comparison of the same file keeps the second pane independently selectable.
            let duplicate = right
                && self.active == Some(index)
                && self.edit_groups.map_or(true, |g| g.peer == Some(index));
            if !duplicate && !position.source {
                return Some((div(), Some(reader.clone().into_any_element())));
            }
            let label = ui_format!("电子书全文", "Full book text");
            return Some((div().px_3().child(label), None));
        }
        if matches!(&*projection, Projection::PagedText(_)) {
            return Some((
                div(),
                Some(tab.text_pages[pane].as_ref()?.clone().into_any_element()),
            ));
        }
        let alt = match (&*projection, position.source) {
            (Projection::Book(_) | Projection::PagedText(_), _) => unreachable!(),
            (Projection::Slides(_), true) => ui_format!("分页文字", "Slide text"),
            (Projection::Table(_), true) => ui_format!("表格", "Table"),
            (Projection::Slides(_), false) => ui_format!("全文", "All text"),
            (Projection::Table(_), false) => ui_format!("源码", "Source"),
        };
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .child(
                self.format_button(button_id("switch-format-view"), alt, cx, move |s, _, c| {
                    if let Some(t) = s.tabs.iter_mut().find(|t| t.editor.entity_id() == id) {
                        t.format_views[pane].source = !t.format_views[pane].source;
                        s.save_session(c);
                        c.notify();
                    }
                }),
            );
        let body = match &*projection {
            Projection::Table(table) if !position.source => {
                bar = bar.child(ui_format!("只读表格", "Read-only table"));
                if table.truncated {
                    bar = bar.child(ui_format!(
                        "部分行、列或长字段已截短",
                        "Some rows, columns or long fields are truncated"
                    ));
                }
                if table.malformed {
                    bar = bar.child(ui_format!(
                        "引号格式异常，请核对源码",
                        "Malformed quotes. Check the source."
                    ));
                }
                let border = cx.theme().border;
                let rows = table.rows.len();
                let cols = table.rows.iter().map(Vec::len).max().unwrap_or_default();
                let model = projection.clone();
                Some(
                    uniform_list(button_id("table-preview"), rows, move |range, _, _| {
                        let Projection::Table(table) = &*model else {
                            unreachable!()
                        };
                        range
                            .map(|row| {
                                let cells = &table.rows[row];
                                div()
                                    .flex()
                                    .h(px(28.))
                                    .child(
                                        div()
                                            .w(px(52.))
                                            .flex_shrink_0()
                                            .px_2()
                                            .child((row + 1).to_string()),
                                    )
                                    .children((0..cols).map(|col| {
                                        div()
                                            .w(px(160.))
                                            .flex_shrink_0()
                                            .px_2()
                                            .border_l_1()
                                            .border_b_1()
                                            .border_color(border)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(
                                                cells
                                                    .get(col)
                                                    .map(|s| s.replace(['\r', '\n'], " ↵ "))
                                                    .unwrap_or_default(),
                                            )
                                    }))
                            })
                            .collect()
                    })
                    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                    .size_full()
                    .into_any_element(),
                )
            }
            Projection::Slides(slides) => {
                #[cfg(target_os = "macos")]
                {
                    let snapshot = slides.snapshot.clone();
                    let title = name(doc.path());
                    bar = bar.child(self.format_button(
                        button_id("slide-layout"),
                        ui_format!("查看原始版式", "View original layout"),
                        cx,
                        move |s, _, c| {
                            if let Err(err) =
                                crate::web_preview::show_slides(snapshot.clone(), &title)
                            {
                                s.status = ui_format!(
                                    "无法打开预览：{err}",
                                    "Could not open preview: {err}"
                                );
                                c.notify();
                            }
                        },
                    ));
                }
                if position.source {
                    None
                } else {
                    let count = slides.pages.len();
                    let page = position.page.min(count.saturating_sub(1));
                    for (key, label, target, enabled) in [
                        (
                            "slide-prev",
                            ui_format!("上一页", "Previous"),
                            page.saturating_sub(1),
                            page > 0,
                        ),
                        (
                            "slide-next",
                            ui_format!("下一页", "Next"),
                            page + 1,
                            page + 1 < count,
                        ),
                    ] {
                        if enabled {
                            bar = bar.child(self.format_button(
                                button_id(key),
                                label,
                                cx,
                                move |s, _, c| {
                                    if let Some(t) =
                                        s.tabs.iter_mut().find(|t| t.editor.entity_id() == id)
                                    {
                                        t.format_views[pane].page = target;
                                        s.save_session(c);
                                        c.notify();
                                    }
                                },
                            ));
                        }
                    }
                    let number = if count == 0 { 0 } else { page + 1 };
                    bar = bar.child(ui_format!(
                        "第 {number} / {count} 页",
                        "Slide {number} / {count}"
                    ));
                    let content = slides
                        .pages
                        .get(page)
                        .filter(|p| !p.is_empty())
                        .cloned()
                        .unwrap_or_else(|| {
                            ui_format!("此页没有可提取的文字", "This slide has no extractable text")
                        });
                    Some(
                        div()
                            .id(button_id("slide-text"))
                            .overflow_y_scroll()
                            .size_full()
                            .p_4()
                            .child(content)
                            .into_any_element(),
                    )
                }
            }
            _ => None,
        };
        Some((bar, body))
    }
}

pub(super) struct TextPage {
    model: Arc<Projection>,
    number: usize,
    text: SharedString,
    load: Option<Task<()>>,
    scroll: ScrollHandle,
}
impl TextPage {
    pub(super) fn new(model: Arc<Projection>) -> Self {
        Self {
            model,
            number: 0,
            text: SharedString::default(),
            load: None,
            scroll: Default::default(),
        }
    }
    pub(super) fn show(&mut self, page: usize, c: &mut Context<Self>) {
        self.number = page;
        let model = self.model.clone();
        let task = c.background_executor().spawn(async move {
            let Projection::PagedText(source) = model.as_ref() else {
                unreachable!()
            };
            source.page(page).unwrap_or_else(|e| e.to_string())
        });
        self.load = Some(c.spawn(async move |view, c| {
            let text = task.await;
            let _ = view.update(c, |s, c| {
                s.text = text.into();
                s.scroll.set_offset(Default::default());
                c.notify();
            });
        }));
        self.text = SharedString::default();
        c.notify();
    }
}
impl Render for TextPage {
    fn render(&mut self, _: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        if self.load.is_none() {
            self.show(0, c);
        }
        let Projection::PagedText(source) = self.model.as_ref() else {
            unreachable!()
        };
        let n = self.number;
        let count = source.count();
        let mut bar = div().flex().items_center().gap_2().px_3().child(ui_format!(
            "大文件只读 · {} / {}",
            "Large file · read only · {} / {}",
            n + 1,
            count
        ));
        for (label, target) in [
            ("‹", n.checked_sub(1)),
            ("›", (n + 1 < count).then_some(n + 1)),
        ] {
            if let Some(target) = target {
                bar = bar.child(
                    div()
                        .id(label)
                        .cursor_pointer()
                        .px_2()
                        .child(label)
                        .on_click(c.listener(move |s, _, _, c| s.show(target, c))),
                );
            }
        }
        div().size_full().flex().flex_col().child(bar).child(
            div()
                .id("paged-text")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .p_4()
                .child(self.text.clone()),
        )
    }
}
