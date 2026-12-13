//! Exercise the packaged app using its regular window, editor and save path.
use super::*;

const INITIAL: &str = "# 构建验收\n\n数量 42\n";
const EDITED: &str = "# 构建验收\n\n数量 43\n";
#[cfg(any(windows, target_os = "macos"))]
#[derive(Clone, Copy)]
enum PdfStep {
    Open,
    Quotation,
    Edited,
    Saved,
}

pub(crate) struct StartupCheck {
    pub(crate) directory: PathBuf,
    pub(crate) document: PathBuf,
}

impl StartupCheck {
    pub(crate) fn create(directory: PathBuf) -> io::Result<Self> {
        // Exclusively create the scratch directory before writing any fixtures.
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let document = directory.join("客户 合同.md");
        fs::write(&document, INITIAL)?;
        Ok(Self {
            directory,
            document,
        })
    }

    /// Exercise a cold Finder launch followed by a second Finder request to the same window.
    pub(crate) fn verify_file_open(self, view: Entity<Workspace>, window: &mut Window) {
        self.finder_frame(view, window, std::time::Instant::now(), false);
    }

    fn finder_frame(
        self,
        view: Entity<Workspace>,
        window: &mut Window,
        start: std::time::Instant,
        edited: bool,
    ) {
        window.on_next_frame(move |w, cx| {
            let mut edited = edited;
            let outcome = view.update(cx, |s, c| -> io::Result<bool> {
                if start.elapsed() > Duration::from_secs(60) {
                    return Err(io::Error::other("等待系统传入文件超时"));
                }
                let fixtures = self.directory.with_file_name("Finder 输入");
                let cold = fixtures.join("初稿 #100%.md");
                let Some(tab) = s.tabs.iter().find(|tab| tab.doc.path() == cold) else {
                    return Ok(false);
                };
                if !edited {
                    if tab.editor.read(c).value().as_str() != INITIAL {
                        return Err(io::Error::other("启动时传入的文件内容不匹配"));
                    }
                    tab.editor
                        .update(c, |input, c| input.set_value(EDITED, w, c));
                    let (doc, text) = titora_core::Document::open(&cold)?;
                    doc.export_docx(
                        &text,
                        &self.directory.join("补充 条款.docx"),
                        Default::default(),
                    )?;
                    fs::write(
                        self.directory.join("核价 #1.xlsx"),
                        include_bytes!("../../../core/tests/fixtures/quote.xlsx"),
                    )?;
                    fs::write(
                        self.directory.join("附件 100%.pdf"),
                        include_bytes!("../../../core/tests/fixtures/reader.pdf"),
                    )?;
                    edited = true;
                    fs::write(self.directory.join("finder-ready"), b"ready")?;
                    return Ok(false);
                }
                if !["补充 条款.docx", "核价 #1.xlsx", "附件 100%.pdf"]
                    .iter()
                    .all(|name| {
                        s.tabs
                            .iter()
                            .any(|tab| tab.doc.path() == self.directory.join(name))
                    })
                {
                    return Ok(false);
                }
                if s.tabs.len() != 4
                    || s.tabs.iter().any(|tab| tab.temporary)
                    || !tab.dirty
                    || tab.editor.read(c).value().as_str() != EDITED
                    || fs::read_to_string(&cold)? != INITIAL
                {
                    return Err(io::Error::other("重复打开后，标签、编辑内容或原件不匹配"));
                }
                // The ordinary editor checkpoints on a debounce. Wait for that write
                // before completing the smoke run so the package verifier can reopen it.
                if tab.draft.is_none() {
                    return Ok(false);
                }
                s.open(self.document.clone(), w, c);
                Ok(true)
            });
            match outcome {
                Ok(true) => self.run(view, w),
                Ok(false) => {
                    self.finder_frame(view, w, start, edited);
                }
                Err(e) => self.finish(Err(e), cx),
            }
        });
        window.refresh();
    }
    pub(crate) fn run(self, view: Entity<Workspace>, window: &mut Window) {
        window.on_next_frame(move |w, cx| {
            let loaded = view.update(cx, |workspace, c| {
                let tab = workspace
                    .active
                    .and_then(|index| workspace.tabs.get(index))
                    .ok_or_else(|| io::Error::other("启动时未打开验收文档"))?;
                if tab.doc.path() != self.document || tab.editor.read(c).value().as_str() != INITIAL
                {
                    return Err(io::Error::other("活动文档或初始正文不匹配"));
                }
                tab.editor
                    .update(c, |input, c| input.set_value(EDITED, w, c));
                Ok(())
            });
            if let Err(err) = loaded {
                self.finish(Err(err), cx);
                return;
            }
            w.on_next_frame(move |w, cx| {
                view.update(cx, |workspace, c| workspace.save(false, c));
                Workspace::after_text_save_frame(view, w, move |view, w, cx| {
                    if let Err(err) = self.verify(view.read(cx)) {
                        self.finish(Err(err), cx);
                        return;
                    }
                    #[cfg(any(windows, target_os = "macos"))]
                    {
                        let sheet = self.directory.join("报价.xlsx");
                        if let Err(err) = fs::write(
                            &sheet,
                            include_bytes!("../../../core/tests/fixtures/print-quote.xlsx"),
                        ) {
                            self.finish(Err(err), cx);
                            return;
                        }
                        view.update(cx, |s, c| s.open(sheet, w, c));
                        Workspace::after_open(view, w, move |view, w, cx| {
                            if let Err(err) = view.update(cx, |s, c| self.verify_prints(s, w, c)) {
                                self.finish(Err(err), cx);
                                return;
                            }
                            let pdf = self.directory.join("客户 附件.pdf");
                            if let Err(err) = fs::write(
                                &pdf,
                                include_bytes!("../../../core/tests/fixtures/reader.pdf"),
                            ) {
                                self.finish(Err(err), cx);
                                return;
                            }
                            view.update(cx, |s, c| s.open(pdf.clone(), w, c));
                            self.check_pdf(view, pdf, std::time::Instant::now(), PdfStep::Open, w);
                        });
                    }
                    #[cfg(not(any(windows, target_os = "macos")))]
                    self.finish(Ok(()), cx);
                });
            });
            w.refresh();
        });
        window.refresh();
    }

