use super::*;
use titora_core::WordAlignment::{self, Center, Justify, Left, Right};

use gpui_component::{
    Icon, IndexPath, Side, Sizable,
    menu::{DropdownMenu, PopupMenuItem},
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
};

#[derive(Clone)]
struct NamedStyle {
    id: Option<String>,
    title: SharedString,
}

impl SelectItem for NamedStyle {
    type Value = Option<String>;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &Self::Value {
        &self.id
    }
    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .h(content_tools::HEIGHT - px(4.))
            .flex()
            .items_center()
            .child(self.title())
    }
    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        self.title.to_lowercase().contains(&query)
            || self
                .id
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(&query))
    }
}

struct Picker {
    editor: EntityId,
    initial: Option<String>,
    select: Entity<SelectState<SearchableVec<NamedStyle>>>,
    _confirmed: Subscription,
}

fn choices() -> [(Option<WordAlignment>, &'static str); 5] {
    [
        (None, crate::tr("跟随样式")),
        (Some(Left), crate::tr("左对齐")),
        (Some(Center), crate::tr("居中")),
        (Some(Right), crate::tr("右对齐")),
        (Some(Justify), crate::tr("两端对齐")),
    ]
}

fn alignment_icon(value: Option<WordAlignment>) -> Icon {
    Icon::default().path(match value {
        None => "brand/paragraph.svg",
        Some(Left) => "brand/align-left.svg",
        Some(Center) => "brand/align-center.svg",
        Some(Right) => "brand/align-right.svg",
        Some(Justify) => "brand/align-justify.svg",
    })
}

#[derive(Default)]
struct History {
    undo: Vec<Property>,
    redo: Vec<Property>,
}

pub(super) struct AlignmentControls {
    pub(super) buttons: [FocusHandle; 5],
    picker: Option<Picker>,
    selection: Option<(EntityId, Subscription)>,
    pub(super) pictures: Option<word_pictures::Strip>,
    pub(super) picture_request: u64,
    pub(super) style_focus: FocusHandle,
    compact: bool,
    pub(super) show_pictures: bool,
    history: HashMap<usize, History>,
}

impl AlignmentControls {
    pub(super) fn reset_picker(&mut self) {
        self.picker = None;
    }
    pub(super) fn new(c: &App) -> Self {
        Self {
            buttons: std::array::from_fn(|_| c.focus_handle().tab_index(0).tab_stop(true)),
            history: HashMap::new(),
            compact: false,
            show_pictures: false,
            style_focus: c.focus_handle(),
            picker: None,
            selection: None,
            pictures: None,
            picture_request: 0,
        }
    }
}

#[derive(Clone, PartialEq)]
enum Property {
    Alignment(Option<WordAlignment>),
    Style(Option<String>),
}
impl Property {
    fn label(&self) -> &'static str {
        match self {
            Self::Alignment(_) => crate::tr("对齐"),
            Self::Style(_) => crate::tr("样式"),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum ClauseChange {
    Format(titora_core::WordEmphasis),
    Resolve(usize, bool),
    Insert,
    InsertRow,
    DeleteRow,
    Delete,
    Undo,
    Redo,
}

#[derive(Clone, Copy)]
enum ToolbarEdit {
    Alignment(Option<WordAlignment>),
    Clause(ClauseChange),
    UndoFormat,
    RedoFormat,
    Pictures,
}

enum Edit {
    Set(Property),
    Undo,
    Redo,
}

impl Workspace {
    pub(super) fn watch_word_selection(&mut self, i: usize, c: &mut Context<Self>) {
        let t = &mut self.tabs[i];
        let Some(a) = t.alignment.as_mut() else {
            return;
        };
        let id = t.editor.entity_id();
        if a.selection
            .as_ref()
            .is_some_and(|(watched, _)| *watched == id)
        {
            return;
        }
        let mut last = t.editor.read(c).source_selection();
        let observer = c.observe(&t.editor, move |s, editor, c| {
            let next = editor.read(c).source_selection();
            if last != next {
                last = next;
                if s.active.is_some_and(|j| s.tabs[j].editor == editor) {
                    c.notify()
                }
            }
        });
        a.selection = Some((id, observer));
    }

    pub(super) fn reveal_word_controls(
        &mut self,
        styles: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(i) = self.active else { return };
        if self.tabs[i].alignment.is_none()
            || self.ribbon_blocked()
            || self.tabs[i].editor.read(c).is_composing()
        {
            return;
        }
        if OFFICE.word_ribbon {
            self.ribbon.folded = false;
            self.tabs[i].ribbon_page = ribbon::Page::Paragraph;
            let target = self.tabs[i].document_id();
            let view = c.weak_entity();
            w.on_next_frame(move |w, c| {
                let _ = view.update(c, |s, c| {
                    if s.active.is_some_and(|i| s.tabs[i].document_id() == target) {
                        if styles {
                            s.focus_styles(w, c)
                        } else {
                            s.focus_alignment(w, c)
                        }
                    }
                });
            });
            c.notify()
        } else if styles {
            self.focus_styles(w, c)
        } else {
            self.focus_alignment(w, c)
        }
    }

    pub(super) fn focus_styles(&self, w: &mut Window, c: &mut Context<Self>) {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else {
            return;
        };
        if !tab.editor.read(c).is_composing()
            && let Some(picker) = tab.alignment.as_ref().and_then(|a| a.picker.as_ref())
            && picker.editor == tab.editor.entity_id()
        {
            picker.select.update(c, |s, c| s.focus(w, c));
        }
    }

    fn prepare_style_picker(&mut self, i: usize, w: &mut Window, c: &mut Context<Self>) {
        let tab = &mut self.tabs[i];
        let (WorkspaceFile::Word(doc), Some(p), Some(a)) =
            (&tab.doc, tab.paragraph, &mut tab.alignment)
        else {
            return;
        };
        let editor = tab.editor.entity_id();
        let initial = doc.paragraph_style(p);
        if !doc.can_style(p)
            || a.picker
                .as_ref()
                .is_some_and(|s| s.editor == editor && s.initial.as_deref() == initial)
        {
            return;
        }
        let options = doc.paragraph_styles();
        let mut items = vec![NamedStyle {
            id: None,
            title: crate::tr("文档默认样式").into(),
        }];
        for (n, &(id, label)) in options.iter().enumerate() {
            let duplicate = (n > 0 && options[n - 1].1 == label)
                || options.get(n + 1).is_some_and(|v| v.1 == label);
            items.push(NamedStyle {
                id: Some(id.to_owned()),
                title: if duplicate {
                    format!("{label} ({id})").into()
                } else {
                    label.to_owned().into()
                },
            });
        }
        let selected = items
            .iter()
            .position(|v| v.id.as_deref() == initial)
            .map(IndexPath::new);
        let select =
            c.new(|c| SelectState::new(SearchableVec::new(items), selected, w, c).searchable(true));
        let confirmed = c.subscribe_in(&select, w, move |s, _, event, w, c| {
            if let SelectEvent::Confirm(Some(id)) = event
                && s.active
                    .and_then(|i| s.tabs.get(i))
                    .is_some_and(|t| t.editor.entity_id() == editor && t.paragraph == Some(p))
            {
                s.change_format(Edit::Set(Property::Style(id.clone())), w, c);
            }
        });
        a.picker = Some(Picker {
            editor,
            initial: initial.map(str::to_owned),
            select,
            _confirmed: confirmed,
        });
    }

    pub(super) fn word_alignment_controls(
        &mut self,
        i: usize,
        pane_width: f32,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> Option<Div> {
        self.prepare_style_picker(i, w, c);
        if !OFFICE.word_ribbon {
            self.prepare_word_pictures(i, c);
        }
        let compact = pane_width < 510.;
        if let Some(a) = self.tabs[i].alignment.as_mut() {
            a.compact = compact;
        }
        let tab = &self.tabs[i];
        let p = tab.paragraph?;
        let controls = tab.alignment.as_ref()?;
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return None;
        };
        if !doc.can_style(p) && !doc.can_undo_clause() && !doc.can_redo_clause() {
            return None;
        }
        let stacked = OFFICE.word_ribbon && !self.ribbon.compact;
        let mut picker_control = None;
        let mut row = if OFFICE.word_ribbon {
            div()
                .flex()
                .items_center()
                .gap_1()
                .h(content_tools::HEIGHT)
                .flex_shrink_0()
        } else {
            content_tools::bar(c)
        }
        .text_size(px(crate::settings::control_size(c)))
        .key_context("TitoraWordAlignment")
        .tab_group()
        .on_action(c.listener(|_, _: &crate::NextFindField, w, _| w.focus_next()))
        .on_action(c.listener(|_, _: &crate::PrevFindField, w, _| w.focus_prev()))
        .on_action(c.listener(|s, _: &crate::LeaveAlignment, w, c| s.focus_document(w, c)))
        .on_action(
            c.listener(|s, _: &crate::UndoAlignment, w, c| s.change_format(Edit::Undo, w, c)),
        )
        .on_action(
            c.listener(|s, _: &crate::RedoAlignment, w, c| s.change_format(Edit::Redo, w, c)),
        );
        if doc.can_style(p)
            && let Some(picker) = &controls.picker
        {
            let selector = div()
                .track_focus(&controls.style_focus)
                .min_w_0()
                .w(px(if stacked {
                    215.
                } else if compact {
                    125.
                } else {
                    164.
                }))
                .child(
                    Select::new(&picker.select)
                        .small()
                        .h(content_tools::HEIGHT)
                        .py_0()
                        .menu_width(px(255.))
                        .placeholder(doc.paragraph_style_label(p).to_owned())
                        .search_placeholder(crate::tr("搜索段落样式")),
                );
            if stacked {
                picker_control = Some(selector)
            } else {
                row = row.child(selector)
            }
        }
        let editor = tab.editor.entity_id();
        let owner = c.weak_entity();
        let command = move |label: String, action: ToolbarEdit| {
            let owner = owner.clone();
            PopupMenuItem::new(label).on_click(move |_, w, c| {
                let owner = owner.clone();
                // Dismiss the menu before moving focus into a newly created paragraph.
                w.defer(c, move |w, c| {
                    let _ = owner.update(c, |s, c| {
                        if s.active != Some(i)
                            || s.tabs[i].editor.entity_id() != editor
                            || s.tabs[i].paragraph != Some(p)
                        {
                            return;
                        }
                        match action {
                            ToolbarEdit::Alignment(value) => {
                                s.change_format(Edit::Set(Property::Alignment(value)), w, c)
                            }
                            ToolbarEdit::Clause(op) => s.change_clause(op, w, c),
                            ToolbarEdit::UndoFormat => s.change_format(Edit::Undo, w, c),
                            ToolbarEdit::RedoFormat => s.change_format(Edit::Redo, w, c),
                            ToolbarEdit::Pictures => {
                                if let Some(a) = s.tabs[i].alignment.as_mut() {
                                    a.show_pictures = !a.show_pictures;
                                }
                                s.focus_document(w, c);
                                c.notify();
                            }
                        }
                    });
                });
            })
        };
        if doc.can_align(p) {
            let current = doc.direct_alignment(p);
            if compact {
                let focus = controls.buttons[0].clone();
                let command = command.clone();
                let label = choices().iter().find(|(v, _)| *v == current).unwrap().1;
                row = row.child(
                    content_tools::menu(
                        ("paragraph-alignment", i),
                        alignment_icon(current),
                        ui_format!("段落对齐 · {label}", "Paragraph alignment · {label}"),
                    )
                    .with_focus_handle(&controls.buttons[0])
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = content_tools::popup(menu).action_context(focus.clone());
                        menu = menu.check_side(Side::Right);
                        for (value, label) in choices() {
                            menu = menu.item(
                                command(label.into(), ToolbarEdit::Alignment(value))
                                    .icon(alignment_icon(value))
                                    .checked(value == current),
                            );
                        }
                        menu
                    }),
                );
            } else {
                let mut segment = div()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .bg(c.theme().background);
                for (n, (value, label)) in choices().into_iter().enumerate() {
                    segment = segment.child(
                        self.keyboard_button(("paragraph-align", n), "", c, move |s, w, c| {
                            s.change_format(Edit::Set(Property::Alignment(value)), w, c)
                        })
                        .size(content_tools::HEIGHT)
                        .p_0()
                        .justify_center()
                        .track_focus(&controls.buttons[n])
                        .when(controls.buttons[n].is_focused(w), |el| {
                            el.relative().child(gpui::deferred(
                                div().absolute().top_full().mt_1().left_0().child(
                                    gpui_component::tooltip::Tooltip::new(label).build(w, c),
                                ),
                            ))
                        })
                        .tooltip(move |_, c| {
                            c.new(|_| gpui_component::tooltip::Tooltip::new(label))
                                .into()
                        })
                        .child(alignment_icon(value).size(px(14.)))
                        .when(current == value, |el| {
                            el.bg(c.theme().accent).border_color(c.theme().primary)
                        }),
                    );
                }
                row = row.child(segment);
            }
        }
        let in_table = doc.paragraphs()[p].cell.is_some();
        let actions = [
            (
                crate::tr("在下方插入段落"),
                ClauseChange::Insert,
                doc.can_insert_clause_after(p),
            ),
            (
                crate::tr("在下方插入行"),
                ClauseChange::InsertRow,
                doc.can_insert_table_row_after(p),
            ),
            (
                crate::tr("删除当前段落"),
                ClauseChange::Delete,
                doc.can_delete_clause(p),
            ),
            (
                crate::tr("删除当前行"),
                ClauseChange::DeleteRow,
                doc.can_delete_table_row(p),
            ),
        ];
        let mut items: Vec<(String, ToolbarEdit)> = actions
            .into_iter()
            .filter(|a| a.2)
            .map(|(label, op, _)| (label.to_owned(), ToolbarEdit::Clause(op)))
            .collect();
        if OFFICE.format && doc.paragraphs()[p].editable() && doc.read_only_reason().is_none() {
            use titora_core::WordEmphasis::*;
            for (label, style) in [
                (ui_format!("选区加粗", "Bold selection"), Bold),
                (ui_format!("选区斜体", "Italic selection"), Italic),
                (ui_format!("选区加下划线", "Underline selection"), Underline),
                (ui_format!("选区设为红色", "Red text"), Red),
                (ui_format!("选区设为 14 磅", "14 pt"), Size14),
                (ui_format!("选区设为宋体", "SimSun"), Song),
            ] {
                items.push((label, ToolbarEdit::Clause(ClauseChange::Format(style))))
            }
        }
        let history_start = items.len();
        if let Some((_, label)) = doc.clause_undo_info() {
            let label = crate::tr(label);
            items.push((
                ui_format!("撤销{label}", "Undo {label}"),
                ToolbarEdit::Clause(ClauseChange::Undo),
            ));
        }
        if let Some((_, label)) = doc.clause_redo_info() {
            let label = crate::tr(label);
            items.push((
                ui_format!("重做{label}", "Redo {label}"),
                ToolbarEdit::Clause(ClauseChange::Redo),
            ));
        }
        if let Some(h) = controls.history.get(&p) {
            if let Some(last) = h.undo.last() {
                items.push((
                    ui_format!("撤销{}", "Undo {}", last.label()),
                    ToolbarEdit::UndoFormat,
                ));
            }
            if let Some(last) = h.redo.last() {
                items.push((
                    ui_format!("重做{}", "Redo {}", last.label()),
                    ToolbarEdit::RedoFormat,
                ));
            }
        }
        if controls.pictures.is_some() {
            items.push((
                (if controls.show_pictures {
                    crate::tr("收起图片工具")
                } else {
                    crate::tr("查看段内图片…")
                })
                .into(),
                ToolbarEdit::Pictures,
            ));
        }
        if !items.is_empty() {
            let focus = if doc.paragraphs()[p].editable() {
                tab.editor.focus_handle(c)
            } else {
                controls.style_focus.clone()
            };
            row = row.child(content_tools::divider(c)).child(
                content_tools::text_menu(
                    ("word-structure", i),
                    if compact {
                        crate::tr("更多")
                    } else if in_table {
                        crate::tr("表格行")
                    } else {
                        crate::tr("段落")
                    },
                    if in_table {
                        crate::tr("表格行")
                    } else {
                        crate::tr("段落")
                    },
                )
                .when(!doc.can_style(p), |b| {
                    b.with_focus_handle(&controls.style_focus)
                })
                .dropdown_menu_with_anchor(Corner::TopRight, move |menu, _, _| {
                    let mut menu = content_tools::popup(menu).action_context(focus.clone());
                    for (n, (label, action)) in items.iter().enumerate() {
                        if n > 0 && n == history_start {
                            menu = menu.separator();
                        }
                        menu = menu.item(command(label.clone(), *action));
                    }
                    menu
                }),
            );
        }
        if stacked {
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .children(picker_control)
                    .child(row),
            );
        }
        if !OFFICE.word_ribbon
            && controls.show_pictures
            && let Some(strip) = &controls.pictures
        {
            return Some(
                div()
                    .child(row)
                    .child(self.word_picture_controls(strip, doc, p, c)),
            );
        }
        Some(row)
    }

    pub(super) fn change_clause(
        &mut self,
        change: ClauseChange,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(i) = self.active else { return };
        let tab = &mut self.tabs[i];
        let Some(anchor) = tab.paragraph.or_else(|| match change {
            ClauseChange::Resolve(index, _) => Some(index),
            _ => None,
        }) else {
            return;
        };
        if tab.editor.read(c).is_composing() {
            return;
        }
        let result = (|| -> io::Result<Option<String>> {
            tab.sync_editor(c)?;
            let WorkspaceFile::Word(doc) = &mut tab.doc else {
                return Ok(None);
            };
            let (next, status) = match change {
                ClauseChange::Format(style) => (
                    doc.format_selection(anchor, tab.editor.read(c).source_selection(), style)?,
                    ui_format!("已更新选区格式", "Selection formatted"),
                ),
                ClauseChange::Resolve(index, accept) => (
                    doc.resolve_revisions(index, accept)?,
                    if accept {
                        ui_format!("已接受本段文字修订", "Accepted paragraph revisions")
                    } else {
                        ui_format!("已拒绝本段文字修订", "Rejected paragraph revisions")
                    },
                ),
                ClauseChange::Insert => (
                    doc.insert_clause_after(anchor)?,
                    crate::tr("已插入段落").into(),
                ),
                ClauseChange::InsertRow => (
                    doc.insert_table_row_after(anchor)?,
                    crate::tr("已插入表格行").into(),
                ),
                ClauseChange::DeleteRow => (
                    doc.delete_table_row(anchor)?,
                    crate::tr("已删除表格行").into(),
                ),
                ClauseChange::Delete => {
                    (doc.delete_clause(anchor)?, crate::tr("已删除段落").into())
                }
                ClauseChange::Undo | ClauseChange::Redo => {
                    let undo = matches!(change, ClauseChange::Undo);
                    let Some((_, label)) = (if undo {
                        doc.clause_undo_info()
                    } else {
                        doc.clause_redo_info()
                    }) else {
                        return Ok(None);
                    };
                    let Some(next) = (if undo {
                        doc.undo_clause()?
                    } else {
                        doc.redo_clause()?
                    }) else {
                        return Ok(None);
                    };
                    let label = crate::tr(label);
                    let action = if undo {
                        crate::tr("撤销")
                    } else {
                        crate::tr("重做")
                    };
                    (next, ui_format!("已{action}{label}", "{action}: {label}"))
                }
            };
            if let Some(find) = &mut tab.word_find {
                find.hide();
            }
            tab.word_find = None;
            if let Some(controls) = &mut tab.alignment {
                // Keep format undo entries attached to their paragraphs across reindexing.
                if let Some((index, removed, added)) =
                    doc.changed_paragraph_range(matches!(change, ClauseChange::Undo))
                {
                    controls.history = controls
                        .history
                        .drain()
                        .filter_map(|(p, h)| {
                            if p < index {
                                Some((p, h))
                            } else if p < index + removed {
                                None
                            } else {
                                Some((p - removed + added, h))
                            }
                        })
                        .collect();
                }
                controls.picker = None;
            }
            let history = matches!(change, ClauseChange::Undo | ClauseChange::Redo);
            let mut target = next;
            if let Some(peer) = &mut tab.source_peer {
                let (start, removed, added) = doc
                    .changed_paragraph_range(matches!(change, ClauseChange::Undo))
                    .unwrap_or((0, 0, 0));
                let remap = |p| {
                    if p < start {
                        p
                    } else if p >= start + removed {
                        p - removed + added
                    } else {
                        next
                    }
                };
                peer.paragraph = peer.paragraph.map(remap);
                if history {
                    target = remap(anchor);
                }
            }
            let keep_editor = history
                && tab.source_peer.is_some()
                && doc.text(target) == Some(tab.editor.read(c).value().as_str());
            if !keep_editor {
                let (editor, changes) = Self::paragraph_editor(doc, target, w, c);
                tab.editor = editor;
                tab._changes = changes;
            }
            tab.pending = None;
            tab.paragraph = Some(target);
            Self::focus_word_paragraph(doc, target, &tab.editor, tab.alignment.as_ref(), w, c);
            if !keep_editor {
                tab.scroll_to_word_paragraph(target);
            }
            tab.dirty = true;
            tab.temporary = false;
            tab.local_edits += 1;
            Ok(Some(status))
        })();
        match result {
            Ok(Some(status)) => {
                self.refresh_word_peer(i, w, c);
                self.status = self
                    .checkpoint(i, c)
                    .map(|()| status)
                    .unwrap_or_else(|e| e.to_string());
            }
            Ok(None) => return,
            Err(e) => self.status = e.to_string(),
        }
        c.notify();
    }

    pub(super) fn focus_alignment(&self, w: &mut Window, c: &App) {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else {
            return;
        };
        let (WorkspaceFile::Word(doc), Some(p), Some(controls)) =
            (&tab.doc, tab.paragraph, &tab.alignment)
        else {
            return;
        };
        if doc.can_align(p)
            && !tab.editor.read(c).is_composing()
            && let Some(n) = choices()
                .iter()
                .position(|(a, _)| *a == doc.direct_alignment(p))
        {
            controls.buttons[if controls.compact { 0 } else { n }].focus(w);
        }
    }

    fn change_format(&mut self, edit: Edit, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        let tab = &mut self.tabs[i];
        let Some(p) = tab.paragraph else { return };
        if tab.editor.read(c).is_composing() {
            return;
        }
        if let Err(err) = tab.sync_editor(c) {
            self.status = err.to_string();
            c.notify();
            return;
        }
        let (WorkspaceFile::Word(doc), Some(controls)) = (&mut tab.doc, &mut tab.alignment) else {
            return;
        };
        let h = controls.history.entry(p).or_default();
        let value = match &edit {
            Edit::Set(v) => Some(v),
            Edit::Undo => h.undo.last(),
            Edit::Redo => h.redo.last(),
        };
        let Some(value) = value else { return };
        let old = match value {
            Property::Alignment(_) => Property::Alignment(doc.direct_alignment(p)),
            Property::Style(_) => Property::Style(doc.paragraph_style(p).map(str::to_owned)),
        };
        if *value == old {
            return;
        }
        let result = match value {
            Property::Alignment(v) => doc.set_alignment(p, *v),
            Property::Style(v) => doc.set_paragraph_style(p, v.as_deref()),
        };
        if let Err(err) = result {
            self.status = err.to_string();
            // Restore the select's displayed value when the package rejects an invalid style.
            controls.picker = None;
            self.focus_document(w, c);
            c.notify();
            return;
        }
        match edit {
            Edit::Set(_) => {
                h.undo.push(old);
                h.redo.clear();
            }
            Edit::Undo => {
                h.undo.pop();
                h.redo.push(old);
            }
            Edit::Redo => {
                h.redo.pop();
                h.undo.push(old);
            }
        }
        tab.editor.update(c, |input, c| {
            input.set_justified_paragraph(doc.effective_alignment(p).ok() == Some(Justify), c)
        });
        tab.temporary = false;
        tab.dirty = true;
        tab.local_edits += 1;
        if doc.can_align(p) {
            self.focus_alignment(w, c);
        } else {
            controls.style_focus.focus(w);
        }
        if let Err(err) = self.checkpoint(i, c) {
            self.status = ui_format!(
                "段落格式已更新，草稿写入失败：{err}",
                "Paragraph formatting updated, but draft could not be saved: {err}"
            );
        }
        c.notify();
    }
}
