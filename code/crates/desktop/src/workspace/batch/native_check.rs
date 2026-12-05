//! Run the production GPUI batch queue against an isolated customer directory.
use super::*;
use std::time::Instant;

const MARKDOWN: &str = "# 工作说明\n\n本次交付 42 台。\n";
const AGREEMENT: &str = "# 签收合同\n\n结算金额 720 元。\n\n![印章](registration.png)\n";
const QUOTE: &[u8] = include_bytes!("../../../../core/tests/fixtures/quote.xlsx");
const PDF: &[u8] = include_bytes!("../../../../core/tests/fixtures/text-quote.pdf");
const STAMP: &[u8] = include_bytes!("../../../../core/tests/fixtures/registration.png");

#[derive(Clone, Copy, Debug)]
enum Stage {
    EditMarkdown,
    OpenWord,
    EditWord,
    OpenSheet,
    EditSheet,
    Open,
    Destination,
    RunEdits,
    RetryGroup,
    RunGroup,
    RetryOne,
    RunOne,
    Reopen,
    DiskOptions,
    RunDisk,
    Finish,
    RunSkip,
    CheckSkip,
    WordRoute,
    RunRevised,
    RevisedWritten,
    WrapRoute,
    RunWrap,
    WrappedWritten,
}
use Stage::*;
const STEPS: &[Stage] = &[
    EditMarkdown,
    OpenWord,
    EditWord,
    OpenSheet,
    EditSheet,
    Open,
    Destination,
    RunEdits,
    RetryGroup,
    RunGroup,
    RetryOne,
    RunOne,
    Reopen,
    DiskOptions,
    RunDisk,
    Finish,
    RunSkip,
    CheckSkip,
    WordRoute,
    RunRevised,
    RevisedWritten,
    WrapRoute,
    RunWrap,
    WrappedWritten,
];

