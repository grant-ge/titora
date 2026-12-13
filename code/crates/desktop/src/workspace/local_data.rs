#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(super) mod check;
use super::*;
use std::collections::BTreeMap;
use titora_core::{DraftInfo, DraftInventory};

struct Sample {
    recent_bytes: Result<u64, String>,
    drafts: Result<DraftInventory, String>,
}

pub(super) enum Removal {
    Recent(Vec<PathBuf>),
    Draft(DraftInfo),
}
#[derive(Default)]
pub(super) struct LocalData {
    sample: Option<Arc<Sample>>,
    load: Option<Task<()>>,
    restore: Option<Task<()>>,
    pub(super) removal: Option<Removal>,
}

impl LocalData {
    pub(super) fn refresh(&mut self) {
        self.load = None;
        self.sample = None;
    }
}

impl Workspace {
    pub(super) fn clear_search_cache(&mut self, c: &mut Context<Self>) {
        if let Some(index) = self.index() {
            index.clear_markdown_cache();
        }
        c.notify();
    }

    fn sample_local_data(&mut self, c: &mut Context<Self>) {
        if self.local_data.load.is_some() || self.local_data.sample.is_some() {
            return;
        }
        let store = self.store.clone();
        let recent = self.data.join("recent.json");
        let open: BTreeMap<_, _> = self
            .tabs
            .iter()
            .filter_map(|t| Some((t.draft.clone()?, t.doc.path().to_owned())))
            .collect();
        let task = c.background_executor().spawn(async move {
            let recent_bytes = match fs::metadata(recent) {
                Ok(m) => Ok(m.len()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
                Err(e) => Err(e.to_string()),
            };
            let drafts = store
                .ok_or_else(|| crate::tr("恢复目录不可用").to_owned())
                .and_then(|s| s.inventory(&open).map_err(|e| e.to_string()));
            Arc::new(Sample {
                recent_bytes,
                drafts,
            })
        });
        self.local_data.load = Some(c.spawn(async move |ws, c| {
            let sample = task.await;
            let _ = ws.update(c, |s, c| {
                s.local_data.sample = Some(sample);
                c.notify();
            });
        }));
    }

    fn view_local_draft(&mut self, item: DraftInfo, w: &mut Window, c: &mut Context<Self>) {
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.draft.as_ref() == Some(&item.slot))
        {
            self.toggle_preferences(w, c);
            self.select_document(i, w, c);
            self.focus_document(w, c);
            return;
        }
        let Some(store) = self.store.clone() else {
            return;
        };
        let slot = item.slot.clone();
        let task = c
            .background_executor()
            .spawn(async move { store.restore_selected(&item) });
        self.local_data.restore = Some(c.spawn_in(w, async move |ws, c| {
            let result = task.await;
            let _ = ws.update_in(c, |s, w, c| {
                match result {
                    Ok(tab) => {
                        s.toggle_preferences(w, c);
                        if let Some(i) = s.tabs.iter().position(|t| t.draft.as_ref() == Some(&slot))
                        {
                            s.select_document(i, w, c);
                        } else {
                            s.add_tab(tab.document, tab.text, tab.draft, tab.grid, w, c);
                        }
                        s.focus_document(w, c);
                        s.save_session(c);
                    }
                    Err(e) => {
                        s.settings_error = Some(ui_format!(
                            "无法查看草稿 · {e}",
                            "Could not read drafts · {e}"
                        ))
                    }
                }
                c.notify();
            });
        }));
    }

    fn request_removal(&mut self, choice: Removal, w: &mut Window, c: &mut Context<Self>) {
        self.local_data.restore = None;
        self.local_data.removal = Some(choice);
        self.settings_error = None;
        self.settings_scroll.set_offset(Point::default());
        self.settings_rows[0].focus(w);
        c.notify();
    }

    pub(super) fn cancel_local_removal(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let row = match self.local_data.removal.take() {
            Some(Removal::Draft(item)) => self
                .local_data
                .sample
                .as_ref()
                .and_then(|s| s.drafts.as_ref().ok())
                .and_then(|v| v.drafts.iter().position(|d| d.slot == item.slot))
                .map_or(2, |i| 4 + i * 2),
            _ => 0,
        };
        self.settings_rows[row].focus(w);
        c.notify();
    }

