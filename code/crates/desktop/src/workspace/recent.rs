use super::*;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(super) mod check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(super) mod startup_choice_check;

#[derive(Clone)]
enum Command {
    Open(PathBuf),
    Browse,
    Recover,
    Forget(PathBuf),
    Clear,
    Close,
}

#[derive(Clone, Copy)]
enum Control {
    File(usize),
    Browse,
    Recover,
    Forget,
    ReviewClear,
    Clear,
    CancelClear,
    Close,
}

pub(super) struct RecentPanel {
    book_progress: HashMap<PathBuf, String>,
    paths: Vec<PathBuf>,
    startup_drafts: Option<usize>,
    interrupted: bool,
    focus: FocusHandle,
    scroll: ScrollHandle,
    cursor: usize,
    selected: usize,
    confirm: bool,
    message: Option<String>,
}
impl EventEmitter<Command> for RecentPanel {}

fn parent_label(path: &Path, paths: &[PathBuf]) -> String {
    let Some(parent) = path.parent() else {
        return String::new();
    };
    let mut parts = parent.components().rev();
    let mut label = PathBuf::new();
    for part in &mut parts {
        let mut suffix = PathBuf::from(part.as_os_str());
        if !label.as_os_str().is_empty() {
            suffix.push(&label);
        }
        label = suffix;
        if !paths.iter().any(|other| {
            other != path
                && other.file_name() == path.file_name()
                && other.parent().is_some_and(|p| p.ends_with(&label))
        }) {
            break;
        }
    }
    label.display().to_string()
}

impl RecentPanel {
    fn controls(&self) -> Vec<Control> {
        if self.confirm {
            return vec![Control::CancelClear, Control::Clear];
        }
        let mut items: Vec<_> = (0..self.paths.len()).map(Control::File).collect();
        items.push(Control::Browse);
        if self.startup_drafts.is_some_and(|n| n > 0) {
            items.push(Control::Recover);
        }
        if self.startup_drafts.is_none() && !self.paths.is_empty() {
            items.push(Control::ReviewClear);
        }
        items.push(Control::Close);
        items
    }

    fn move_cursor(&mut self, backward: bool) {
        let controls = self.controls();
        self.cursor = if backward {
            (self.cursor + controls.len() - 1) % controls.len()
        } else {
            (self.cursor + 1) % controls.len()
        };
        if let Control::File(i) = controls[self.cursor] {
            self.selected = i;
            self.message = None;
            self.scroll.scroll_to_item(i);
        }
    }

    fn activate(&mut self, control: Control, c: &mut Context<Self>) {
        match control {
            Control::File(i) => {
                self.selected = i;
                self.cursor = i;
                let path = &self.paths[i];
                match fs::metadata(path) {
                    Ok(m) if m.is_file() => c.emit(Command::Open(path.clone())),
                    Ok(_) => {
                        self.message =
                            Some(crate::tr("原位置已不是文件，可另选文件或移除这条记录。").into())
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        self.message =
                            Some(crate::tr("原文件已移动或删除，可另选文件或移除这条记录。").into())
                    }
                    Err(e) => {
                        self.message = Some(ui_format!(
                            "暂时无法打开文件 · {e}",
                            "Cannot open file · {e}"
                        ))
                    }
                }
            }
            Control::Close => c.emit(Command::Close),
            Control::Browse => c.emit(Command::Browse),
            Control::Recover => c.emit(Command::Recover),
            Control::Forget => {
                if let Some(path) = self.paths.get(self.selected) {
                    c.emit(Command::Forget(path.clone()));
                }
            }
            Control::ReviewClear => {
                self.confirm = true;
                self.cursor = 0;
                self.message = None;
            }
            Control::CancelClear => {
                self.confirm = false;
                self.cursor = self
                    .controls()
                    .iter()
                    .position(|control| matches!(control, Control::ReviewClear))
                    .unwrap_or(0);
            }
            Control::Clear => c.emit(Command::Clear),
        }
        c.notify();
    }

    fn set_paths(&mut self, paths: Vec<PathBuf>) {
        let selected = self.paths.get(self.selected);
        self.selected = selected
            .and_then(|old| paths.iter().position(|p| p == old))
            .unwrap_or_else(|| self.selected.min(paths.len().saturating_sub(1)));
        self.paths = paths;
        self.cursor = self.selected;
        self.confirm = false;
        self.message = None;
    }
}

