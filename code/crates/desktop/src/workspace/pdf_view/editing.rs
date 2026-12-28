use super::*;
#[path = "pages.rs"]
mod pages;
use titora_core::{PagePoint, PdfAnnotation};

#[derive(Clone, Copy, PartialEq)]
enum MarkTool {
    Highlight,
    Note,
}

pub(super) struct Editing {
    show_annotations: bool,
    marks: Option<(usize, Result<Vec<PdfAnnotation>, String>)>,
    loading_marks: Option<(u64, usize)>,
    note: Entity<InputState>,
    tool: Option<MarkTool>,
    drag_start: Option<PagePoint>,
    surface: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    editing_mark: Option<usize>,
    attachments: Vec<PathBuf>,
    assembly_cancel: Option<Arc<AtomicBool>>,
}
impl Editing {
    pub(super) fn new(window: &mut Window, cx: &mut Context<PdfViewer>) -> Self {
        Self {
            show_annotations: false,
            marks: None,
            loading_marks: None,
            note: cx
                .new(|c| InputState::new(window, c).placeholder_label(|| crate::tr("批注内容"))),
            tool: None,
            drag_start: None,
            surface: Default::default(),
            editing_mark: None,
            attachments: Vec::new(),
            assembly_cancel: None,
        }
    }
}
impl PdfViewer {
    pub(super) fn clear_annotation_state(&mut self) {
        self.editing.tool = None;
        self.editing.marks = None;
    }
    fn select_mark_tool(&mut self, tool: MarkTool, c: &mut Context<Self>) {
        self.editing.tool = Some(tool);
        self.editing.drag_start = None;
        self.editing.editing_mark = None;
        self.message = match tool {
            MarkTool::Highlight => crate::tr("在页面文字上按住并拖动"),
            MarkTool::Note => crate::tr("输入备注内容，再点击页面上的位置"),
        }
        .into();
        c.notify();
    }
    #[cfg(feature = "native-checks")]
    pub(in crate::workspace) fn start_note(
        &mut self,
        text: &str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.editing
            .note
            .update(c, |f, c| f.set_value(text.to_owned(), w, c));
        self.select_mark_tool(MarkTool::Note, c);
    }
    pub(in crate::workspace) fn place_note(
        &mut self,
        point: PagePoint,
        text: &str,
        c: &mut Context<Self>,
    ) {
        let result = self.document.add_note(self.page, point, text);
        self.finish_edit(result, c);
    }
    pub(in crate::workspace) fn mark_hit(
        &mut self,
        hit: titora_core::PdfHit,
        text: &str,
        c: &mut Context<Self>,
    ) {
        let result = self.document.add_highlight(hit, text);
        self.finish_edit(result, c);
    }
    fn mark_panel(&mut self, c: &mut Context<Self>) -> AnyElement {
        if self
            .editing
            .marks
            .as_ref()
            .is_none_or(|(page, _)| *page != self.page)
        {
            let request = (self.generation, self.page);
            if self.editing.loading_marks != Some(request) {
                self.editing.loading_marks = Some(request);
                let document = self.document.clone();
                let task = c.background_executor().spawn(async move {
                    document.annotations(request.1).map_err(|e| e.to_string())
                });
                c.spawn(async move |view, c| {
                    let marks = task.await;
                    let _ = view.update(c, |v, c| {
                        if v.editing.loading_marks == Some(request) {
                            v.editing.loading_marks = None;
                            if (v.generation, v.page) == request {
                                v.editing.marks = Some((request.1, marks));
                            }
                            c.notify();
                        }
                    });
                })
                .detach();
            }
            return div()
                .child(crate::tr("正在读取本页批注…"))
                .into_any_element();
        }
        let marks = match &self.editing.marks.as_ref().unwrap().1 {
            Ok(marks) => marks,
            Err(message) => return div().child(message.clone()).into_any_element(),
        };
        let editable = self.document.allows_annotations();
        let mut panel = div().flex().flex_col().gap_1();
        if editable {
            let mut tools = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(div().w(px(200.)).child(Input::new(&self.editing.note)));
            if let Some(index) = self.editing.editing_mark {
                tools = tools.child(self.action(
                    "update-mark",
                    crate::tr("应用修改"),
                    c,
                    move |v, c| {
                        let text = v.editing.note.read(c).value();
                        let result = v.document.set_annotation_text(v.page, index, text.as_ref());
                        v.finish_edit(result, c);
                    },
                ));
            } else {
                if self.highlight().is_some() {
                    tools = tools.child(self.action(
                        "mark-match",
                        crate::tr("高亮当前匹配"),
                        c,
                        move |v, c| {
                            let text = v.editing.note.read(c).value();
                            let Some(hit) = v.highlight().cloned() else {
                                return;
                            };
                            v.mark_hit(hit, text.as_ref(), c);
                        },
                    ));
                }
                for (id, label, tool) in [
                    ("highlight-text", crate::tr("拖选高亮"), MarkTool::Highlight),
                    ("place-note", crate::tr("放置备注"), MarkTool::Note),
                ] {
                    tools = tools
                        .child(self.action(id, label, c, move |v, c| v.select_mark_tool(tool, c)));
                }
            }
            if self.editing.tool.is_some() || self.editing.editing_mark.is_some() {
                tools = tools.child(self.action("cancel-mark", crate::tr("取消"), c, |v, c| {
                    v.editing.tool = None;
                    v.editing.editing_mark = None;
                    v.message.clear();
                    c.notify();
                }));
            }
            if self.document.has_changes() {
                tools =
                    tools.child(self.action("undo-mark", crate::tr("撤销上次修改"), c, Self::undo));
            }
            panel = panel.child(tools);
        }
        let mut list = div().id("pdf-marks").max_h(px(110.)).overflow_y_scroll();
        for (i, mark) in marks.iter().enumerate() {
            let label = if mark.highlight {
                crate::tr("高亮")
            } else {
                crate::tr("备注")
            };
            let mut row = div()
                .flex()
                .items_center()
                .gap_2()
                .child(format!("{label}　{}", mark.contents));
            if editable && !mark.locked {
                let text = mark.contents.clone();
                row = row
                    .child(
                        div()
                            .id(("edit-mark", i))
                            .cursor_pointer()
                            .child(crate::tr("编辑"))
                            .on_click(c.listener(move |v, _, w, c| {
                                v.editing.note =
                                    c.new(|cx| InputState::new(w, cx).default_value(text.clone()));
                                v.editing.editing_mark = Some(i);
                                v.editing.tool = None;
                                v.message.clear();
                                c.notify();
                            })),
                    )
                    .child(
                        div()
                            .id(("remove-mark", i))
                            .cursor_pointer()
                            .child(crate::tr("删除"))
                            .on_click(c.listener(move |v, _, _, c| {
                                let result = v.document.remove_annotation(v.page, i);
                                v.finish_edit(result, c);
                            })),
                    );
            }
            list = list.child(row);
        }
        panel.child(list).into_any_element()
    }
    #[cfg(feature = "native-checks")]
    pub(in crate::workspace) fn annotation_bounds(&self) -> Option<Bounds<Pixels>> {
        self.editing.surface.get()
    }
    pub(super) fn page_image(&self, image: Div, width: f32, c: &Context<Self>) -> AnyElement {
        let Some(tool) = self.editing.tool else {
            return div().w(relative(width)).child(image).into_any_element();
        };
        let bounds = self.editing.surface.clone();
        let measured = bounds.clone();
        let point = move |position: Point<Pixels>| -> Option<PagePoint> {
            let b = bounds.get()?;
            if b.size.width <= px(0.) || b.size.height <= px(0.) {
                return None;
            }
            Some(PagePoint {
                x: f64::from(f32::from(position.x - b.origin.x) / f32::from(b.size.width))
                    .clamp(0., 1.),
                y: f64::from(f32::from(position.y - b.origin.y) / f32::from(b.size.height))
                    .clamp(0., 1.),
            })
        };
        let down = point.clone();
        div()
            .id("pdf-annotation-surface")
            .relative()
            .w(relative(width))
            .child(image)
            .child(
                gpui::canvas(move |b, _, _| measured.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                c.listener(move |v, e: &MouseDownEvent, _, _| {
                    v.editing.drag_start = down(e.position);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                c.listener(move |v, e: &MouseUpEvent, _, c| {
                    let (Some(start), Some(end)) = (v.editing.drag_start.take(), point(e.position))
                    else {
                        return;
                    };
                    let text = v.editing.note.read(c).value();
                    let result = match tool {
                        MarkTool::Note => return v.place_note(end, text.as_ref(), c),
                        MarkTool::Highlight => v
                            .document
                            .select_text(v.page, start, end)
                            .and_then(|hit| v.document.add_highlight(hit, text.as_ref())),
                    };
                    v.finish_edit(result, c);
                }),
            )
            .into_any_element()
    }
}
impl PdfViewer {
    pub(super) fn editing_panel(&mut self, mut nav: Div, c: &mut Context<Self>) -> Div {
        if !self.document.allows_annotations() && !self.document.allows_page_management() {
            nav = nav.child(crate::tr("只读"));
        }
        nav = self.page_button(nav, c);
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if OFFICE.forms
            && self.form.is_none()
            && self.document.allows_annotations()
            && self.document.allows_text_export()
        {
            nav = nav.child(
                content_tools::button("open-form", crate::tr("填表…"))
                    .on_click(c.listener(|v, _, w, c| v.open_form(w, c))),
            );
        }
        nav = nav.child(self.action("annotations", crate::tr("批注"), c, |v, c| {
            v.editing.show_annotations = !v.editing.show_annotations;
            if v.editing.show_annotations {
                v.show_pages = false;
            }
            v.editing.tool = None;
            v.editing.drag_start = None;
            v.editing.editing_mark = None;
            v.message.clear();
            c.notify();
        }));
        nav = nav.child(self.action(
            "pdf-find",
            if self.show_search {
                crate::tr("收起查找")
            } else {
                crate::tr("查找…")
            },
            c,
            |v, c| {
                v.show_search = !v.show_search;
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                if !v.show_search {
                    v.ocr.clear();
                }
                c.notify();
            },
        ));
        let mut panel = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .child(nav)
            .when(self.show_search, |p| p.child(self.search_bar(c)));
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(fields) = self.form_panel(c) {
            panel = panel.child(fields);
        }
        if self.show_pages {
            panel = panel.child(self.page_controls(c));
            panel = panel.child(self.assembly_controls(c));
        }
        if self.editing.show_annotations {
            panel = panel.child(self.mark_panel(c));
        }
        panel
    }
}

impl PdfViewer {
    pub(super) fn close_annotation_tools(&mut self) {
        self.editing.show_annotations = false;
        self.editing.tool = None;
        self.reset_drag();
    }
    pub(super) fn cancel_edits(&mut self) {
        if let Some(token) = self.editing.assembly_cancel.take() {
            token.store(true, Ordering::Relaxed);
        }
    }
    pub(super) fn reset_drag(&mut self) {
        self.editing.surface.set(None);
        self.editing.drag_start = None;
        self.editing.editing_mark = None;
    }
}