    fn apply_local_removal(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(choice) = self.local_data.removal.take() else {
            return;
        };
        let result = match choice {
            Removal::Recent(paths) => {
                if self.recent.paths().eq(paths.iter().map(|p| p.as_path())) {
                    self.recent.clear(&self.data)
                } else {
                    Err(io::Error::other(crate::tr("最近记录已变化，请重新核对")))
                }
            }
            Removal::Draft(item) => {
                let result = self
                    .store
                    .as_ref()
                    .ok_or_else(|| io::Error::other(crate::tr("恢复目录不可用")))
                    .and_then(|store| store.discard_selected(&item));
                if result.is_ok() || item.slot.try_exists().is_ok_and(|exists| !exists) {
                    for tab in self
                        .tabs
                        .iter_mut()
                        .filter(|t| t.draft.as_ref() == Some(&item.slot))
                    {
                        tab.pending = None;
                        if let Some(placeholder) = &mut tab.deferred {
                            placeholder.load = None;
                            placeholder.error = None;
                            tab.dirty = false;
                            tab.generation = tab.generation.wrapping_add(1);
                        }
                        tab.draft = None;
                        tab.recovered_checkpoint = None;
                    }
                    self.save_session(c);
                }
                result
            }
        };
        self.settings_error = result.err().map(|e| e.to_string());
        self.local_data.refresh();
        self.settings_first.focus(w);
        c.notify();
    }

