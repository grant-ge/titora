use super::*;
use gpui_component::{Icon, IconName, input::Position};
use titora_core::MarkdownOutline;

pub(super) struct State {
    revision: u64,
    result: Option<Result<(u64, Arc<MarkdownOutline>), String>>,
    section: Option<usize>,
    choice: Option<usize>,
    scroll: UniformListScrollHandle,
    _task: Task<()>,
    _cursor: Subscription,
}

impl Workspace {
    fn update_outline(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[index];
        let revision = tab.local_edits;
        if let Some(state) = &mut tab.outline
            && state.revision == revision
        {
            if let Some(Ok((ready, data))) = &state.result
                && *ready == revision
            {
                state.section = data.section_at(tab.editor.read(cx).cursor_position().line);
            }
            return;
        }

        let editor = tab.editor.clone();
        let id = editor.entity_id();
        let (scroll, result, section) = tab
            .outline
            .take()
            .map(|old| (old.scroll, old.result, old.section))
            .unwrap_or_default();
        let cursor = cx.observe(&editor, |s, editor, c| {
            if !s.show_outline {
                return;
            }
            let Some(tab) = s.active.and_then(|i| s.tabs.get_mut(i)) else {
                return;
            };
            if tab.editor != editor {
                return;
            }
            if let Some(state) = &mut tab.outline
                && let Some(Ok((ready, data))) = &state.result
                && *ready == tab.local_edits
            {
                let section = data.section_at(editor.read(c).cursor_position().line);
                if state.section != section {
                    state.section = section;
                    state.choice = None;
                    c.notify();
                }
            }
        });
        let executor = cx.background_executor().clone();
        let timer = executor.timer(Duration::from_millis(90));
        let task = cx.spawn(async move |view, c| {
            timer.await;
            // Take the editor snapshot after coalescing edits. Never re-read the on-disk version.
            let Ok(Some(text)) = view.update(c, |s, c| {
                s.tab_index(id).and_then(|i| {
                    let tab = &s.tabs[i];
                    (tab.local_edits == revision).then(|| tab.editor.read(c).committed_value())
                })
            }) else {
                return;
            };
            let result = executor
                .spawn(async move { MarkdownOutline::parse(&text) })
                .await;
            let _ = view.update(c, |s, c| {
                let Some(index) = s.tab_index(id) else {
                    return;
                };
                let tab = &mut s.tabs[index];
                if tab.local_edits != revision {
                    return;
                }
                if let Some(state) = &mut tab.outline
                    && state.revision == revision
                {
                    state.section = result
                        .as_ref()
                        .ok()
                        .and_then(|o| o.section_at(tab.editor.read(c).cursor_position().line));
                    state.result = Some(
                        result
                            .map(|data| (revision, Arc::new(data)))
                            .map_err(|err| err.to_string()),
                    );
                    c.notify();
                }
            });
        });
        tab.outline = Some(State {
            revision,
            result,
            section,
            choice: None,
            scroll,
            _task: task,
            _cursor: cursor,
        });
    }

    pub(super) fn open_outline(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.show_settings {
            return;
        }
        let Some(tab) = self
            .active
            .and_then(|i| self.tabs.get_mut(i))
            .filter(|tab| matches!(tab.doc, WorkspaceFile::Markdown(_)))
        else {
            self.status = crate::tr("打开 Markdown 文档可查看标题大纲").into();
            c.notify();
            return;
        };
        if tab
            .editor
            .update(c, |input, c| input.marked_text_range(w, c).is_some())
        {
            self.status = crate::tr("请完成当前输入法组词后再查看大纲").into();
        } else {
            if let Some(state) = &mut tab.outline {
                state.choice = None;
            }
            self.show_outline = true;
            self.narrow_tree = true;
            self.outline_focus.focus(w);
            self.save_session(c);
        }
        c.notify();
    }

    fn outline_key(&mut self, e: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        if self.show_settings || !self.outline_focus.is_focused(w) {
            return;
        }
        let reading = self.markdown_reading();
        let Some(tab) = self.active.and_then(|i| self.tabs.get_mut(i)) else {
            return;
        };
        let key = e.keystroke.key.as_str();
        if key == "escape" {
            self.narrow_tree = false;
            self.narrow_preview = false;
            if reading {
                self.focus.focus(w);
            } else {
                tab.editor.focus_handle(c).focus(w);
            }
            if let Some(state) = &mut tab.outline {
                state.choice = None;
            }
        } else {
            let Some(state) = &mut tab.outline else {
                return;
            };
            let Some(Ok((ready, data))) = &state.result else {
                return;
            };
            if *ready != tab.local_edits {
                return;
            }
            let Some(last) = data.headings.len().checked_sub(1) else {
                return;
            };
            let selected = state.choice.or(state.section);
            let index = match key {
                "up" => selected.unwrap_or(0).saturating_sub(1),
                "down" => selected.map_or(0, |i| (i + 1).min(last)),
                "home" => 0,
                "end" => last,
                "enter" => selected.unwrap_or(0),
                _ => return,
            };
            if key == "enter" {
                let id = tab.editor.entity_id();
                let revision = state.revision;
                self.jump_to_heading(id, revision, index, w, c);
            } else {
                state.choice = Some(index);
                state.scroll.scroll_to_item(index, ScrollStrategy::Center);
            }
        }
        w.prevent_default();
        c.stop_propagation();
        c.notify();
    }

