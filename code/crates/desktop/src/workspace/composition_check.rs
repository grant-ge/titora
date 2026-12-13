//! Exercise document snapshots and history through the platform text input protocol.
use super::*;
use std::ops::Range;

use titora_core::{Document, Workbook};
const INITIAL: &str = "前📄旧值｜尾";
const JUSTIFIED_BODY: &str = "BodyStart 采购双方确认交付计划 the supplier shall review every milestone and certify the final specifications before delivery. The parties agree to verify the signed contracts and all supporting documents at each acceptance meeting. 双方确认 payment follows completion of the inspection. BodyTail";
const JUSTIFIED_CELL: &str = "本合同约定采购各方审阅交付材料并在约定期限内签署确认所有数量单价服务范围及验收日期均以书面记录为准合同附件随货交付签收生效";
const BEFORE: &str = "x前📄旧值｜尾";
const AFTER: &str = "x前📄报价｜尾";

#[derive(Clone, Copy)]
enum TextCommand {
    Mark(&'static str, usize, usize),
    ReplaceMark(&'static str, usize, usize),
    Commit(&'static str),
    Unmark,
    Probe(usize, usize, usize, usize),
    #[cfg(target_os = "macos")]
    RecordOrigin(&'static str),
    #[cfg(target_os = "macos")]
    RecordWrap(&'static str, &'static str),
}

#[derive(Clone, Copy)]
enum Step {
    StartEditor,
    SearchLiveText,
    ChooseLiveText,
    CheckLiveText,
    CheckReadOnlyText,
    ReplaceSelectedText,
    OpenFindContract,
    EditOpenedParagraph(usize),
    OpenAlignmentContract,
    OpenStyleContract,
    OpenKeepContract,
    #[cfg(any(windows, target_os = "macos"))]
    QueueWordPdf(&'static str),
    CheckStyle(Option<&'static str>),
    SelectParagraph(usize),
    CheckParagraphText(&'static str),
    CheckAlignment(Option<titora_core::WordAlignment>),
    #[cfg(any(windows, target_os = "macos"))]
    RecoverFormat(&'static str),
    WordHits(usize, usize, usize),
    WordRowVisible(usize),
    SaveFindSample(&'static str),
    EnterCell,
    Preview,
    ExportStyle(&'static str, &'static str),
    Panel(&'static str),
    LinkError,
    ClosedLink,
    ClickLink,
    ReturnSource,
    OpenReferences,
    ReviewExport(&'static str),
    ReferencePanel(bool),
    ReferenceRow,
    Exported(&'static str),
    FormatRejected,
    Key(&'static str),
    Input(TextCommand),
    State(&'static str, &'static str, usize, usize),
    AwaitDraft,
    Disk(&'static str, &'static str),
}

use Step::{AwaitDraft, Disk, Input as Send, Key, State};
use TextCommand::{Commit, Mark, Probe, ReplaceMark, Unmark};

const STEPS: &[Step] = &[
    Step::StartEditor,
    Step::EnterCell,
    #[cfg(target_os = "macos")]
    Key("cmd-left"),
    #[cfg(not(target_os = "macos"))]
    Key("home"),
    Key("x"),
    Key("right"),
    Key("right"),
    Key("shift-right"),
    Key("shift-right"),
    State(BEFORE, BEFORE, 4, 6),
    Send(Mark("a😀b", 1, 3)),
    State("x前📄a😀b｜尾", BEFORE, 5, 7),
    Send(Probe(4, 8, 5, 7)),
    Send(Mark("bao", 2, 2)),
    State("x前📄bao｜尾", BEFORE, 6, 6),
    AwaitDraft,
    Disk("编辑之前", INITIAL),
    Key("secondary-s"),
    Disk("组合时保存", BEFORE),
    Send(Mark("", 0, 0)),
    State(BEFORE, BEFORE, 4, 6),
    Send(Mark("baojia", 6, 6)),
    Send(Commit("报价")),
    State(AFTER, AFTER, 6, 6),
    Key("secondary-s"),
    Disk("确认后保存", AFTER),
    Key("secondary-z"),
    State(BEFORE, BEFORE, 4, 6),
    Key("secondary-s"),
    Disk("撤销后保存", BEFORE),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    State(AFTER, AFTER, 6, 6),
    Send(Mark("单", 1, 1)),
    Send(Unmark),
    State("x前📄报价单｜尾", "x前📄报价单｜尾", 7, 7),
    Key("secondary-z"),
    State(AFTER, AFTER, 6, 6),
    Key("secondary-s"),
    Disk("最终保存", AFTER),
    // Re-convert 报价, then widen the marked replacement to include 前📄.
    Send(ReplaceMark("核", 4, 6)),
    Send(ReplaceMark("合", 1, 5)),
    State("x合｜尾", AFTER, 2, 2),
    Send(Mark("", 0, 0)),
    State(AFTER, AFTER, 6, 6),
    Send(Mark("houxuan", 7, 7)),
    Key("secondary-,"),
    Key("escape"),
    State(AFTER, AFTER, 6, 6),
    Disk("最终保存", AFTER),
];

const TEXT_QUERY: &str = "draft needle";
const TEXT_STEPS: &[Step] = &[
    Step::SearchLiveText,
    Step::ChooseLiveText,
    Step::CheckLiveText,
    Key("secondary-a"),
    Step::ReplaceSelectedText,
    Key("backspace"),
    Step::CheckReadOnlyText,
];

const BOLD: &str = "x**前📄报价**｜尾";
const BOTH: &str = "x***前📄报价***｜尾";
const LOCAL: &str = "附件/报价 A(2).md#核价-1";
const WEB: &str = "https://example.org/quote?a=1&b=2";
const LOCAL_SOURCE: &str = "x[**前📄报价**](<附件/报价 A(2).md#核价-1>)｜尾";
const WEB_SOURCE: &str = "x[**前📄报价**](<https://example.org/quote?a=1&amp;b=2>)｜尾";
const REQUIRED: &str = "# 引用交付\n\n![缺图](缺少印章.png)\n\n[条款](#缺少章节)";
const OPTIONAL: &str = "# 引用交付\n\n[附件](稍后提供.pdf)\n\n[本页](#引用交付)";
const FIXED: &str = "# 引用交付\n\n[附件](<附件/报价 A(2).md#核价-1>)\n\n[本页](#引用交付)";
const STYLE_STEPS: &[Step] = &[
    Step::Preview,
    Key("shift-left"),
    Key("shift-left"),
    Key("shift-left"),
    State(AFTER, AFTER, 2, 6),
    Key("secondary-b"),
    Step::FormatRejected,
    State(AFTER, AFTER, 2, 6),
    Key("shift-left"),
    State(AFTER, AFTER, 1, 6),
    Key("secondary-b"),
    State(BOLD, BOLD, 3, 8),
    Key("secondary-i"),
    State(BOTH, BOTH, 4, 9),
    Key("secondary-z"),
    State(BOLD, BOLD, 3, 8),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    State(BOTH, BOTH, 4, 9),
    Key("secondary-s"),
    Disk("组合格式", BOTH),
    Step::ExportStyle("组合格式", BOTH),
    Key("secondary-b"),
    State("x*前📄报价*｜尾", "x*前📄报价*｜尾", 2, 7),
    Key("secondary-i"),
    State(AFTER, AFTER, 1, 6),
    Key("secondary-s"),
    Disk("取消格式", AFTER),
    Key("secondary-b"),
    State(BOLD, BOLD, 3, 8),
    Key("secondary-k"),
    Step::Panel(""),
    Key("enter"),
    Step::LinkError,
    Key("escape"),
    Step::ClosedLink,
    State(BOLD, BOLD, 3, 8),
    Key("secondary-k"),
    Step::Panel(""),
    Send(Commit(LOCAL)),
    Key("enter"),
    Step::ClosedLink,
    State(LOCAL_SOURCE, LOCAL_SOURCE, 4, 9),
    Key("secondary-s"),
    Disk("相对链接", LOCAL_SOURCE),
    Step::ExportStyle("相对链接", LOCAL_SOURCE),
    Step::ClickLink,
    Step::ReturnSource,
    Key("secondary-k"),
    Step::Panel(LOCAL),
    Key("secondary-a"),
    Send(Commit(WEB)),
    Key("enter"),
    Step::ClosedLink,
    State(WEB_SOURCE, WEB_SOURCE, 4, 9),
    Key("secondary-s"),
    Disk("更新链接", WEB_SOURCE),
    Step::ExportStyle("更新链接", WEB_SOURCE),
    Key("secondary-z"),
    State(LOCAL_SOURCE, LOCAL_SOURCE, 4, 9),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    State(WEB_SOURCE, WEB_SOURCE, 4, 9),
    Key("secondary-k"),
    Step::Panel(WEB),
    Key("shift-tab"),
    Key("tab"),
    Key("tab"),
    Key("enter"),
    Step::ClosedLink,
    State(BOLD, BOLD, 3, 8),
    Key("secondary-s"),
    Disk("移除链接", BOLD),
    Key("secondary-b"),
    State(AFTER, AFTER, 1, 6),
    Key("secondary-s"),
    Step::OpenReferences,
    Key("secondary-a"),
    Send(Commit(REQUIRED)),
    Step::ReviewExport("中止导出.docx"),
    Step::ReferencePanel(true),
    Step::ReferenceRow,
    Key("secondary-a"),
    Send(Commit(OPTIONAL)),
    Step::ReviewExport("保留链接.docx"),
    Step::ReferencePanel(false),
    Key("enter"),
    Step::Exported("保留链接.docx"),
    #[cfg(any(windows, target_os = "macos"))]
    Step::ReviewExport("保留链接.pdf"),
    #[cfg(any(windows, target_os = "macos"))]
    Step::ReferencePanel(false),
    #[cfg(any(windows, target_os = "macos"))]
    Key("enter"),
    #[cfg(any(windows, target_os = "macos"))]
    Step::Exported("保留链接.pdf"),
    Key("secondary-a"),
    Send(Commit(FIXED)),
    Step::ReviewExport("修复引用.docx"),
    Step::Exported("修复引用.docx"),
];

const FIND_STEPS: &[Step] = &[
    Step::OpenFindContract,
    Step::EditOpenedParagraph(4),
    #[cfg(target_os = "macos")]
    Key("cmd-right"),
    #[cfg(not(target_os = "macos"))]
    Key("end"),
    Send(Commit("甲方线索")),
    Key("secondary-f"),
    Send(Commit("甲方")),
    Step::WordHits(0, 6, 0),
    Key("shift-enter"),
    Step::WordHits(5, 6, 55),
    Step::WordRowVisible(55),
    Key("enter"),
    Step::WordHits(0, 6, 0),
    Step::WordRowVisible(0),
    Key("enter"),
    Step::WordHits(1, 6, 0),
    Key("enter"),
    Step::WordHits(2, 6, 2),
    Key("shift-enter"),
    Key("shift-enter"),
    Step::WordHits(0, 6, 0),
    Key("escape"),
    State("📄 甲方与甲方", "📄 甲方与甲方", 3, 5),
    #[cfg(target_os = "macos")]
    Key("cmd-alt-f"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-h"),
    Step::WordHits(0, 6, 0),
    Send(Commit("乙📄")),
    Key("enter"),
    Step::WordHits(0, 5, 0),
    Key("secondary-s"),
    Step::SaveFindSample("单处替换"),
    Key("secondary-enter"),
    Step::WordHits(0, 1, 3),
    Key("secondary-s"),
    Step::SaveFindSample("全部替换"),
    Key("tab"),
    Key("tab"),
    Key("tab"),
    Key("enter"),
    Step::WordHits(0, 5, 0),
    Key("secondary-s"),
    Step::SaveFindSample("撤销全部"),
    Key("tab"),
    Key("enter"),
    Step::WordHits(0, 1, 3),
    Key("secondary-s"),
    Step::SaveFindSample("重做全部"),
    Step::OpenAlignmentContract,
    Step::EditOpenedParagraph(1),
    Key("secondary-a"),
    Send(Commit("CenterTitle")),
    #[cfg(target_os = "macos")]
    Send(TextCommand::RecordOrigin("left")),
    Key("secondary-shift-a"),
    Key("tab"),
    Key("enter"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Left)),
    Key("tab"),
    Key("enter"),
    Key("escape"),
    #[cfg(target_os = "macos")]
    Send(TextCommand::RecordOrigin("center")),
    Key("secondary-shift-a"),
    Key("tab"),
    Key("enter"),
    Key("escape"),
    #[cfg(target_os = "macos")]
    Send(TextCommand::RecordOrigin("right")),
    Key("secondary-shift-a"),
    Key("secondary-z"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Center)),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Right)),
    Key("secondary-z"),
    Key("escape"),
    Step::SelectParagraph(2),
    Key("secondary-shift-a"),
    Key("tab"),
    Key("tab"),
    Key("tab"),
    Key("enter"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Right)),
    Key("escape"),
    Step::SelectParagraph(5),
    Key("secondary-shift-a"),
    Key("tab"),
    Key("tab"),
    Key("tab"),
    Key("enter"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Right)),
    Key("shift-tab"),
    Key("shift-tab"),
    Key("shift-tab"),
    Key("enter"),
    Step::CheckAlignment(None),
    Key("secondary-z"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Right)),
    Key("escape"),
    Step::SelectParagraph(7),
    Key("secondary-shift-a"),
    Key("tab"),
    Key("tab"),
    Key("tab"),
    Key("tab"),
    Key("enter"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Justify)),
    Key("secondary-z"),
    Step::CheckAlignment(None),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Justify)),
    Key("escape"),
    #[cfg(target_os = "macos")]
    Send(TextCommand::RecordWrap("body", JUSTIFIED_BODY)),
    Key("enter"),
    Send(Commit("跨段\n输入")),
    Step::CheckParagraphText(JUSTIFIED_BODY),
    Step::SelectParagraph(10),
    Key("secondary-shift-a"),
    Key("tab"),
    Key("tab"),
    Key("tab"),
    Key("tab"),
    Key("enter"),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Justify)),
    Key("escape"),
    #[cfg(target_os = "macos")]
    Send(TextCommand::RecordWrap("cell", JUSTIFIED_CELL)),
    #[cfg(any(windows, target_os = "macos"))]
    Step::RecoverFormat("对齐"),
    Key("secondary-s"),
    Step::SaveFindSample("对齐保存"),
    Step::OpenStyleContract,
    Step::EditOpenedParagraph(1),
    Key("secondary-alt-shift-s"),
    Key("enter"),
    Key("down"),
    Key("escape"),
    Step::CheckStyle(None),
    Key("secondary-alt-shift-s"),
    Key("enter"),
    Key("h"),
    Key("e"),
    Key("a"),
    Key("d"),
    Key("enter"),
    Step::CheckStyle(Some("Heading1")),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Center)),
    Key("secondary-z"),
    Step::CheckStyle(None),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Step::CheckStyle(Some("Heading1")),
    Step::SelectParagraph(5),
    Key("secondary-alt-shift-s"),
    Key("enter"),
    Key("n"),
    Key("o"),
    Key("r"),
    Key("enter"),
    Step::CheckStyle(Some("Normal")),
    Key("secondary-alt-shift-s"),
    Key("enter"),
    Key("up"),
    Key("up"),
    Key("enter"),
    Step::CheckStyle(None),
    Key("secondary-z"),
    Step::CheckStyle(Some("Normal")),
    Step::CheckAlignment(Some(titora_core::WordAlignment::Right)),
    #[cfg(any(windows, target_os = "macos"))]
    Step::RecoverFormat("样式"),
    Key("secondary-s"),
    Step::SaveFindSample("样式保存"),
    Step::OpenKeepContract,
    Step::EditOpenedParagraph(1),
    #[cfg(any(windows, target_os = "macos"))]
    Step::QueueWordPdf("分页初稿.pdf"),
    Step::Exported("分页初稿.pdf"),
    Key("secondary-alt-shift-s"),
    Key("enter"),
    Key("c"),
    Key("o"),
    Key("n"),
    Key("enter"),
    Step::CheckStyle(Some("ContractHeading")),
    #[cfg(any(windows, target_os = "macos"))]
    Step::QueueWordPdf("分页定稿.pdf"),
    Key("secondary-z"),
    Step::CheckStyle(None),
    Step::Exported("分页定稿.pdf"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Step::CheckStyle(Some("ContractHeading")),
    #[cfg(any(windows, target_os = "macos"))]
    Step::RecoverFormat("分页"),
    Key("secondary-s"),
    Step::SaveFindSample("分页保存"),
];

pub(crate) struct CompositionCheck {
    pub(crate) directory: PathBuf,
    extension: String,
    step: usize,
    click_attempt: usize,
    started: std::time::Instant,
    #[cfg(target_os = "macos")]
    native: Option<async_channel::Receiver<io::Result<()>>>,
    #[cfg(target_os = "macos")]
    activation_request: Option<std::time::Instant>,
}

impl CompositionCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        extension: &str,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !matches!(extension, "md" | "txt" | "docx" | "xlsx") {
            return Err(io::Error::other("组合输入验收支持 md、txt、docx 和 xlsx"));
        }
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let file = directory.join(format!("中文输入.{extension}"));
        match extension {
            "txt" => {
                initial.push(directory.clone());
                fs::write(&file, INITIAL)?;
                fs::write(directory.join("source.jsonl"), "# **literal**")?;
            }
            "docx" => {
                let seed = directory.join("合同底稿.md");
                fs::write(&seed, format!("{INITIAL}\n\n相邻条款保留。"))?;
                let (doc, text) = Document::open(&seed)?;
                doc.export_docx(&text, &file, Default::default())?;
            }
            "xlsx" => {
                fs::write(
                    &file,
                    include_bytes!("../../../core/tests/fixtures/quote.xlsx"),
                )?;
                let mut book = Workbook::open(&file)?;
                book.set_text(0, "A2", INITIAL)?;
                book.save()?;
            }
            _ => {
                fs::create_dir(directory.join("附件"))?;
                fs::write(
                    directory.join("附件/报价 A(2).md"),
                    "# 核价\n\n旧条款\n\n# 核价\n\n确认交付。\n",
                )?;
                fs::write(&file, INITIAL)?;
            }
        }
        initial.push(file);
        Ok(Self {
            directory,
            extension: extension.into(),
            step: 0,
            click_attempt: 0,
            started: std::time::Instant::now(),
            #[cfg(target_os = "macos")]
            native: None,
            #[cfg(target_os = "macos")]
            activation_request: None,
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, window: &mut Window) {
        Workspace::after_text_save_frame(view, window, move |view, w, cx| {
            match self.advance(&view, w, cx) {
                Ok(true) => return self.run(view, w),
                result => {
                    let message = match result {
                        Ok(false) => "OK\n".to_owned(),
                        Err(e) => format!("第 {} 步失败 · {e}\n", self.step + 1),
                        _ => unreachable!(),
                    };
                    if let Err(e) = fs::write(self.directory.join("composition.txt"), message) {
                        eprintln!("记录中文输入结果失败：{e}");
                    }
                    cx.quit();
                }
            }
        });
    }

    fn advance(
        &mut self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        if self.started.elapsed() > Duration::from_secs(30) {
            let workspace = view.read(c);
            return Err(io::Error::other(format!(
                "等待超时 · {} · 路径 {:?} · 指针次数 {}",
                workspace.status,
                workspace.active.map(|i| workspace.tabs[i].doc.path()),
                self.click_attempt
            )));
        }
        if !view.read(c).opening.pending.is_empty() {
            return Ok(true);
        }
        #[cfg(target_os = "macos")]
        if let Some(receipt) = &self.native {
            match receipt.try_recv() {
                Ok(done) => {
                    self.native = None;
                    match done {
                        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                            if self.activation_request.is_none() {
                                c.activate(true);
                                w.activate_window();
                                self.activation_request = Some(std::time::Instant::now());
                            }
                            if self
                                .activation_request
                                .is_some_and(|t| t.elapsed() >= Duration::from_secs(5))
                            {
                                return Err(err);
                            }
                        }
                        other => {
                            other?;
                            self.activation_request = None;
                            self.step += 1;
                        }
                    }
                }
                Err(async_channel::TryRecvError::Empty) => return Ok(true),
                Err(e) => return Err(io::Error::other(e)),
            }
        }
        let step = STEPS.get(self.step).or_else(|| {
            let extra = match self.extension.as_str() {
                "md" => STYLE_STEPS,
                "txt" => TEXT_STEPS,
                "docx" => FIND_STEPS,
                _ => return None,
            };
            extra.get(self.step.checked_sub(STEPS.len())?)
        });
        let Some(step) = step.copied() else {
            return Ok(false);
        };
        let workspace = view.read(c);
        let tab = workspace
            .active
            .and_then(|i| workspace.tabs.get(i))
            .ok_or_else(|| io::Error::other("没有活动文档"))?;
        let index = workspace.active.unwrap();
        if matches!(step, Step::StartEditor | Step::EnterCell) {
            match (step, self.extension.as_str()) {
                (Step::StartEditor, "docx") => {
                    view.update(c, |s, cx| s.edit_paragraph(index, 0, w, cx))
                }
                (Step::StartEditor, "xlsx") => view.update(c, |s, cx| {
                    s.change_grid(index, 0, 1, 1, Some("A2".into()), w, cx)
                }),
                (Step::EnterCell, "xlsx") => {
                    w.dispatch_keystroke(Keystroke::parse("f2").unwrap(), c);
                }
                _ => {}
            }
            self.step += 1;
            return Ok(true);
        }
        let editor = tab.editor.clone();
        if !workspace.show_settings
            && workspace.link_panel.is_none()
            && workspace.reference_review.is_none()
            && !tab.word_find.as_ref().is_some_and(|f| f.visible)
            && !tab.alignment.as_ref().is_some_and(|a| {
                a.style_focus.contains_focused(w, c) || a.buttons.iter().any(|b| b.is_focused(w))
            })
            && !matches!(
                step,
                Step::ClickLink
                    | Step::ReturnSource
                    | Step::EditOpenedParagraph(_)
                    | Step::ChooseLiveText
            )
            && !editor.focus_handle(c).is_focused(w)
        {
            return Err(io::Error::other("编辑器未聚焦"));
        }
        match step {
            Step::StartEditor | Step::EnterCell => unreachable!(),
            Step::SearchLiveText => {
                editor.update(c, |f, c| {
                    f.set_value(format!("# 原文\n😀{TEXT_QUERY}"), w, c)
                });
                view.update(c, |s, c| s.find_in_folder(w, c));
                let picker = view
                    .read(c)
                    .quick_open
                    .as_ref()
                    .and_then(|(v, _)| v.clone().downcast::<crate::folder_find::FolderFind>().ok())
                    .ok_or_else(|| io::Error::other("Folder search did not open"))?;
                picker
                    .read(c)
                    .input
                    .clone()
                    .update(c, |f, c| f.set_value(TEXT_QUERY, w, c));
            }
            Step::ChooseLiveText => {
                let picker = workspace
                    .quick_open
                    .as_ref()
                    .and_then(|(v, _)| v.clone().downcast::<crate::folder_find::FolderFind>().ok())
                    .ok_or_else(|| io::Error::other("Folder search closed"))?;
                if picker.read(c).hits.is_empty() {
                    return Ok(true);
                }
                w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), c);
            }
            Step::CheckLiveText => {
                let input = editor.read(c);
                if !tab.dirty
                    || fs::read_to_string(tab.doc.path())? != AFTER
                    || input.committed_value().get(input.source_selection()) != Some(TEXT_QUERY)
                    || workspace.quick_open.is_some()
                {
                    return Err(io::Error::other(
                        "Unsaved TXT result did not select the live match",
                    ));
                }
                view.update(c, |s, c| s.open(self.directory.join("source.jsonl"), w, c));
            }
            Step::ReplaceSelectedText => {
                let input = editor.read(c);
                if input.source_selection() != (0.."# **literal**".len()) {
                    return Err(io::Error::other("Read-only source was not selected"));
                }
                editor.update(c, |input, c| {
                    input.replace_text_in_range(None, "replacement", w, c);
                });
            }
            Step::CheckReadOnlyText => {
                if !tab.read_only_source()
                    || tab.dirty
                    || editor.read(c).value().as_str() != "# **literal**"
                {
                    return Err(io::Error::other("Read-only source accepted an edit"));
                }
            }
            Step::EditOpenedParagraph(para) => {
                view.update(c, |s, c| s.edit_paragraph(s.active.unwrap(), para, w, c))
            }
            Step::OpenFindContract => {
                let mut source = String::from(
                    "📄 **甲**方与甲方\n\n| 合同 |\n| --- |\n| 甲方 |\n\n[甲方](https://example.org)\n\n相邻条款。",
                );
                for n in 1..=50 {
                    source.push_str(&format!("\n\n归档条款 {n}。"));
                }
                source.push_str("\n\n签署甲方。");

                let seed = self.directory.join("查找底稿.md");
                fs::write(&seed, &source)?;
                let path = self.directory.join("查找合同.docx");
                Document::open(&seed)?
                    .0
                    .export_docx(&source, &path, Default::default())?;
                fs::copy(&path, self.directory.join("查找原件.docx"))?;
                view.update(c, |s, c| {
                    s.open_files(&[path], w, c);
                });
            }
            Step::OpenAlignmentContract => {
                let seed = self.directory.join("对齐底稿.md");
                let source = format!(
                    "LeftEdge\n\n**Before**\n\nRightEdge\n\n| Start | Neighbour |\n| --- | --- |\n| CellEnd | Untouched |\n\n{JUSTIFIED_BODY}\n\n| 审阅 | 签署归档清单及相关收件人员与确认资料清单 |\n| --- | --- |\n| {JUSTIFIED_CELL} | Date |"
                );
                fs::write(&seed, &source)?;
                let path = self.directory.join("对齐合同.docx");
                Document::open(&seed)?
                    .0
                    .export_docx(&source, &path, Default::default())?;
                fs::copy(&path, self.directory.join("对齐原件.docx"))?;
                view.update(c, |s, c| {
                    s.open_files(&[path], w, c);
                });
            }
            Step::OpenKeepContract => {
                let bytes = include_bytes!("../../../core/tests/fixtures/keep-contract.docx");
                let path = self.directory.join("分页合同.docx");
                fs::write(&path, bytes)?;
                fs::write(self.directory.join("分页原件.docx"), bytes)?;
                view.update(c, |s, c| {
                    s.open_files(&[path], w, c);
                });
            }
            #[cfg(any(windows, target_os = "macos"))]
            Step::QueueWordPdf(name) => {
                view.update(c, |s, c| {
                    s.start_print_job(index, self.directory.join(name), None, w, c)
                })?;
            }
            Step::OpenStyleContract => {
                let path = self.directory.join("样式合同.docx");
                fs::copy(self.directory.join("对齐保存.docx"), &path)?;
                view.update(c, |s, c| {
                    s.open_files(&[path], w, c);
                });
            }
            Step::CheckStyle(expected) => {
                let WorkspaceFile::Word(doc) = &tab.doc else {
                    return Err(io::Error::other("需要 Word 合同"));
                };
                let actual = tab.paragraph.and_then(|p| doc.paragraph_style(p));
                if actual != expected {
                    return Err(io::Error::other(format!(
                        "段落 {:?} 预期样式 {expected:?}，实际 {actual:?}，{}",
                        tab.paragraph, workspace.status
                    )));
                }
            }
            Step::SelectParagraph(p) => view.update(c, |s, c| s.edit_paragraph(index, p, w, c)),
            Step::CheckParagraphText(expected) => {
                if editor.read(c).committed_value().as_str() != expected
                    || editor.read(c).value().as_str() != expected
                {
                    return Err(io::Error::other("单段编辑器接受了跨段输入"));
                }
            }
            Step::CheckAlignment(expected) => {
                let WorkspaceFile::Word(doc) = &tab.doc else {
                    return Err(io::Error::other("需要 Word 合同"));
                };
                if tab
                    .paragraph
                    .is_none_or(|p| doc.direct_alignment(p) != expected)
                {
                    return Err(io::Error::other(format!(
                        "段落 {:?} 对齐不符，预期 {expected:?}，当前 {:?}",
                        tab.paragraph,
                        tab.paragraph.and_then(|p| doc.direct_alignment(p))
                    )));
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            Step::RecoverFormat(label) => {
                let WorkspaceFile::Word(doc) = &tab.doc else {
                    return Err(io::Error::other("需要 Word 合同"));
                };
                let session = Session::load(&workspace.data)?;
                let mut restored = session.restore_tabs(workspace.store.as_ref());
                let recovered = restored
                    .tabs
                    .iter_mut()
                    .find(|t| t.draft.is_some() && t.draft == tab.draft)
                    .ok_or_else(|| io::Error::other("未找到已对齐的恢复草稿"))?;
                let WorkspaceFile::Word(copy) = &mut recovered.document else {
                    return Err(io::Error::other("草稿类型错误"));
                };
                doc.body_pdf_export()?(&self.directory.join(format!("{label}预览.pdf")))?;
                copy.save_as(&self.directory.join(format!("{label}恢复.docx")))?;
                titora_core::WordDocument::open(copy.path())?
                    .export_body_pdf(&self.directory.join(format!("{label}交付.pdf")))?;
            }
            Step::WordHits(selected, count, paragraph) => {
                let Some(f) = tab.word_find.as_ref().filter(|f| f.visible) else {
                    return Err(io::Error::other("未打开 Word 查找面板"));
                };
                if f.progress().1 == 0 {
                    return Ok(true);
                }
                if f.progress() != (selected, count)
                    || f.current().map(|h| h.paragraph) != Some(paragraph)
                {
                    return Err(io::Error::other(format!(
                        "查找结果 {:?}，段落 {:?}，状态 {}",
                        f.progress(),
                        f.current(),
                        workspace.status
                    )));
                }
            }
            Step::WordRowVisible(paragraph) => {
                let scroll = tab
                    .word_scroll
                    .as_ref()
                    .ok_or_else(|| io::Error::other("缺少正文滚动区域"))?;
                // This fixture has one cell per table row and one header before the body.
                let Some(bounds) = scroll.row_bounds(paragraph + 1) else {
                    return Ok(true);
                };
                let viewport = scroll.bounds();
                if bounds.top() < viewport.top() - px(1.)
                    || bounds.bottom() > viewport.bottom() + px(1.)
                {
                    return Ok(true);
                }
            }
            Step::SaveFindSample(name) => {
                if tab.dirty {
                    return Err(io::Error::other(format!(
                        "Word 查找修改未保存：{}",
                        workspace.status
                    )));
                }
                fs::copy(tab.doc.path(), self.directory.join(format!("{name}.docx")))?;
            }
            Step::Preview => view.update(c, |s, c| {
                if !s.preview {
                    s.toggle_preview(c);
                }
            }),
            Step::FormatRejected => {
                if !workspace.status.contains("Markdown 语法边界") {
                    return Err(io::Error::other(format!(
                        "缺少格式提示 · {}",
                        workspace.status
                    )));
                }
            }
            Step::Panel(target) => {
                let Some((form, _)) = &workspace.link_panel else {
                    return Ok(true);
                };
                let form = form.read(c);
                if form.label.read(c).value().as_str() != "前📄报价"
                    || form.address.read(c).value().as_str() != target
                    || !form.address.focus_handle(c).is_focused(w)
                {
                    return Err(io::Error::other("链接表单字段或焦点错误"));
                }
            }
            Step::LinkError => {
                let (form, _) = workspace
                    .link_panel
                    .as_ref()
                    .ok_or_else(|| io::Error::other("缺少链接错误提示"))?;
                if form.read(c).error.is_empty() {
                    return Ok(true);
                }
            }
            Step::ClosedLink => {
                if let Some((form, _)) = &workspace.link_panel {
                    let error = &form.read(c).error;
                    if !error.is_empty() {
                        return Err(io::Error::other(error.clone()));
                    }
                    return Ok(true);
                }
            }
            Step::ClickLink => {
                let destination = self.directory.join("附件/报价 A(2).md");
                if tab.doc.path() == destination {
                    if editor.read(c).cursor_position().line != 4 {
                        return Ok(true);
                    }
                } else {
                    let pane = workspace
                        .markdown_pane
                        .as_ref()
                        .ok_or_else(|| io::Error::other("缺少预览区"))?
                        .read(c);
                    let origin = pane.viewport.bounds().origin;
                    let attempt = self.click_attempt;
                    if attempt >= 240 {
                        return Err(io::Error::other(format!(
                            "点击预览链接后未切换至附件 · {:?} · {}",
                            pane.viewport.bounds(),
                            workspace.status
                        )));
                    }
                    self.click_attempt += 1;
                    let position = origin
                        + point(
                            px(14. + (attempt % 8) as f32 * 8.),
                            px(4. + (attempt / 8 % 9) as f32 * 5.),
                        );
                    native_click(position, false, w)?;
                    return Ok(true);
                }
            }
            Step::ReturnSource => view.update(c, |s, c| {
                s.open_files(&[self.directory.join("中文输入.md")], w, c)
            }),
            Step::OpenReferences => {
                let path = self.directory.join("引用检查.md");
                fs::write(&path, "# 磁盘版本")?;
                fs::write(self.directory.join("中止导出.docx"), "已有交付件")?;
                view.update(c, |s, c| s.open_files(&[path], w, c));
            }
            Step::ReviewExport(name) => {
                #[cfg(any(windows, target_os = "macos"))]
                let output = if name.ends_with(".pdf") {
                    markdown_export::Output::Pdf(None)
                } else {
                    markdown_export::Output::Word
                };
                #[cfg(not(any(windows, target_os = "macos")))]
                let output = markdown_export::Output::Word;
                view.update(c, |s, c| {
                    s.review_markdown_export(
                        index,
                        Default::default(),
                        self.directory.join(name),
                        output,
                        w,
                        c,
                    )
                });
            }
            Step::ReferencePanel(required) => {
                let Some(review) = &workspace.reference_review else {
                    if workspace.document_export_cancel.is_none() {
                        return Err(io::Error::other(workspace.status.clone()));
                    }
                    return Ok(true);
                };
                let actual = review
                    .issues
                    .iter()
                    .map(|i| (i.line, i.required))
                    .collect::<Vec<_>>();
                if required {
                    if actual != [(3, true), (5, true)] {
                        return Err(io::Error::other(format!("必修引用行号错误：{actual:?}")));
                    }
                    if fs::read_to_string(self.directory.join("中止导出.docx"))? != "已有交付件"
                    {
                        return Err(io::Error::other("引用检查提前修改目标"));
                    }
                    let bounds = review.scroll.bounds();
                    if bounds.size.height <= px(0.) {
                        return Ok(true);
                    }
                    native_click(bounds.origin + point(px(35.), px(10.)), false, w)?;
                } else {
                    if actual != [(3, false)] {
                        return Err(io::Error::other(format!("附件提示错误：{actual:?}")));
                    }
                    review.proceed.focus(w);
                    w.refresh();
                }
            }
            Step::ReferenceRow => {
                if workspace.reference_review.is_some() {
                    return Ok(true);
                }
                if editor.read(c).cursor_position().line != 2
                    || workspace.document_export_cancel.is_some()
                {
                    return Err(io::Error::other("引用未定位到缺少图片所在的第 3 行"));
                }
            }
            Step::Exported(name) => {
                if workspace.document_export_cancel.is_some() || workspace.status == "正在正文排印…"
                {
                    return Ok(true);
                }
                if !self.directory.join(name).is_file() || !workspace.status.contains("已导出") {
                    return Err(io::Error::other(format!("{name}：{}", workspace.status)));
                }
            }
            Step::ExportStyle(stage, expected) => {
                let display = workspace
                    .markdown_pane
                    .as_ref()
                    .and_then(|v| v.read(c).display.as_ref().map(|s| s.as_str()));
                if display != Some(expected) {
                    return Err(io::Error::other("分栏预览未显示当前格式"));
                }
                let WorkspaceFile::Markdown(doc) = &tab.doc else {
                    return Err(io::Error::other("验收文档类型有误"));
                };
                doc.export_docx(
                    editor.read(c).committed_value().as_ref(),
                    &self.directory.join(format!("{stage}.docx")),
                    Default::default(),
                )?;
            }
            Key(key) => {
                w.dispatch_keystroke(Keystroke::parse(key).expect("输入验收按键"), c);
            }
            Send(operation) => {
                #[cfg(target_os = "macos")]
                if self.extension != "txt" {
                    // AppKit re-enters GPUI. Deliver this callback on the main thread after
                    // the current window update releases its borrow of the application.
                    let (tx, rx) = async_channel::bounded(1);
                    self.native = Some(rx);
                    let directory = self.directory.clone();
                    c.foreground_executor()
                        .spawn(async move {
                            let _ = tx.try_send(appkit(operation, &directory));
                        })
                        .detach();
                    return Ok(true);
                }
                {
                    let input_editor = workspace
                        .link_panel
                        .as_ref()
                        .and_then(|(form, _)| {
                            let form = form.read(c);
                            [&form.address, &form.label]
                                .into_iter()
                                .find(|field| field.focus_handle(c).is_focused(w))
                                .cloned()
                        })
                        .or_else(|| {
                            let f = tab.word_find.as_ref().filter(|f| f.visible)?;
                            [&f.query, &f.replacement]
                                .into_iter()
                                .find(|field| field.focus_handle(c).is_focused(w))
                                .cloned()
                        })
                        .unwrap_or_else(|| editor.clone());
                    input_editor.update(c, |input, c| -> io::Result<()> {
                        match operation {
                            Mark(text, a, b) => {
                                input.replace_and_mark_text_in_range(None, text, Some(a..b), w, c)
                            }
                            ReplaceMark(text, a, b) => {
                                let length = text.encode_utf16().count();
                                input.replace_and_mark_text_in_range(
                                    Some(a..b),
                                    text,
                                    Some(length..length),
                                    w,
                                    c,
                                );
                            }
                            Commit(text) => input.replace_text_in_range(None, text, w, c),
                            Unmark => input.unmark_text(w, c),
                            #[cfg(target_os = "macos")]
                            TextCommand::RecordOrigin(_) | TextCommand::RecordWrap(_, _) => {
                                return Err(io::Error::other("Layout probes require AppKit"));
                            }
                            Probe(a, b, s, e) => {
                                if input.marked_text_range(w, c) != Some(a..b)
                                    || input.selected_text_range(false, w, c).map(|s| s.range)
                                        != Some(s..e)
                                {
                                    return Err(io::Error::other("组合文本或选区范围不匹配"));
                                }
                            }
                        }
                        Ok(())
                    })?;
                }
            }
            State(visible, saved, a, b) => {
                let (actual, committed, selection) = editor.update(c, |input, c| {
                    (
                        input.value(),
                        input.committed_value(),
                        input.selected_text_range(false, w, c).map(|s| s.range),
                    )
                });
                if actual.as_str() != visible
                    || committed.as_str() != saved
                    || selection != Some(Range { start: a, end: b })
                {
                    return Err(io::Error::other(format!(
                        "显示 {actual:?}，已确认 {committed:?}，选区 {selection:?}"
                    )));
                }
            }
            Disk(stage, expected) => {
                let source = tab.doc.path();
                let (reopened, text) = WorkspaceFile::open(source)?;
                let matches = match reopened {
                    WorkspaceFile::Markdown(_) | WorkspaceFile::Text(_) => text == expected,
                    WorkspaceFile::Word(doc) => doc.text(0) == Some(expected),
                    WorkspaceFile::Excel(mut book) => {
                        book.cell(0, "A2")? == titora_core::CellValue::Text(expected.into())
                    }
                    _ => false,
                };
                if !matches {
                    return Err(io::Error::other(format!("{stage}的磁盘正文不匹配")));
                }
                fs::copy(
                    source,
                    self.directory.join(format!("{stage}.{}", self.extension)),
                )?;
            }
            AwaitDraft => {
                let Some(path) = &tab.draft else {
                    return Ok(true);
                };
                let session = Session::load(&workspace.data)?;
                let mut restored = session.restore_tabs(workspace.store.as_ref());
                let mut recovered = restored
                    .tabs
                    .pop()
                    .filter(|t| {
                        t.draft.as_ref() == Some(path) && t.document.path() == tab.doc.path()
                    })
                    .ok_or_else(|| io::Error::other("无法从磁盘恢复当前编辑草稿"))?;
                recovered.document.save_as(
                    &self.directory.join(format!("草稿恢复.{}", self.extension)),
                    &recovered.text,
                )?;
                fs::copy(path, self.directory.join("组合时的草稿.json"))?;
            }
        }
        self.step += 1;
        Ok(true)
    }
}

