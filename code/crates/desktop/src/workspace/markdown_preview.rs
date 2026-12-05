use super::*;
use gpui_component::text::{LocateMarkdownBlock, MarkdownCursor, MarkdownViewport};
use titora_core::{PreviewImages, preferences::Writing};

/// Translate the viewer's image destinations into GPUI file resources for this document only.
struct LocalImages {
    manifest: PreviewImages,
    decoded: Entity<RetainAllImageCache>,
    failures: Vec<String>,
}
impl ImageCache for LocalImages {
    fn load(
        &mut self,
        resource: &Resource,
        w: &mut Window,
        c: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let target: &str = match resource {
            Resource::Uri(uri) => uri.as_ref(),
            Resource::Embedded(key) => key.as_ref(),
            Resource::Path(_) => {
                return Some(Err(ImageCacheError::Asset(
                    crate::tr("未知的预览图片").into(),
                )));
            }
        };
        let Some(path) = self.manifest.file_for(target) else {
            return Some(Err(ImageCacheError::Asset(
                crate::tr("预览图片不可用").into(),
            )));
        };
        let file = Resource::from(path.to_owned());
        let result = self.decoded.update(c, |cache, c| cache.load(&file, w, c));
        if let Some(Err(err)) = &result {
            let reason = ui_format!(
                "图片读取失败 · {} · {err}",
                "Could not read image · {} · {err}",
                path.display()
            );
            if !self.failures.contains(&reason) {
                self.failures.push(reason);
                w.refresh();
            }
        }
        result
    }
}

pub(super) struct MarkdownPane {
    pub(super) viewport: ScrollHandle,
    owner: EntityId,
    editor: Entity<InputState>,
    caret: usize,
    request: u64,
    pub(super) rendered: Option<MarkdownViewport>,
    _cursor_events: Subscription,
    path: PathBuf,
    revision: u64,
    source: SharedString,
    editable: bool,
    displayed_revision: u64,
    pub(super) display: Option<SharedString>,
    cache: Entity<LocalImages>,
    writing: Writing,
    problem: Option<String>,
    task: Option<Task<()>>,
}

impl MarkdownPane {
    fn cache(manifest: PreviewImages, c: &mut App) -> Entity<LocalImages> {
        let decoded = RetainAllImageCache::new(c);
        c.new(|_| LocalImages {
            manifest,
            decoded,
            failures: Vec::new(),
        })
    }

    fn prepare(&mut self, refresh: bool, c: &mut Context<Self>) {
        self.task = None;
        self.problem = None;
        if !self.source.contains("![") {
            self.display = Some(self.source.clone());
            self.displayed_revision = self.revision;
            if self.cache.read(c).manifest.has_images() {
                self.cache = Self::cache(PreviewImages::default(), c);
            }
            c.notify();
            return;
        }
        let path = self.path.clone();
        let source = self.source.clone();
        let revision = self.revision;
        let executor = c.background_executor().clone();
        let timer = executor.timer(Duration::from_millis(100));
        self.task = Some(c.spawn(async move |view, c| {
            timer.await;
            let result = executor
                .spawn(async move { PreviewImages::resources(&path, source.as_ref()) })
                .await;
            let _ = view.update(c, |s, c| {
                if s.revision != revision {
                    return;
                }
                s.displayed_revision = revision;
                match result {
                    Ok(manifest) => {
                        s.display = Some(s.source.clone());
                        if !refresh && s.cache.read(c).manifest.same_files(&manifest) {
                            s.cache.update(c, |cache, _| cache.manifest = manifest);
                        } else {
                            s.cache = Self::cache(manifest, c);
                        }
                    }
                    Err(err) => {
                        s.display = Some(s.source.clone());
                        s.cache = Self::cache(PreviewImages::default(), c);
                        s.problem = Some(ui_format!(
                            "图片预览失败：{err}",
                            "Could not preview image: {err}"
                        ));
                    }
                }
                c.notify();
            });
        }));
    }

    pub(super) fn for_tab(
        slot: &mut Option<Entity<Self>>,
        tab: &Tab,
        writing: Writing,
        editable: bool,
        cx: &mut Context<Workspace>,
    ) -> Entity<Self> {
        let id = tab.editor.entity_id();
        let path = tab.doc.path();
        let revision = tab.local_edits;
        if let Some(view) = slot
            && view.read(cx).owner == id
            && view.read(cx).path == path
        {
            if view.read(cx).revision != revision {
                let text = tab.editor.read(cx).committed_value();
                view.update(cx, |s, c| {
                    s.source = text;
                    s.revision = revision;
                    s.writing = writing;
                    s.editable = editable;
                    s.prepare(false, c);
                });
            } else if view.read(cx).writing != writing || view.read(cx).editable != editable {
                view.update(cx, |s, c| {
                    s.writing = writing;
                    s.editable = editable;
                    c.notify();
                });
            }
            return view.clone();
        }
        let text = tab.editor.read(cx).committed_value();
        let cache = Self::cache(PreviewImages::default(), cx);
        let view = cx.new(|c| {
            let editor = tab.editor.clone();
            let events = c.observe(&editor, |pane: &mut Self, editor, c| {
                let input = editor.read(c);
                if !input.is_composing() && pane.caret != input.cursor() {
                    pane.caret = input.cursor();
                    if pane.editable {
                        c.notify();
                    }
                }
            });
            let mut pane = Self {
                caret: editor.read(c).cursor(),
                editor,
                request: 0,
                rendered: None,
                _cursor_events: events,
                viewport: ScrollHandle::new(),
                owner: id,
                path: path.to_owned(),
                revision,
                source: text,
                displayed_revision: revision,
                editable,
                writing,
                cache,
                display: None,
                problem: None,
                task: None,
            };
            pane.prepare(false, c);
            pane
        });
        *slot = Some(view.clone());
        view
    }
}