    pub(super) fn local_data_body(
        &mut self,
        mut body: Stateful<Div>,
        stacked: bool,
        c: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.sample_local_data(c);
        let size = crate::settings::control_size(c);
        let row = |label: &'static str| {
            div()
                .min_h(px(44.))
                .py_1()
                .flex()
                .gap_2()
                .when(stacked, |el| el.flex_col())
                .when(!stacked, |el| el.items_center())
                .child(div().w(px(126.)).flex_shrink_0().child(label))
        };
        if let Some(choice) = &self.local_data.removal {
            let (title, detail) = match choice {
                Removal::Recent(paths) => (
                    ui_format!(
                        "清除 {} 条最近打开记录？",
                        "Clear {} recent entries?",
                        paths.len()
                    ),
                    crate::tr("原件、已打开的标签和恢复草稿会保留。").into(),
                ),
                Removal::Draft(item) => (
                    ui_format!(
                        "删除这份恢复草稿（{}）？",
                        "Delete recovery draft for {}?",
                        search_usage::byte_label(item.bytes)
                    ),
                    ui_format!(
                        "{}。删除后将失去这份恢复副本。已打开的编辑内容会保留，继续编辑或退出时选择保留，会生成新草稿。",
                        "{}. This recovery copy will be deleted. Open edits will be kept. Continuing to edit or choosing Keep at exit creates a new draft.",
                        item.original.as_deref().unwrap_or(&item.slot).display()
                    ),
                ),
            };
            return body
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().py_2().child(detail))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            self.keyboard_button(
                                "cancel-local",
                                crate::tr("取消"),
                                c,
                                |s, w, c| s.cancel_local_removal(w, c),
                            )
                            .track_focus(&self.settings_rows[0]),
                        )
                        .child(
                            self.keyboard_button(
                                "confirm-local",
                                crate::tr("确认清除"),
                                c,
                                |s, w, c| s.apply_local_removal(w, c),
                            )
                            .track_focus(&self.settings_rows[1]),
                        ),
                );
        }
        let paths = self.recent.paths().len();
        let sample = self.local_data.sample.clone();
        let size_text = sample.as_ref().map_or_else(
            || crate::tr("正在统计…").to_owned(),
            |s| match &s.recent_bytes {
                Ok(n) => search_usage::byte_label(*n),
                Err(e) => ui_format!("读取失败 · {e}", "Could not read · {e}"),
            },
        );
        body = body.child(
            row(crate::tr("最近打开记录"))
                .child(div().flex_1().child(ui_format!(
                    "{paths} 条 · {size_text} · 用于重开文档",
                    "{paths} entries · {size_text} · used to reopen documents"
                )))
                .when(paths > 0, |el| {
                    el.child(
                        self.keyboard_button(
                            "clear-local-recent",
                            crate::tr("清除记录…"),
                            c,
                            |s, w, c| {
                                s.request_removal(
                                    Removal::Recent(s.recent.paths().map(Path::to_owned).collect()),
                                    w,
                                    c,
                                );
                            },
                        )
                        .track_focus(&self.settings_rows[0]),
                    )
                }),
        );
        let usage = self.index().map(|i| i.markdown_cache_usage());
        let cache = usage.map_or_else(
            || crate::tr("尚未打开文件夹").into(),
            |(n, bytes)| {
                ui_format!(
                    "{n} 个文件版本 · 内存约 {} · 用于重复搜索 Markdown",
                    "{n} file versions · about {} in memory · used for repeated Markdown searches",
                    search_usage::byte_label(bytes as u64)
                )
            },
        );
        body = body.child(
            row(crate::tr("工作区搜索缓存"))
                .child(div().flex_1().child(cache))
                .when(usage.is_some(), |el| {
                    el.child(
                        self.keyboard_button(
                            "clear-local-cache",
                            crate::tr("清除缓存"),
                            c,
                            |s, _, c| {
                                s.clear_search_cache(c);
                            },
                        )
                        .track_focus(&self.settings_rows[1]),
                    )
                }),
        );
        let drafts = sample.as_ref().map(|s| &s.drafts);
        let summary = match drafts {
            None => crate::tr("正在统计…").into(),
            Some(Err(e)) => ui_format!("读取失败 · {e}", "Could not read · {e}"),
            Some(Ok(inv)) => {
                let total = inv.drafts.iter().map(|d| d.bytes).sum::<u64>() + inv.detached_bytes;
                let mut text = ui_format!(
                    "{} 份 · {} · 用于找回未保存的修改",
                    "{} drafts · {} · used to recover unsaved edits",
                    inv.drafts.len(),
                    search_usage::byte_label(total)
                );
                if inv.detached_files > 0 {
                    text.push_str(&ui_format!(
                        "（含 {} 个未关联快照，{}）",
                        " (includes {} unlinked snapshots, {})",
                        inv.detached_files,
                        search_usage::byte_label(inv.detached_bytes)
                    ));
                }
                text
            }
        };
        body = body.child(
            row(crate::tr("恢复草稿"))
                .child(div().flex_1().child(summary))
                .child(
                    self.keyboard_button(
                        "refresh-local",
                        crate::tr("刷新占用"),
                        c,
                        |s, _, c| {
                            s.local_data.refresh();
                            c.notify();
                        },
                    )
                    .track_focus(&self.settings_rows[2]),
                ),
        );
        if let Some(Ok(inv)) = drafts {
            self.settings_rows
                .resize_with((3 + 2 * inv.drafts.len()).max(5), || c.focus_handle());
            for (i, item) in inv.drafts.iter().enumerate() {
                let open = item.clone();
                let remove = item.clone();
                let path = item.original.as_deref().unwrap_or(&item.slot);
                let state = if self
                    .tabs
                    .iter()
                    .any(|t| t.draft.as_ref() == Some(&item.slot))
                {
                    crate::tr("编辑中")
                } else {
                    crate::tr("恢复副本")
                };
                let label = if item.original.is_some() {
                    path.display().to_string()
                } else {
                    ui_format!(
                        "原路径无法读取 · {}",
                        "Original path unavailable · {}",
                        name(&item.slot)
                    )
                };
                let age = item.modified.elapsed().unwrap_or_default().as_secs() / 60;
                let age = if age == 0 {
                    crate::tr("刚刚记录").to_owned()
                } else {
                    ui_format!("{age} 分钟前记录", "Saved {age} min ago")
                };
                let info = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(label)
                    .child(
                        div()
                            .text_size(px(size - 1.))
                            .text_color(c.theme().muted_foreground)
                            .child(format!(
                                "{state} · {age} · {}",
                                search_usage::byte_label(item.bytes)
                            )),
                    );
                body = body.child(
                    div()
                        .border_t_1()
                        .border_color(c.theme().border)
                        .py_2()
                        .flex()
                        .gap_2()
                        .when(stacked, |el| el.flex_col())
                        .when(!stacked, |el| el.items_center())
                        .child(info)
                        .child(
                            div()
                                .flex()
                                .gap_1()
                                .child(
                                    self.keyboard_button(
                                        ("view-local", i),
                                        crate::tr("查看"),
                                        c,
                                        move |s, w, c| s.view_local_draft(open.clone(), w, c),
                                    )
                                    .track_focus(&self.settings_rows[3 + i * 2]),
                                )
                                .child(
                                    self.keyboard_button(
                                        ("discard-local", i),
                                        crate::tr("删除草稿…"),
                                        c,
                                        move |s, w, c| {
                                            s.request_removal(Removal::Draft(remove.clone()), w, c)
                                        },
                                    )
                                    .track_focus(&self.settings_rows[4 + i * 2]),
                                ),
                        ),
                );
            }
        }
        body
    }
}
