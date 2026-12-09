use super::*;
use titora_core::{FormatEdit, MarkdownCell};

enum CellEvent {
    Cancel,
    Apply(FormatEdit),
}

pub(super) struct CellForm {
    pub(super) input: Entity<InputState>,
    cell: MarkdownCell,
    snapshot: Arc<str>,
    pending: bool,
    pub(super) error: String,
}
impl EventEmitter<CellEvent> for CellForm {}

impl CellForm {
    fn new(cell: MarkdownCell, snapshot: Arc<str>, w: &mut Window, c: &mut Context<Self>) -> Self {
        let input = c.new(|c| InputState::new(w, c).default_value(cell.value.clone()));
        input.update(c, |f, c| f.select_source_range(0..cell.value.len(), w, c));
        Self {
            input,
            cell,
            snapshot,
            pending: false,
            error: String::new(),
        }
    }

    fn submit(&mut self, c: &mut Context<Self>) {
        if self.pending || self.input.read(c).is_composing() {
            return;
        }
        let value = self.input.read(c).committed_value();
        if value.as_str() == self.cell.value {
            c.emit(CellEvent::Cancel);
            return;
        }
        self.pending = true;
        self.error.clear();
        let cell = self.cell.clone();
        let snapshot = self.snapshot.clone();
        let submitted = value.clone();
        let job = c
            .background_executor()
            .spawn(async move { cell.edit(&snapshot, value.as_str()) });
        c.spawn(async move |form, c| {
            let result = job.await;
            let _ = form.update(c, |s, c| {
                s.pending = false;
                if !s.input.read(c).is_composing() && s.input.read(c).committed_value() == submitted
                {
                    match result {
                        Ok(edit) => c.emit(CellEvent::Apply(edit)),
                        Err(err) => s.error = err.to_string(),
                    }
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }
}

impl Render for CellForm {
    fn render(&mut self, _: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        let size = crate::settings::control_size(c);
        div()
            .key_context("TitoraCell")
            .occlude()
            .rounded_md()
            .shadow_lg()
            .border_1()
            .border_color(c.theme().border)
            .bg(c.theme().background)
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .text_size(px(size))
            .child(
                div()
                    .text_size(px(size + 2.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui_format!(
                        "编辑表格 · 第 {} 行，第 {} 列",
                        "Edit cell · Row {}, column {}",
                        self.cell.row,
                        self.cell.column
                    )),
            )
            .child(Input::new(&self.input).text_size(px(size)))
            .child(
                div()
                    .text_size(px(size - 1.))
                    .text_color(c.theme().muted_foreground)
                    .child(crate::tr("支持行内 Markdown，竖线会自动转义。")),
            )
            .when(!self.error.is_empty(), |v| {
                v.child(div().text_color(c.theme().danger).child(self.error.clone()))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        controls::activate(
                            controls::face(
                                "cancel-cell",
                                crate::tr("取消"),
                                Tone::Secondary,
                                true,
                                c,
                            ),
                            c,
                            |_, _, c| c.emit(CellEvent::Cancel),
                        )
                        .key_context("TitoraCommand"),
                    )
                    .child(
                        controls::face(
                            "apply-cell",
                            if self.pending {
                                crate::tr("应用中…")
                            } else {
                                crate::tr("应用")
                            },
                            Tone::Primary,
                            !self.pending,
                            c,
                        )
                        .when(!self.pending, |button| {
                            controls::activate(button, c, |s, _, c| s.submit(c))
                                .key_context("TitoraCommand")
                        }),
                    ),
            )
            .on_action(c.listener(|s, _: &crate::SubmitTableCell, _, c| {
                if s.input.read(c).is_composing() {
                    c.propagate();
                } else {
                    s.submit(c);
                }
            }))
            .on_action(c.listener(|s, _: &crate::CancelTableCell, _, c| {
                if s.input.read(c).is_composing() {
                    c.propagate();
                } else {
                    c.emit(CellEvent::Cancel);
                }
            }))
    }
}

impl Workspace {
    pub(super) fn open_markdown_cell(
        &mut self,
        from_preview: Option<usize>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(tab) = self.active.map(|i| &self.tabs[i]) else {
            return;
        };
        let editor = tab.editor.clone();
        let field = editor.read(c);
        if !matches!(tab.doc, WorkspaceFile::Markdown(_))
            || field.is_composing()
            || (from_preview.is_none() && !field.focus_handle(c).is_focused(w))
        {
            return;
        }
        let revision = tab.local_edits;
        let caret = field.cursor();
        let pos = from_preview.unwrap_or(caret);
        let rope = field.text().clone();
        let job = c.background_executor().spawn(async move {
            let source: Arc<str> = rope.to_string().into();
            MarkdownCell::at(&source, pos).map(|cell| (source, cell))
        });
        c.spawn_in(w, async move |view, c| {
            let result = job.await;
            let _ = view.update_in(c, |s, w, c| {
                if s.show_settings
                    || s.quick_open.is_some()
                    || s.link_panel.is_some()
                    || !s.active.is_some_and(|i| {
                        s.tabs[i].editor == editor && s.tabs[i].local_edits == revision
                    })
                    || editor.read(c).is_composing()
                    || (from_preview.is_some()
                        && !s.editable_preview(editor.entity_id().as_u64(), revision))
                    || (from_preview.is_none()
                        && (!editor.focus_handle(c).is_focused(w)
                            || editor.read(c).cursor() != caret))
                {
                    return;
                }
                match result {
                    Ok((source, Some(cell))) => {
                        let form = c.new(|c| CellForm::new(cell, source, w, c));
                        let events =
                            c.subscribe_in(&form, w, move |s, form, event: &CellEvent, w, c| {
                                if let CellEvent::Apply(edit) = event {
                                    if s.active.is_some_and(|i| {
                                        s.tabs[i].editor == editor
                                            && s.tabs[i].local_edits == revision
                                    }) && editor.update(c, |f, c| {
                                        f.apply_source_edit(
                                            edit.range.clone(),
                                            &edit.text,
                                            edit.selection.clone(),
                                            w,
                                            c,
                                        )
                                    }) {
                                        s.status = crate::tr("已更新表格单元格").into();
                                    } else {
                                        form.update(c, |form, c| {
                                            form.error = crate::tr(
                                                "源文已变化。可复制当前输入，再重新打开单元格。",
                                            )
                                            .into();
                                            c.notify();
                                        });
                                        return;
                                    }
                                }
                                s.quick_open = None;
                                s.focus_document(w, c);
                                c.notify();
                            });
                        s.quick_open = Some((form.into(), events));
                    }
                    Ok((_, None)) => {
                        s.status = crate::tr("光标所在位置没有 Markdown 表格单元格").into()
                    }
                    Err(e) => s.status = e.to_string(),
                }
                c.notify();
            });
        })
        .detach();
    }
}