    fn verify(&self, workspace: &Workspace) -> io::Result<()> {
        if workspace
            .active
            .and_then(|i| workspace.tabs.get(i))
            .is_none_or(|tab| tab.dirty)
            || titora_core::Document::open(&self.document)?.1 != EDITED
        {
            return Err(io::Error::other(format!(
                "保存回读失败 · {}",
                workspace.status
            )));
        }
        let session = Session::load(&workspace.data)?;
        if session
            .active
            .and_then(|i| session.tabs.get(i))
            .is_none_or(|tab| tab.path != self.document)
        {
            return Err(io::Error::other("工作区未记住当前文档"));
        }
        Ok(())
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn verify_prints(
        &self,
        workspace: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        use titora_core::{Document, PdfDocument, WordDocument, Workbook};
        let (doc, text) = Document::open(&self.document)?;
        let markdown = self.directory.join("排印 Markdown.pdf");
        doc.export_markdown_pdf(&text, &markdown, Default::default(), || false)?;
        let contract = self.directory.join("合同.docx");
        doc.export_docx(&text, &contract, Default::default())?;
        let word = self.directory.join("排印 Word.pdf");
        WordDocument::open(&contract)?.export_body_pdf(&word)?;
        let sheet = self.directory.join("报价.xlsx");
        let index = workspace
            .active
            .filter(|&i| workspace.tabs[i].doc.path() == sheet)
            .ok_or_else(|| io::Error::other("验收报价表未打开"))?;
        workspace.change_grid(index, 0, 1, 1, Some("E4:F5".into()), w, c);
        workspace.paste_grid_text(index, "4\t1250.25\r\n5\t102.50", w, c)?;
        workspace.change_grid(index, 1, 1, 1, Some("B1".into()), w, c);
        let tab = &mut workspace.tabs[index];
        let (WorkspaceFile::Excel(live), Some(grid)) = (&mut tab.doc, &tab.grid) else {
            return Err(io::Error::other("未打开报价汇总页"));
        };
        if grid.sheet != 1 || live.copy_values(1, "B1".parse()?)? != "10711.5" {
            return Err(io::Error::other("汇总页未反映明细表的两行改价"));
        }
        workspace.change_grid(index, 0, 1, 1, Some("E4:F5".into()), w, c);
        workspace.save(false, c);
        if workspace.tabs[index].dirty {
            return Err(io::Error::other(workspace.status.clone()));
        }
        let mut book = Workbook::open(&sheet)?;
        if book.copy_values(0, "E4:F5".parse()?)? != "4\t1250.25\r\n5\t102.5" {
            return Err(io::Error::other("保存后两行报价数量与单价发生变化"));
        }
        if book.display_cell(0, "G4")?.text != "5,001.00"
            || book.display_cell(0, "G29")?.text != "10,711.50"
        {
            return Err(io::Error::other("明细网格的金额显示与交付件不符"));
        }
        if book.copy_values(1, "B1".parse()?)? != "10711.5" {
            return Err(io::Error::other("保存后汇总页未保留改价结果"));
        }
        let excel = self.directory.join("排印 Excel.pdf");
        book.export_sheet_pdf(0, &excel)?;
        for (file, count, required) in [
            (markdown, 1, "43"),
            (word, 1, "43"),
            (excel, 2, "10,711.50"),
        ] {
            let pdf = PdfDocument::open(&file)?;
            if pdf.page_count() != count || pdf.search(required, 1, || false)?.hits.is_empty() {
                return Err(io::Error::other(format!(
                    "{} 页数或金额有误",
                    file.display()
                )));
            }
            pdf.export_text(1..=count, &file.with_extension("txt"))?;
        }
        Ok(())
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn check_pdf(
        self,
        view: Entity<Workspace>,
        path: PathBuf,
        start: std::time::Instant,
        mut step: PdfStep,
        w: &mut Window,
    ) {
        w.on_next_frame(move |w, cx| {
            let result = view.update(cx, |s, c| -> io::Result<bool> {
                if start.elapsed() > Duration::from_secs(60) {
                    return Err(io::Error::other(format!(
                        "等待 PDF 页面超时 · {}",
                        s.status
                    )));
                }
                if s.opening.pending.contains_key(&path) {
                    return Ok(false);
                }
                let tab = s
                    .active
                    .and_then(|i| s.tabs.get(i))
                    .filter(|tab| tab.doc.path() == path)
                    .and_then(|tab| tab.pdf.as_ref())
                    .ok_or_else(|| io::Error::other(format!("未打开 PDF 标签 · {}", s.status)))?;
                let reader = tab.view.read(c);
                if reader.document.page_count() != 3 {
                    return Err(io::Error::other("PDF 页数错误"));
                }
                if !reader.bitmap_ready()? {
                    return Ok(false);
                }
                match step {
                    PdfStep::Open if reader.page == 1 => {
                        step = PdfStep::Quotation;
                        tab.view.update(c, |v, c| v.next_page(c));
                        Ok(false)
                    }
                    PdfStep::Quotation if reader.page == 2 && tab.page == 2 => {
                        let matches = reader.document.search("total", 4, || false)?;
                        if matches.hits.iter().map(|h| h.page).collect::<Vec<_>>() != [1, 2, 2] {
                            return Err(io::Error::other("PDF 搜索结果与报价页不匹配"));
                        }
                        let empty = reader
                            .document
                            .export_text(1..=3, &self.directory.join("附件文字.txt"))?;
                        if empty != 1 {
                            return Err(io::Error::other("未识别纯图片附件页"));
                        }
                        let hit = reader
                            .document
                            .search("215.00", 1, || false)?
                            .hits
                            .into_iter()
                            .next()
                            .ok_or_else(|| io::Error::other("未找到验收金额"))?;
                        tab.view.update(c, |v, c| {
                            v.mark_hit(hit, "报价已核对", c);
                            v.rotate(false, c);
                            v.move_to(1, c);
                        });
                        step = PdfStep::Edited;
                        Ok(false)
                    }
                    PdfStep::Edited if reader.page == 1 && tab.page == 1 => {
                        if !reader.document.has_changes() {
                            return Err(io::Error::other("页面整理未生效"));
                        }
                        let pdf_view = tab.view.clone();
                        s.save(false, c);
                        if pdf_view.read(c).document.has_changes() {
                            return Err(io::Error::other("页面整理未保存"));
                        }
                        pdf_view.update(c, |v, c| v.next_page(c));
                        step = PdfStep::Saved;
                        Ok(false)
                    }
                    PdfStep::Saved if reader.page == 2 && tab.page == 2 => {
                        let reopened = titora_core::PdfDocument::open(&path)?;
                        let marks = reopened.annotations(1)?;
                        if !marks
                            .iter()
                            .any(|m| m.highlight && m.contents == "报价已核对")
                        {
                            return Err(io::Error::other("重新打开后缺少报价批注"));
                        }
                        reopened.export_text(1..=3, &self.directory.join("整理后文字.txt"))?;
                        #[cfg(windows)]
                        let image = reopened.render(1, 280)?;
                        #[cfg(target_os = "macos")]
                        let image = reopened.render(1, 280, None)?;
                        if (image.width, image.height) != (280, 170) {
                            return Err(io::Error::other("保存后报价页的方向错误"));
                        }
                        let appendix = self.directory.join("原始附件.pdf");
                        fs::write(
                            &appendix,
                            include_bytes!("../../../core/tests/fixtures/page-review.pdf"),
                        )?;
                        let delivery = self.directory.join("报价合订本.pdf");
                        reopened.export_pages(1..=1, &[appendix], &delivery)?;
                        let book = titora_core::PdfDocument::open(&delivery)?;
                        if book.page_count() != 4
                            || book.outline()?.iter().map(|b| b.page).collect::<Vec<_>>()
                                != [Some(1), Some(2), Some(3), Some(4)]
                        {
                            return Err(io::Error::other("合订本页数或书签目标错误"));
                        }
                        book.export_text(1..=4, &self.directory.join("合订本文字.txt"))?;
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            });
            match result {
                Ok(false) => self.check_pdf(view, path, start, step, w),
                done => self.finish(done.map(|_| ()), cx),
            }
        });
        w.refresh();
    }

    fn finish(&self, result: io::Result<()>, cx: &mut App) {
        let report = match result {
            Ok(()) => format!("Titora {} OK\n", env!("CARGO_PKG_VERSION")),
            Err(err) => format!("FAIL · {err}\n"),
        };
        if let Err(err) = fs::write(self.directory.join("result.txt"), report) {
            eprintln!("无法记录桌面验收结果：{err}");
        }
        cx.quit();
    }
}
