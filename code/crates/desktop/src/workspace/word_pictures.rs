//! Thumbnails and occurrence-specific file replacement for the selected Word paragraph.
use super::*;
use titora_core::{WordDocument, WordPictureFile};

pub(super) struct Strip {
    key: (EntityId, u64),
    pub(super) thumbnails: Vec<Option<Arc<gpui::Image>>>,
}

impl Workspace {
    pub(super) fn prepare_word_pictures(&mut self, i: usize, c: &mut Context<Self>) {
        let tab = &mut self.tabs[i];
        let (WorkspaceFile::Word(doc), Some(p), Some(controls)) =
            (&tab.doc, tab.paragraph, &mut tab.alignment)
        else {
            return;
        };
        let count = doc.paragraphs()[p].inline_picture_count();
        if count == 0 || !doc.can_style(p) {
            controls.show_pictures = false;
            controls.pictures = None;
            return;
        }
        let key = (tab.editor.entity_id(), doc.picture_revision());
        if controls.pictures.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        controls.pictures = Some(Strip {
            key,
            thumbnails: vec![None; count],
        });
        let loaders: Vec<_> = (0..count)
            .map(|n| doc.inline_picture_loader(p, n))
            .collect();
        let task = c.background_executor().spawn(async move {
            loaders
                .into_iter()
                .map(|loader| {
                    let bytes = loader.ok()?().ok()?;
                    let small = image::load_from_memory(&bytes).ok()?.thumbnail(112, 72);
                    let mut png = std::io::Cursor::new(Vec::new());
                    small.write_to(&mut png, image::ImageFormat::Png).ok()?;
                    Some(Arc::new(gpui::Image::from_bytes(
                        gpui::ImageFormat::Png,
                        png.into_inner(),
                    )))
                })
                .collect()
        });
        c.spawn(async move |view, c| {
            let thumbnails = task.await;
            let _ = view.update(c, |s, c| {
                if let Some(strip) = s
                    .tabs
                    .iter_mut()
                    .filter_map(|t| t.alignment.as_mut())
                    .filter_map(|a| a.pictures.as_mut())
                    .find(|strip| strip.key == key)
                {
                    strip.thumbnails = thumbnails;
                    c.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn word_picture_controls(
        &self,
        strip: &Strip,
        doc: &WordDocument,
        p: usize,
        c: &Context<Self>,
    ) -> Div {
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .bg(c.theme().sidebar)
            .border_b_1()
            .border_color(c.theme().border)
            .text_size(px(crate::settings::control_size(c)));
        for (n, thumbnail) in strip.thumbnails.iter().enumerate() {
            let Some((alt, width, height)) = doc.paragraphs()[p].inline_picture(n) else {
                continue;
            };
            let label = if alt.is_empty() {
                ui_format!("图片 {}", "Image {}", n + 1)
            } else {
                alt.to_owned()
            };
            let item = div()
                .flex()
                .items_center()
                .gap_1()
                .when_some(thumbnail.clone(), |box_, image| {
                    box_.child(
                        img(image)
                            .max_w(px(56.))
                            .max_h(px(36.))
                            .object_fit(gpui::ObjectFit::Contain),
                    )
                })
                .child(ui_format!(
                    "{label}（{width:.0} × {height:.0} 磅）",
                    "{label} ({width:.0} × {height:.0} pt)"
                ))
                .child(
                    self.keyboard_button(
                        ("word-replace-picture", n),
                        crate::tr("替换图片"),
                        c,
                        move |s, w, c| {
                            let id = s.active.map(|i| s.tabs[i].editor.entity_id());
                            let response = FileDialog::new()
                                .set_title(crate::tr("选择替换图片"))
                                .add_filter(crate::tr("PNG 或 JPEG"), &["png", "jpg", "jpeg"])
                                .pick_file();
                            dialogs::run_in(w, c, response, move |s, path, w, c| {
                                let Some(path) = path else { return };
                                if s.active.map(|i| s.tabs[i].editor.entity_id()) == id {
                                    s.load_word_picture(p, n, path.path().into(), w, c);
                                }
                            });
                        },
                    )
                    .bg(c.theme().background)
                    .border_color(c.theme().border),
                );
            row = row.child(item);
        }
        row
    }

    pub(super) fn load_word_picture(
        &mut self,
        p: usize,
        n: usize,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(i) = self.active else { return };
        let tab = &mut self.tabs[i];
        if tab.paragraph != Some(p) || tab.editor.read(c).is_composing() {
            return;
        }
        let Some(controls) = &mut tab.alignment else {
            return;
        };
        controls.picture_request = controls.picture_request.wrapping_add(1);
        let request = controls.picture_request;
        let editor = tab.editor.entity_id();
        let revision = tab.local_edits;
        let task = c
            .background_executor()
            .spawn(async move { WordPictureFile::open(&path) });
        self.status = crate::tr("正在读取替换图片…").into();
        c.notify();
        c.spawn_in(w, async move |view, c| {
            let file = task.await;
            let _ = view.update_in(c, |s, w, c| {
                let Some(tab) = s.tabs.get_mut(i).filter(|t| {
                    s.active == Some(i)
                        && t.editor.entity_id() == editor
                        && t.alignment
                            .as_ref()
                            .is_some_and(|a| a.picture_request == request)
                }) else {
                    return;
                };
                if revision != tab.local_edits || tab.editor.read(c).is_composing() {
                    s.status = crate::tr("段落已改变，请重新选择图片").into();
                    c.notify();
                    return;
                }
                let result = (|| -> io::Result<bool> {
                    let file = file?;
                    tab.sync_editor(c)?;
                    let WorkspaceFile::Word(doc) = &mut tab.doc else {
                        return Ok(false);
                    };
                    if !doc.replace_inline_picture(p, n, file)? {
                        return Ok(false);
                    }
                    tab.dirty = true;
                    tab.temporary = false;
                    tab.local_edits += 1;
                    Ok(true)
                })();
                s.status = match result {
                    Ok(true) => s
                        .checkpoint(i, c)
                        .map(|()| crate::tr("已替换所选图片").into())
                        .unwrap_or_else(|e| {
                            ui_format!(
                                "图片已替换，草稿写入失败：{e}",
                                "Image replaced, but draft could not be saved: {e}"
                            )
                        }),
                    Ok(false) => crate::tr("图片内容相同").into(),
                    Err(e) => e.to_string(),
                };
                s.focus_document(w, c);
                c.notify();
            });
        })
        .detach();
    }
}
