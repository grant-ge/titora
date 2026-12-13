use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use titora_core::{FileIndex, SearchResults};

pub enum Pick {
    File(PathBuf),
    Cancel,
}

pub struct QuickOpen {
    input: Entity<InputState>,
    index: Arc<FileIndex>,
    hits: SearchResults,
    selected: usize,
    scroll: ScrollHandle,
    height: Pixels,
    pending: Option<Task<()>>,
    _input_events: Subscription,
    _progress: Task<()>,
}

impl EventEmitter<Pick> for QuickOpen {}

impl QuickOpen {
    pub fn new(index: Arc<FileIndex>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder_label(|| crate::tr("输入文件名或相对路径"))
        });
        input.focus_handle(cx).focus(window);
        let events = cx.subscribe(&input, |picker, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                picker.selected = 0;
                picker.hits.paths.clear();
                picker.search(cx);
            }
            InputEvent::PressEnter { .. } => picker.choose(picker.selected, cx),
            _ => {}
        });
        let progress = cx.spawn(async move |picker, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let refreshed = picker.update(cx, |picker, cx| {
                    if picker.pending.is_none()
                        && picker
                            .index
                            .try_revision()
                            .is_some_and(|r| r != picker.hits.revision)
                    {
                        picker.search(cx);
                    }
                });
                if refreshed.is_err() {
                    break;
                }
            }
        });
        let mut picker = Self {
            input,
            index,
            hits: SearchResults::default(),
            pending: None,
            selected: 0,
            scroll: ScrollHandle::new(),
            height: px(0.),
            _input_events: events,
            _progress: progress,
        };
        picker.search(cx);
        picker
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value();
        let index = self.index.clone();
        let executor = cx.background_executor().clone();
        self.pending = Some(cx.spawn(async move |picker, cx| {
            executor.timer(Duration::from_millis(35)).await;
            let hits = executor
                .spawn(async move { index.search(query.as_ref(), 12) })
                .await;
            let _ = picker.update(cx, |p, cx| {
                p.selected = p
                    .hits
                    .paths
                    .get(p.selected)
                    .and_then(|path| hits.paths.iter().position(|hit| hit == path))
                    .unwrap_or(0);
                p.hits = hits;
                p.scroll.scroll_to_item(p.selected);
                p.pending = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose(&self, which: usize, cx: &mut Context<Self>) {
        if let Some(relative) = self.hits.paths.get(which) {
            cx.emit(Pick::File(self.index.root().join(relative)));
        }
    }
}

impl Render for QuickOpen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = crate::settings::control_size(cx);
        let height = window.viewport_size().height;
        if height != self.height {
            self.height = height;
            self.scroll.scroll_to_item(self.selected);
        }
        // The overlay starts 44 pt below the window title.
        let panel = div()
            .max_h((height - px(56.)).max(px(0.)))
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(size + 2.))
                    .line_height(px(size + 9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(format!(
                        "{} · {}",
                        crate::tr("快速打开"),
                        self.index.root().display()
                    )),
            )
            .child(Input::new(&self.input).text_size(px(size)))
            .capture_key_down(cx.listener(|picker, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if !matches!(key, "escape" | "up" | "down") {
                    return;
                }
                if picker.input.update(cx, |input, cx| {
                    input.marked_text_range(window, cx).is_some()
                }) {
                    return;
                }
                match key {
                    "escape" => cx.emit(Pick::Cancel),
                    "up" => picker.selected = picker.selected.saturating_sub(1),
                    _ => {
                        picker.selected =
                            (picker.selected + 1).min(picker.hits.paths.len().saturating_sub(1))
                    }
                }
                picker.scroll.scroll_to_item(picker.selected);
                cx.stop_propagation();
                window.prevent_default();
                cx.notify();
            }));
        let mut results = div()
            .id("quick-results")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for (i, path) in self.hits.paths.iter().enumerate() {
            results = results.child(
                div()
                    .id(("result", i))
                    .h(px(28.))
                    .px_2()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .when(i == self.selected, |row| {
                        row.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                            .border_l_2()
                            .border_color(cx.theme().primary)
                    })
                    .when(i != self.selected, |row| {
                        row.hover(|s| {
                            s.bg(cx.theme().secondary)
                                .text_color(cx.theme().secondary_foreground)
                        })
                    })
                    .child(div().truncate().child(path.display().to_string()))
                    .on_click(cx.listener(move |picker, _, _, cx| picker.choose(i, cx))),
            );
        }
        let mut status = match (self.hits.finished, self.hits.total) {
            (false, n) => ui_format!(
                "正在索引 · 已匹配 {n} 个文件",
                "Indexing · {n} matching files"
            ),
            (true, 0) => crate::tr("没有匹配的文件").into(),
            (true, n) if n > self.hits.paths.len() => {
                ui_format!(
                    "显示前 {} 个，共 {n} 个匹配",
                    "Showing the first {} of {n} matches",
                    self.hits.paths.len()
                )
            }
            (true, n) => ui_format!("{n} 个匹配", "{n} matches"),
        };
        if self.hits.skipped > 0 {
            status.push_str(&ui_format!(
                " · {} 项无法读取",
                " · {} unreadable",
                self.hits.skipped
            ));
        }
        panel.child(results).child(
            div()
                .px_2()
                .py_1()
                .text_size(px(size - 1.))
                .line_height(px(size + 5.))
                .child(status),
        )
    }
}
