use super::*;
use titora_core::{FormatEdit, MarkdownLink};

pub(super) enum LinkEvent {
    Cancel,
    Apply(FormatEdit),
}

/// The document revision and its two draft fields live independently of the source editor.
pub(super) struct LinkForm {
    link: Arc<MarkdownLink>,
    source: Arc<str>,
    pub(super) label: Entity<InputState>,
    pub(super) address: Entity<InputState>,
    apply: FocusHandle,
    remove: FocusHandle,
    cancel: FocusHandle,
    pending: bool,
    pub(super) error: String,
}

impl EventEmitter<LinkEvent> for LinkForm {}

impl LinkForm {
    fn new(link: MarkdownLink, source: Arc<str>, w: &mut Window, c: &mut Context<Self>) -> Self {
        let label = c.new(|c| InputState::new(w, c).default_value(link.label.clone()));
        let address = c.new(|c| {
            InputState::new(w, c)
                .placeholder_label(|| crate::tr("网址、相对路径或 #标题"))
                .default_value(link.target.clone().unwrap_or_default())
        });
        if link.label.is_empty() {
            label.focus_handle(c).focus(w)
        } else {
            address.focus_handle(c).focus(w)
        }
        Self {
            link: Arc::new(link),
            source,
            label,
            address,
            apply: c.focus_handle(),
            remove: c.focus_handle(),
            cancel: c.focus_handle(),
            pending: false,
            error: String::new(),
        }
    }

    fn submit(&mut self, remove: bool, c: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let label = self.label.read(c).committed_value();
        let address = self.address.read(c).committed_value();
        if !remove
            && self.link.label == label.as_str()
            && self.link.target.as_deref() == Some(address.trim())
        {
            c.emit(LinkEvent::Cancel);
            return;
        }
        let link = self.link.clone();
        let source = self.source.clone();
        let task = c.background_executor().spawn(async move {
            link.edit(
                &source,
                if remove { &link.label } else { label.as_str() },
                (!remove).then_some(address.as_str()),
            )
        });
        self.pending = true;
        c.notify();
        c.spawn(async move |view, c| {
            let result = task.await;
            let _ = view.update(c, |form, c| {
                form.pending = false;
                match result {
                    Ok(edit) => c.emit(LinkEvent::Apply(edit)),
                    Err(err) => form.error = err.to_string(),
                }
                c.notify();
            });
        })
        .detach();
    }

    fn composing(&self, c: &App) -> bool {
        self.address.read(c).is_composing() || self.label.read(c).is_composing()
    }

    fn focus_next(&self, backwards: bool, w: &mut Window, c: &mut Context<Self>) {
        if self.composing(c) {
            c.propagate();
            return;
        }
        let mut order = vec![self.label.focus_handle(c), self.address.focus_handle(c)];
        if self.link.target.is_some() {
            order.push(self.remove.clone());
        }
        order.extend([self.cancel.clone(), self.apply.clone()]);
        let now = order.iter().position(|h| h.is_focused(w)).unwrap_or(0);
        let next = if backwards {
            now + order.len() - 1
        } else {
            now + 1
        };
        order[next % order.len()].focus(w);
        c.notify();
    }
}

impl Render for LinkForm {
    fn render(&mut self, w: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        let size = crate::settings::control_size(c);
        let mut buttons = div().flex().justify_end().gap_2();
        for (id, label, focus) in [
            ("remove", crate::tr("移除链接"), &self.remove),
            ("cancel", crate::tr("取消"), &self.cancel),
            ("apply", crate::tr("应用"), &self.apply),
        ] {
            if id == "remove" && self.link.target.is_none() {
                continue;
            }
            let border = if focus.is_focused(w) {
                c.theme().primary
            } else {
                c.theme().border
            };
            buttons = buttons.child(
                controls::face(
                    id,
                    label,
                    if id == "apply" {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    },
                    true,
                    c,
                )
                .track_focus(focus)
                .when(focus.is_focused(w), |s| s.border_color(border))
                .on_click(c.listener(move |s, _, _, c| {
                    if id == "cancel" {
                        c.emit(LinkEvent::Cancel)
                    } else {
                        s.submit(id == "remove", c)
                    }
                })),
            );
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(48.))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .id("dismiss-link")
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        c.listener(|_, _, _, c| c.emit(LinkEvent::Cancel)),
                    ),
            )
            .child(
                div()
                    .id("markdown-link-form")
                    .occlude()
                    .w(px(440.))
                    .max_w_full()
                    .p_4()
                    .rounded_md()
                    .border_1()
                    .border_color(c.theme().border)
                    .bg(c.theme().background)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_size(px(size))
                    .key_context("TitoraLink")
                    .on_action(
                        c.listener(|s, _: &crate::NextLinkField, w, c| s.focus_next(false, w, c)),
                    )
                    .on_action(
                        c.listener(|s, _: &crate::PreviousLinkField, w, c| {
                            s.focus_next(true, w, c)
                        }),
                    )
                    .on_action(c.listener(|s, _: &crate::ActivateLinkField, w, c| {
                        if s.composing(c) {
                            c.propagate();
                        } else if s.cancel.is_focused(w) {
                            c.emit(LinkEvent::Cancel);
                        } else {
                            s.submit(s.remove.is_focused(w), c);
                        }
                    }))
                    .on_action(c.listener(|s, _: &crate::CancelLinkForm, _, c| {
                        if s.composing(c) {
                            c.propagate();
                        } else {
                            c.emit(LinkEvent::Cancel);
                        }
                    }))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(size + 2.))
                            .child(if self.link.target.is_some() {
                                crate::tr("编辑链接")
                            } else {
                                crate::tr("插入链接")
                            }),
                    )
                    .child(crate::tr("显示文字"))
                    .child(
                        Input::new(&self.label)
                            .text_size(px(size))
                            .disabled(self.pending),
                    )
                    .child(crate::tr("链接地址"))
                    .child(
                        Input::new(&self.address)
                            .text_size(px(size))
                            .disabled(self.pending),
                    )
                    .when(!self.error.is_empty(), |d| {
                        d.child(div().text_color(c.theme().danger).child(self.error.clone()))
                    })
                    .child(buttons),
            )
    }
}

