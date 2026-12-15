//! Form inputs live only in this viewer. The user exports a verified new file.
use super::*;
use std::collections::BTreeMap;
use titora_core::PdfField;

static JOBS: async_lock::Semaphore = async_lock::Semaphore::new(1);
pub(super) struct Form {
    source: PdfDocument,
    fields: Vec<PdfField>,
    inputs: BTreeMap<String, Entity<InputState>>,
    index: usize,
    cancel: Arc<AtomicBool>,
    busy: bool,
}
impl Drop for Form {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed)
    }
}
impl PdfViewer {
    #[cfg(feature = "native-checks")]
    pub(in crate::workspace) fn check_form(&self, c: &App) -> bool {
        self.form
            .as_ref()
            .and_then(|f| f.inputs.get("amount"))
            .is_some_and(|input| input.read(c).value().as_str() == "42,150.75")
    }
    pub(super) fn open_form(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.form.is_some() {
            return;
        }
        let source = self.document.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.form = Some(Form {
            source: source.clone(),
            fields: vec![],
            inputs: BTreeMap::new(),
            index: 0,
            cancel: cancel.clone(),
            busy: true,
        });
        self.message.clear();
        let task = c.background_executor().spawn(async move {
            let _permit = JOBS.acquire().await;
            let result = source.form_fields(|| cancel.load(Ordering::Relaxed));
            (result, cancel)
        });
        c.spawn_in(w, async move |view, c| {
            let (result, cancel) = task.await;
            let _ = view.update_in(c, |v, w, c| {
                let Some(form) = v.form.as_mut().filter(|f| Arc::ptr_eq(&f.cancel, &cancel)) else {
                    return;
                };
                match result {
                    Ok(fields) if form.source.same_revision(&v.document) => {
                        for f in &fields {
                            if f.kind == "text" && !f.locked {
                                form.inputs.entry(f.name.clone()).or_insert_with(|| {
                                    c.new(|c| InputState::new(w, c).default_value(f.value.clone()))
                                });
                            }
                        }
                        let page = fields[0].page;
                        form.fields = fields;
                        form.busy = false;
                        v.show_page(page, c);
                    }
                    Ok(_) => {
                        v.form = None;
                        v.message = ui_format!(
                            "文件已变化，请重新打开表单",
                            "Document changed. Reopen the form."
                        )
                    }
                    Err(e) => {
                        v.form = None;
                        v.message = e.to_string()
                    }
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }
    fn step_form(&mut self, forward: bool, c: &mut Context<Self>) {
        let Some(f) = self.form.as_mut().filter(|f| !f.busy) else {
            return;
        };
        let n = f.fields.len();
        f.index = (f.index + if forward { 1 } else { n - 1 }) % n;
        let page = f.fields[f.index].page;
        self.show_page(page, c);
        c.notify();
    }
    fn choose_field(&mut self, c: &mut Context<Self>) {
        let Some(form) = self.form.as_mut().filter(|f| !f.busy) else {
            return;
        };
        let current = form.fields[form.index].clone();
        if current.locked {
            return;
        }
        for (n, item) in form.fields.iter_mut().enumerate() {
            if !item.locked && item.name == current.name {
                let checked = if current.kind == "radio" {
                    n == form.index
                } else {
                    current.value == "0"
                };
                item.value = if checked { "1" } else { "0" }.into();
            }
        }
        c.notify();
    }
    fn export_form(&mut self, c: &mut Context<Self>) {
        let Some(form) = self
            .form
            .as_mut()
            .filter(|f| !f.busy && f.source.same_revision(&self.document))
        else {
            return;
        };
        let mut fields = form.fields.clone();
        for f in &mut fields {
            if f.kind == "text" && !f.locked {
                let input = form.inputs[&f.name].read(c);
                if input.is_composing() {
                    return;
                }
                f.value = input.value().to_string();
            }
        }
        let doc = form.source.clone();
        let cancel = form.cancel.clone();
        let stem = doc.path().file_stem().unwrap_or_default().to_string_lossy();
        let response = FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_directory(doc.path().parent().unwrap_or(Path::new(".")))
            .set_file_name(ui_format!("{stem}-已填.pdf", "{stem}-filled.pdf"))
            .save_file();
        form.busy = true;
        c.notify();
        dialogs::run(c, response, move |v, path, c| {
            let Some(form) = v.form.as_mut().filter(|f| Arc::ptr_eq(&f.cancel, &cancel)) else {
                return;
            };
            let Some(file) = path.filter(|_| doc.same_revision(&v.document)) else {
                form.busy = false;
                c.notify();
                return;
            };
            let path = file.path().to_path_buf();
            let task = c.background_executor().spawn(async move {
                let _permit = JOBS.acquire().await;
                let result =
                    doc.export_filled_form(&path, &fields, || cancel.load(Ordering::Relaxed));
                (path, result, cancel)
            });
            c.spawn(async move |view, c| {
                let (path, result, cancel) = task.await;
                let _ = view.update(c, |v, c| {
                    let current = v.form.as_mut().filter(|f| Arc::ptr_eq(&f.cancel, &cancel));
                    match result {
                        Ok(()) => {
                            if current.is_some() {
                                v.form = None;
                            }
                            v.message = ui_format!(
                                "已另存表单副本 · {}",
                                "Filled copy saved · {}",
                                path.display()
                            );
                            c.emit(PdfExported(path));
                        }
                        Err(e) => {
                            if let Some(f) = current {
                                f.busy = false;
                                v.message = e.to_string()
                            }
                        }
                    }
                    c.notify();
                });
            })
            .detach();
        });
    }
    pub(super) fn form_panel(&self, c: &Context<Self>) -> Option<Div> {
        let form = self.form.as_ref()?;
        let mut row = div().flex().items_center().flex_wrap().gap_1().child(
            content_tools::button(
                "form-dismiss",
                if form.busy {
                    ui_format!("取消", "Cancel")
                } else {
                    ui_format!("放弃填写", "Discard form")
                },
            )
            .on_click(c.listener(|v, _, _, c| {
                v.form = None;
                c.notify()
            })),
        );
        if form.busy {
            return Some(row.child(ui_format!("正在处理表单…", "Processing form…")));
        }
        if !form.source.same_revision(&self.document) {
            return Some(row.child(ui_format!(
                "原文件已更改，无法按旧字段导出",
                "Document changed. Reopen the form before exporting."
            )));
        }
        let field = &form.fields[form.index];
        row = row
            .child(self.action("field-prev", crate::tr("上一处"), c, |v, c| {
                v.step_form(false, c)
            }))
            .child(format!(
                "{} / {} · p.{} · {}{} {}",
                form.index + 1,
                form.fields.len(),
                field.page,
                field.name,
                if field.required { " *" } else { "" },
                field.option
            ))
            .child(self.action("field-next", crate::tr("下一处"), c, |v, c| {
                v.step_form(true, c)
            }));
        row = if field.locked {
            row.child(format!("{} · {}", crate::tr("只读"), field.value))
        } else if field.kind == "text" {
            row.child(
                div()
                    .w(px(210.))
                    .child(Input::new(&form.inputs[&field.name])),
            )
        } else {
            row.child(self.action(
                "field-choice",
                if field.value == "1" { "☑" } else { "☐" },
                c,
                Self::choose_field,
            ))
        };
        Some(
            row.child(self.action(
                "save-form",
                crate::tr("另存表单副本…"),
                c,
                Self::export_form,
            ))
            .child(ui_format!(
                "仅本次填写，关闭前请另存",
                "Session only. Save a copy before closing."
            )),
        )
    }
}
