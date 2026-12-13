//! Keep long Word documents scrollable by paragraph or table row.
use super::*;
use std::{cell::RefCell, ops::Range, rc::Rc};
use titora_core::{WordDocument, WordParagraph};

const VIRTUALIZE_AT: usize = 256;

fn cell_row(p: &WordParagraph) -> Option<(usize, usize)> {
    p.cell.map(|cell| (cell.table, cell.row))
}

// A table row, including all paragraphs of its cells, is one layout item.
fn row_starts(doc: &WordDocument) -> Rc<[usize]> {
    let ps = doc.paragraphs();
    (0..ps.len())
        .filter(|&i| {
            i == 0 || cell_row(&ps[i]).is_none() || cell_row(&ps[i]) != cell_row(&ps[i - 1])
        })
        .chain([ps.len()])
        .collect()
}

pub(super) enum WordViewport {
    Entire(ScrollHandle),
    Visible {
        list: ListState,
        layout: RefCell<WordLayout>,
    },
}

pub(super) struct WordLayout {
    starts: Rc<[usize]>,
    revision: u64,
    selected: Option<(usize, EntityId)>,
    control_size: f32,
}

impl WordViewport {
    pub(super) fn new(doc: &WordDocument) -> Self {
        if doc.paragraphs().len() < VIRTUALIZE_AT {
            return Self::Entire(ScrollHandle::new());
        }
        let starts = row_starts(doc);
        Self::Visible {
            list: ListState::new(starts.len(), ListAlignment::Top, px(200.)),
            layout: RefCell::new(WordLayout {
                starts,
                revision: 0,
                selected: None,
                control_size: 0.,
            }),
        }
    }

    pub(super) fn bookmark(&self) -> Option<(usize, f32)> {
        match self {
            Self::Visible { list, .. } => {
                let mark = list.logical_scroll_top();
                Some((mark.item_ix, mark.offset_in_item.into()))
            }
            Self::Entire(scroll) if scroll.children_count() > 0 => {
                let (i, y) = scroll.logical_scroll_top();
                Some((i, f32::from(-y).max(0.)))
            }
            _ => None,
        }
    }

    pub(super) fn restore(&mut self, mark: Option<(usize, f32)>, offset: Point<Pixels>) {
        if let Self::Visible { list, .. } = self
            && let Some((i, y)) = mark.filter(|(_, y)| y.is_finite() && *y >= 0.)
        {
            list.scroll_to(ListOffset {
                item_ix: i.min(list.item_count().saturating_sub(1)),
                offset_in_item: px(y),
            });
        } else {
            // Sessions predating row bookmarks contain an exact pixel offset.
            let scroll = ScrollHandle::new();
            scroll.set_offset(offset);
            *self = Self::Entire(scroll);
        }
    }

    pub(super) fn offset(&self) -> Point<Pixels> {
        match self {
            Self::Entire(scroll) => scroll.offset(),
            Self::Visible { list, .. } => list.scroll_px_offset_for_scrollbar(),
        }
    }

    #[cfg(feature = "native-checks")]
    pub(super) fn bounds(&self) -> Bounds<Pixels> {
        match self {
            Self::Entire(scroll) => scroll.bounds(),
            Self::Visible { list, .. } => list.viewport_bounds(),
        }
    }

    #[cfg(feature = "native-checks")]
    pub(super) fn row_bounds(&self, i: usize) -> Option<Bounds<Pixels>> {
        match self {
            Self::Entire(scroll) => scroll
                .bounds_for_item(i)
                .map(|bounds| bounds + scroll.offset()),
            Self::Visible { list, .. } => list.bounds_for_item(i),
        }
    }

    pub(super) fn reveal(&self, row: usize) {
        match self {
            Self::Entire(scroll) => scroll.scroll_to_item(row),
            Self::Visible { list, .. } => {
                let viewport = list.viewport_bounds();
                if list
                    .bounds_for_item(row)
                    .is_none_or(|r| r.top() < viewport.top() || r.bottom() > viewport.bottom())
                {
                    list.scroll_to(ListOffset {
                        item_ix: row,
                        offset_in_item: px(0.),
                    });
                }
            }
        }
    }
}

