use super::*;

#[derive(Clone, Copy)]
pub(super) struct Groups {
    pub(super) peer: Option<usize>,
    pub(super) right: bool,
}

pub(super) struct SourceView {
    pub(super) editor: Entity<InputState>,
    changes: Subscription,
    pub(super) grid: Option<GridState>,
    view_revision: u64,
    pub(super) paragraph: Option<usize>,
    pub(super) word_scroll: Option<WordViewport>,
    format_controls: Option<Subscription>,
}
impl Tab {
    pub(super) fn has_peer(&self) -> bool {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if self.pdf_peer.is_some() {
            return true;
        }
        self.source_peer.is_some()
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub(super) fn pdf_views(&self, c: &App) -> Option<[titora_core::PdfViewPosition; 2]> {
        Some([
            self.pdf.as_ref()?.view.read(c).position(),
            self.pdf_peer.as_ref()?.view.read(c).position(),
        ])
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub(super) fn restore_pdf_views(
        &mut self,
        positions: [titora_core::PdfViewPosition; 2],
        c: &mut App,
    ) {
        for (reader, mark) in self
            .pdf
            .iter_mut()
            .chain(self.pdf_peer.iter_mut())
            .zip(positions)
        {
            reader.view.update(c, |v, c| v.restore_position(mark, c));
            let pos = reader.view.read(c).position();
            reader.page = pos.page;
            reader.zoom = pos.zoom;
        }
    }
    fn exchange_source_views(&mut self) {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if self.pdf_peer.is_some() {
            std::mem::swap(&mut self.pdf, &mut self.pdf_peer);
        }
        if let Some(peer) = &mut self.source_peer {
            std::mem::swap(&mut self.paragraph, &mut peer.paragraph);
            std::mem::swap(&mut self.word_scroll, &mut peer.word_scroll);
            std::mem::swap(&mut self.grid, &mut peer.grid);
            peer.view_revision = self.local_edits;
            std::mem::swap(&mut self.editor, &mut peer.editor);
            std::mem::swap(&mut self._changes, &mut peer.changes);
            std::mem::swap(&mut self._format_controls, &mut peer.format_controls);
        }
    }
}
impl Workspace {
    pub(super) fn attach_source_peer(
        &mut self,
        i: usize,
        mark: Option<TextBookmark>,
        grid_mark: Option<GridBookmark>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let Some(pdf) = &self.tabs[i].pdf {
            let doc = pdf.view.read(c).document.clone();
            let mark = pdf.view.read(c).position();
            let mut other = Self::make_pdf_tab(doc, w, c);
            other.view.update(c, |v, c| v.restore_position(mark, c));
            other.page = mark.page;
            other.zoom = mark.zoom;
            pdf.view.update(c, |v, c| v.pair(&other.view, c));
            self.tabs[i].pdf_peer = Some(other);
            return;
        }
        if matches!(self.tabs[i].doc, WorkspaceFile::Excel(_)) {
            let tab = &mut self.tabs[i];
            let mark = grid_mark.or_else(|| tab.grid.as_ref()?.bookmark(&tab.doc));
            let WorkspaceFile::Excel(book) = &mut tab.doc else {
                unreachable!()
            };
            let mut grid = GridState::new(book, mark, w, c);
            let value = grid.selected_input(book);
            grid.editing = value.is_some();
            let (editor, changes) = Self::editor(value.unwrap_or_default(), EditorKind::Cell, w, c);
            tab.source_peer = Some(SourceView {
                editor,
                changes,
                format_controls: None,
                paragraph: None,
                word_scroll: None,
                grid: Some(grid),
                view_revision: tab.local_edits,
            });
            return;
        }
        if let WorkspaceFile::Word(doc) = &self.tabs[i].doc {
            let tab = &self.tabs[i];
            let paragraph = mark
                .and_then(|m| m.paragraph)
                .or(tab.paragraph)
                .filter(|&p| {
                    doc.paragraphs().get(p).is_some_and(|v| v.editable()) || doc.can_style(p)
                });
            let (editor, changes) = if let Some(p) = paragraph {
                Self::paragraph_editor(doc, p, w, c)
            } else {
                Self::editor(String::new(), EditorKind::Paragraph, w, c)
            };
            if let Some(m) = mark.or_else(|| tab.text_bookmark(c)) {
                editor.update(c, |f, c| {
                    if f.text().len() == m.bytes && m.paragraph == paragraph {
                        f.restore_source_selection(m.anchor, m.caret, c);
                    }
                });
            }
            let mut scroll = WordViewport::new(doc);
            if let Some(original) = &tab.word_scroll {
                scroll.restore(original.bookmark(), original.offset());
            }
            self.tabs[i].source_peer = Some(SourceView {
                editor,
                changes,
                paragraph,
                word_scroll: Some(scroll),
                grid: None,
                view_revision: 0,
                format_controls: None,
            });
            return;
        }
        let (editor, changes) = Self::editor(String::new(), EditorKind::Source, w, c);
        self.tabs[i]
            .editor
            .update(c, |input, c| input.link_source_view(&editor, c));
        if let Some(mark) = mark {
            editor.update(c, |f, c| {
                if f.text().len() == mark.bytes {
                    f.restore_source_selection(mark.anchor, mark.caret, c);
                }
            });
        }
        let format_controls = matches!(self.tabs[i].doc, WorkspaceFile::Markdown(_))
            .then(|| Self::observe_format_controls(&editor, w, c));
        self.tabs[i].source_peer = Some(SourceView {
            editor,
            changes,
            format_controls,
            paragraph: None,
            word_scroll: None,
            grid: None,
            view_revision: 0,
        });
    }

    pub(super) fn refresh_word_peer(&mut self, i: usize, w: &mut Window, c: &mut Context<Self>) {
        let tab = &mut self.tabs[i];
        let Some(peer) = &mut tab.source_peer else {
            return;
        };
        let (Some(p), WorkspaceFile::Word(doc)) = (peer.paragraph, &tab.doc) else {
            return;
        };
        if tab.local_edits == peer.view_revision {
            return;
        }
        peer.view_revision = tab.local_edits;
        if doc.paragraphs().get(p).is_some_and(|v| v.editable()) {
            let justify =
                doc.effective_alignment(p).ok() == Some(titora_core::WordAlignment::Justify);
            peer.editor
                .update(c, |f, c| f.set_justified_paragraph(justify, c));
        }
        let Some(text) = doc.text(p) else { return };
        if !doc.paragraphs()[p].editable() || peer.editor.read(c).value().as_str() == text {
            return;
        }
        let previous = peer.editor.read(c).value().to_string();
        let mark = Tab::source_bookmark(peer.editor.read(c), Some(p));
        (peer.editor, peer.changes) = Self::paragraph_editor(doc, p, w, c);
        if let Some(mark) = mark {
            // Retain offsets in the unchanged prefix and suffix, including UTF-8 boundaries.
            let prefix = previous
                .chars()
                .zip(text.chars())
                .take_while(|(a, b)| a == b)
                .map(|(ch, _)| ch.len_utf8())
                .sum::<usize>();
            let tail = previous[prefix..]
                .chars()
                .rev()
                .zip(text[prefix..].chars().rev())
                .take_while(|(a, b)| a == b)
                .map(|(ch, _)| ch.len_utf8())
                .sum::<usize>();
            let remap = |n| {
                if n < prefix {
                    n
                } else if n >= previous.len() - tail {
                    text.len() - (previous.len() - n)
                } else {
                    text.len() - tail
                }
            };
            peer.editor.update(c, |f, c| {
                f.restore_source_selection(remap(mark.anchor), remap(mark.caret), c)
            });
        }
    }
    fn refresh_grid_peer(&mut self, i: usize, w: &mut Window, c: &mut Context<Self>) {
        let tab = &mut self.tabs[i];
        let Some(peer) = &mut tab.source_peer else {
            return;
        };
        let (Some(grid), WorkspaceFile::Excel(book)) = (&mut peer.grid, &mut tab.doc) else {
            return;
        };
        if peer.view_revision == tab.local_edits {
            return;
        }
        grid.refresh_editor(book, &mut peer.editor, &mut peer.changes, w, c);
        peer.view_revision = tab.local_edits;
    }

    fn leave_shared_view(&mut self, w: &mut Window, c: &mut Context<Self>) -> bool {
        if let Some(i) = self.active
            && self.tabs[i]
                .source_peer
                .as_ref()
                .is_some_and(|p| p.word_scroll.is_some())
        {
            let tab = &mut self.tabs[i];
            if tab.editor.read(c).is_composing() {
                self.status = crate::tr("请先确认当前段落的输入").into();
                c.notify();
                return false;
            }
            if let Err(e) = tab.sync_editor(c) {
                self.status = e.to_string();
                c.notify();
                return false;
            }
            if let WorkspaceFile::Word(doc) = &mut tab.doc {
                doc.finish_paragraph_input();
            }
            self.refresh_word_peer(i, w, c);
            if let Some(f) = &mut self.tabs[i].word_find {
                f.hide();
            }
        }
        if let Some(i) = self.active
            && self.tabs[i]
                .source_peer
                .as_ref()
                .is_some_and(|p| p.grid.is_some())
        {
            if let Err(err) = self.tabs[i].sync_editor(c) {
                self.status = err.to_string();
                let t = &self.tabs[i];
                let field = t
                    .grid
                    .as_ref()
                    .and_then(|g| g.formula.as_ref())
                    .map_or(&t.editor, |(f, _)| f);
                field.focus_handle(c).focus(w);
                c.notify();
                return false;
            }
            self.refresh_grid_peer(i, w, c);
            if let WorkspaceFile::Excel(book) = &mut self.tabs[i].doc {
                book.finish_cell_input();
            }
        }
        true
    }

    pub(super) fn end_source_views(&mut self) {
        if let Some(i) = self.active {
            self.tabs[i].source_peer = None;
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            {
                self.tabs[i].pdf_peer = None;
            }
        }
    }

    pub(super) fn split_source(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        if self.tabs[i].has_peer() {
            return;
        }
        if matches!(self.tabs[i].doc, WorkspaceFile::Word(_))
            && let Err(e) = self.tabs[i].sync_editor(c)
        {
            self.status = e.to_string();
            c.notify();
            return;
        }
        self.tabs[i].markdown_reading = false;
        self.attach_source_peer(i, None, None, w, c);
        self.tabs[i].temporary = false;
        self.edit_groups = Some(Groups {
            peer: Some(i),
            right: self.edit_groups.is_some_and(|g| g.right),
        });
        self.preview = false;
        self.disk_preview = None;
        self.pinned = None;
        self.narrow_preview = false;
        self.focus_document(w, c);
        self.save_session(c);
        c.notify();
    }

    // The active tab remains the single target of all document commands.
    // On a focus change the peer exchanges roles with it, without moving either view.
    pub(super) fn select_document(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        let path = self.tabs[index].doc.path().to_owned();
        self.opening.leave(Some(&path));
        if self.active == Some(index) {
            self.reveal_document(&path, c);
            return;
        }
        if !self.leave_shared_view(w, c) {
            return;
        }
        if let Some(i) = self.active
            && self.tabs[i].has_peer()
        {
            self.tabs[i].exchange_source_views();
            self.end_source_views();
        }
        if let Some(g) = &mut self.edit_groups
            && (g.peer == Some(index) || g.peer.is_none())
        {
            g.peer = self.active;
            g.right = !g.right;
        }
        self.remember_departure(c);
        self.active = Some(index);
        self.reveal_document(&path, c);
    }

    pub(super) fn toggle_edit_groups(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(active) = self.active else { return };
        self.end_source_views();
        self.tabs[active].markdown_reading = false;
        if self.edit_groups.take().is_none() {
            let peer = self
                .pinned
                .filter(|i| *i != active)
                .or_else(|| (0..self.tabs.len()).rev().find(|i| *i != active));
            self.tabs[active].temporary = false;
            if let Some(i) = peer {
                self.tabs[i].temporary = false;
            }
            self.preview = false;
            self.pinned = None;
            self.disk_preview = None;
            self.edit_groups = Some(Groups { peer, right: false });
        }
        self.narrow_preview = false;
        self.focus_document(w, c);
        self.save_session(c);
        c.notify();
    }

    pub(super) fn activate_group(
        &mut self,
        right: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        if let Some(g) = self.edit_groups
            && g.right != right
            && let Some(peer) = g.peer
        {
            self.opening.leave(None);
            if self.active == Some(peer) && self.tabs[peer].has_peer() {
                if !self.leave_shared_view(w, c) {
                    return false;
                }
                self.tabs[peer].exchange_source_views();
                self.edit_groups = Some(Groups { right, ..g });
            } else {
                self.select_document(peer, w, c);
            }
            self.save_session(c);
            c.notify();
        }
        true
    }

    pub(super) fn switch_group(&mut self, right: bool, w: &mut Window, c: &mut Context<Self>) {
        if self
            .edit_groups
            .is_some_and(|g| g.peer.is_none() && g.right != right)
        {
            self.pick(false, w, c);
        } else if self.activate_group(right, w, c) {
            self.focus_document(w, c);
        }
    }

    pub(super) fn split_grip(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("resize-split")
            .absolute()
            .left(px(-4.))
            .top_0()
            .bottom_0()
            .w(px(8.))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, c| {
                    s.update_drag(e.position.x, w);
                    c.notify();
                }),
            )
    }

