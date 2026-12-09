use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use titora_core::{
    FileIndex,
    folder_search::{self, Hit, Matches, SearchControl, SearchDocument, SearchProgress},
    preferences::SearchExclusions,
};

pub enum Pick {
    Hit(Hit, String),
    Cancel,
}

const PAGE: usize = 7;
const LIMIT: usize = 100;

pub struct FolderFind {
    index: Arc<FileIndex>,
    excluded: Arc<SearchExclusions>,
    revisions: Arc<Mutex<BTreeMap<PathBuf, SearchDocument>>>,
    pub(crate) input: Entity<InputState>,
    pub(crate) hits: Vec<Hit>,
    selected: usize,
    status: String,
    pub(crate) control: Option<Arc<SearchControl>>,
    pub(crate) pause_button: FocusHandle,
    ticker: Option<Task<()>>,
    task: Option<Task<()>>,
    _changes: Subscription,
}

impl Drop for FolderFind {
    fn drop(&mut self) {
        if let Some(control) = self.control.take() {
            control.cancel();
        }
    }
}
impl EventEmitter<Pick> for FolderFind {}

impl FolderFind {
    pub fn new(
        index: Arc<FileIndex>,
        excluded: SearchExclusions,
        revisions: BTreeMap<PathBuf, SearchDocument>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> Self {
        let input = c.new(|c| {
            InputState::new(w, c).placeholder_label(|| crate::tr("输入要在文件夹中查找的文字"))
        });
        input.focus_handle(c).focus(w);
        let changes = c.subscribe(&input, |this, _, event: &InputEvent, c| match event {
            InputEvent::Change => this.search(c),
            InputEvent::PressEnter { .. } => this.choose(this.selected, c),
            _ => {}
        });
        Self {
            index,
            excluded: Arc::new(excluded),
            revisions: Arc::new(Mutex::new(revisions)),
            input,
            hits: vec![],
            selected: 0,
            status: String::new(),
            control: None,
            pause_button: c.focus_handle().tab_stop(true),
            ticker: None,
            task: None,
            _changes: changes,
        }
    }

    pub(crate) fn uses_exclusions(&self, current: Option<&SearchExclusions>) -> bool {
        match current {
            Some(scope) => self.excluded.as_ref() == scope,
            None => self.excluded.directories().is_empty(),
        }
    }

    fn choose(&self, i: usize, c: &mut Context<Self>) {
        if let Some(hit) = self.hits.get(i) {
            c.emit(Pick::Hit(
                hit.clone(),
                self.input.read(c).committed_value().trim().to_owned(),
            ));
        }
    }

    fn search(&mut self, c: &mut Context<Self>) {
        if let Some(control) = self.control.take() {
            control.cancel();
        }
        self.task = None;
        self.ticker = None;
        self.selected = 0;
        self.hits.clear();
        self.status.clear();
        c.notify();
        let query = self.input.read(c).committed_value();
        if query.trim().is_empty() {
            return;
        }
        let index = self.index.clone();
        let excluded = self.excluded.clone();
        let revisions = self.revisions.clone();
        let control = Arc::new(index.search_control());
        self.control = Some(control.clone());
        let watched = control.clone();
        self.ticker = Some(c.spawn(async move |view, c| {
            let mut last = SearchProgress::default();
            loop {
                c.background_executor()
                    .timer(Duration::from_millis(90))
                    .await;
                let next = watched.progress();
                if watched.is_cancelled() {
                    break;
                }
                if next != last {
                    last = next;
                    if view.update(c, |_, c| c.notify()).is_err() {
                        break;
                    }
                }
            }
        }));
        self.task = Some(c.spawn(async move |view, c| {
            c.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let worker = control.clone();
            let timer = c.background_executor().clone();
            let task = c.background_executor().spawn(async move {
                let (paths, skipped) = loop {
                    if worker.wait_if_paused() {
                        return None;
                    }
                    if let Some(paths) = index.document_paths_in(&excluded) {
                        break paths;
                    }
                    timer.timer(Duration::from_millis(80)).await;
                };
                let mut docs = revisions.lock().unwrap();
                let result = folder_search::search_controlled(
                    index.root(),
                    &paths,
                    &mut docs,
                    query.as_str(),
                    LIMIT,
                    &worker,
                );
                Some(result.map(|mut found| {
                    found.skipped += skipped;
                    found
                }))
            });
            let Some(result) = task.await else {
                return;
            };
            let _ = view.update(c, |view, c| {
                if control.is_cancelled() {
                    return;
                }
                let position = control.progress();
                view.ticker = None;
                view.control = None;
                match result {
                    Ok(Matches {
                        hits,
                        truncated,
                        skipped,
                        pages_without_text,
                        ..
                    }) => {
                        view.status = if truncated {
                            ui_format!(
                                "已显示前 {LIMIT} 处，请缩小搜索范围",
                                "Showing the first {LIMIT} results. Narrow your search."
                            )
                        } else {
                            ui_format!("{} 处匹配", "{} matches", hits.len())
                        };
                        view.status.push_str(&ui_format!(
                            " · 已查 {}/{} 个文件",
                            " · searched {}/{} files",
                            position.completed,
                            position.total
                        ));
                        if skipped > 0 {
                            view.status.push_str(&ui_format!(
                                " · 跳过 {skipped} 项",
                                " · {skipped} skipped"
                            ));
                        }
                        if pages_without_text > 0 {
                            view.status.push_str(&ui_format!(
                                " · {pages_without_text} 页无可搜索文字",
                                " · {pages_without_text} pages without searchable text"
                            ));
                        }
                        view.hits = hits;
                    }
                    Err(err) => view.status = err.to_string(),
                }
                c.notify();
            });
        }));
    }

    fn toggle_pause(&self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(control) = &self.control {
            control.toggle_pause();
            self.input.focus_handle(c).focus(w);
            c.notify();
        }
    }

    fn step(&mut self, distance: isize, c: &mut Context<Self>) {
        self.selected = self
            .selected
            .saturating_add_signed(distance)
            .min(self.hits.len().saturating_sub(1));
        c.notify();
    }
}

impl Render for FolderFind {
    fn render(&mut self, _: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        let size = crate::settings::control_size(c);
        let mut panel = div()
            .bg(c.theme().background)
            .border_1()
            .border_color(c.theme().border)
            .rounded_md()
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(size + 2.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(format!(
                        "{} · {}",
                        crate::tr("在文件夹中查找"),
                        self.index.root().display()
                    )),
            )
            .child(Input::new(&self.input).text_size(px(size)))
            .capture_key_down(c.listener(|this, e: &KeyDownEvent, w, c| {
                let key = e.keystroke.key.as_str();
                if !matches!(key, "escape" | "up" | "down" | "pageup" | "pagedown")
                    || this
                        .input
                        .update(c, |input, c| input.marked_text_range(w, c).is_some())
                {
                    return;
                }
                match key {
                    "escape" => c.emit(Pick::Cancel),
                    "up" => this.step(-1, c),
                    "down" => this.step(1, c),
                    "pageup" => this.step(-(PAGE as isize), c),
                    _ => this.step(PAGE as isize, c),
                }
                c.stop_propagation();
                w.prevent_default();
            }));
        let first = self.selected / PAGE * PAGE;
        for (i, hit) in self.hits.iter().enumerate().skip(first).take(PAGE) {
            panel = panel.child(
                div()
                    .id(("folder-result", i))
                    .px_2()
                    .py_1()
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .when(i == self.selected, |row| row.bg(c.theme().accent))
                    .child(div().truncate().text_size(px(size)).child(format!(
                        "{} · {}",
                        hit.relative.display(),
                        hit.location.label()
                    )))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(size - 1.))
                            .text_color(c.theme().muted_foreground)
                            .child(hit.snippet.clone()),
                    )
                    .on_click(c.listener(move |this, _, _, c| this.choose(i, c))),
            );
        }
        let progress = self.control.as_ref().map(|c| c.progress());
        let status = match &progress {
            Some(p) => {
                let state = if p.paused {
                    crate::tr("已暂停")
                } else if p.pause_requested {
                    crate::tr("正在暂停")
                } else if p.current.is_none() && p.total == 0 {
                    crate::tr("正在准备文件列表")
                } else {
                    crate::tr("正在搜索")
                };
                if p.current.is_some() || p.total > 0 {
                    ui_format!(
                        "{state} · 已查 {}/{} 个文件",
                        "{state} · searched {}/{} files",
                        p.completed,
                        p.total
                    )
                } else {
                    state.to_owned()
                }
            }
            None => self.status.clone(),
        };
        if let Some(path) = progress.as_ref().and_then(|p| p.current.as_ref()) {
            panel = panel.child(
                div()
                    .truncate()
                    .text_size(px(size - 1.))
                    .text_color(c.theme().muted_foreground)
                    .child(path.display().to_string()),
            );
        }
        let ring = c.theme().primary;
        let mut footer = div()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(size - 1.))
            .child(div().flex_1().child(status))
            .when_some(progress, |footer, p| {
                footer.child(
                    div()
                        .id("pause-folder-search")
                        .track_focus(&self.pause_button)
                        .tab_index(0)
                        .cursor_pointer()
                        .border_1()
                        .border_color(c.theme().border)
                        .rounded_sm()
                        .px_2()
                        .py_1()
                        .focus(move |s| s.border_color(ring))
                        .child(if p.paused || p.pause_requested {
                            crate::tr("继续搜索")
                        } else {
                            crate::tr("暂停搜索")
                        })
                        .on_click(c.listener(|s, _, w, c| s.toggle_pause(w, c)))
                        .on_key_down(c.listener(|s, e: &KeyDownEvent, w, c| {
                            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                s.toggle_pause(w, c);
                                c.stop_propagation();
                                w.prevent_default();
                            }
                        })),
                )
            })
            .when(!self.excluded.directories().is_empty(), |f| {
                f.child(ui_format!(
                    "已排除 {} 个目录",
                    "{} folders excluded",
                    self.excluded.directories().len()
                ))
            });
        for (id, label, delta, available) in [
            ("prev", crate::tr("上一页"), -(PAGE as isize), first > 0),
            (
                "next",
                crate::tr("下一页"),
                PAGE as isize,
                first + PAGE < self.hits.len(),
            ),
        ] {
            if available {
                footer = footer.child(
                    div()
                        .id(id)
                        .cursor_pointer()
                        .child(label)
                        .on_click(c.listener(move |this, _, _, c| this.step(delta, c))),
                );
            }
        }
        panel.child(footer)
    }
}