#[cfg(target_os = "macos")]
fn appkit(input: TextCommand, directory: &Path) -> io::Result<()> {
    use objc2::{class, msg_send, runtime::AnyObject, sel};
    use objc2_foundation::{NSPoint, NSRange, NSRect, NSString};
    // The application instance, key window and responder are borrowed only for this
    // main-thread callback. These selectors are the NSTextInputClient protocol.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let window: *mut AnyObject = msg_send![app, keyWindow];
        if window.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "AppKit 尚未提供活动窗口",
            ));
        }
        let responder: *mut AnyObject = msg_send![window, firstResponder];
        let accepts: bool = !responder.is_null()
            && msg_send![responder, respondsToSelector: sel!(setMarkedText:selectedRange:replacementRange:)];
        if !accepts {
            return Err(io::Error::other("当前响应者未接入 NSTextInputClient"));
        }
        let current = NSRange::new(isize::MAX as usize, 0);
        match input {
            TextCommand::RecordWrap(name, text) => {
                let mut positions = Vec::new();
                for i in 0..=text.encode_utf16().count() {
                    let mut actual = current;
                    let rect: NSRect = msg_send![responder, firstRectForCharacterRange:NSRange::new(i,0), actualRange:&mut actual as *mut NSRange];
                    if !rect.origin.x.is_finite() || rect.size.height <= 0. {
                        return Err(io::Error::other("两端对齐编辑行没有有效输入坐标"));
                    }
                    positions.push((rect.origin.x, rect.origin.y));
                }
                // Query the native text hit at an interior position on every visible line.
                let mut first = 0;
                let utf16: Vec<_> = text.encode_utf16().collect();
                let mut edges = Vec::new();
                for row in positions.chunk_by(|a, b| a.1 == b.1) {
                    let mut end = (first + row.len()).min(utf16.len());
                    while end > first && utf16[end - 1] == u16::from(b' ') {
                        end -= 1;
                    }
                    let mut actual = current;
                    let rect: NSRect = msg_send![responder, firstRectForCharacterRange:NSRange::new(first,end-first), actualRange:&mut actual as *mut NSRange];
                    if rect.size.width <= 0. || (rect.origin.x - row[0].0).abs() > 1. {
                        return Err(io::Error::other("换行后的文字选区边界无效"));
                    }
                    edges.push(rect.origin.x + rect.size.width);
                    let offset = row.len() / 2;
                    if let Some(next) = row.get(offset + 1) {
                        let (x, y) = row[offset];
                        if next.0 - x > 1. {
                            let point = NSPoint::new((x + next.0) / 2., y + 4.);
                            let hit: usize = msg_send![responder, characterIndexForPoint:point];
                            if hit != first + offset {
                                return Err(io::Error::other(format!(
                                    "两端对齐点击位置 {hit} 与预期 {} 不符",
                                    first + offset
                                )));
                            }
                        }
                    }
                    first += row.len();
                }
                fs::write(
                    directory.join(format!("justify-{name}-edges.json")),
                    serde_json::to_vec(&edges)?,
                )?;
                fs::write(
                    directory.join(format!("justify-{name}.json")),
                    serde_json::to_vec(&positions)?,
                )?;
            }
            TextCommand::RecordOrigin(name) => {
                let mut actual = current;
                let rect: NSRect = msg_send![responder, firstRectForCharacterRange:NSRange::new(0,0), actualRange:&mut actual as *mut NSRange];
                if !rect.origin.x.is_finite() || rect.size.height <= 0. {
                    return Err(io::Error::other("段首无有效输入坐标"));
                }
                fs::write(
                    directory.join(format!("input-{name}.txt")),
                    rect.origin.x.to_string(),
                )?;
            }
            Mark(text, a, b) => {
                let text = NSString::from_str(text);
                let _: () = msg_send![responder, setMarkedText: &*text, selectedRange: NSRange::from(a..b), replacementRange: current];
            }
            ReplaceMark(text, a, b) => {
                let caret = NSRange::new(text.encode_utf16().count(), 0);
                let text = NSString::from_str(text);
                let _: () = msg_send![responder, setMarkedText: &*text, selectedRange: caret, replacementRange: NSRange::from(a..b)];
            }
            Commit(text) => {
                let text = NSString::from_str(text);
                let _: () = msg_send![responder, insertText: &*text, replacementRange: current];
            }
            Unmark => {
                let _: () = msg_send![responder, unmarkText];
            }
            Probe(a, b, s, e) => {
                let marked: NSRange = msg_send![responder, markedRange];
                let selected: NSRange = msg_send![responder, selectedRange];
                let mut actual = NSRange::new(0, 0);
                let rect: NSRect = msg_send![responder, firstRectForCharacterRange:selected, actualRange:&mut actual as *mut NSRange];
                if marked != NSRange::from(a..b)
                    || selected != NSRange::from(s..e)
                    || !rect.size.height.is_finite()
                    || rect.size.height <= 0.
                {
                    return Err(io::Error::other(format!(
                        "AppKit 标记 {marked:?}，选区 {selected:?}，候选窗锚点 {rect:?}"
                    )));
                }
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn native_click(position: Point<Pixels>, shift: bool, _: &Window) -> io::Result<()> {
    appkit_click(position, shift, 1)
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn native_double_click(position: Point<Pixels>, w: &Window) -> io::Result<()> {
    native_click(position, false, w)?;
    #[cfg(target_os = "macos")]
    return appkit_click(position, false, 2);
    #[cfg(windows)]
    return native_click(position, false, w);
}

#[cfg(target_os = "macos")]
fn appkit_click(position: Point<Pixels>, shift: bool, count: isize) -> io::Result<()> {
    appkit_pointer(position, shift, count, &[1, 2])
}

#[cfg(target_os = "macos")]
pub(super) fn native_hover(position: Point<Pixels>) -> io::Result<()> {
    appkit_pointer(position, false, 0, &[5])
}

#[cfg(target_os = "macos")]
fn appkit_pointer(
    position: Point<Pixels>,
    shift: bool,
    count: isize,
    kinds: &[usize],
) -> io::Result<()> {
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::{NSPoint, NSRect};
    // Queue an AppKit event so the preview receives it after this GPUI frame.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let window: *mut AnyObject = msg_send![app, keyWindow];
        if window.is_null() {
            return Err(io::Error::other("缺少活动窗口"));
        }
        let view: *mut AnyObject = msg_send![window, contentView];
        let bounds: NSRect = msg_send![view, bounds];
        let location = NSPoint::new(
            f32::from(position.x) as f64,
            bounds.size.height - f32::from(position.y) as f64,
        );
        let number: isize = msg_send![window, windowNumber];
        let nil: *mut AnyObject = std::ptr::null_mut();
        let modifiers = usize::from(shift) << 17;
        for &kind in kinds {
            let event: *mut AnyObject = msg_send![class!(NSEvent), mouseEventWithType: kind, location: location, modifierFlags: modifiers, timestamp: 0.0f64, windowNumber: number, context: nil, eventNumber: 1isize, clickCount: count, pressure: 0.0f32];
            if event.is_null() {
                return Err(io::Error::other("无法创建鼠标事件"));
            }
            let _: () = msg_send![app, postEvent: event, atStart: false];
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn native_click(
    position: Point<Pixels>,
    shift: bool,
    window: &Window,
) -> io::Result<()> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetActiveWindow() -> *mut std::ffi::c_void;
        fn PostMessageW(hwnd: *mut std::ffi::c_void, msg: u32, wp: usize, lp: isize) -> i32;
    }
    let scale = window.scale_factor();
    let x = (f32::from(position.x) * scale).round() as u16;
    let y = (f32::from(position.y) * scale).round() as u16;
    unsafe {
        let hwnd = GetActiveWindow();
        let position = ((usize::from(y) << 16) | usize::from(x)) as isize;
        if hwnd.is_null()
            || PostMessageW(hwnd, 0x0201, 1 | (usize::from(shift) << 2), position) == 0
            || PostMessageW(hwnd, 0x0202, usize::from(shift) << 2, position) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn native_click(_: Point<Pixels>, _: bool, _: &Window) -> io::Result<()> {
    Err(io::Error::other("当前平台不支持原生预览点击验收"))
}
