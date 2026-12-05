//! Packaged-window acceptance for immutable print previews and returning to the editor.
use super::*;
use Step::*;
#[derive(Debug)]
enum Step {
    EditWord,
    Key(&'static str),
    Page(&'static str, usize, usize, usize),
    Target(&'static str),
    Exported(&'static str),
    Narrow,
    FocusMode,
    Range(&'static str),
    Invalid,
    Collision,
    WordReturned,
    OpenQuote,
    EditQuote,
    QuoteReturned,
    SelectQuoteRows,
    SheetOptionBeforePageRange(usize),
    InvalidAfterLayout,
    RowsReturned,
    OpenMarkdown,
    Review(bool),
    RepairImage,
    HideImage,
    DeliverTo(&'static str),
    MarkdownReturned,
    OpenFootnote,
    OpenTableNotes,
    OpenRevision,
    OpenCommented,
    ChooseComments,
    ChooseFinalText,
    CloseSample,
}
const STEPS: &[Step] = &[
    EditWord,
    Key("shift-left"),
    Key("shift-left"),
    Key("secondary-alt-p"),
    Key("escape"),
    Key("secondary-alt-p"),
    Page("合同首页", 1, 11, 1),
    Key("pagedown"),
    Page("合同第二页", 2, 11, 1),
    Key("pageup"),
    Page("合同回翻", 1, 11, 1),
    Target("合同全本"),
    Key("enter"),
    Exported("合同全本"),
    Narrow,
    Key("secondary-l"),
    Range("0"),
    Invalid,
    Range("5-4"),
    Invalid,
    Range("2-7"),
    Range("2-3"),
    FocusMode,
    Key("enter"),
    Page("合同摘页", 1, 2, 2),
    Key("pagedown"),
    Page("摘页末页", 2, 2, 2),
    Target("已有文件"),
    Key("enter"),
    Collision,
    Target("合同节选"),
    Key("enter"),
    Exported("合同节选"),
    Key("secondary-s"),
    Key("escape"),
    WordReturned,
    OpenQuote,
    EditQuote,
    Key("secondary-alt-p"),
    Page("报价首页", 1, 2, 1),
    Key("pagedown"),
    Page("报价末页", 2, 2, 1),
    Target("改价报价"),
    Key("enter"),
    Exported("改价报价"),
    Key("escape"),
    QuoteReturned,
    SelectQuoteRows,
    Key("secondary-alt-p"),
    Key("secondary-l"),
    SheetOptionBeforePageRange(7),
    SheetOptionBeforePageRange(5),
    SheetOptionBeforePageRange(2),
    FocusMode,
    Key("enter"),
    Page("选区原大左页", 1, 2, 1),
    Key("pagedown"),
    Page("选区原大右页", 2, 2, 1),
    Key("secondary-l"),
    Range("2"),
    FocusMode,
    Key("enter"),
    Page("选区金额页", 1, 1, 2),
    Key("secondary-l"),
    SheetOptionBeforePageRange(1),
    InvalidAfterLayout,
    Key("secondary-l"),
    Range(""),
    FocusMode,
    Key("enter"),
    Page("选区纵向一页宽", 1, 1, 1),
    Target("两项服务"),
    Key("enter"),
    Exported("两项服务"),
    Key("secondary-l"),
    SheetOptionBeforePageRange(4),
    FocusMode,
    Key("enter"),
    Page("选区横向一页宽", 1, 1, 1),
    Key("secondary-l"),
    SheetOptionBeforePageRange(8),
    FocusMode,
    Key("enter"),
    Page("整张报价", 1, 0, 1),
    Key("escape"),
    RowsReturned,
    Key("secondary-alt-p"),
    Page("重新预览报价", 1, 2, 1),
    Key("escape"),
    OpenMarkdown,
    Key("secondary-alt-p"),
    Review(true),
    RepairImage,
    Key("secondary-alt-p"),
    Review(false),
    Key("enter"),
    Page("交付稿全本", 1, 0, 1),
    HideImage,
    Key("secondary-l"),
    Range("1"),
    FocusMode,
    Key("enter"),
    Page("交付稿首页", 1, 1, 1),
    DeliverTo("第一次选择"),
    DeliverTo("最终交付"),
    Page("交付稿新位置", 1, 1, 1),
    Key("enter"),
    Exported("最终交付/工作说明"),
    Key("escape"),
    MarkdownReturned,
    OpenFootnote,
    Key("secondary-alt-p"),
    Page("脚注预览", 1, 1, 1),
    Target("脚注交付"),
    Key("enter"),
    Exported("脚注交付"),
    Key("escape"),
    CloseSample,
    OpenTableNotes,
    Key("secondary-alt-p"),
    Page("报价脚注首页", 1, 0, 1),
    Key("pagedown"),
    Page("报价脚注次页", 2, 0, 1),
    Target("报价脚注交付"),
    Key("enter"),
    Exported("报价脚注交付"),
    Key("escape"),
    CloseSample,
    OpenRevision,
    Key("secondary-alt-p"),
    ChooseFinalText,
    Page("修订合同预览", 1, 2, 1),
    Target("最终正文"),
    Key("enter"),
    Exported("最终正文"),
    Key("escape"),
    CloseSample,
    OpenCommented,
    Key("secondary-alt-p"),
    Page("批注合同正文", 1, 2, 1),
    FocusMode,
    Key("enter"),
    ChooseComments,
    Page("批注合同审阅", 1, 3, 1),
    Key("pagedown"),
    Key("pagedown"),
    Page("批注合同附录", 3, 3, 1),
    Target("带批注交付"),
    Key("enter"),
    Exported("带批注交付"),
    Key("escape"),
    CloseSample,
];
pub(crate) struct PrintCheck {
    pub(crate) directory: PathBuf,
    step: usize,
    started: std::time::Instant,
}
impl PrintCheck {
    pub(crate) fn prepare(directory: PathBuf, initial: &mut Vec<PathBuf>) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let file = directory.join("签署合同.docx");
        fs::write(
            &file,
            include_bytes!("../../../core/tests/fixtures/keep-contract.docx"),
        )?;
        fs::write(
            directory.join("采购报价.xlsx"),
            include_bytes!("../../../core/tests/fixtures/print-quote.xlsx"),
        )?;
        fs::write(directory.join("已有文件.pdf"), b"existing")?;
        initial.push(file);
        Ok(Self {
            directory,
            step: 0,
            started: std::time::Instant::now(),
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &Window, c: &mut App) {
        let window = w.window_handle();
        c.spawn(async move |c| {
            let result = async {
                while let Some(step) = STEPS.get(self.step) {
                    let advanced = c
                        .update_window(window, |_, w, c| {
                            // Keyboard dispatch uses the focus tree of the last rendered frame.
                            w.draw(c).clear();
                            if !view.read(c).opening.pending.is_empty() {
                                return Ok(false);
                            }
                            self.advance(step, &view, w, c)
                        })
                        .map_err(io::Error::other)?
                        .map_err(|e| {
                            io::Error::other(format!("第 {} 步 {step:?} · {e}", self.step + 1))
                        })?;
                    if advanced {
                        self.step += 1;
                    } else if self.started.elapsed() >= Duration::from_secs(45) {
                        let status = view
                            .read_with(c, |s, _| s.status.clone())
                            .map_err(io::Error::other)?;
                        return Err(io::Error::other(format!(
                            "第 {} 步 {step:?} 超时 · {status}",
                            self.step + 1
                        )));
                    }
                    c.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                }
                Ok::<_, io::Error>(())
            }
            .await;
            let message = result.map_or_else(|e| format!("{e}\n"), |_| "OK\n".into());
            if let Err(e) = fs::write(self.directory.join("print-preview.txt"), message) {
                eprintln!("{e}");
            }
            let _ = c.update(|c| c.quit());
        })
        .detach();
    }
    fn advance(
        &self,
        step: &Step,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        let ws = view.read(c);
        let preview = || {
            ws.paper
                .as_ref()
                .ok_or_else(|| io::Error::other("未打开排印预览"))
        };
        let i = ws.active.ok_or_else(|| io::Error::other("没有活动标签"))?;
        match *step {
            EditWord => view.update(c, |s, c| {
                s.edit_paragraph(i, 1, w, c);
                s.tabs[i].editor.update(c, |input, c| {
                    input.replace_text_in_range(Some(0..4), "结算条款", w, c)
                });
            }),
            Key(key) => {
                w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
            }
            Page(label, page, pages, start) => {
                if ws.paper.is_none() && ws.document_export_cancel.is_some() {
                    return Ok(false);
                }
                let p = preview()?;
                if w.viewport_size().width < px(800.) && p.settings {
                    return Err(io::Error::other("窄窗仍显示设置，预览纸张不可见"));
                }
                if !p.error.is_empty() {
                    return Err(io::Error::other(p.error.clone()));
                }
                let Some((snap, v, r)) = &p.displayed else {
                    return Ok(false);
                };
                let v = v.read(c);
                if !v.bitmap_ready()? || !p.ready(c) {
                    return Ok(false);
                }
                let count = v.document.page_count();
                if v.page != page
                    || *r.start() != start
                    || (pages == 0 && count < 2)
                    || (pages != 0 && count != pages)
                {
                    return Err(io::Error::other(format!(
                        "预览页或范围不符：第 {} 页，共 {} 页，范围 {r:?}",
                        v.page,
                        v.document.page_count()
                    )));
                }
                fs::write(
                    self.directory.join(format!("{label}.png")),
                    v.bitmap_png().unwrap(),
                )?;
                if let Some(scope) = &snap.sheet {
                    fs::write(
                        self.directory.join(format!("{label}-排印范围.txt")),
                        &scope.description,
                    )?;
                }
                fs::copy(snap.doc.path(), self.directory.join(format!("{label}.pdf")))?;
            }
            Target(label) => {
                view.update(c, |s, _| {
                    let p = s.paper.as_mut().unwrap();
                    p.destination = Some(self.directory.join(format!("{label}.pdf")));
                    p.last.focus(w);
                });
            }
            Exported(label) => {
                let p = preview()?;
                if !p.error.is_empty() {
                    return Err(io::Error::other(p.error.clone()));
                }
                if !self.directory.join(format!("{label}.pdf")).exists() || !p.ready(c) {
                    return Ok(false);
                }
            }
            FocusMode => preview()?.mode.focus(w),
            Narrow => w.resize(size(px(650.), px(490.))),
            Range(value) => {
                let p = preview()?;
                if !p.settings
                    || w.viewport_size().width >= px(800.)
                    || !p.range.focus_handle(c).is_focused(w)
                {
                    return Err(io::Error::other("窄窗未切换到页码输入框"));
                }
                p.range.clone().update(c, |input, c| {
                    let end = input.value().encode_utf16().count();
                    input.replace_text_in_range(Some(0..end), value, w, c);
                });
            }
            Invalid => {
                let p = preview()?;
                if p.error.is_empty() || p.ready(c) || p.displayed.is_some() {
                    return Err(io::Error::other("无效范围仍可导出"));
                }
            }
            Collision => {
                let p = preview()?;
                if p.error.is_empty() {
                    return Ok(false);
                }
                if fs::read(self.directory.join("已有文件.pdf"))? != b"existing" {
                    return Err(io::Error::other("重名目标被覆盖"));
                }
            }
            WordReturned => {
                let tab = &ws.tabs[i];
                if ws.paper.is_some()
                    || !tab.dirty
                    || tab.paragraph != Some(1)
                    || !tab.editor.focus_handle(c).is_focused(w)
                    || tab.editor.read(c).committed_value().as_str() != "结算条款"
                    || tab.editor.clone().update(c, |input, c| {
                        input.selected_text_range(false, w, c).map(|r| r.range)
                    }) != Some(2..4)
                    || titora_core::WordDocument::open(&self.directory.join("签署合同.docx"))?
                        .text(1)
                        != Some("合同条款")
                {
                    return Err(io::Error::other("未恢复合同焦点、选区、草稿或原件"));
                }
            }
            OpenQuote => view.update(c, |s, c| s.open(self.directory.join("采购报价.xlsx"), w, c)),
            EditQuote => view.update(c, |s, c| -> io::Result<()> {
                let i = s.active.unwrap();
                s.change_grid(i, 0, 1, 1, Some("E4:F5".into()), w, c);
                s.paste_grid_text(i, "4\t1250.25\r\n5\t102.50", w, c)?;
                s.tabs[i].grid.as_ref().unwrap().focus.focus(w);
                Ok(())
            })?,
            CloseSample => {
                if ws.tabs[i].dirty || ws.paper.is_some() {
                    return Err(io::Error::other("排印修改了合同或预览未关闭"));
                }
                view.update(c, |s, c| s.close_active(c));
                let ws = view.read(c);
                if ws
                    .active
                    .is_none_or(|i| ws.tabs[i].doc.path() != self.directory.join("工作说明.md"))
                {
                    return Err(io::Error::other("关闭样本后未返回工作说明"));
                }
            }
            OpenCommented => {
                let path = self.directory.join("批注合同.docx");
                fs::write(
                    &path,
                    include_bytes!("../../../core/tests/fixtures/illustrated-comments.docx"),
                )?;
                view.update(c, |s, c| s.open_files(&[path], w, c));
            }
            ChooseComments => {
                let p = preview()?;
                if !p.settings {
                    return Err(io::Error::other("未显示批注输出选项"));
                }
                p.mode.focus(w);
                w.focus_next();
                w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), c);
            }
            OpenRevision => {
                let path = self.directory.join("修订协议.docx");
                fs::write(
                    &path,
                    include_bytes!("../../../core/tests/fixtures/revised-contract.docx"),
                )?;
                view.update(c, |s, c| s.open_files(&[path], w, c));
            }
            ChooseFinalText => {
                let p = preview()?;
                if !p.settings || p.ready(c) || p.displayed.is_some() || !p.error.is_empty() {
                    return Err(io::Error::other("未选择最终正文时已经排印或未显示选项"));
                }
                p.mode.focus(w);
                w.focus_next();
                w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), c);
            }
            OpenFootnote | OpenTableNotes => {
                let (name, data): (&str, &[u8]) = match step {
                    OpenTableNotes => (
                        "报价脚注.docx",
                        include_bytes!("../../../core/tests/fixtures/table-footnotes.docx"),
                    ),
                    _ => (
                        "脚注协议.docx",
                        include_bytes!("../../../core/tests/fixtures/footnote-contract.docx"),
                    ),
                };
                let path = self.directory.join(name);
                fs::write(&path, data)?;
                view.update(c, |s, c| s.open_files(&[path], w, c));
            }
            OpenMarkdown => {
                let path = self.directory.join("工作说明.md");
                fs::write(&path, "# 磁盘版本")?;
                for folder in ["第一次选择", "最终交付", "附件"] {
                    fs::create_dir(self.directory.join(folder))?;
                }
                fs::write(self.directory.join("附件/报价 A.md"), "# 价格")?;
                let source = format!(
                    "# 交付草稿\n\n![签章](印章.png)\n\n[本地报价](<附件/报价 A.md#价格>) · [待签文件](待签.pdf) · [末页](#结尾) · [首页](#交付草稿)\n\n{}\n# 结尾",
                    "现场验收，核对数量。\n\n".repeat(100)
                );
                view.update(c, |s, c| {
                    s.open_files(&[path], w, c);
                    let tab = &s.tabs[s.active.unwrap()];
                    tab.editor
                        .update(c, |e, c| e.replace_text_in_range(Some(0..6), &source, w, c));
                    tab.editor.focus_handle(c).focus(w);
                });
            }
            Review(required) => {
                let Some(review) = &ws.reference_review else {
                    if ws.document_export_cancel.is_some() {
                        return Ok(false);
                    }
                    return Err(io::Error::other(ws.status.clone()));
                };
                if ws.paper.is_some()
                    || review.issues.iter().any(|issue| issue.required) != required
                    || !review
                        .issues
                        .iter()
                        .any(|issue| issue.target == "待签.pdf" && !issue.required)
                {
                    return Err(io::Error::other("缺失引用未正确区分签章和附件"));
                }
                if required {
                    let line = review.issues.iter().find(|i| i.required).unwrap().line;
                    view.update(c, |s, c| s.locate_reference(line, w, c));
                } else {
                    review.proceed.focus(w);
                }
            }
            RepairImage => {
                if ws.tabs[i].editor.read(c).cursor_position().line != 2
                    || ws.reference_review.is_some()
                {
                    return Err(io::Error::other("没有返回签章所在行"));
                }
                fs::write(
                    self.directory.join("印章.png"),
                    include_bytes!("../../../core/tests/fixtures/registration.png"),
                )?;
            }
            HideImage => fs::rename(
                self.directory.join("印章.png"),
                self.directory.join("排印后移动.png"),
            )?,
            DeliverTo(folder) => {
                let file = self.directory.join(folder).join("工作说明.pdf");
                if file.exists() {
                    return Err(io::Error::other("确认前目标已经存在"));
                }
                view.update(c, |s, c| {
                    if s.set_paper_target(file, w, c) || s.paper.as_ref().unwrap().ready(c) {
                        return Err(io::Error::other("更改目录后仍可导出旧链接"));
                    }
                    s.paper.as_ref().unwrap().last.focus(w);
                    Ok(())
                })?;
            }
            MarkdownReturned => {
                let tab = &ws.tabs[i];
                if ws.paper.is_some()
                    || !tab.dirty
                    || !tab.editor.focus_handle(c).is_focused(w)
                    || tab.editor.read(c).cursor_position().line != 2
                    || fs::read_to_string(tab.doc.path())? != "# 磁盘版本"
                    || self.directory.join("第一次选择/工作说明.pdf").exists()
                {
                    return Err(io::Error::other("未恢复 Markdown 草稿、光标或交付位置错误"));
                }
            }
            SelectQuoteRows => {
                view.update(c, |s, c| {
                    s.change_grid(i, 0, 1, 1, Some("B4:G5".into()), w, c);
                    s.tabs[i].grid.as_ref().unwrap().focus.focus(w);
                });
            }
            InvalidAfterLayout => {
                let p = preview()?;
                if p.full.is_none() {
                    return Ok(false);
                }
                if p.full.as_ref().unwrap().doc.page_count() != 1
                    || p.ready(c)
                    || p.displayed.is_some()
                    || !p.error.contains("1 至 1")
                    || p.range.read(c).committed_value().as_str() != "2"
                {
                    return Err(io::Error::other("缩为一页后未保留并阻止失效页码"));
                }
            }
            SheetOptionBeforePageRange(offset) => {
                let p = preview()?;
                if !p.settings || w.viewport_size().width >= px(800.) {
                    return Err(io::Error::other("报价设置未显示"));
                }
                // Use the adjacent page-range field as the keyboard anchor.
                // Clip notices and wrap controls can precede these choices.
                p.range.focus_handle(c).focus(w);
                for _ in 0..offset {
                    w.focus_prev();
                }
                w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), c);
            }
            RowsReturned => {
                let grid = ws.tabs[i].grid.as_ref().unwrap();
                if ws.paper.is_some()
                    || !ws.tabs[i].dirty
                    || grid.range != Some("B4:G5".parse()?)
                    || !grid.focus.is_focused(w)
                {
                    return Err(io::Error::other("排印选项改变了源工作表、网格焦点或选区"));
                }
            }
            QuoteReturned => {
                let tab = &ws.tabs[i];
                let grid = tab
                    .grid
                    .as_ref()
                    .ok_or_else(|| io::Error::other("未返回报价表"))?;
                if ws.paper.is_some()
                    || !tab.dirty
                    || grid.sheet != 0
                    || grid.range != Some("E4:F5".parse()?)
                    || !grid.focus.is_focused(w)
                {
                    return Err(io::Error::other("未恢复原工作表、网格焦点或矩形选区"));
                }
            }
        }
        Ok(true)
    }
}