impl Workspace {
    pub(super) fn word_page(
        tab: &Tab,
        index: usize,
        interactive: bool,
        peer: bool,
        disk: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return div().into_any_element();
        };
        let other = tab.source_peer.as_ref().filter(|_| peer);
        let selected = other.map_or(tab.paragraph, |p| p.paragraph);
        let editor = other.map_or(&tab.editor, |p| &p.editor);
        let focus = selected
            .filter(|&i| interactive && doc.paragraphs().get(i).is_some_and(|p| p.editable()))
            .map(|i| (i, editor.entity_id()));
        let scroll = if interactive {
            other.map_or(&tab.word_scroll, |p| &p.word_scroll)
        } else {
            &tab.word_preview_scroll
        };
        let id = (
            if interactive {
                "word-edit"
            } else {
                "word-preview"
            },
            index,
        );
        let reason = doc.read_only_reason().map(str::to_owned);
        let size = crate::settings::control_size(cx);
        let header = move || {
            if let Some(reason) = &reason {
                div().py_2().text_size(px(size)).child(reason.clone())
            } else if interactive {
                div()
                    .py_1()
                    .text_size(px(size - 1.))
                    .child(crate::tr("正文视图 · 单击普通段落或表格文字进行编辑"))
            } else {
                div()
            }
        };
        let (desk, edge, sheet) = (cx.theme().sidebar, cx.theme().border, cx.theme().background);
        let paper = |body: AnyElement| {
            div()
                .size_full()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .px_3()
                .pt_2()
                .bg(desk)
                .child(
                    div()
                        .size_full()
                        .max_w(px(816.))
                        .min_h_0()
                        .min_w_0()
                        .border_1()
                        .border_color(edge)
                        .bg(sheet)
                        .child(body),
                )
                .into_any_element()
        };
        if let Some(WordViewport::Visible {
            list: state,
            layout,
        }) = scroll
        {
            let mut layout = layout.borrow_mut();
            if layout.revision != tab.local_edits
                || layout.starts.last() != Some(&doc.paragraphs().len())
                || layout.selected != focus
                || layout.control_size != size
            {
                let top = state.logical_scroll_top();
                if layout.revision != tab.local_edits
                    || layout.starts.last() != Some(&doc.paragraphs().len())
                {
                    layout.starts = row_starts(doc);
                }
                let focus_row =
                    focus.map(|(i, _)| layout.starts.partition_point(|&start| start <= i));
                state.splice_focusable(
                    0..state.item_count(),
                    (0..layout.starts.len())
                        .map(|row| (focus_row == Some(row)).then(|| editor.focus_handle(cx))),
                );

                state.scroll_to(top);
                layout.revision = tab.local_edits;
                layout.selected = focus;
                layout.control_size = size;
            }
            let starts = layout.starts.clone();
            let view = cx.entity();
            return paper(
                div()
                    .id(id)
                    .size_full()
                    .px_4()
                    .text_size(px(16.))
                    .child(
                        list(state.clone(), move |row, _, cx| {
                            if row == 0 {
                                return header().into_any_element();
                            }
                            view.update(cx, |ws, cx| {
                                let tab = if disk {
                                    ws.disk_preview.as_ref().map(|(_, t)| t)
                                } else {
                                    ws.tabs.get(index)
                                };
                                let Some(tab) = tab else {
                                    return div().into_any_element();
                                };
                                Self::word_row(
                                    tab,
                                    index,
                                    interactive,
                                    peer,
                                    starts[row - 1]..starts[row],
                                    cx,
                                )
                            })
                        })
                        .size_full()
                        .py_3(),
                    )
                    .into_any_element(),
            );
        }
        let mut page = div()
            .id(id)
            .size_full()
            .overflow_y_scroll()
            .px_4()
            .py_3()
            .text_size(px(16.));
        if let Some(WordViewport::Entire(handle)) = scroll {
            page = page.track_scroll(handle);
        }
        if interactive || doc.read_only_reason().is_some() {
            page = page.child(header());
        }
        for row in row_starts(doc).windows(2) {
            page = page.child(Self::word_row(
                tab,
                index,
                interactive,
                peer,
                row[0]..row[1],
                cx,
            ));
        }
        paper(page.into_any_element())
    }

    fn word_row(
        tab: &Tab,
        index: usize,
        interactive: bool,
        peer: bool,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return div().into_any_element();
        };
        let Some(group) = doc.paragraphs().get(range.clone()) else {
            return div().into_any_element();
        };
        let other = tab.source_peer.as_ref().filter(|_| peer);
        let selected = other.map_or(tab.paragraph, |p| p.paragraph);
        let editor = other.map_or(&tab.editor, |p| &p.editor);
        let find = tab
            .word_find
            .as_ref()
            .filter(|f| interactive && !peer && f.visible);
        let border = cx.theme().border;
        let mut render_paragraph = |i: usize, paragraph: &titora_core::WordParagraph| {
            let editable = interactive && paragraph.editable() && doc.read_only_reason().is_none();
            let current = selected == Some(i);
            let text = if current && paragraph.editable() {
                editor.read(cx).committed_value().to_string()
            } else {
                doc.text(i).unwrap_or_default().to_owned()
            };
            let mut row = div()
                .id(("word-paragraph", i))
                .min_h(px(26.))
                .py_1()
                .font_family(font_family(Typeface::System))
                .line_height(px(24.));
            let appearance = doc.paragraph_appearance(i).unwrap_or_default();
            let size = px(appearance
                .points
                .map_or(16., |pt| (pt * 4. / 3.).clamp(4., 256.) as f32));
            row = row
                .text_size(size)
                .line_height(size * 1.5)
                .when(appearance.bold, |r| r.font_weight(FontWeight::BOLD))
                .when(appearance.italic, |r| r.italic());
            let alignment = appearance.alignment;
            row = match alignment {
                titora_core::WordAlignment::Center => row.text_center(),
                titora_core::WordAlignment::Right => row.text_right(),
                titora_core::WordAlignment::Left | titora_core::WordAlignment::Justify => row,
            };
            let highlight = find
                .and_then(|f| f.current())
                .filter(|h| h.paragraph == i)
                .map(|hit| {
                    (
                        hit.range.clone(),
                        HighlightStyle {
                            background_color: Some(cx.theme().accent),
                            font_weight: Some(FontWeight::BOLD),
                            ..Default::default()
                        },
                    )
                });
            if editable && current {
                if tab.source_peer.is_some() {
                    row = row.key_context("TitoraSharedParagraph");
                }
                if paragraph.inline_picture_count() > 0 {
                    tab.preview_images.input(doc, i, editor, cx);
                }
                row = row.child(Input::new(editor).text_size(size));
            } else if paragraph.inline_picture_count() > 0
                && let Some(content) = tab.preview_images.paragraph(
                    doc,
                    i,
                    &text,
                    alignment,
                    size,
                    if interactive {
                        word_preview_images::PictureView::Editor
                    } else {
                        word_preview_images::PictureView::Preview
                    },
                    highlight.clone(),
                )
            {
                row = row.child(content);
            } else {
                let highlight =
                    word_preview_images::display_highlight(&text, 0, highlight.as_ref());
                let display = text.replace('\u{fffc}', crate::tr("〔图片〕"));
                row = if alignment == titora_core::WordAlignment::Justify {
                    row.child(gpui_component::text::JustifiedText::new(
                        display.into(),
                        highlight,
                        text.match_indices('\n')
                            .enumerate()
                            .filter_map(|(line, (offset, _))| {
                                (doc.justify_soft_breaks()
                                    && paragraph.page_breaks().binary_search(&offset).is_err())
                                .then_some(line)
                            })
                            .collect(),
                    ))
                } else if let Some(hit) = highlight {
                    row.child(StyledText::new(display).with_highlights([hit]))
                } else {
                    row.child(display)
                };
            }
            if !(editable && current) && (editable || (interactive && doc.can_style(i))) {
                row = row
                    .cursor_text()
                    .on_click(cx.listener(move |s, _, w, c| s.edit_paragraph(index, i, w, c)));
            }
            if let Some(label) = paragraph.list_label().filter(|l| !l.is_empty()) {
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .py_1()
                            .text_size(size)
                            .line_height(size * 1.5)
                            .child(label.to_owned()),
                    )
                    .child(div().flex_1().min_w_0().child(row))
                    .into_any_element()
            } else {
                row.into_any_element()
            }
        };
        let mut i = range.start;
        if group[0].cell.is_none() {
            return render_paragraph(i, &group[0]);
        }
        let mut table_row = div().flex().w_full();
        for cell in group.chunk_by(|a, b| a.cell == b.cell) {
            let mut cell_view = div()
                .flex_1()
                .min_w_0()
                .px_2()
                .border_1()
                .border_color(border);
            for p in cell {
                cell_view = cell_view.child(render_paragraph(i, p));
                i += 1;
            }
            table_row = table_row.child(cell_view);
        }
        table_row.into_any_element()
    }
}
