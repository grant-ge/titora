use super::*;
use crate::folder_find::FolderFind;
use docone_core::{Document, Workbook};
use std::time::Instant;

const NEEDLE: &str = "215.00";
const CONTRACT: &str = "合同编号 2026-111";
const LEDGER: &str = "01-流水.md";
const REVIEW: &str = "待签金额";
const PAID: &str = "已付款编号";
const ORIGINAL: &str = "# 报价说明\n\n等待核价\n";
const EDITED: &str = "# 报价说明\n\n未保存的核价 😀 215.00\n";
const FILES: [&str; 4] = ["A.md", "子目录/B.docx", "子目录/C.xlsx", "子目录/D.pdf"];

pub(crate) struct FolderSearchCheck {
    pub(crate) directory: PathBuf,
    step: usize,
    reopen: bool,
    deadline: Instant,
    paused_at: Option<Instant>,
    paused_query: Option<std::sync::Arc<docone_core::folder_search::SearchControl>>,
    pauses: Vec<serde_json::Value>,
}
impl FolderSearchCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if reopen {
            let directory = directory.canonicalize()?;
            initial.push(directory.join("客户项目"));
            return Ok(Self {
                directory,
                step: 25,
                reopen,
                deadline: Instant::now() + Duration::from_secs(50),
                paused_at: None,
                paused_query: None,
                pauses: Vec::new(),
            });
        }
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let progress = directory.join("搜索进度");
        fs::create_dir(&progress)?;
        fs::write(progress.join("00-摘要.md"), REVIEW)?;
        fs::write(progress.join("02-回执.md"), PAID)?;
        let mut ledger = fs::File::create(progress.join(LEDGER))?;
        {
            use std::io::Write;
            let block = "1\n".repeat(64 * 1024);
            for _ in 0..64 {
                ledger.write_all(block.as_bytes())?;
            }
            ledger.write_all(REVIEW.as_bytes())?;
        }
        let root = directory.join("客户项目");
        fs::create_dir_all(root.join("子目录"))?;
        fs::create_dir(directory.join("其他客户"))?;
        for project in [&root, &directory.join("其他客户")] {
            for group in ["当前", "归档"] {
                fs::create_dir(project.join(group))?;
                fs::write(project.join(group).join("报价.md"), CONTRACT)?;
            }
        }
        fs::write(directory.join("其他客户/新报价.md"), NEEDLE)?;
        fs::write(root.join(FILES[0]), ORIGINAL)?;
        let (md, _) = Document::open(&root.join(FILES[0]))?;
        md.export_docx(
            "合同\n\n签约金额 215.00",
            &root.join(FILES[1]),
            Default::default(),
        )?;
        let path = root.join(FILES[2]);
        Workbook::create(&path)?;
        let mut book = Workbook::open(&path)?;
        book.set_text(0, "D42", "应收 215.00")?;
        book.save()?;
        fs::write(
            root.join(FILES[3]),
            include_bytes!("../../../core/tests/fixtures/page-review.pdf"),
        )?;
        initial.extend([root.clone(), root.join(FILES[0])]);
        Ok(Self {
            directory,
            step: 0,
            reopen,
            deadline: Instant::now() + Duration::from_secs(50),
            paused_at: None,
            paused_query: None,
            pauses: Vec::new(),
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = if Instant::now() > self.deadline {
                Err(io::Error::other("等待窗口或搜索结果超时"))
            } else {
                self.advance(&view, w, c)
            };
            match result {
                Ok(done) if !done || self.step < if self.reopen { 52 } else { 31 } => {
                    if done {
                        self.step += 1;
                    }
                    self.run(view, w);
                }
                done => {
                    let report = done.map_or_else(
                        |e| format!("第 {} 步 · {e}\n", self.step),
                        |_| "OK\n".into(),
                    );
                    if let Err(e) = fs::write(
                        self.directory.join(if self.reopen {
                            "folder-search-reopen.txt"
                        } else {
                            "folder-search.txt"
                        }),
                        report,
                    ) {
                        eprintln!("{e}");
                    }
                    c.quit();
                }
            }
        });
        w.refresh();
    }

    fn advance(
        &mut self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        let ws = view.read(c);
        let root = self.directory.join("客户项目");
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
        };
        let picker = || {
            ws.quick_open
                .as_ref()
                .and_then(|(v, _)| v.clone().downcast::<FolderFind>().ok())
                .ok_or_else(|| io::Error::other("查找面板未打开"))
        };
        match self.step {
            0 => {
                let Some(i) = ws.active else { return Ok(false) };
                ws.tabs[i]
                    .editor
                    .clone()
                    .update(c, |f, c| f.set_value(EDITED, w, c));
            }
            1 | 5 | 9 | 13 | 17 => key("secondary-shift-f", w, c),
            2 | 6 | 10 | 14 | 18 | 21 => picker()?
                .read(c)
                .input
                .clone()
                .update(c, |f, c| f.set_value(NEEDLE, w, c)),
            3 | 7 | 11 | 15 => {
                let picker = picker()?;
                let hits = &picker.read(c).hits;
                if hits.is_empty() {
                    return Ok(false);
                }
                let target = (self.step - 3) / 4;
                if hits.len() != 4
                    || hits
                        .iter()
                        .zip(FILES)
                        .any(|(h, name)| h.relative != Path::new(name))
                {
                    return Err(io::Error::other(format!("跨格式结果不符 {hits:?}")));
                }
                for _ in 0..target {
                    key("down", w, c);
                }
                key("enter", w, c);
            }
            4 | 8 | 12 | 16 => {
                let target = self.step / 4 - 1;
                let Some(t) = ws
                    .active
                    .map(|i| &ws.tabs[i])
                    .filter(|t| t.doc.path() == root.join(FILES[target]))
                else {
                    return Ok(false);
                };
                let selected_text = || {
                    let f = t.editor.read(c);
                    f.committed_value().get(f.source_selection()) == Some(NEEDLE)
                };
                let valid = match target {
                    0 => t.dirty && selected_text(),
                    1 => t.paragraph == Some(1) && selected_text(),
                    2 => t
                        .grid
                        .as_ref()
                        .is_some_and(|g| g.selected.as_deref() == Some("D42")),
                    _ => t.pdf.as_ref().is_some_and(|p| p.view.read(c).page == 2),
                };
                if !valid {
                    return Err(io::Error::other(format!("{} 未定位到正文", FILES[target])));
                }
            }
            19 => view.update(c, |s, c| s.open(self.directory.join("其他客户"), w, c)),
            20 => key("secondary-shift-f", w, c),
            22 => {
                let picker = picker()?;
                let hits = &picker.read(c).hits;
                if hits.is_empty() {
                    return Ok(false);
                }
                if ws.tree.as_ref().map(|t| &t.root) != Some(&self.directory.join("其他客户"))
                    || hits.len() != 1
                    || hits[0].relative != Path::new("新报价.md")
                    || fs::read_to_string(root.join(FILES[0]))? != ORIGINAL
                {
                    return Err(io::Error::other("切换目录或保留原稿失败"));
                }
            }
            23 => {
                key("escape", w, c);
                view.update(c, |s, c| s.open(root.clone(), w, c));
            }
            24 => view.update(c, |s, c| {
                s.exclude_search_directory(&root.join("归档"), w, c)
            }),
            25 => key("secondary-shift-f", w, c),
            26 => picker()?
                .read(c)
                .input
                .clone()
                .update(c, |f, c| f.set_value(CONTRACT, w, c)),
            27 | 31 => {
                let picker = picker()?;
                let hits = &picker.read(c).hits;
                if hits.is_empty() {
                    return Ok(false);
                }
                if ws.show_settings {
                    return Err(io::Error::other("移除目录后未能从设置返回搜索"));
                }
                if !picker.read(c).uses_exclusions(
                    ws.settings
                        .search_exclusions(&ws.tree.as_ref().unwrap().root),
                ) {
                    return Err(io::Error::other("搜索范围未随工作区设置更新"));
                }
                let index = ws.index.as_ref().unwrap();
                let archived = Path::new("归档/报价.md");
                let expected = if self.step == 27 {
                    vec![Path::new("当前/报价.md")]
                } else {
                    vec![archived, Path::new("当前/报价.md")]
                };
                if !hits.iter().map(|h| h.relative.as_path()).eq(expected)
                    || index
                        .search("报价.md", 8)
                        .paths
                        .iter()
                        .all(|p| p != archived)
                {
                    return Err(io::Error::other(format!(
                        "正文范围或快速打开结果不符 {hits:?}"
                    )));
                }
                view.update(c, |s, _| -> io::Result<()> {
                    let tree = s.tree.as_mut().unwrap();
                    tree.expand(&tree.root.join("归档"))?;
                    if !tree
                        .visible()
                        .iter()
                        .any(|(e, _, _)| e.path == tree.root.join(archived))
                    {
                        return Err(io::Error::other("归档文件未出现在目录树中"));
                    }
                    Ok(())
                })?;
            }
            28 => {
                if self.reopen {
                    view.update(c, |s, _| s.settings_page = preferences::Page::Files);
                    key("secondary-,", w, c);
                } else {
                    key("escape", w, c);
                    view.update(c, |s, c| s.open(self.directory.join("其他客户"), w, c));
                }
            }
            29 if self.reopen => {
                if !ws.show_settings || ws.settings_page != preferences::Page::Files {
                    return Err(io::Error::other("文件与搜索设置未打开"));
                }
                ws.settings_rows[2].focus(w);
                key("enter", w, c);
            }
            30 if self.reopen => {
                if ws.settings.search_exclusions(&root).is_some() {
                    return Err(io::Error::other("移除排除按钮未生效"));
                }
                key("escape", w, c);
            }
            29 => key("secondary-shift-f", w, c),
            30 => picker()?
                .read(c)
                .input
                .clone()
                .update(c, |f, c| f.set_value(CONTRACT, w, c)),
            32 => {
                key("escape", w, c);
                view.update(c, |s, c| s.open(self.directory.join("搜索进度"), w, c));
            }
            33 => key("secondary-shift-f", w, c),
            34 | 38 | 42 | 46 => {
                let query = match self.step {
                    34 => REVIEW,
                    38 => "取消这次查询",
                    _ => "关闭这次查询",
                };
                picker()?
                    .read(c)
                    .input
                    .clone()
                    .update(c, |f, c| f.set_value(query, w, c));
            }
            35 | 39 | 43 | 47 => {
                let picker = picker()?;
                let panel = picker.read(c);
                let Some(control) = &panel.control else {
                    return Err(io::Error::other("未能在流水文件读取期间暂停"));
                };
                let p = control.progress();
                if p.current.as_deref() != Some(Path::new(LEDGER)) {
                    return Ok(false);
                }
                if (p.completed, p.total) != (1, 3) {
                    return Err(io::Error::other("文件进度与目录不符"));
                }
                panel.pause_button.focus(w);
                key("enter", w, c);
                self.paused_at = None;
            }
            36 | 40 | 44 | 48 => {
                let picker = picker()?;
                let panel = picker.read(c);
                let control = panel
                    .control
                    .clone()
                    .ok_or_else(|| io::Error::other("暂停未生效"))?;
                let p = control.progress();
                if !p.paused {
                    return Ok(false);
                }
                let held = self.paused_at.get_or_insert_with(Instant::now).elapsed();
                if held < Duration::from_millis(260) {
                    return Ok(false);
                }
                if p.current.as_deref() != Some(Path::new(LEDGER))
                    || p.completed != 1
                    || p.total != 3
                    || ws.index.as_ref().unwrap().search("流水", 10).total != 1
                {
                    return Err(io::Error::other("暂停期间进度移动或文件名索引不可用"));
                }
                self.pauses.push(serde_json::json!({
                    "current": p.current, "completed": p.completed, "total": p.total, "heldMs": held.as_millis(),
                    "action": match self.step {36 => "resume",40 => "replace",44 => "close",_ => "switch"}
                }));
                self.paused_query = Some(control);
                if self.step == 36 {
                    panel.pause_button.focus(w);
                    key("space", w, c);
                } else if self.step == 40 {
                    panel
                        .input
                        .clone()
                        .update(c, |f, c| f.set_value(PAID, w, c));
                } else if self.step == 44 {
                    key("escape", w, c);
                } else {
                    view.update(c, |s, c| s.open(self.directory.join("其他客户"), w, c));
                }
            }
            37 | 41 => {
                let picker = picker()?;
                let panel = picker.read(c);
                if panel.control.is_some() {
                    return Ok(false);
                }
                if self.step == 41 && !self.paused_query.as_ref().unwrap().is_cancelled() {
                    return Err(io::Error::other("替换查询未取消已暂停的任务"));
                }
                let expected = if self.step == 37 {
                    vec!["00-摘要.md", LEDGER]
                } else {
                    vec!["02-回执.md"]
                };
                if !panel
                    .hits
                    .iter()
                    .map(|h| h.relative.as_path())
                    .eq(expected.into_iter().map(Path::new))
                {
                    return Err(io::Error::other(format!(
                        "继续或替换搜索后的命中有误 {:?}",
                        panel.hits
                    )));
                }
            }
            45 => {
                if ws.quick_open.is_some() {
                    return Err(io::Error::other("Esc 未关闭暂停中的查找"));
                }
                if !self.paused_query.as_ref().unwrap().is_cancelled() {
                    return Err(io::Error::other("关闭查找未唤醒已暂停的任务"));
                }
                key("secondary-shift-f", w, c);
            }
            49 => {
                if ws.quick_open.is_some() || !self.paused_query.as_ref().unwrap().is_cancelled() {
                    return Err(io::Error::other("切换工作区后仍保留旧查询"));
                }
                key("secondary-shift-f", w, c);
            }
            50 => picker()?
                .read(c)
                .input
                .clone()
                .update(c, |f, c| f.set_value(NEEDLE, w, c)),
            51 => {
                let picker = picker()?;
                let panel = picker.read(c);
                if panel.control.is_some() || panel.hits.is_empty() {
                    return Ok(false);
                }
                if panel.hits.len() != 1 || panel.hits[0].relative != Path::new("新报价.md") {
                    return Err(io::Error::other("切换后显示了旧工作区结果"));
                }
            }
            52 => {
                fs::write(
                    self.directory.join("search-progress.json"),
                    serde_json::to_vec_pretty(&self.pauses)?,
                )?;
            }
            _ => unreachable!(),
        }
        Ok(true)
    }
}