    fn jump_to_heading(
        &mut self,
        id: EntityId,
        revision: u64,
        heading: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(tab) = self.active.and_then(|i| self.tabs.get_mut(i)) else {
            return;
        };
        if tab.editor.entity_id() != id || tab.local_edits != revision {
            return;
        }
        let Some(entry) = tab.outline.as_ref().and_then(|s| {
            let (ready, data) = s.result.as_ref()?.as_ref().ok()?;
            if *ready != revision {
                return None;
            }
            data.headings.get(heading)
        }) else {
            return;
        };
        let target = Position::new(entry.row, 0);
        if tab.editor.update(c, |input, c| {
            if input.marked_text_range(w, c).is_some() {
                return false;
            }
            input.set_cursor_position(target, w, c);
            true
        }) {
            if let Some(state) = &mut tab.outline {
                state.choice = None;
            }
            self.narrow_tree = false;
            self.narrow_preview = false;
            if self.markdown_reading() {
                self.focus.focus(w);
            }
        } else {
            self.status = crate::tr("请完成当前输入法组词后再定位章节").into();
        }
        c.notify();
    }

    fn outline_body(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        self.update_outline(index, cx);
        let tab = &self.tabs[index];
        let state = tab.outline.as_ref().expect("outline requested");
        let back = controls::activate(
            controls::sidebar_row("outline-files", false, true, cx)
                .size(px(28.))
                .justify_center()
                .child(Icon::new(IconName::ArrowLeft).size(px(15.))),
            cx,
            |s, w, c| {
                s.show_outline = false;
                s.focus.focus(w);
                s.save_session(c);
                c.notify();
            },
        )
        .key_context("TitoraCommand")
        .tooltip(|_, c| {
            c.new(|_| gpui_component::tooltip::Tooltip::new(crate::tr("返回文件树")))
                .into()
        });
        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px_1()
            .py_1()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .items_center()
                    .h(px(30.))
                    .child(back)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name(tab.doc.path())),
                    ),
            );
        let notice = |message: String| div().p_3().child(message);
        let (revision, headings) = match &state.result {
            None => {
                return body
                    .child(notice(crate::tr("正在更新大纲…").into()))
                    .into_any_element();
            }
            Some(Err(err)) => {
                return body
                    .child(notice(ui_format!(
                        "无法读取大纲：{err}",
                        "Could not read outline: {err}"
                    )))
                    .into_any_element();
            }
            Some(Ok((_, o))) if o.headings.is_empty() => {
                return body
                    .child(notice(crate::tr("文档中还没有标题").into()))
                    .into_any_element();
            }
            Some(Ok((revision, data))) => (*revision, data.clone()),
        };
        let view = cx.weak_entity();
        let id = tab.editor.entity_id();
        let pending = revision != tab.local_edits;
        let selected = state.choice.or(state.section);
        let height = f32::from(self.settings.layout.row_height);
        let secondary = f32::from(self.settings.interface.size) - 1.;
        body = body.child(
            uniform_list(
                "markdown-outline-rows",
                headings.headings.len(),
                move |range, _, c| {
                    range
                        .map(|i| {
                            let h = &headings.headings[i];
                            let view = view.clone();
                            controls::sidebar_row(
                                ("outline-heading", i),
                                selected == Some(i),
                                !pending,
                                c,
                            )
                            .w_full()
                            .h(px(height))
                            .pl(px(12. + 12. * h.depth as f32))
                            .pr_2()
                            .gap_2()
                            .when(pending, |row| row.opacity(0.65))
                            .child(div().flex_1().min_w_0().truncate().child(
                                if h.title.is_empty() {
                                    crate::tr("无标题").into()
                                } else {
                                    h.title.clone()
                                },
                            ))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(secondary))
                                    .child(format!("{}", h.row + 1)),
                            )
                            .on_click(move |_, w, c| {
                                let _ =
                                    view.update(c, |s, c| s.jump_to_heading(id, revision, i, w, c));
                            })
                        })
                        .collect()
                },
            )
            .track_scroll(state.scroll.clone())
            .flex_1()
            .min_h_0()
            .w_full(),
        );
        body.into_any_element()
    }

    pub(super) fn sidebar(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let doc = self
            .active
            .filter(|&i| matches!(&self.tabs[i].doc, WorkspaceFile::Markdown(_)));
        let use_outline = doc.is_some() && self.show_outline;
        let body = match doc {
            Some(i) if use_outline => self.outline_body(i, cx),
            _ => self.directory_body(cx).into_any_element(),
        };
        div()
            .id("navigation")
            .when(use_outline, |pane| {
                pane.track_focus(&self.outline_focus)
                    .on_key_down(cx.listener(|s, e, w, c| s.outline_key(e, w, c)))
            })
            .flex()
            .flex_col()
            .w(px(self.settings.layout.width.into()))
            .flex_shrink_0()
            .h_full()
            .bg(cx.theme().sidebar)
            .when(self.settings.layout.sidebar_right, |p| p.border_l_1())
            .when(!self.settings.layout.sidebar_right, |p| p.border_r_1())
            .border_color(cx.theme().sidebar_border)
            .child(body)
    }
}