impl Render for MarkdownPane {
    fn render(&mut self, w: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        let mut pane = div()
            .id("markdown-preview-pane")
            .track_scroll(&self.viewport)
            .flex()
            .flex_col()
            .size_full()
            .min_h_0();
        let cache = self.cache.read(c);
        if cache.manifest.has_images() || self.problem.is_some() {
            let mut notices = div()
                .id("markdown-picture-status")
                .max_h(px(110.))
                .overflow_y_scroll()
                .text_size(px(crate::settings::control_size(c) - 1.));
            for message in self
                .problem
                .iter()
                .chain(&cache.manifest.issues)
                .chain(&cache.failures)
            {
                notices = notices.child(div().child(message.clone()));
            }
            pane = pane.child(
                notices.child(
                    div()
                        .id("reload-markdown-pictures")
                        .cursor_pointer()
                        .py_1()
                        .child(crate::tr("刷新图片"))
                        .on_click(c.listener(|s, _, _, c| s.prepare(true, c))),
                ),
            );
        }
        if let Some(text) = &self.display {
            let size = f32::from(self.writing.size);
            let style = gpui_component::text::TextViewStyle {
                markdown_editor: self
                    .editable
                    .then_some((self.owner.as_u64(), self.displayed_revision)),
                link_base: url::Url::from_file_path(&self.path).ok(),
                ..Default::default()
            };
            let view = TextView::markdown("document-preview", text.clone(), w, c)
                .follow_markdown_cursor(
                    (self.editable && !self.editor.read(c).is_composing()).then_some(
                        MarkdownCursor {
                            owner: self.owner.as_u64(),
                            revision: self.revision,
                            byte: self.caret,
                            request: self.request,
                        },
                    ),
                )
                .style(style)
                .text_size(px(size))
                .line_height(px(size * f32::from(self.writing.leading_percent) / 100.))
                .font_family(font_family(self.writing.font))
                .scrollable(true)
                .selectable(true);
            let rendered = view.markdown_viewport();
            self.rendered = Some(rendered.clone());
            pane.child(
                div()
                    .capture_any_mouse_down(move |event, window, cx| {
                        if event.button == MouseButton::Left
                            && event.modifiers.shift
                            && let Some(action) = rendered.source_at(Some(event.position), cx)
                        {
                            window.prevent_default();
                            cx.stop_propagation();
                            window.dispatch_action(Box::new(action), cx);
                        }
                    })
                    .flex_1()
                    .min_h_0()
                    .child(image_cache(self.cache.clone()).size_full().child(view)),
            )
        } else {
            pane.child(crate::tr("正在读取图片…"))
        }
    }
}

impl Workspace {
    pub(super) fn locate_markdown_source(
        &mut self,
        action: &LocateMarkdownBlock,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.editable_preview(action.owner, action.revision) {
            return;
        }
        let editor = self.tabs[self.active.unwrap()].editor.clone();
        if editor.read(c).is_composing() {
            return;
        }
        self.narrow_preview = false;
        editor.update(c, |input, c| {
            input.select_source_range(action.start..action.start, w, c)
        });
        c.notify();
    }

    pub(super) fn locate_markdown_preview(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(tab) = self.active.map(|index| &self.tabs[index]) else {
            return;
        };
        if !matches!(&tab.doc, WorkspaceFile::Markdown(_))
            || tab.editor.read(c).is_composing()
            || self.edit_groups.is_some()
            || self
                .disk_preview
                .as_ref()
                .is_some_and(|(watch, _)| Arc::ptr_eq(watch, &tab.watch))
            || self.show_settings
            || self.quick_open.is_some()
            || self.link_panel.is_some()
            || self.pinned.is_some_and(|p| Some(p) != self.active)
        {
            return;
        }
        if !self.preview {
            self.toggle_preview(c);
        }
        let panes = self.pane_layout(w.viewport_size().width, true);
        self.narrow_preview = panes.left.is_none();
        if self.narrow_preview {
            // The source field leaves the dispatch tree while only the preview is visible.
            self.focus.focus(w);
        }
        if let Some(pane) = &self.markdown_pane {
            pane.update(c, |pane, c| {
                pane.request = pane.request.wrapping_add(1);
                c.notify();
            });
        }
        c.notify();
    }

    pub(super) fn editable_preview(&self, owner: u64, revision: u64) -> bool {
        let Some(i) = self.active else {
            return false;
        };
        let tab = &self.tabs[i];
        self.preview
            && !self.show_settings
            && self.quick_open.is_none()
            && self.link_panel.is_none()
            && self.pinned.is_none_or(|p| p == i)
            && self.edit_groups.is_none()
            && !self
                .disk_preview
                .as_ref()
                .is_some_and(|(w, _)| Arc::ptr_eq(w, &tab.watch))
            && tab.editor.entity_id().as_u64() == owner
            && tab.local_edits == revision
            && matches!(tab.doc, WorkspaceFile::Markdown(_))
    }
}