pub(crate) struct BatchCheck {
    pub(crate) directory: PathBuf,
    scope: PathBuf,
    output: PathBuf,
    step: usize,
    started: Instant,
}
impl BatchCheck {
    pub(crate) fn prepare(directory: PathBuf, initial: &mut Vec<PathBuf>) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let scope = directory.join("客户文件");
        let output = scope.join("交付");
        fs::create_dir_all(output.join("合同.media"))?;
        fs::create_dir(scope.join("待复核"))?;
        fs::write(output.join("合同.media/已有附件.txt"), "客户附件")?;
        fs::write(output.join("报价.csv"), "客户原始报价")?;
        fs::write(scope.join("工作说明.md"), MARKDOWN)?;
        fs::write(scope.join("报价.xlsx"), QUOTE)?;
        fs::write(scope.join("附件.pdf"), PDF)?;
        for f in ["补单.xlsx", "复核.xlsx"] {
            fs::write(scope.join("待复核").join(f), b"incomplete xlsx")?;
        }
        let original = directory.join("合同底稿.md");
        fs::write(&original, AGREEMENT)?;
        fs::write(directory.join("registration.png"), STAMP)?;
        let contract = scope.join("合同.docx");
        titora_core::Document::open(&original)?.0.export_docx(
            AGREEMENT,
            &contract,
            Default::default(),
        )?;
        fs::copy(&contract, directory.join("合同原件.docx"))?;
        initial.extend([scope.clone(), scope.join("工作说明.md")]);
        Ok(Self {
            directory,
            scope,
            output,
            step: 0,
            started: Instant::now(),
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let stage = STEPS[self.step];
            let result = if matches!(stage, Open) {
                w.dispatch_keystroke(Keystroke::parse("secondary-alt-b").unwrap(), c);
                Ok(true)
            } else {
                view.update(c, |s, c| self.advance(stage, s, w, c))
            };
            let message = match result {
                Ok(true) if self.step + 1 == STEPS.len() => "OK\n".to_owned(),
                Ok(next) if self.started.elapsed() < Duration::from_secs(60) => {
                    if next {
                        self.step += 1;
                    }
                    return self.run(view, w);
                }
                Ok(_) => format!("{stage:?} 等待超时 · {}\n", view.read(c).status),
                Err(e) => format!("{stage:?} 失败 · {e}\n"),
            };
            if let Err(e) = fs::write(self.directory.join("batch.txt"), message) {
                eprintln!("{e}");
            }
            c.quit();
        });
        w.refresh();
    }

    fn record(&self, label: &str, b: &Batch) -> io::Result<()> {
        let rows = b
            .entries
            .iter()
            .zip(&b.rows)
            .map(|(e, status)| {
                let state = match status {
                    Some(Progress::Written(_)) => "已导出",
                    Some(Progress::Skipped(_)) => "跳过",
                    Some(Progress::Failed(_)) => "失败",
                    _ => return Err(io::Error::other("队列未返回最终结果")),
                };
                Ok(format!(
                    "{}\t{}\t{state}\n",
                    name(e.source()),
                    name(e.target())
                ))
            })
            .collect::<io::Result<String>>()?;
        fs::write(self.directory.join(format!("{label}.tsv")), rows)
    }

    fn advance(
        &self,
        stage: Stage,
        s: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<bool> {
        if let Some((path, note, alternate, _)) = s.batch.as_ref().and_then(|b| b.review.as_ref()) {
            if path == &self.directory.join("长编码.xlsx") {
                if !matches!(stage, WrappedWritten)
                    || *alternate != Some(ReviewChoice::WrapText)
                    || !note.contains("60 个单元格的文字被裁切（A1:A60）")
                    || path.with_extension("pdf").exists()
                {
                    return Err(io::Error::other(format!(
                        "工作表换行选择或地址有误 · {note}"
                    )));
                }
                fs::write(self.directory.join("长编码核对.txt"), note.as_bytes())?;
                s.choose_batch_review(ReviewChoice::WrapText, c);
                return Ok(false);
            }
            if path == &self.directory.join("修订协议.docx") {
                if !matches!(stage, RevisedWritten)
                    || !note.contains("2 处插入、2 处删除")
                    || self.directory.join("修订协议.pdf").exists()
                {
                    return Err(io::Error::other(format!(
                        "修订合同确认内容或时机不符 · {note}"
                    )));
                }
                fs::write(self.directory.join("最终正文核对.txt"), note.as_bytes())?;
                s.answer_batch_review(true, c);
                return Ok(false);
            }
            if path == &self.scope.join("报价.xlsx") {
                if !matches!(stage, Finish)
                    || self.output.join("报价.pdf").exists()
                    || !note.contains("客户报价")
                    || !note.contains("A1:D4")
                    || !note.contains("其余 1 张工作表")
                {
                    return Err(io::Error::other(format!(
                        "工作表范围或发布时机不符 · {note}"
                    )));
                }
                fs::write(self.directory.join("报价打印范围.txt"), note.as_bytes())?;
                s.answer_batch_review(true, c);
                return Ok(false);
            }
            let skip = matches!(stage, CheckSkip);
            let target = if skip { &self.scope } else { &self.output }.join("附件.txt");
            if path.file_name().and_then(|s| s.to_str()) != Some("附件.pdf")
                || !note.contains("第 2 页没有可提取文字")
                || target.exists()
            {
                return Err(io::Error::other(format!(
                    "成品已提前写入或缺页提示错误 · {note}"
                )));
            }
            fs::write(self.directory.join("附件文字检查.txt"), note.as_bytes())?;
            s.answer_batch_review(!skip, c);
            return Ok(false);
        }
        if s.batch.as_ref().is_some_and(|b| b.loading || b.running) {
            return Ok(false);
        }
        match stage {
            EditMarkdown => {
                let md = s.active.ok_or_else(|| io::Error::other("工作说明未打开"))?;
                s.tabs[md]
                    .editor
                    .update(c, |i, c| i.set_value(MARKDOWN.replace("42", "43"), w, c));
            }
            OpenWord => s.open_path(self.scope.join("合同.docx"), false, w, c),
            EditWord => {
                let path = self.scope.join("合同.docx");
                if s.opening.pending.contains_key(&path) {
                    return Ok(false);
                }
                let word = s
                    .active
                    .filter(|&i| s.tabs[i].doc.path() == path)
                    .ok_or_else(|| io::Error::other("合同未打开"))?;
                let WorkspaceFile::Word(doc) = &s.tabs[word].doc else {
                    return Err(io::Error::other("合同未打开"));
                };
                let p = (0..doc.paragraphs().len())
                    .find(|&i| doc.text(i).is_some_and(|v| v.contains("720")))
                    .ok_or_else(|| io::Error::other("合同缺少结算金额"))?;
                s.edit_paragraph(word, p, w, c);
                s.tabs[word]
                    .editor
                    .update(c, |i, c| i.set_value("结算金额 840 元。", w, c));
            }
            OpenSheet => s.open_path(self.scope.join("报价.xlsx"), false, w, c),
            EditSheet => {
                let path = self.scope.join("报价.xlsx");
                if s.opening.pending.contains_key(&path) {
                    return Ok(false);
                }
                let sheet = s
                    .active
                    .filter(|&i| s.tabs[i].doc.path() == path)
                    .ok_or_else(|| io::Error::other("报价未打开"))?;
                s.change_grid(sheet, 0, 1, 1, Some("B2".into()), w, c);
                s.paste_grid_text(sheet, "4", w, c)?;
            }
            Open => unreachable!("keyboard dispatch runs outside the workspace update"),
            Destination | Reopen => {
                let b = s
                    .batch
                    .as_mut()
                    .ok_or_else(|| io::Error::other("批量转换面板未打开"))?;
                if matches!(stage, Reopen) {
                    self.record("重试此项", b)?;
                }
                b.output = Some(self.output.clone());
                s.refresh_batch(true, c);
            }
            RunEdits => {
                let b = s.batch.as_ref().unwrap();
                if b.entries.len() != 6 || !b.use_editor || !b.visible || !b.issues.is_empty() {
                    return Err(io::Error::other(format!(
                        "预览文件清单有误 · {:?}",
                        b.issues
                    )));
                }
                s.run_batch(c);
                let md = s
                    .tabs
                    .iter()
                    .find(|t| t.doc.path() == self.scope.join("工作说明.md"))
                    .unwrap();
                md.editor
                    .update(c, |i, c| i.set_value(MARKDOWN.replace("42", "44"), w, c));
            }
            RetryGroup => {
                let b = s.batch.as_ref().unwrap();
                self.record("编辑版本", b)?;
                if !b.finished || (0..b.rows.len()).filter(|&i| b.retryable(i)).count() != 2 {
                    return Err(io::Error::other("未识别两份损坏的报价表"));
                }
                fs::write(self.scope.join("待复核/补单.xlsx"), QUOTE)?;
                fs::write(self.output.join("补单.csv"), "客户补录单")?;
                s.retry_batch(None, c);
            }
            RunGroup | RunOne => {
                let b = s.batch.as_ref().unwrap();
                let expected = if matches!(stage, RunGroup) { 2 } else { 1 };
                if b.entries.len() != expected
                    || b.entries
                        .iter()
                        .any(|e| e.skipped || !e.source().starts_with(self.scope.join("待复核")))
                {
                    return Err(io::Error::other("重试预览包含无关项目或无法执行"));
                }
                s.run_batch(c);
            }
            RetryOne => {
                let b = s.batch.as_ref().unwrap();
                self.record("重试失败项", b)?;
                let row = (0..b.rows.len())
                    .find(|&i| b.retryable(i))
                    .ok_or_else(|| io::Error::other("缺少仍待重试的项目"))?;
                fs::write(self.scope.join("待复核/复核.xlsx"), QUOTE)?;
                s.retry_batch(Some(row), c);
            }
            DiskOptions => {
                let b = s.batch.as_mut().unwrap();
                if b.entries.len() != 6 {
                    return Err(io::Error::other("重新预览未恢复客户目录"));
                }
                b.use_editor = false;
                for r in &mut b.requests {
                    r.enabled = !r.source.starts_with(self.scope.join("待复核"));
                    r.collision = Collision::Skip;
                    if let Some(pdf) = Route::choices(&r.source)
                        .iter()
                        .find(|v| v.extension() == "pdf")
                    {
                        r.route = *pdf;
                    }
                }
                s.refresh_batch(false, c);
            }
            RunDisk => {
                s.run_batch(c);
            }
            Finish => {
                self.record("磁盘版本", s.batch.as_ref().unwrap())?;
                s.begin_batch(self.scope.join("附件.pdf"), c);
            }
            RunSkip => s.run_batch(c),
            CheckSkip => {
                let batch = s.batch.as_ref().unwrap();
                if !matches!(batch.rows.as_slice(), [Some(Progress::Skipped(note))] if note.contains("第 2 页"))
                    || self.scope.join("附件.txt").exists()
                {
                    return Err(io::Error::other("跳过逐文件检查后仍发布了文字或状态错误"));
                }
                self.record("跳过扫描附件", batch)?;
                let contract = self.directory.join("修订协议.docx");
                fs::write(
                    &contract,
                    include_bytes!("../../../../core/tests/fixtures/revised-contract.docx"),
                )?;
                s.begin_batch(contract, c);
            }
            WordRoute => {
                let batch = s.batch.as_mut().unwrap();
                if batch.requests.len() != 1 {
                    return Err(io::Error::other("修订合同预览包含其他文件"));
                }
                batch.requests[0].route = Route::WordPdf;
                s.refresh_batch(false, c);
            }
            RunRevised => s.run_batch(c),
            RevisedWritten => {
                let batch = s.batch.as_ref().unwrap();
                if !matches!(batch.rows.as_slice(), [Some(Progress::Written(note))] if note == "最终正文 · 2 页")
                {
                    return Err(io::Error::other(format!(
                        "确认修订合同后未生成最终正文 · {:?}",
                        batch.rows
                    )));
                }
                let quote = self.directory.join("长编码.xlsx");
                fs::write(
                    &quote,
                    include_bytes!("../../../../core/tests/fixtures/quote-wrap.xlsx"),
                )?;
                s.begin_batch(quote, c);
            }
            WrapRoute => {
                let batch = s.batch.as_mut().unwrap();
                batch.requests[0].route = Route::SheetPdf;
                s.refresh_batch(false, c);
            }
            RunWrap => s.run_batch(c),
            WrappedWritten => {
                let b = s.batch.as_ref().unwrap();
                if !matches!(b.rows.as_slice(), [Some(Progress::Written(note))]
                    if note.contains("按列宽换行") && !note.contains("被裁切"))
                {
                    return Err(io::Error::other(format!(
                        "工作表换行交付失败 · {:?}",
                        b.rows
                    )));
                }
            }
        }
        if matches!(stage, Reopen) && !self.output.join("复核.csv").is_file() {
            return Err(io::Error::other("单项重试缺少交付文件"));
        }
        Ok(true)
    }
}