impl Render for RecentPanel {
    fn render(&mut self, w: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        let size = crate::settings::control_size(c);
        let controls = self.controls();
        let mut panel = div()
            .id("recent-panel")
            .key_context("TitoraRecent")
            .on_action(c.listener(|s, _: &crate::NextFindField, _, c| {
                s.move_cursor(false);
                c.notify();
            }))
            .on_action(c.listener(|s, _: &crate::PrevFindField, _, c| {
                s.move_cursor(true);
                c.notify();
            }))
            .track_focus(&self.focus)
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(c.theme().border)
            .bg(c.theme().background)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(size))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(size + 2.))
                    .child(if self.startup_drafts.is_some() {
                        crate::tr("选择要打开的文档")
                    } else {
                        crate::tr("最近打开")
                    }),
            )
            .on_key_down(c.listener(|s, e: &KeyDownEvent, w, c| {
                let controls = s.controls();
                match e.keystroke.key.as_str() {
                    "escape" => s.activate(
                        if s.confirm {
                            Control::CancelClear
                        } else {
                            Control::Close
                        },
                        c,
                    ),
                    "enter" | "space" => s.activate(controls[s.cursor], c),
                    "backspace" | "delete"
                        if s.startup_drafts.is_none() && !s.confirm && s.cursor < s.paths.len() =>
                    {
                        s.activate(Control::Forget, c)
                    }
                    "left" | "right" | "up" | "down" | "tab" => {
                        let backward = matches!(e.keystroke.key.as_str(), "up" | "left")
                            || (e.keystroke.key == "tab" && e.keystroke.modifiers.shift);
                        s.move_cursor(backward);
                    }
                    _ => return,
                }
                w.prevent_default();
                c.stop_propagation();
                c.notify();
            }));
        if let Some(count) = self.startup_drafts.filter(|n| *n > 0) {
            let label = if self.interrupted {
                crate::tr("上次意外退出")
            } else {
                crate::tr("上次编辑")
            };
            panel = panel.child(ui_format!(
                "{label}留下 {count} 份恢复草稿，可逐份查看。",
                "{label}: {count} recovery drafts available for review."
            ));
        }
        if self.confirm {
            panel = panel.child(ui_format!(
                "清除全部 {} 条打开记录？原件和恢复草稿将保留。",
                "Clear all {} recent entries? Originals and recovery drafts will be kept.",
                self.paths.len()
            ));
        } else if self.paths.is_empty() {
            panel = panel.child(
                div()
                    .text_color(c.theme().muted_foreground)
                    .child(crate::tr("还没有最近打开的文档")),
            );
        }
        let mut list = div()
            .id("recent-paths")
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .max_h(
                (w.viewport_size().height - px(198.))
                    .max(px(50.))
                    .min(px(390.)),
            );
        let mut footer = div().flex().flex_wrap().gap_1();
        for (i, control) in controls.into_iter().enumerate() {
            let mut item = div()
                .id(("recent-item", i))
                .cursor_pointer()
                .rounded_sm()
                .px_2()
                .py_1()
                .when(self.cursor == i, |row| {
                    row.bg(c.theme().accent)
                        .text_color(c.theme().accent_foreground)
                        .border_l_2()
                        .border_color(c.theme().primary)
                })
                .hover(|row| {
                    row.bg(c.theme().accent)
                        .text_color(c.theme().accent_foreground)
                })
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .on_click(c.listener(move |s, _, _, c| s.activate(control, c)));
            if let Control::File(n) = control {
                let path = &self.paths[n];
                item = item
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(name(path)))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(size - 1.))
                            .text_color(c.theme().muted_foreground)
                            .child(
                                self.book_progress
                                    .get(path)
                                    .cloned()
                                    .unwrap_or_else(|| parent_label(path, &self.paths)),
                            ),
                    );
                let path = path.clone();
                let remove = div()
                    .id(("forget-recent", n))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_size(px(size - 1.))
                    .text_color(c.theme().muted_foreground)
                    .cursor_pointer()
                    .hover(|row| {
                        row.bg(c.theme().accent)
                            .text_color(c.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(c.listener(move |_, _, _, c| c.emit(Command::Forget(path.clone()))))
                    .child(crate::tr("移除"));
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .child(item.flex_1().min_w_0())
                        .when(self.startup_drafts.is_none(), |r| r.child(remove)),
                );
            } else {
                let label = match control {
                    Control::Browse => crate::tr("浏览文件…"),
                    Control::Recover => crate::tr("查看恢复草稿…"),
                    Control::Forget => crate::tr("移除所选记录"),
                    Control::ReviewClear => crate::tr("清除记录…"),
                    Control::Clear => crate::tr("确认清除"),
                    Control::CancelClear => crate::tr("取消"),
                    Control::Close if self.startup_drafts.is_some() => crate::tr("恢复上次工作区"),
                    Control::Close => crate::tr("关闭"),
                    Control::File(_) => unreachable!(),
                };
                footer = footer.child(
                    item.border_1()
                        .border_color(if self.cursor == i {
                            c.theme().primary
                        } else {
                            c.theme().input
                        })
                        .child(label),
                );
            }
        }
        if !self.confirm && !self.paths.is_empty() {
            panel = panel.child(list);
        }
        panel
            .when_some(self.message.clone(), |p, msg| p.child(msg))
            .child(footer)
    }
}

