use super::*;
use crate::folder_find::FolderFind;
use serde_json::{Value, json};
use std::time::Instant;
use titora_core::{Document, Workbook};

const CONTRACT: &str = "合同.docx";
const WORKING: &str = "待签条款 245.00";
const EXTERNAL: &str = "客户外部修订 319.00";
const QUOTE: &str = "在审报价.xlsx";

pub(crate) struct LocalDataCheck {
    pub(crate) directory: PathBuf,
    step: usize,
    reopen: bool,
    deadline: Instant,
    samples: Vec<Value>,
    word_slot: Option<PathBuf>,
}
impl LocalDataCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        if !reopen {
            let project = directory.join("客户项目");
            fs::create_dir(&project)?;
            let store = DraftStore::new(directory.join("state/drafts"))?;
            let word = project.join(CONTRACT);
            fs::write(
                &word,
                include_bytes!("../../../../core/tests/fixtures/keep-contract.docx"),
            )?;
            let mut doc = titora_core::WordDocument::open(&word)?;
            doc.set_text(1, WORKING)?;
            store.checkpoint_word(None, &doc)?;
            let mut customer = titora_core::WordDocument::open(&word)?;
            customer.set_text(1, EXTERNAL)?;
            customer.save()?;
            let xlsx = project.join(QUOTE);
            Workbook::create(&xlsx)?;
            let mut book = Workbook::open(&xlsx)?;
            book.set_text(0, "C3", "245.00")?;
            store.checkpoint_workbook(None, &book)?;
            let md = project.join("说明.md");
            fs::write(&md, "原始说明")?;
            let (doc, _) = Document::open(&md)?;
            store.checkpoint(None, &doc, "未保存说明")?;
            let pdf = project.join("附件.pdf");
            fs::write(
                &pdf,
                include_bytes!("../../../../core/tests/fixtures/page-review.pdf"),
            )?;
            store.checkpoint_pdf(None, &titora_core::PdfDocument::open(&pdf)?)?;
            fs::write(project.join("未打开.md"), "交接文件")?;
            initial.extend([project, md, xlsx]);
            let copies = directory.join("初始恢复文件");
            fs::create_dir(&copies)?;
            for entry in fs::read_dir(directory.join("state/drafts"))? {
                let entry = entry?;
                fs::copy(entry.path(), copies.join(entry.file_name()))?;
            }
            let originals = directory.join("原件备查");
            fs::create_dir(&originals)?;
            for name in [CONTRACT, QUOTE, "说明.md", "附件.pdf", "未打开.md"] {
                fs::copy(directory.join("客户项目").join(name), originals.join(name))?;
            }
        }
        Ok(Self {
            directory,
            step: if reopen { 30 } else { 0 },
            reopen,
            deadline: Instant::now() + Duration::from_secs(50),
            samples: Vec::new(),
            word_slot: None,
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = if Instant::now() > self.deadline {
                Err(io::Error::other("等待本机数据超时"))
            } else {
                self.advance(&view, w, c)
            };
            match result {
                Ok(ready) if !ready || self.step < if self.reopen { 32 } else { 27 } => {
                    if ready {
                        self.step += 1;
                    }
                    self.run(view, w);
                }
                result => {
                    let report = match result {
                        Ok(_) => json!({"samples":self.samples}),
                        Err(e) => {
                            json!({"step":self.step,"error":e.to_string(),"samples":self.samples})
                        }
                    };
                    let file = if self.reopen {
                        "local-reopen.json"
                    } else {
                        "local.json"
                    };
                    if let Err(e) = fs::write(self.directory.join(file), report.to_string()) {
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
        let key = |s: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(s).unwrap(), c);
        };
        let expect = |condition: bool, msg: &str| {
            if condition {
                Ok(())
            } else {
                Err(io::Error::other(msg.to_owned()))
            }
        };
        let project = self.directory.join("客户项目");
        let contract = project.join(CONTRACT);
        let cached = || ws.index.as_ref().map_or(0, |i| i.markdown_cache_usage().0);
        let report = || {
            ws.local_data
                .sample
                .as_ref()
                .and_then(|s| s.drafts.as_ref().ok())
        };
        let action = |i: usize, w: &mut Window, c: &mut App| {
            view.read(c).settings_rows[i].focus(w);
            key("enter", w, c);
        };
        match self.step {
            0 => key("secondary-shift-f", w, c),
            1 => {
                let Some(panel) = ws
                    .quick_open
                    .as_ref()
                    .and_then(|(v, _)| v.clone().downcast::<FolderFind>().ok())
                else {
                    return Ok(false);
                };
                panel
                    .read(c)
                    .input
                    .clone()
                    .update(c, |f, c| f.set_value("交接文件", w, c));
            }
            2 => {
                if cached() == 0 {
                    return Ok(false);
                }
                key("escape", w, c);
            }
            3 | 30 => key("secondary-,", w, c),
            4 | 31 => {
                for _ in 0..4 {
                    key("tab", w, c);
                }
                key("enter", w, c);
            }
            5 | 8 | 13 | 15 | 17 | 24 | 32 => {
                let Some(inv) = report() else {
                    return Ok(false);
                };
                let sample = ws.local_data.sample.as_ref().unwrap();
                let recent = *sample
                    .recent_bytes
                    .as_ref()
                    .map_err(|e| io::Error::other(e.clone()))?;
                let expected_drafts = if self.step >= 24 { 3 } else { 4 };
                let expected_recent = if self.step >= 13 { 0 } else { 2 };
                if ws.settings_page != preferences::Page::LocalData
                    || inv.drafts.len() != expected_drafts
                    || ws.recent.paths().len() != expected_recent
                    || recent != fs::metadata(ws.data.join("recent.json"))?.len()
                {
                    return Ok(false);
                }
                expect((cached() > 0) == (self.step < 15), "缓存清理范围有误")?;
                let mut rows = Vec::new();
                for d in &inv.drafts {
                    let path = d
                        .original
                        .as_ref()
                        .ok_or_else(|| io::Error::other("缺少原路径"))?;
                    rows.push(json!({"original":name(path),"slot":name(&d.slot),"bytes":d.bytes}));
                    if path == &contract {
                        self.word_slot = Some(d.slot.clone());
                    }
                }
                self.samples.push(json!({"step":self.step,"drafts":rows,"recentCount":expected_recent,"recentBytes":recent,"cacheVersions":cached()}));
                if self.step == 32 {
                    let word = ws
                        .tabs
                        .iter()
                        .find(|t| t.doc.path() == contract)
                        .ok_or_else(|| io::Error::other("缺少重开合同"))?;
                    expect(
                        !word.dirty
                            && matches!(&word.doc,WorkspaceFile::Word(d) if d.text(1)==Some(EXTERNAL)),
                        "删除后重启未能读回客户的合同版本",
                    )?;
                }
            }
            6 | 18 | 22 => {
                let Some(inv) = report() else {
                    return Ok(false);
                };
                let i = inv
                    .drafts
                    .iter()
                    .position(|d| d.original.as_ref() == Some(&contract))
                    .ok_or_else(|| io::Error::other("缺少合同草稿"))?;
                action(4 + i * 2, w, c);
            }
            7 => {
                expect(
                    matches!(&ws.local_data.removal, Some(Removal::Draft(_))),
                    "删除前缺少影响范围",
                )?;
                key("escape", w, c);
            }
            9 => action(0, w, c),

            10 => {
                key("escape", w, c);
            }
            11 => {
                if ws.local_data.removal.is_none() {
                    action(0, w, c);
                } else {
                    expect(
                        matches!(&ws.local_data.removal,Some(Removal::Recent(p)) if p.len()==2),
                        "历史影响范围不符",
                    )?;
                }
            }
            12 | 23 => action(1, w, c),
            14 => action(1, w, c),
            16 => action(2, w, c),
            19 => {
                // A background editor checkpoint replaced the same slot after the user reviewed it.
                let i = ws
                    .tabs
                    .iter()
                    .position(|t| t.doc.path() == contract)
                    .unwrap();
                view.update(c, |s, c| s.checkpoint(i, c))?;
            }
            20 => action(1, w, c),
            21 => {
                expect(
                    ws.settings_error
                        .as_ref()
                        .is_some_and(|e| e.contains("更新"))
                        && self.word_slot.as_ref().unwrap().is_file(),
                    "过时确认删除了较新草稿",
                )?;
                if report().is_none() {
                    return Ok(false);
                }
            }
            25 => {
                let slot = self.word_slot.as_ref().unwrap();
                expect(
                    !slot.exists() && !slot.with_extension("wordbase").exists(),
                    "合同草稿或基础包仍然存在",
                )?;
                let word = ws.tabs.iter().find(|t| t.doc.path() == contract).unwrap();
                expect(
                    word.dirty
                        && word.draft.is_none()
                        && matches!(&word.doc,WorkspaceFile::Word(d) if d.text(1)==Some(WORKING)),
                    "删除恢复副本改变了当前合同编辑",
                )?;
                let Some(inv) = report() else {
                    return Ok(false);
                };
                let i = inv
                    .drafts
                    .iter()
                    .position(|d| d.original.as_ref() == Some(&project.join(QUOTE)))
                    .unwrap();
                action(3 + i * 2, w, c);
            }
            26 => {
                expect(
                    !ws.show_settings
                        && ws.active.is_some_and(|i| {
                            ws.tabs[i].dirty && ws.tabs[i].doc.path() == project.join(QUOTE)
                        }),
                    "查看草稿未回到报价编辑页",
                )?;
            }
            27 => {
                for n in [CONTRACT, QUOTE, "说明.md", "附件.pdf", "未打开.md"] {
                    expect(
                        fs::read(project.join(n))?
                            == fs::read(self.directory.join("原件备查").join(n))?,
                        "原件发生变化",
                    )?;
                }
            }
            _ => unreachable!(),
        }
        Ok(true)
    }
}
