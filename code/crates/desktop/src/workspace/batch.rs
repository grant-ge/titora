use super::*;
use gpui_component::button::Button;
use std::sync::mpsc::{self, Sender, TryRecvError};
use titora_core::batch::{
    self, BatchRevision, Collision, Entry, Inventory, Progress, Request, ReviewChoice, Route,
};

#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod native_check;
#[cfg(feature = "native-checks")]
mod word_markdown_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use native_check::BatchCheck;
#[cfg(feature = "native-checks")]
pub(crate) use word_markdown_check::WordMarkdownCheck;

const PAGE: usize = 16;
pub(super) struct Batch {
    scope: PathBuf,
    output: Option<PathBuf>,
    retry_sources: HashMap<PathBuf, Request>,
    retry_protected: std::collections::BTreeSet<PathBuf>,
    requests: Vec<Request>,
    entries: Vec<Entry>,
    issues: Vec<String>,
    rows: Vec<Option<Progress>>,
    review: Option<(
        PathBuf,
        SharedString,
        Option<ReviewChoice>,
        Sender<ReviewChoice>,
    )>,
    token: Arc<AtomicBool>,
    loading: bool,
    pub(super) running: bool,
    finished: bool,
    pub(super) visible: bool,
    use_editor: bool,
    page: usize,
}
impl Batch {
    pub(super) fn stop(&self) {
        self.token.store(true, Ordering::Relaxed);
    }
    fn retryable(&self, i: usize) -> bool {
        matches!(
            self.rows.get(i),
            Some(Some(Progress::Failed(_) | Progress::Cancelled))
        )
    }

    fn new(scope: PathBuf) -> Self {
        Self {
            scope,
            output: None,
            retry_sources: HashMap::new(),
            retry_protected: Default::default(),
            requests: vec![],
            entries: vec![],
            issues: vec![],
            rows: vec![],
            review: None,
            token: Arc::new(AtomicBool::new(false)),
            loading: false,
            running: false,
            finished: false,
            visible: true,
            use_editor: true,
            page: 0,
        }
    }
}
enum Event {
    Row(usize, Progress),
    Review(PathBuf, String, Option<ReviewChoice>, Sender<ReviewChoice>),
}
impl Workspace {
    pub(super) fn show_batch(&mut self, c: &mut Context<Self>) {
        if let Some(b) = &mut self.batch
            && (!b.visible || b.running)
        {
            b.visible = true;
            c.notify();
            return;
        }
        if let Some(scope) = self.tree().map(|t| t.root.clone()) {
            self.begin_batch(scope, c);
        } else {
            let response = FileDialog::new()
                .set_title(crate::tr("选择待转换目录"))
                .pick_folder();
            dialogs::run(c, response, |s, scope, c| {
                if let Some(scope) = scope {
                    s.begin_batch(scope.path().into(), c);
                }
            });
        }
    }

    pub(super) fn begin_batch(&mut self, scope: PathBuf, c: &mut Context<Self>) {
        if let Some(b) = &mut self.batch {
            if b.running {
                b.visible = true;
                c.notify();
                return;
            }
            b.token.store(true, Ordering::Relaxed);
        }
        self.batch = Some(Batch::new(scope));
        self.refresh_batch(true, c);
    }
    fn retry_batch(&mut self, only: Option<usize>, c: &mut Context<Self>) {
        let Some(b) = &mut self.batch else { return };
        if !b.finished {
            return;
        }
        let retry: Vec<_> = b
            .requests
            .iter()
            .enumerate()
            .filter(|(i, _)| only.is_none_or(|row| row == *i) && b.retryable(*i))
            .map(|(_, req)| req.clone())
            .collect();
        if retry.is_empty() {
            return;
        }
        b.retry_sources.extend(
            b.requests
                .iter()
                .cloned()
                .map(|req| (req.source.clone(), req)),
        );
        for (entry, state) in b.entries.iter().zip(&b.rows) {
            if matches!(state, Some(Progress::Written(_))) {
                b.retry_protected.insert(entry.target().to_owned());
                b.retry_protected.extend(entry.media().map(Path::to_owned));
            }
        }
        b.requests = retry;
        b.page = 0;
        self.refresh_batch(false, c);
    }