impl Workspace {
    fn refresh_recent(&mut self, result: io::Result<()>, c: &mut Context<Self>) {
        self.local_data.refresh();
        let error = result.err().map(|e| {
            ui_format!(
                "最近打开记录保存失败 · {e}",
                "Could not save recent files · {e}"
            )
        });
        if let Some(message) = &error {
            self.status = message.clone();
        }
        if let Some(panel) = self
            .quick_open
            .as_ref()
            .and_then(|(v, _)| v.clone().downcast::<RecentPanel>().ok())
        {
            let paths = self.recent.paths().map(Path::to_owned).collect();
            panel.update(c, |s, c| {
                if s.paths == paths && error.is_none() {
                    return;
                }
                s.set_paths(paths);
                s.message = error;
                c.notify();
            });
        }
    }

    pub(super) fn remember_open(&mut self, path: &Path, order: u64, c: &mut Context<Self>) {
        let result = self.recent.opened(&self.data, path, order);
        self.refresh_recent(result, c);
    }
    pub(super) fn recent_moved(&mut self, old: &Path, new: &Path, c: &mut Context<Self>) {
        for reader in self.tabs.iter().filter_map(|tab| tab.book.as_ref()) {
            reader.update(c, |reader, c| reader.moved(old, new, c));
        }
        let result = self.recent.moved(&self.data, old, new);
        self.refresh_recent(result, c);
    }

    pub(super) fn show_recent(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let focus = c.focus_handle();
        focus.focus(w);
        let paths: Vec<_> = self.recent.paths().map(Path::to_owned).collect();
        let data = self.data.clone();
        let recent_paths = paths.clone();
        let startup_drafts = self.startup_pending.then(|| self.startup_draft_count());
        let interrupted = self._instance.interrupted;
        let picker = c.new(|_| RecentPanel {
            book_progress: Default::default(),
            paths,
            startup_drafts,
            interrupted,
            focus,
            scroll: ScrollHandle::new(),
            cursor: 0,
            selected: 0,
            confirm: false,
            message: None,
        });
        let summaries = c
            .background_executor()
            .spawn(async move { ebook::Reader::summaries(&data, &recent_paths) });
        let panel = picker.downgrade();
        c.spawn(async move |_, c| {
            let progress = summaries.await;
            let _ = panel.update(c, |panel, c| {
                panel.book_progress = progress;
                c.notify();
            });
        })
        .detach();
        let events = c.subscribe_in(&picker, w, |s, _, command: &Command, w, c| {
            match command {
                Command::Forget(path) => {
                    let result = s.recent.forget(&s.data, path);
                    if result.is_ok()
                        && let Some(pending) = s.opening.pending.get_mut(path)
                    {
                        pending.recent_order = None;
                    }
                    s.refresh_recent(result, c);
                }
                Command::Clear => {
                    let result = s.recent.clear(&s.data);
                    s.refresh_recent(result, c);
                }
                Command::Open(path) => {
                    s.open_files(std::slice::from_ref(path), w, c);
                }
                Command::Recover => {
                    s.show_recovery(w, c);
                }
                Command::Browse => {
                    let response = document_dialog().pick_file();
                    dialogs::run_in(w, c, response, |s, path, w, c| {
                        if let Some(path) = path {
                            s.open_files(&[path.path().into()], w, c);
                        }
                    });
                }
                Command::Close if s.startup_pending => {
                    s.restore_workspace(w, c);
                }
                Command::Close => {
                    s.quick_open = None;
                    s.focus_document(w, c);
                }
            }
            c.notify();
        });
        self.quick_open = Some((picker.into(), events));
        c.notify();
    }
}
