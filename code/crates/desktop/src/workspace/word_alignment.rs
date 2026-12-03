use super::*;
use docone_core::WordAlignment::{self, Center, Justify, Left, Right};

use gpui_component::{
    IndexPath, Sizable,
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

const CHOICES: [(Option<WordAlignment>, &str); 5] = [
    (None, "跟随样式"),
    (Some(Left), "左对齐"),
    (Some(Center), "居中"),
    (Some(Right), "右对齐"),
    (Some(Justify), "两端对齐"),
];

#[derive(Default)]
struct History {
    undo: Vec<Property>,
    redo: Vec<Property>,
}

pub(super) struct AlignmentControls {
    pub(super) buttons: [FocusHandle; CHOICES.len()],
    picker: Option<Picker>,
    pub(super) pictures: Option<word_pictures::Strip>,
    pub(super) picture_request: u64,
    pub(super) style_focus: FocusHandle,
    history: HashMap<usize, History>,
}

impl AlignmentControls {
    pub(super) fn new(c: &App) -> Self {
        Self {
            buttons: std::array::from_fn(|_| c.focus_handle().tab_index(0).tab_stop(true)),
            history: HashMap::new(),
            style_focus: c.focus_handle(),
            picker: None,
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
            Self::Alignment(_) => "对齐",
            Self::Style(_) => "样式",
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum ClauseChange {
    Insert,
    InsertRow,
    DeleteRow,
    Delete,
    Undo,
    Redo,
}

enum Edit {
    Set(Property),
    Undo,
    Redo,
}

impl Workspace {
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
            title: "使用文档默认样式".into(),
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
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> Option<Div> {
        self.prepare_style_picker(i, w, c);
        self.prepare_word_pictures(i, c);
        let tab = &self.tabs[i];
        let p = tab.paragraph?;
        let controls = tab.alignment.as_ref()?;
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return None;
        };
        if !doc.can_style(p) && !doc.can_undo_clause() && !doc.can_redo_clause() {
            return None;
        }
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(c.theme().border)
            .text_size(px(crate::settings::control_size(c)))
            .key_context("DocOneWordAlignment")
            .tab_group()
            .on_action(c.listener(|_, _: &crate::NextFindField, w, _| w.focus_next()))
            .on_action(c.listener(|_, _: &crate::PrevFindField, w, _| w.focus_prev()))
            .on_action(c.listener(|s, _: &crate::LeaveAlignment, w, c| s.focus_document(w, c)))
            .on_action(
                c.listener(|s, _: &crate::UndoAlignment, w, c| s.change_format(Edit::Undo, w, c)),
            )
            .on_action(
                c.listener(|s, _: &crate::RedoAlignment, w, c| s.change_format(Edit::Redo, w, c)),
            )
            .child(if doc.paragraphs()[p].cell.is_some() {
                "单元格段落"
            } else {
                "段落"
            });
        if doc.can_style(p)
            && let Some(picker) = &controls.picker
        {
            row = row.child(
                div().track_focus(&controls.style_focus).w(px(180.)).child(
                    Select::new(&picker.select)
                        .small()
                        .menu_width(px(255.))
                        .placeholder(doc.paragraph_style_label(p).to_owned())
                        .search_placeholder("搜索段落样式"),
                ),
            );
        }
        if doc.can_align(p) {
            for (n, (value, label)) in CHOICES.iter().enumerate() {
                row = row.child(
                    self.keyboard_button(("paragraph-align", n), *label, c, move |s, w, c| {
                        s.change_format(Edit::Set(Property::Alignment(CHOICES[n].0)), w, c)
                    })
                    .track_focus(&controls.buttons[n])
                    .when(*value == doc.direct_alignment(p), |b| {
                        b.bg(c.theme().accent)
                    }),
                );
            }
        }
        if doc.can_insert_clause_after(p) {
            row = row.child(self.keyboard_button(
                "word-insert-clause",
                "在下方插入条款",
                c,
                |s, w, c| s.change_clause(ClauseChange::Insert, w, c),
            ));
        }
        if doc.can_insert_table_row_after(p) {
            row = row.child(self.keyboard_button(
                "word-insert-row",
                "在下方插入行",
                c,
                |s, w, c| s.change_clause(ClauseChange::InsertRow, w, c),
            ));
        }
        if doc.can_delete_table_row(p) {
            row = row.child(self.keyboard_button(
                "word-delete-row",
                "删除当前行",
                c,
                |s, w, c| s.change_clause(ClauseChange::DeleteRow, w, c),
            ));
        }
        if doc.can_delete_clause(p) {
            row = row.child(self.keyboard_button(
                "word-delete-clause",
                "删除当前条款",
                c,
                |s, w, c| s.change_clause(ClauseChange::Delete, w, c),
            ));
        }
        if let Some((_, label)) = doc.clause_undo_info() {
            row = row.child(
                self.keyboard_button(
                    "word-undo-clause",
                    format!("撤销{label}"),
                    c,
                    |s, w, c| s.change_clause(ClauseChange::Undo, w, c),
                )
                .when(!doc.can_style(p), |b| b.track_focus(&controls.style_focus)),
            );
        }
        if let Some((_, label)) = doc.clause_redo_info() {
            row = row.child(
                self.keyboard_button(
                    "word-redo-clause",
                    format!("重做{label}"),
                    c,
                    |s, w, c| s.change_clause(ClauseChange::Redo, w, c),
                )
                .when(!doc.can_style(p) && !doc.can_undo_clause(), |b| {
                    b.track_focus(&controls.style_focus)
                }),
            );
        }
        if let Some(h) = controls.history.get(&p) {
            if let Some(last) = h.undo.last() {
                row = row.child(self.keyboard_button(
                    "paragraph-align-undo",
                    format!("撤销{}", last.label()),
                    c,
                    |s, w, c| s.change_format(Edit::Undo, w, c),
                ));
            }
            if let Some(last) = h.redo.last() {
                row = row.child(self.keyboard_button(
                    "paragraph-align-redo",
                    format!("重做{}", last.label()),
                    c,
                    |s, w, c| s.change_format(Edit::Redo, w, c),
                ));
            }
        }
        if doc.can_style(p)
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
        let Some(anchor) = tab.paragraph else { return };
        if tab.editor.read(c).is_composing() {
            return;
        }
        let result = (|| -> io::Result<Option<String>> {
            tab.sync_editor(c)?;
            let WorkspaceFile::Word(doc) = &mut tab.doc else {
                return Ok(None);
            };
            let (next, status) = match change {
                ClauseChange::Insert => (doc.insert_clause_after(anchor)?, "已插入条款".into()),
                ClauseChange::InsertRow => {
                    (doc.insert_table_row_after(anchor)?, "已插入表格行".into())
                }
                ClauseChange::DeleteRow => (doc.delete_table_row(anchor)?, "已删除表格行".into()),
                ClauseChange::Delete => (doc.delete_clause(anchor)?, "已删除条款".into()),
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
                    let action = if undo { "撤销" } else { "重做" };
                    (next, format!("已{action}{label}"))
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
            && let Some(n) = CHOICES
                .iter()
                .position(|(a, _)| *a == doc.direct_alignment(p))
        {
            controls.buttons[n].focus(w);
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
            self.status = format!("段落格式已更新，草稿写入失败：{err}");
        }
        c.notify();
    }
}