    fn refresh_batch(&mut self, scan: bool, c: &mut Context<Self>) {
        let mut protected = self
            .tabs
            .iter()
            .map(|t| t.doc.path().to_owned())
            .collect::<Vec<_>>();
        let Some(b) = &mut self.batch else { return };
        if b.running {
            return;
        }
        let mut previous = Vec::new();
        if scan {
            previous.extend(b.retry_sources.values().cloned());
        } else {
            protected.extend(b.retry_sources.keys().cloned());
            protected.extend(b.retry_protected.iter().cloned());
        }
        previous.extend(b.requests.iter().cloned());
        b.token.store(true, Ordering::Relaxed);
        let token = Arc::new(AtomicBool::new(false));
        b.token = token.clone();
        b.loading = true;
        b.finished = false;
        b.entries.clear();
        b.rows.clear();
        let (scope, output) = (b.scope.clone(), b.output.clone());
        let issues = b.issues.clone();
        let check = token.clone();
        let task = c.background_executor().spawn(async move {
            let cancel = || check.load(Ordering::Relaxed);
            let mut inventory = if scan && scope.is_dir() {
                Inventory::scan(&scope, output.as_deref(), cancel)?
            } else if scan {
                Inventory {
                    inputs: Request::new(scope).into_iter().collect(),
                    issues: vec![],
                }
            } else {
                Inventory {
                    inputs: previous.clone(),
                    issues,
                }
            };
            if scan {
                let mut old = previous
                    .into_iter()
                    .map(|r| (r.source.clone(), r))
                    .collect::<HashMap<_, _>>();
                for r in &mut inventory.inputs {
                    if let Some(saved) = old.remove(&r.source) {
                        *r = saved;
                    }
                }
            }
            let entries = batch::preview(&inventory.inputs, output.as_deref(), &protected, cancel)?;
            Ok::<_, io::Error>((inventory, entries))
        });
        c.spawn(async move |view, c| {
            let result = task.await;
            let _ = view.update(c, |s, c| {
                let Some(b) = &mut s.batch else { return };
                if !Arc::ptr_eq(&token, &b.token) {
                    return;
                }
                b.loading = false;
                match result {
                    Ok((inventory, entries)) => {
                        if scan {
                            b.retry_sources.clear();
                            b.retry_protected.clear();
                        }
                        b.requests = inventory.inputs;
                        b.issues = inventory.issues;
                        b.entries = entries;
                        b.page = b.page.min(b.entries.len().saturating_sub(1) / PAGE);
                    }
                    Err(e) => b.issues = vec![e.to_string()],
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }
    fn run_batch(&mut self, c: &mut Context<Self>) {
        let Some(b) = &mut self.batch else { return };
        if b.loading || b.running || b.finished || b.entries.iter().all(|e| e.skipped) {
            return;
        }
        let count = b.entries.iter().filter(|e| e.replaces()).count();
        if count > 0 {
            let owner = b.token.clone();
            let response = self
                .message_dialog
                .clone()
                .set_title(crate::tr("确认覆盖已有文件"))
                .set_description(ui_format!(
                    "将替换预览中标记为覆盖的 {count} 个文件。",
                    "This will replace the {count} files marked for replacement in the preview."
                ))
                .set_buttons(MessageButtons::OkCancel)
                .show();
            dialogs::run(c, response, move |s, choice, c| {
                if choice == MessageDialogResult::Ok
                    && s.batch
                        .as_ref()
                        .is_some_and(|b| Arc::ptr_eq(&owner, &b.token))
                {
                    s.run_batch_confirmed(c);
                }
            });
            return;
        }
        self.run_batch_confirmed(c);
    }

    fn run_batch_confirmed(&mut self, c: &mut Context<Self>) {
        let Some(b) = &mut self.batch else { return };
        if b.loading || b.running || b.finished || b.entries.iter().all(|e| e.skipped) {
            return;
        }
        let entries = b.entries.clone();
        let mut revisions = HashMap::new();
        for e in entries.iter().filter(|e| !e.skipped) {
            if self.tabs.iter().any(|t| t.doc.path() == e.target()) {
                revisions.insert(
                    e.source().into(),
                    Err(io::Error::other(crate::tr(
                        "目标已在标签中打开，请重新预览",
                    ))),
                );
                continue;
            }
            if b.use_editor
                && let Some(tab) = self.tabs.iter_mut().find(|t| t.doc.path() == e.source())
            {
                let snapshot = tab.sync_editor(c).and_then(|_| {
                    let text = if matches!(&tab.doc, WorkspaceFile::Markdown(_)) {
                        tab.editor.read(c).committed_value().to_string()
                    } else {
                        String::new()
                    };
                    BatchRevision::capture(
                        &tab.doc,
                        &text,
                        tab.grid.as_ref().map(|g| g.sheet),
                        e.route(),
                    )
                });
                revisions.insert(e.source().into(), snapshot);
            }
        }
        b.running = true;
        b.rows = vec![None; entries.len()];
        let token = b.token.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = token.clone();
        let executor = c.background_executor().clone();
        let worker = executor.spawn(async move {
            batch::execute_with_review(
                &entries,
                revisions,
                || cancel.load(Ordering::Relaxed),
                |i, p| {
                    let _ = tx.send(Event::Row(i, p));
                },
                |e, review| {
                    let (reply, answer) = mpsc::channel();
                    if tx
                        .send(Event::Review(
                            e.source().into(),
                            review.notes.clone(),
                            review.alternate_choice(),
                            reply,
                        ))
                        .is_err()
                    {
                        return ReviewChoice::Skip;
                    }
                    while !cancel.load(Ordering::Relaxed) {
                        match answer.recv_timeout(Duration::from_millis(100)) {
                            Ok(v) => return v,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            _ => {}
                        }
                    }
                    ReviewChoice::Skip
                },
            );
        });
        c.spawn(async move |view, c| {
            loop {
                let mut events = Vec::new();
                let disconnected = loop {
                    match rx.try_recv() {
                        Ok(e) => events.push(e),
                        Err(e) => break e == TryRecvError::Disconnected,
                    }
                };
                if !events.is_empty() || disconnected {
                    if view
                        .update(c, |s, c| s.batch_events(events, disconnected, c))
                        .is_err()
                    {
                        token.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                if disconnected {
                    break;
                }
                executor.timer(Duration::from_millis(65)).await;
            }
            worker.await;
        })
        .detach();
        c.notify();
    }
    fn batch_events(&mut self, events: Vec<Event>, done: bool, c: &mut Context<Self>) {
        let Some(b) = &mut self.batch else { return };
        let mut parents = std::collections::BTreeSet::new();
        for event in events {
            match event {
                Event::Review(path, notes, alternate, reply) => {
                    if !b.token.load(Ordering::Relaxed) {
                        self.status = ui_format!(
                            "等待核对转换内容 · {}",
                            "Waiting for review · {}",
                            name(&path)
                        );
                        b.visible = true;
                        b.review = Some((path, notes.into(), alternate, reply));
                    }
                }
                Event::Row(i, state) => {
                    if state == Progress::Started {
                        self.status = ui_format!(
                            "批量转换 {}/{} · {}",
                            "Converting {}/{} · {}",
                            i + 1,
                            b.entries.len(),
                            name(b.entries[i].source())
                        );
                    }
                    if matches!(&state, Progress::Written(_)) {
                        let path = b.entries[i].target();
                        for folder in &self.folders {
                            folder.index_file(path);
                        }
                        if let Some(parent) = path.parent() {
                            parents.insert(parent.to_owned());
                        }
                    }
                    b.rows[i] = Some(state);
                }
            }
        }
        for folder in &mut self.folders {
            let tree = &mut folder.tree;
            for parent in &parents {
                if let Err(e) = tree.refresh_directory(&parent) {
                    b.issues.push(ui_format!(
                        "目录刷新失败：{e}",
                        "Could not refresh the folder: {e}"
                    ));
                }
            }
        }
        if done {
            b.review = None;
            b.running = false;
            b.finished = true;
            let written = b
                .rows
                .iter()
                .filter(|r| matches!(r, Some(Progress::Written(_))))
                .count();
            let mut summary = vec![ui_format!("已导出 {written} 项", "{written} exported")];
            let counts = b
                .rows
                .iter()
                .flatten()
                .fold([0usize; 3], |mut counts, state| {
                    match state {
                        Progress::Failed(_) => counts[0] += 1,
                        Progress::Skipped(_) => counts[1] += 1,
                        Progress::Cancelled => counts[2] += 1,
                        _ => {}
                    }
                    counts
                });
            for (label, count) in [crate::tr("失败"), crate::tr("跳过"), crate::tr("取消")]
                .into_iter()
                .zip(counts)
            {
                if count > 0 {
                    summary.push(ui_format!("{label} {count} 项", "{label}: {count}"));
                }
            }
            self.status = ui_format!(
                "批量转换结束 · {}",
                "Batch conversion finished · {}",
                summary.join("，")
            );
        }
        c.notify();
    }
}
impl Workspace {
    fn answer_batch_review(&mut self, accept: bool, c: &mut Context<Self>) {
        self.choose_batch_review(
            if accept {
                ReviewChoice::Publish
            } else {
                ReviewChoice::Skip
            },
            c,
        );
    }
    fn choose_batch_review(&mut self, choice: ReviewChoice, c: &mut Context<Self>) {
        if let Some((_, _, _, reply)) = self.batch.as_mut().and_then(|b| b.review.take()) {
            let _ = reply.send(choice);
        }
        c.notify();
    }

    pub(super) fn batch_panel(&self, c: &Context<Self>) -> Div {
        let b = self.batch.as_ref().expect("visible batch");
        let locked = b.loading || b.running || b.finished;
        let mut controls = div().flex().flex_wrap().items_center().gap_2().child(
            div().font_weight(FontWeight::SEMIBOLD).child(ui_format!(
                "批量转换 · {}",
                "Batch Convert · {}",
                name(&b.scope)
            )),
        );
        if !b.running {
            controls = controls.child(
                self.button(
                    "batch-folder",
                    b.output
                        .as_ref()
                        .map(|p| ui_format!("输出到 {}", "Output to {}", p.display()))
                        .unwrap_or_else(|| crate::tr("输出到源文件旁").into()),
                    c,
                    |s, _, c| {
                        let Some(batch) = &s.batch else { return };
                        let owner = batch.token.clone();
                        let response = FileDialog::new()
                            .set_title(crate::tr("选择集中输出目录"))
                            .pick_folder();
                        dialogs::run(c, response, move |s, folder, c| {
                            let Some(folder) = folder else { return };
                            let Some(b) = &mut s.batch else { return };
                            if b.running || !Arc::ptr_eq(&owner, &b.token) {
                                return;
                            }
                            b.output = Some(folder.path().into());
                            let scan = b.retry_sources.is_empty();
                            s.refresh_batch(scan, c);
                        });
                    },
                ),
            );
            if b.output.is_some() {
                controls = controls.child(self.button(
                    "batch-beside",
                    crate::tr("改为源文件旁"),
                    c,
                    |s, _, c| {
                        let b = s.batch.as_mut().unwrap();
                        b.output = None;
                        let scan = b.retry_sources.is_empty();
                        s.refresh_batch(scan, c);
                    },
                ));
            }
            if !b.finished {
                controls = controls.child(self.button(
                    "batch-version",
                    if b.use_editor {
                        crate::tr("已打开文件用编辑版本")
                    } else {
                        crate::tr("全部用磁盘版本")
                    },
                    c,
                    |s, _, c| {
                        let b = s.batch.as_mut().unwrap();
                        b.use_editor = !b.use_editor;
                        c.notify();
                    },
                ));
            }
        }
        if !locked && !b.requests.is_empty() {
            let all = b.requests.iter().all(|r| r.enabled);
            controls = controls.child(self.button(
                "batch-select-all",
                if all {
                    crate::tr("清除选择")
                } else {
                    crate::tr("全选")
                },
                c,
                move |s, _, c| {
                    for r in &mut s.batch.as_mut().unwrap().requests {
                        r.enabled = !all;
                    }
                    s.refresh_batch(false, c);
                },
            ));
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            {
                controls = controls.child(self.button(
                    "batch-all-pdf",
                    crate::tr("所选文档转 PDF"),
                    c,
                    |s, _, c| {
                        for r in &mut s.batch.as_mut().unwrap().requests {
                            if r.enabled
                                && let Some(pdf) = Route::choices(&r.source)
                                    .iter()
                                    .find(|v| v.extension() == "pdf")
                            {
                                r.route = *pdf;
                            }
                        }
                        s.refresh_batch(false, c);
                    },
                ));
            }
        }
        if b.running {
            controls = controls.child(self.button(
                "batch-stop",
                crate::tr("取消剩余任务"),
                c,
                |s, _, c| {
                    s.batch
                        .as_ref()
                        .unwrap()
                        .token
                        .store(true, Ordering::Relaxed);
                    s.status = crate::tr("正在取消批量转换…").into();
                    c.notify();
                },
            ));
        } else if b.finished {
            if (0..b.rows.len())
                .filter(|&i| b.retryable(i))
                .take(2)
                .count()
                == 2
            {
                controls = controls.child(self.button(
                    "batch-retry",
                    crate::tr("重试失败及取消项"),
                    c,
                    |s, _, c| s.retry_batch(None, c),
                ));
            }
            controls = controls.child(self.button(
                "batch-run-again",
                crate::tr("重新预览"),
                c,
                |s, _, c| s.refresh_batch(true, c),
            ));
        } else if !b.loading && b.entries.iter().any(|e| !e.skipped) {
            controls = controls.child(self.button(
                "batch-start",
                crate::tr("开始转换"),
                c,
                |s, _, c| s.run_batch(c),
            ));
        }
        controls = controls.child(self.button("batch-hide", crate::tr("收起"), c, |s, _, c| {
            s.batch.as_mut().unwrap().visible = false;
            c.notify();
        }));
        let mut list = div()
            .id("batch-list")
            .max_h(px(245.))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if b.loading {
            list = list.child(crate::tr("正在读取目录和目标文件…"));
        } else if b.entries.is_empty() {
            list = list.child(crate::tr("此范围内没有可转换的文件"));
        }
        for issue in &b.issues {
            list = list.child(div().child(issue.clone()));
        }
        for (i, e) in b.entries.iter().enumerate().skip(b.page * PAGE).take(PAGE) {
            let req = &b.requests[i];
            let source = e
                .source()
                .strip_prefix(&b.scope)
                .ok()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(e.source());
            let mut row = div()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(c.theme().border);
            if !locked {
                row = row.child(self.button(
                    ("batch-select", i),
                    if req.enabled { "☑" } else { "☐" },
                    c,
                    move |s, _, c| {
                        let req = &mut s.batch.as_mut().unwrap().requests[i];
                        req.enabled = !req.enabled;
                        s.refresh_batch(false, c);
                    },
                ));
            }
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(source.display().to_string())
                    .child(
                        div()
                            .text_size(px(f32::from(self.settings.interface.size) - 1.))
                            .child(e.target().display().to_string()),
                    ),
            );
            if !locked {
                row = row
                    .child(self.button(
                        ("batch-route", i),
                        e.route().extension().to_uppercase(),
                        c,
                        move |s, _, c| {
                            let r = &mut s.batch.as_mut().unwrap().requests[i];
                            let choices = Route::choices(&r.source);
                            if let Some(index) = choices.iter().position(|x| *x == r.route) {
                                r.route = choices[(index + 1) % choices.len()];
                            }
                            s.refresh_batch(false, c);
                        },
                    ))
                    .child(self.button(
                        ("batch-conflict", i),
                        match req.collision {
                            Collision::Rename => crate::tr("重名改名"),
                            Collision::Skip => crate::tr("重名跳过"),
                            Collision::Replace => crate::tr("重名覆盖"),
                        },
                        c,
                        move |s, _, c| {
                            let r = &mut s.batch.as_mut().unwrap().requests[i];
                            r.collision = match r.collision {
                                Collision::Rename => Collision::Skip,
                                Collision::Skip => Collision::Replace,
                                Collision::Replace => Collision::Rename,
                            };
                            s.refresh_batch(false, c);
                        },
                    ));
            }
            let detail = match b.rows.get(i).and_then(Option::as_ref) {
                Some(Progress::Started) => crate::tr("正在转换").into(),
                Some(Progress::Written(note)) => ui_format!("已导出 {note}", "Exported {note}"),
                Some(Progress::Failed(msg)) => ui_format!("失败 · {msg}", "Failed · {msg}"),
                Some(Progress::Skipped(msg)) => ui_format!("跳过 · {msg}", "Skipped · {msg}"),
                Some(Progress::Cancelled) => crate::tr("已取消").into(),
                None => {
                    let tab = self
                        .tabs
                        .iter()
                        .find(|t| t.doc.path() == e.source())
                        .filter(|_| b.use_editor);
                    let version = match tab {
                        Some(t) if t.dirty => crate::tr("未保存的编辑版本"),
                        Some(_) => crate::tr("打开的版本"),
                        None => crate::tr("磁盘版本"),
                    };
                    let options = match e.route() {
                        Route::SheetCsv | Route::SheetPdf => {
                            let sheet = tab
                                .and_then(|t| {
                                    if let (WorkspaceFile::Excel(w), Some(g)) = (&t.doc, &t.grid) {
                                        w.sheets().get(g.sheet).map(|s| s.name.as_str())
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(crate::tr("首张可见表"));
                            if e.route() == Route::SheetCsv {
                                ui_format!(
                                    "{sheet} · UTF-8 BOM，逗号 · 导出前检查隐藏数据",
                                    "{sheet} · UTF-8 BOM, comma · check hidden data before export"
                                )
                            } else {
                                ui_format!("{sheet} · 原打印区域", "{sheet} · original print area")
                            }
                        }
                        Route::MarkdownPdf | Route::MarkdownWord => {
                            crate::tr("A4 · 22 mm · 标准").into()
                        }
                        Route::PdfText => crate::tr("全部页 · UTF-8").into(),
                        Route::WordPdf => crate::tr("正文排印").into(),
                        Route::WordMarkdown => ui_format!(
                            "保留编号、表格 · 图片 {}",
                            "Keep numbering and tables · Images: {}",
                            e.media().map(name).unwrap_or_default()
                        ),
                    };
                    format!("{version} · {options} {}", e.note)
                }
            };
            row = row.child(
                div()
                    .text_size(px(f32::from(self.settings.interface.size) - 1.))
                    .child(detail),
            );
            if b.finished && b.retryable(i) {
                row = row.child(self.button(
                    ("batch-retry-row", i),
                    crate::tr("重试此项"),
                    c,
                    move |s, _, c| s.retry_batch(Some(i), c),
                ));
            }
            if matches!(b.rows.get(i), Some(Some(Progress::Written(_)))) {
                let path = e.target().to_owned();
                row = row.child(self.button(
                    ("batch-show", i),
                    crate::tr("定位"),
                    c,
                    move |s, _, c| {
                        if let Err(e) = tree_menu::reveal(&path) {
                            s.status =
                                ui_format!("无法定位成品：{e}", "Could not locate the output: {e}");
                            c.notify();
                        }
                    },
                ));
            }
            list = list.child(row);
        }
        if b.entries.len() > PAGE {
            controls = controls.child(div().child(ui_format!(
                "{} / {} 页",
                "Page {} of {}",
                b.page + 1,
                b.entries.len().div_ceil(PAGE)
            )));
            if b.page > 0 {
                controls = controls.child(self.button(
                    "batch-prev",
                    crate::tr("上一页"),
                    c,
                    |s, _, c| {
                        s.batch.as_mut().unwrap().page -= 1;
                        c.notify();
                    },
                ));
            }
            if (b.page + 1) * PAGE < b.entries.len() {
                controls = controls.child(self.button(
                    "batch-next",
                    crate::tr("下一页"),
                    c,
                    |s, _, c| {
                        s.batch.as_mut().unwrap().page += 1;
                        c.notify();
                    },
                ));
            }
        }
        div()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(c.theme().border)
            .child(controls)
            .when_some(b.review.as_ref(), |panel, (path, notes, alternate, _)| {
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .py_2()
                        .child(ui_format!(
                            "转换前检查 · {}",
                            "Review before converting · {}",
                            path.display()
                        ))
                        .child(
                            div()
                                .id("batch-review-notes")
                                .max_h(px(96.))
                                .overflow_y_scroll()
                                .child(notes.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .flex_wrap()
                                .child(
                                    Button::new("batch-review-skip")
                                        .label(crate::tr("跳过此文件"))
                                        .on_click(c.listener(|s, _, _, c| {
                                            s.answer_batch_review(false, c)
                                        })),
                                )
                                .child(
                                    Button::new("batch-review-accept")
                                        .label(match alternate {
                                            Some(ReviewChoice::IncludeComments) => {
                                                crate::tr("仅导出正文")
                                            }
                                            Some(ReviewChoice::VisibleCsv) => crate::tr("导出整表"),
                                            Some(ReviewChoice::WrapText) => {
                                                crate::tr("保留文件排版")
                                            }
                                            _ => crate::tr("继续转换此文件"),
                                        })
                                        .on_click(
                                            c.listener(|s, _, _, c| s.answer_batch_review(true, c)),
                                        ),
                                )
                                .when_some(*alternate, |row, choice| {
                                    let label = match choice {
                                        ReviewChoice::IncludeComments => crate::tr("附上批注"),
                                        ReviewChoice::VisibleCsv if OFFICE.batch_csv => {
                                            crate::tr("仅导出可见行列")
                                        }
                                        ReviewChoice::WrapText => crate::tr("按列宽换行"),
                                        _ => return row,
                                    };
                                    row.child(Button::new("batch-alternate").label(label).on_click(
                                        c.listener(move |s, _, _, c| {
                                            s.choose_batch_review(choice, c)
                                        }),
                                    ))
                                }),
                        ),
                )
            })
            .child(list)
    }
}