    #[cfg(target_os = "macos")]
    pub(super) fn web_preview_button(
        &self,
        tab: &Tab,
        right: bool,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !tab.read_only_source() {
            return None;
        }
        let path = tab.doc.path();
        use titora_core::formats::{View, resolve};
        let label = match resolve(path)?.view {
            View::StyleSheet => crate::tr("在新窗口查看 CSS 样式示例"),
            View::WebPage => crate::tr("在新窗口预览 HTML 页面"),
            _ => return None,
        };
        let path = path.to_owned();
        Some(
            self.keyboard_button(
                ("web-preview", usize::from(right)),
                label,
                cx,
                move |s, _, c| {
                    if let Err(err) = crate::web_preview::show(&path, titora_core::i18n::english())
                    {
                        s.status =
                            ui_format!("无法打开预览：{err}", "Could not open preview: {err}");
                        c.notify();
                    }
                },
            )
            .key_context("TitoraToolbar")
            .border_color(cx.theme().border),
        )
    }

    pub(super) fn edit_pane(
        &mut self,
        index: Option<usize>,
        right: bool,
        groups: Option<Groups>,
        pane_width: f32,
        sheet_tools: &mut Option<ribbon::SheetTools>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(index) = index else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.keyboard_button(
                    "open-peer",
                    crate::tr("打开右侧文件…"),
                    cx,
                    |s, w, c| s.pick(false, w, c),
                ))
                .into_any_element();
        };
        let writing = self.settings.writing;
        let body_size = f32::from(writing.size);
        let leading = body_size * f32::from(writing.leading_percent) / 100.;
        let mut primary = div().flex().flex_col().min_w_0().size_full();
        if matches!(&self.tabs[index].doc, WorkspaceFile::Word(_)) {
            self.refresh_word_peer(index, window, cx);
            let peer =
                groups.is_some_and(|g| g.right != right) && self.tabs[index].source_peer.is_some();
            if !peer
                && !OFFICE.word_ribbon
                && let Some(controls) = self.word_alignment_controls(index, pane_width, window, cx)
            {
                primary = primary.child(controls.flex_shrink_0());
            }
            if groups.is_some() && self.tabs[index].source_peer.is_none() {
                if let Some(find) = self.tabs[index].word_find.as_ref().filter(|s| s.visible) {
                    primary = primary.child(self.word_find_panel(find, cx));
                }
            }
            primary = primary.child(div().flex_1().min_h_0().min_w_0().child(Self::word_page(
                &self.tabs[index],
                index,
                true,
                peer,
                false,
                cx,
            )));
        } else if matches!(&self.tabs[index].doc, WorkspaceFile::Excel(_)) {
            self.refresh_grid_peer(index, window, cx);
            let collect = OFFICE.sheet_ribbon
                && self.active == Some(index)
                && groups.is_none_or(|g| g.right == right);
            primary = primary.child(div().flex_1().min_w_0().h_full().child(Self::sheet_view(
                &mut self.tabs[index],
                index,
                true,
                groups.is_some_and(|g| g.right != right),
                pane_width,
                collect.then_some(sheet_tools),
                cx,
            )));
        } else if matches!(&self.tabs[index].doc, WorkspaceFile::Text(_)) {
            let tab = &self.tabs[index];
            let editor = if groups.is_some_and(|g| g.right != right) {
                tab.source_peer.as_ref().map_or(&tab.editor, |p| &p.editor)
            } else {
                &tab.editor
            };
            let mut projection = None;
            if titora_core::is_plain_text(tab.doc.path())
                && !tab.read_only_source()
                && !right
                && groups.is_none()
            {
                let label = if tab.book.is_some() {
                    ui_format!("返回编辑", "Edit text")
                } else {
                    ui_format!("阅读模式", "Read text")
                };
                primary = primary.child(div().flex().items_center().justify_end().px_2().child(
                    self.button("plain-reading-mode", label, cx, move |s, w, c| {
                        s.toggle_text_reader(index, w, c)
                    }),
                ));
                projection = tab
                    .book
                    .as_ref()
                    .map(|reader| reader.clone().into_any_element());
            } else if let Some((bar, body)) = self.format_preview(index, right, cx) {
                primary = primary.child(bar);
                projection = body;
            } else if tab.read_only_source() {
                let bar = div()
                    .px_4()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(match &tab.doc {
                        WorkspaceFile::Text(d) if d.is_unregistered_text() => {
                            crate::tr("文本预览（只读）").to_owned()
                        }
                        WorkspaceFile::Text(d) => d
                            .plugin_view
                            .as_ref()
                            .map(|v| v.label.localized().to_owned())
                            .unwrap_or_else(|| crate::tr("只读源码").to_owned()),
                        _ => unreachable!(),
                    });
                #[cfg(target_os = "macos")]
                let bar = bar.children(self.web_preview_button(tab, right, cx));
                primary = primary.child(bar);
            }
            let content = projection.unwrap_or_else(|| {
                div()
                    .p_4()
                    .size_full()
                    .child(
                        Input::new(editor)
                            .disabled(tab.read_only_source())
                            .font_family(font_family(Typeface::Mono))
                            .text_size(px(body_size))
                            .line_height(px(leading))
                            .appearance(false)
                            .size_full(),
                    )
                    .into_any_element()
            });
            primary = primary.child(div().flex_1().min_h_0().min_w_0().child(content));
        } else {
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            let reader = if groups.is_some_and(|g| g.right != right) {
                self.tabs[index]
                    .pdf_peer
                    .as_ref()
                    .or(self.tabs[index].pdf.as_ref())
            } else {
                self.tabs[index].pdf.as_ref()
            }
            .map(|p| p.view.clone().into_any_element());
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            let reader = if self.tabs[index].pdf.is_some() && groups.is_none() && !right {
                let book = self.tabs[index].book.clone();
                let label = if book.is_some() {
                    ui_format!("返回 PDF 工具", "PDF tools")
                } else {
                    ui_format!("书页阅读", "Book view")
                };
                primary = primary.child(div().flex().justify_end().px_2().child(self.button(
                    "pdf-book-mode",
                    label,
                    cx,
                    move |s, w, c| s.toggle_pdf_reader(index, w, c),
                )));
                book.map(|r| r.into_any_element()).or(reader)
            } else {
                reader
            };
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            let reader: Option<AnyElement> = None;
            let editor = if groups.is_some_and(|g| g.right != right) {
                self.tabs[index]
                    .source_peer
                    .as_ref()
                    .map(|p| &p.editor)
                    .unwrap_or(&self.tabs[index].editor)
            } else {
                &self.tabs[index].editor
            };
            primary =
                primary
                    .when(reader.is_none(), |p| p.items_center())
                    .child(reader.unwrap_or_else(|| {
                        div()
                            .flex_1()
                            .min_h_0()
                            .p_4()
                            .w_full()
                            .max_w(px(writing.width.into()))
                            .key_context("TitoraMarkdown")
                            .on_action(cx.listener(|s, _: &crate::ToggleMarkdownWriting, w, c| {
                                if s.active
                                    .is_some_and(|i| !s.tabs[i].editor.read(c).is_composing())
                                {
                                    s.change_settings(
                                        |p| p.writing.inline_layout = !p.writing.inline_layout,
                                        w,
                                        c,
                                    );
                                }
                            }))
                            .on_action(cx.listener(|s, _: &crate::EditTableCell, w, c| {
                                s.open_markdown_cell(None, w, c)
                            }))
                            .on_action(cx.listener(|s, _: &crate::ToggleTaskLine, w, c| {
                                s.toggle_task_line(w, c)
                            }))
                            .on_action(
                                cx.listener(|s, _: &crate::EditLink, w, c| s.open_link(w, c)),
                            )
                            .on_action(cx.listener(|s, _: &crate::ToggleBold, w, c| {
                                s.format_markdown(titora_core::InlineFormat::Bold, w, c)
                            }))
                            .on_action(cx.listener(|s, _: &crate::ToggleItalic, w, c| {
                                s.format_markdown(titora_core::InlineFormat::Italic, w, c)
                            }))
                            .child(
                                Input::new(editor)
                                    .markdown_writing(writing.inline_layout)
                                    .text_size(px(body_size))
                                    .line_height(px(leading))
                                    .font_family(font_family(if writing.inline_layout {
                                        writing.font
                                    } else {
                                        Typeface::Mono
                                    }))
                                    .appearance(false)
                                    .h_full(),
                            )
                            .into_any_element()
                    }));
        }

        if let Some(g) = groups {
            let title = name(self.tabs[index].doc.path());
            let handle = self.group_focus[usize::from(right)].clone();
            return div()
                .id(("edit-group", usize::from(right)))
                .size_full()
                .min_w_0()
                .flex()
                .flex_col()
                .track_focus(&handle)
                .capture_any_mouse_down(cx.listener(move |s, _, w, c| {
                    if s.edit_groups.is_some_and(|g| g.right != right) {
                        if s.activate_group(right, w, c) {
                            s.focus_document(w, c);
                        } else {
                            w.prevent_default();
                            c.stop_propagation();
                        }
                    }
                }))
                .when(
                    self.pane_layout(window.viewport_size().width, true)
                        .left
                        .is_some(),
                    |pane| {
                        pane.child(
                            div()
                                .px_3()
                                .h(px(30.))
                                .flex()
                                .items_center()
                                .flex_shrink_0()
                                .border_b_1()
                                .border_color(if g.right == right {
                                    cx.theme().primary
                                } else {
                                    cx.theme().border
                                })
                                .child(div().truncate().child(title))
                                .when(self.tabs[index].dirty, |h| h.child(" •"))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, _, w, c| {
                                        w.prevent_default();
                                        s.switch_group(right, w, c)
                                    }),
                                ),
                        )
                    },
                )
                .child(div().flex_1().min_h_0().min_w_0().child(primary))
                .into_any_element();
        }
        primary.into_any_element()
    }
}
