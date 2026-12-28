use super::*;
use std::sync::Mutex;
use titora_core::DiskWatch;
pub(super) type Watcher = Arc<Mutex<DiskWatch>>;

impl Workspace {
    pub(super) fn monitor_files(c: &mut Context<Self>) {
        let executor = c.background_executor().clone();
        c.spawn(async move |view, c| {
            loop {
                let Ok(watches) = view.update(c, |s, c| {
                    let mut changed = false;
                    let mut expansion_changed = false;
                    for folder in &mut s.folders {
                        changed |= folder.refresh(&mut expansion_changed);
                    }
                    if expansion_changed {
                        s.save_session(c);
                    }
                    if changed {
                        c.notify();
                    }
                    s.tabs
                        .iter()
                        .filter(|t| t.deferred.is_none())
                        .map(|t| Arc::downgrade(&t.watch))
                        .collect::<Vec<_>>()
                }) else {
                    break;
                };
                let (plugins_changed, reports) = executor
                    .spawn(async move {
                        let plugins_changed = titora_core::plugins::refresh();
                        let reports = watches
                            .into_iter()
                            .filter_map(|weak| {
                                let watch = weak.upgrade()?;
                                let report = watch.lock().unwrap_or_else(|e| e.into_inner()).poll();
                                Some((weak, report))
                            })
                            .collect::<Vec<_>>();
                        (plugins_changed, reports)
                    })
                    .await;
                if view
                    .update(c, |s, c| {
                        match plugins_changed {
                            Ok(true) => c.notify(),
                            Err(e) => {
                                s.status = e.to_string();
                                c.notify();
                            }
                            _ => {}
                        }
                        // Weak references keep the allocation address unique without
                        // holding other files open while a slow volume is polled.
                        let live: HashMap<_, _> = s
                            .tabs
                            .iter()
                            .enumerate()
                            .map(|(i, t)| (Arc::as_ptr(&t.watch), i))
                            .collect();
                        for (watch, report) in reports {
                            if let Some(&i) = live.get(&watch.as_ptr())
                                && s.tabs
                                    .get(i)
                                    .is_some_and(|t| Arc::as_ptr(&t.watch) == watch.as_ptr())
                            {
                                s.observe_disk(i, report, c);
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
                executor.timer(Duration::from_millis(750)).await;
            }
        })
        .detach();
    }
    pub(super) fn clear_disk_preview(&mut self, i: usize) {
        if self
            .disk_preview
            .as_ref()
            .is_some_and(|(w, _)| Arc::ptr_eq(w, &self.tabs[i].watch))
        {
            self.disk_preview = None;
        }
    }
    fn observe_disk(&mut self, i: usize, report: DiskReport, c: &mut Context<Self>) {
        let path = self.tabs[i].doc.path();
        let destination = &report.location;
        let local_move = path.parent() == destination.parent()
            || self.owner(path).is_some() && self.owner(destination).is_some();
        if report.moved() && local_move && !self.tabs.iter().any(|t| t.doc.path() == destination) {
            if self
                .adopt_tab_move(i, c, |doc| doc.follow_move(&report))
                .is_ok()
            {
                self.tabs[i].external = (report.content != DiskContent::Current).then_some(report);
                return;
            }
        }
        let notice = (report.moved() || report.content != DiskContent::Current).then_some(report);
        if self.tabs[i].external != notice {
            if notice.is_none() {
                self.clear_disk_preview(i);
            }
            self.tabs[i].external = notice;
            c.notify();
        }
    }
    fn adopt_tab_move(
        &mut self,
        i: usize,
        c: &mut Context<Self>,
        apply: impl FnOnce(&mut WorkspaceFile) -> io::Result<()>,
    ) -> io::Result<()> {
        let tab = &mut self.tabs[i];
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let (WorkspaceFile::Pdf(doc), Some(pdf)) = (&mut tab.doc, &tab.pdf) {
            *doc = pdf.view.read(c).document.clone();
        }
        let old = tab.doc.path().to_owned();
        apply(&mut tab.doc)?;
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let WorkspaceFile::Pdf(doc) = &tab.doc {
            for pdf in tab.pdf.iter().chain(tab.pdf_peer.iter()) {
                pdf.view.update(c, |v, c| {
                    v.document = doc.clone();
                    c.notify();
                });
            }
        }
        tab.advance_document();
        tab.external = None;
        let new = tab.doc.path().to_owned();
        self.recent_moved(&old, &new, c);
        for place in self.history.iter_mut().chain(&mut self.recently_closed) {
            if place.path == old {
                place.path.clone_from(&new);
            }
        }
        if self.active == Some(i) {
            self.reveal_document(&new, c);
            self.prune_folders();
        }

        self.clear_disk_preview(i);
        self.status = ui_format!(
            "文档已移至 {}",
            "Document moved to {}",
            self.tabs[i].doc.path().display()
        );
        if let Err(e) = self.checkpoint(i, c) {
            self.status = ui_format!(
                "已跟随移动，草稿更新失败：{e}",
                "Document moved, but the draft could not be updated: {e}"
            );
        }
        self.save_session(c);
        c.notify();
        Ok(())
    }
    pub(super) fn follow_tree_move(&mut self, old: &Path, new: &Path, c: &mut Context<Self>) {
        if old == new {
            return;
        }
        self.recent_moved(old, new, c);
        for i in 0..self.tabs.len() {
            let Ok(relative) = self.tabs[i].doc.path().strip_prefix(old) else {
                continue;
            };
            let dest = if relative.as_os_str().is_empty() {
                new.to_owned()
            } else {
                new.join(relative)
            };
            let watch = self.tabs[i].watch.clone();
            if let Err(e) = self.adopt_tab_move(i, c, |doc| {
                doc.follow_workspace_move(&watch.lock().unwrap(), &dest)
            }) {
                self.status = ui_format!(
                    "条目已移动，标签仍保留原路径：{e}",
                    "Item moved. This tab still uses its original path: {e}"
                );
            }
        }
    }
    pub(super) fn external_panel(&self, i: usize, c: &Context<Self>) -> Option<Div> {
        let t = &self.tabs[i];
        let report = t.external.as_ref()?;
        let message = if report.moved() {
            ui_format!(
                "文件已移至 {}",
                "File moved to {}",
                report.location.display()
            )
        } else {
            match &report.content {
                DiskContent::Current => return None,
                DiskContent::Modified => {
                    if t.dirty {
                        crate::tr("磁盘文件已更新 · 本地修改已保留").into()
                    } else {
                        crate::tr("磁盘文件已更新").into()
                    }
                }
                DiskContent::Missing => crate::tr("原文件已移除 · 当前标签仍可另存").into(),
                DiskContent::Unavailable(e) => ui_format!(
                    "无法读取磁盘版本 · {e}",
                    "Could not read disk version · {e}"
                ),
            }
        };
        let mut panel = div()
            .px_3()
            .py_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.theme().border)
            .child(message);
        if matches!(report.content, DiskContent::Current | DiskContent::Modified) {
            let comparing = self
                .disk_preview
                .as_ref()
                .is_some_and(|(w, _)| Arc::ptr_eq(w, &t.watch));
            panel = panel.child(self.button(
                "external-compare",
                if comparing {
                    crate::tr("关闭磁盘对照")
                } else {
                    crate::tr("查看磁盘版本")
                },
                c,
                move |s, w, c| {
                    if comparing {
                        s.clear_disk_preview(i);
                        c.notify();
                    } else {
                        s.load_disk(i, false, w, c);
                    }
                },
            ));
            if t.doc.path() == report.location {
                panel = panel.child(self.button(
                    "external-reload",
                    crate::tr("重新载入"),
                    c,
                    move |s, w, c| s.load_disk(i, true, w, c),
                ));
            }
        }
        Some(panel.when(!t.read_only_source(), |panel| {
            panel.child(self.button(
                "external-save-copy",
                crate::tr("另存本地副本"),
                c,
                |s, _, c| s.save(true, c),
            ))
        }))
    }
    fn load_disk(&mut self, i: usize, replace: bool, w: &mut Window, c: &mut Context<Self>) {
        let tab = &mut self.tabs[i];
        if replace && let Err(err) = tab.check_formula_entry(c) {
            self.status = err.to_string();
            c.notify();
            return;
        }
        if replace && tab.dirty {
            let id = tab.editor.entity_id();
            let edits = tab.local_edits;
            let response = self
                .message_dialog
                .clone()
                .set_title(crate::tr("重新载入磁盘版本"))
                .set_description(ui_format!(
                    "将用磁盘版本替换 {} 的未保存修改。",
                    "Replace unsaved edits to {} with the disk version?",
                    name(tab.doc.path())
                ))
                .set_buttons(MessageButtons::OkCancel)
                .show();
            dialogs::run_in(w, c, response, move |s, choice, w, c| {
                if choice != MessageDialogResult::Ok {
                    return;
                }
                let Some(i) = s.tab_index(id) else { return };
                if s.tabs[i].local_edits == edits {
                    s.load_disk_confirmed(i, replace, w, c);
                } else {
                    s.status = crate::tr("文档已继续编辑，请重新确认载入磁盘版本").into();
                    c.notify();
                }
            });
        } else {
            self.load_disk_confirmed(i, replace, w, c);
        }
    }

    fn load_disk_confirmed(
        &mut self,
        i: usize,
        replace: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let tab = &mut self.tabs[i];
        tab.disk_request += 1;
        let request = tab.disk_request;
        let edits = tab.local_edits;
        let owner = tab.watch.clone();
        let path = tab
            .external
            .as_ref()
            .map(|r| r.location.clone())
            .unwrap_or_else(|| tab.doc.path().into());
        self.status = ui_format!(
            "正在读取磁盘版本 · {}",
            "Reading disk version · {}",
            name(&path)
        );
        c.notify();
        let task = c
            .background_executor()
            .spawn(async move { WorkspaceFile::open(&path) });
        c.spawn_in(w, async move |view, c| {
            let result = task.await;
            let _ = view.update_in(c, |s, w, c| {
                let Some(i) = s
                    .tabs
                    .iter()
                    .position(|t| Arc::ptr_eq(&owner, &t.watch) && t.disk_request == request)
                else {
                    return;
                };
                if replace
                    && (s.tabs[i].check_formula_entry(c).is_err()
                        || s.tabs[i].local_edits != edits
                        || s.tabs[i]
                            .editor
                            .update(c, |input, c| input.marked_text_range(w, c).is_some()))
                {
                    s.status = crate::tr("读取期间已有新的编辑，已保留本地版本").into();
                    c.notify();
                    return;
                }
                let (doc, text) = match result {
                    Ok(pair) => pair,
                    Err(e) => {
                        s.status =
                            ui_format!("磁盘版本读取失败：{e}", "Could not read disk version: {e}");
                        c.notify();
                        return;
                    }
                };
                let old = &s.tabs[i];
                let grid = old.grid.as_ref().and_then(|g| g.bookmark(&old.doc));
                let mut fresh = Self::make_tab(&s.data, doc, text, None, grid, w, c);
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                if let (Some(previous), Some(next)) = (&old.pdf, &mut fresh.pdf) {
                    next.page = next.view.update(c, |v, c| {
                        v.page = previous.page.min(v.document.page_count());
                        c.notify();
                        v.page
                    });
                }
                if replace {
                    if let Some(p) = old.paragraph
                        && let WorkspaceFile::Word(doc) = &fresh.doc
                        && doc.read_only_reason().is_none()
                        && (doc.paragraphs().get(p).is_some_and(|p| p.editable())
                            || doc.can_style(p))
                    {
                        (fresh.editor, fresh._changes) = Self::paragraph_editor(doc, p, w, c);
                        fresh.paragraph = Some(p);
                    }
                    if let Some(draft) = &old.draft
                        && let Err(e) = DraftStore::remove(draft)
                    {
                        s.status = ui_format!(
                            "草稿无法清理，已保留本地版本：{e}",
                            "Could not remove the draft. Local version kept: {e}"
                        );
                        c.notify();
                        return;
                    }
                    let shared = old.has_peer();
                    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                    let pdf_views = old.pdf_views(c);
                    let peer_mark = old
                        .source_peer
                        .as_ref()
                        .and_then(|p| Tab::source_bookmark(p.editor.read(c), p.paragraph));
                    let peer_grid = old
                        .source_peer
                        .as_ref()
                        .and_then(|p| p.grid.as_ref())
                        .and_then(|g| g.bookmark(&old.doc));
                    s.clear_disk_preview(i);
                    s.tabs[i] = fresh;
                    if shared {
                        s.attach_source_peer(i, peer_mark, peer_grid, w, c);
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        if let Some(marks) = pdf_views {
                            s.tabs[i].restore_pdf_views(marks, c);
                        }
                    }
                    s.save_session(c);
                    s.status = crate::tr("已重新载入磁盘版本").into();
                } else {
                    s.disk_preview = Some((owner, fresh));
                    s.status = crate::tr("已打开只读磁盘快照").into();
                }
                c.notify();
            });
        })
        .detach();
    }
}