impl Workspace {
    pub(super) fn follow_preview_link(
        &mut self,
        target: &str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Ok(url) = url::Url::parse(target) else {
            return;
        };
        let Ok(path) = url.to_file_path() else {
            c.open_url(target);
            return;
        };
        if let Some(fragment) = url.fragment().filter(|f| f.starts_with("titora-book-")) {
            let path = ebook::Reader::locate_file(&self.data, &path, fragment);
            self.open_files(std::slice::from_ref(&path), w, c);
            if let Some(pending) = self.opening.pending.get_mut(&path) {
                pending.book_fragment = Some(fragment.to_string());
            } else {
                self.follow_book_location(&path, fragment, w, c);
            }
            return;
        }
        let markdown = titora_core::is_markdown(&path);
        if !titora_core::formats::supported(&path) {
            c.open_url(target);
            return;
        }
        if url.fragment().is_some()
            && self.active.is_some_and(|i| {
                path.canonicalize()
                    .is_ok_and(|p| p == self.tabs[i].doc.path())
            })
        {
            self.remember_departure(c);
        }
        self.open_files(std::slice::from_ref(&path), w, c);
        let Some(fragment) = url.fragment().filter(|f| !f.is_empty() && markdown) else {
            return;
        };
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else {
            return;
        };
        if !path.canonicalize().is_ok_and(|p| tab.doc.path() == p) {
            return;
        }
        let editor = tab.editor.clone();
        let revision = tab.local_edits;
        let text = editor.read(c).text().clone();
        let fragment = fragment.to_owned();
        let work = c.background_executor().spawn(async move {
            titora_core::MarkdownOutline::parse(&text.to_string())?
                .fragment_row(&fragment)
                .ok_or_else(|| {
                    io::Error::other(ui_format!(
                        "找不到标题：{fragment}",
                        "Heading not found: {fragment}"
                    ))
                })
        });
        c.spawn_in(w, async move |view, c| {
            let row = work.await;
            let _ = view.update_in(c, |s, w, c| {
                if !s
                    .active
                    .and_then(|i| s.tabs.get(i))
                    .is_some_and(|t| t.editor == editor && t.local_edits == revision)
                    || !(editor.focus_handle(c).is_focused(w)
                        || (s.markdown_reading() && s.focus.is_focused(w)))
                    || editor.read(c).is_composing()
                {
                    return;
                }
                match row {
                    Ok(row) => {
                        editor.update(c, |input, c| {
                            input.set_cursor_position(
                                gpui_component::input::Position::new(row, 0),
                                w,
                                c,
                            )
                        });
                        if s.markdown_reading() {
                            s.focus.focus(w);
                        }
                    }
                    Err(e) => s.status = e.to_string(),
                }
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_link(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else {
            return;
        };
        let editor = tab.editor.clone();
        if !matches!(tab.doc, WorkspaceFile::Markdown(_))
            || editor.read(c).is_composing()
            || !editor.focus_handle(c).is_focused(w)
        {
            return;
        }
        let range = editor.read(c).source_selection();
        let snapshot = editor.read(c).text().clone();
        let request = range.clone();
        let revision = tab.local_edits;
        let task = c.background_executor().spawn(async move {
            let source: Arc<str> = snapshot.to_string().into();
            MarkdownLink::inspect(&source, request).map(|link| (link, source))
        });
        c.spawn_in(w, async move |view, c| {
            let result = task.await;
            let _ = view.update_in(c, |s, w, c| {
                if !s
                    .active
                    .and_then(|i| s.tabs.get(i))
                    .is_some_and(|t| t.editor == editor && t.local_edits == revision)
                    || !editor.focus_handle(c).is_focused(w)
                    || editor.read(c).source_selection() != range
                    || editor.read(c).is_composing()
                {
                    return;
                }
                match result {
                    Ok((link, source)) => {
                        let form = c.new(|c| LinkForm::new(link, source, w, c));
                        let subscription = c.subscribe_in(&form, w, move |s, _, event, w, c| {
                            s.link_panel = None;
                            if s.active
                                .and_then(|i| s.tabs.get(i))
                                .is_some_and(|t| t.editor == editor && t.local_edits == revision)
                            {
                                editor.focus_handle(c).focus(w);
                                if let LinkEvent::Apply(edit) = event {
                                    editor.update(c, |input, c| {
                                        input.apply_source_edit(
                                            edit.range.clone(),
                                            &edit.text,
                                            edit.selection.clone(),
                                            w,
                                            c,
                                        )
                                    });
                                    s.status = crate::tr("已更新链接").into();
                                }
                            } else {
                                s.status = crate::tr("文档已更改，请重新打开链接编辑").into();
                                s.focus_document(w, c);
                            }
                            c.notify();
                        });
                        s.link_panel = Some((form, subscription));
                    }
                    Err(err) => s.status = err.to_string(),
                }
                c.notify();
            });
        })
        .detach();
    }
}
