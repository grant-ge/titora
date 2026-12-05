//! Verify ordinary opens, editing, cancellation and retries in one real window.
use super::*;
use serde_json::json;
use std::time::Instant;

pub(crate) struct OpenCheck {
    pub(crate) directory: PathBuf,
    note: PathBuf,
    word: PathBuf,
    sheet: PathBuf,
    pdf_source: PathBuf,
    pdf: PathBuf,
    stage: usize,
    frames: usize,
    cancel_gate: Vec<async_lock::SemaphoreGuardArc>,
    start: Instant,
    open_us: u128,
}

impl OpenCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        source: PathBuf,
        workbook: PathBuf,
        pdf_source: PathBuf,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let word = source.canonicalize()?;
        let sheet = workbook.canonicalize()?;
        let note = directory.join("交接.md");
        fs::write(&note, "交接")?;
        let pdf = directory.join("附件.pdf");
        fs::write(&pdf, b"incomplete attachment")?;
        initial.push(note.clone());
        Ok(Self {
            directory,
            note,
            word,
            sheet,
            pdf_source,
            pdf,
            stage: 0,
            frames: 0,
            cancel_gate: Vec::new(),
            start: Instant::now(),
            open_us: 0,
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = if self.start.elapsed() > Duration::from_secs(60) {
                Err(io::Error::other("等待打开验收超时"))
            } else {
                self.advance(&view, w, c)
            };
            let report = match result {
                Ok(true) if self.stage == 7 => json!({
                    "queuedOpenUs": self.open_us, "pendingFrames": self.frames,
                    "cancelledAndRetried": true, "keptEditingFocus": true,
                    "repairedPdfPages": 4, "openedDocuments": view.read(c).tabs.len(),
                }),
                Ok(advanced) => {
                    if advanced {
                        self.stage += 1;
                    }
                    self.run(view, w);
                    return;
                }
                Err(error) => json!({"stage": self.stage, "error": error.to_string()}),
            };
            if let Err(error) =
                fs::write(self.directory.join("office-open.json"), report.to_string())
            {
                eprintln!("{error}");
            }
            c.quit();
        });
        w.refresh();
    }

    fn advance(
        &mut self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        let fail = |s| io::Error::other(s);
        match self.stage {
            0 => {
                if !self.cancel_gate.is_empty() {
                    if !w.is_action_available(&crate::CancelOpen, c) {
                        return Err(fail("有待打开文件时取消菜单仍不可用"));
                    }
                    w.dispatch_action(Box::new(crate::CancelOpen), c);
                    return Ok(true);
                }
                // Hold the readers until a real frame exposes the pending-open command.
                let workers = &view.read(c).opening.workers;
                while let Some(permit) = workers.try_acquire_arc() {
                    self.cancel_gate.push(permit);
                }
                // Supersede a temporary tree preview before it can reach the window.
                let start = Instant::now();
                view.update(c, |s, c| -> io::Result<()> {
                    s.open_path(self.word.clone(), true, w, c);
                    let old = s.opening.pending[&self.word].cancel.clone();
                    s.open(self.sheet.clone(), w, c);
                    if !old.load(Ordering::Acquire) {
                        return Err(fail("旧目录预览仍在读取"));
                    }
                    let first = s.opening.pending[&self.sheet].cancel.clone();
                    s.open(self.sheet.clone(), w, c);
                    if !Arc::ptr_eq(&first, &s.opening.pending[&self.sheet].cancel) {
                        return Err(fail("重复请求启动了两次读取"));
                    }
                    Ok(())
                })?;
                self.open_us = start.elapsed().as_micros();
                return Ok(false);
            }
            1 => {
                self.cancel_gate.clear();
                let s = view.read(c);
                if s.opening.pending.contains_key(&self.sheet)
                    || s.tabs.len() != 1
                    || !s.status.contains("已取消打开")
                {
                    return Err(fail("取消后出现了文件标签或仍有打开请求"));
                }
                view.update(c, |s, c| {
                    s.open(self.sheet.clone(), w, c);
                    s.open(self.word.clone(), w, c);
                    s.open(self.note.clone(), w, c);
                });
                w.dispatch_keystroke(Keystroke::parse("end").unwrap(), c);
                w.dispatch_keystroke(Keystroke::parse("a").unwrap(), c);
            }
            2 => {
                let s = view.read(c);
                let i = s.active.ok_or_else(|| fail("没有活动标签"))?;
                let tab = &s.tabs[i];
                if tab.doc.path() != self.note
                    || !tab.editor.focus_handle(c).is_focused(w)
                    || !tab.dirty
                    || !tab.editor.read(c).committed_value().contains('a')
                {
                    return Err(fail("后台打开打断了当前输入"));
                }
                if !s.opening.pending.is_empty() {
                    self.frames += 1;
                    return Ok(false);
                }
                if s.tabs.len() != 3
                    || s.recent.paths().collect::<Vec<_>>()
                        != [
                            self.note.as_path(),
                            self.word.as_path(),
                            self.sheet.as_path(),
                        ]
                {
                    return Err(fail("标签重复、丢失或最近记录与请求顺序不同"));
                }
                view.update(c, |s, c| {
                    s.save(false, c);
                    s.open(self.sheet.clone(), w, c);
                });
            }
            3 => {
                let s = view.read(c);
                let i = s.active.ok_or_else(|| fail("缺少报价"))?;
                if !matches!(&s.tabs[i].doc,WorkspaceFile::Excel(d) if d.path()==self.sheet) {
                    return Err(fail("未激活报价"));
                }
                view.update(c, |s, c| {
                    s.change_grid(i, 0, 1, 1, Some("A1".into()), w, c);
                    s.paste_grid_text(i, "7250", w, c)
                })?;
                view.update(c, |s, c| {
                    s.write_tab(i, Some(&self.directory.join("改价.xlsx")), "", c)
                });
            }
            4 => {
                let mut book = titora_core::Workbook::open(&self.directory.join("改价.xlsx"))?;
                if book.display_cell(0, "A1")?.text != "7250" {
                    return Err(fail("改价副本不正确"));
                }
                view.update(c, |s, c| s.open(self.word.clone(), w, c));
            }
            5 => {
                let s = view.read(c);
                let i = s.active.ok_or_else(|| fail("缺少合同"))?;
                if !matches!(&s.tabs[i].doc,WorkspaceFile::Word(d) if d.path()==self.word && !d.paragraphs().is_empty())
                {
                    return Err(fail("未加载合同"));
                }
                view.update(c, |s, c| {
                    s.open(self.note.clone(), w, c);
                    s.open(self.pdf.clone(), w, c);
                });
            }
            6 => {
                let s = view.read(c);
                if !s.opening.pending.is_empty() {
                    return Ok(false);
                }
                if !s.status.contains("附件.pdf")
                    || s.active.map(|i| s.tabs[i].doc.path()) != Some(self.note.as_path())
                    || s.recent.paths().any(|path| path == self.pdf)
                    || s.tabs.len() != 3
                {
                    return Err(fail("损坏的附件未提示错误或改变了当前标签和记录"));
                }
                fs::copy(&self.pdf_source, &self.pdf)?;
                view.update(c, |s, c| s.open(self.pdf.clone(), w, c));
            }
            7 => {
                let s = view.read(c);
                if !s.opening.pending.is_empty() {
                    return Ok(false);
                }
                let tab = s.active.map(|i| &s.tabs[i]);
                if !matches!(tab.map(|t| &t.doc), Some(WorkspaceFile::Pdf(pdf)) if pdf.path() == self.pdf && pdf.page_count() == 4)
                    || s.recent.paths().next() != Some(self.pdf.as_path())
                    || s.tabs.len() != 4
                {
                    return Err(fail("替换损坏附件后未能在原路径打开四页 PDF"));
                }
                view.update(c, |s, c| s.open(self.note.clone(), w, c));
            }
            _ => unreachable!(),
        }
        Ok(true)
    }
}
