//! Resume a profile written by a previous packaged app with no initial files.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Office,
    Selections,
    Files,
    Pdf,
}
const TEXT: &str = "交付😀\n数量 47 台\n";
pub(crate) struct RecoveryCheck {
    pub(crate) directory: PathBuf,
    source: PathBuf,
    phase: Phase,
    office_active: Option<PathBuf>,
}
impl RecoveryCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        phase: &str,
        replay_from: Option<PathBuf>,
    ) -> io::Result<Self> {
        let (phase, marker) = match phase {
            "office" => (Phase::Office, "print-preview.txt"),
            "selections" => (Phase::Selections, "recovery-office.txt"),
            "files" => (Phase::Files, "result.txt"),
            "pdf" => (Phase::Pdf, "recovery-files.txt"),
            _ => return Err(io::Error::other("未知恢复验收阶段")),
        };
        let source = replay_from.as_ref().unwrap_or(&directory).canonicalize()?;
        let previous = fs::read_to_string(source.join(marker))?;
        let ready = if phase == Phase::Files {
            (previous.starts_with("Titora ") || previous.starts_with("DocOne "))
                && previous.ends_with(" OK\n")
        } else {
            previous == "OK\n"
        };
        if !ready || !source.join("state/session.json").is_file() {
            return Err(io::Error::other("缺少上一阶段的验收配置"));
        }
        // Check the active tab actually saved by the writer. The 0.1.60
        // print check ended on its footnote sample instead of the Markdown tab.
        let office_active = if phase == Phase::Office {
            let session: serde_json::Value =
                serde_json::from_slice(&fs::read(source.join("state/session.json"))?)?;
            let path = session["active"]
                .as_u64()
                .and_then(|i| session["tabs"].get(i as usize))
                .and_then(|t| t["path"].as_str())
                .ok_or_else(|| io::Error::other("原会话没有活动文档路径"))?;
            Some(PathBuf::from(path))
        } else {
            None
        };
        let directory = if replay_from.is_some() {
            if !matches!(phase, Phase::Selections | Phase::Pdf) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "只有新版读取阶段可使用复验目录",
                ));
            }
            let parent = directory.parent().unwrap_or_else(|| Path::new("."));
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            if parent.canonicalize()?.starts_with(&source) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "复验目录须位于旧版资料之外",
                ));
            }
            fs::create_dir(&directory)?;
            let directory = directory.canonicalize()?;
            Self::copy_profile(&source, &directory)?;
            fs::copy(source.join(marker), directory.join(marker))?;
            if phase == Phase::Pdf {
                fs::copy(source.join("恢复初稿.md"), directory.join("恢复初稿.md"))?;
            }
            directory
        } else {
            source.clone()
        };
        Ok(Self {
            directory,
            source,
            phase,
            office_active,
        })
    }

    fn copy_profile(source: &Path, destination: &Path) -> io::Result<()> {
        let input = source.join("state");
        let output = destination.join("state");
        let old_drafts = input.join("drafts");
        let new_drafts = output.join("drafts");
        fs::create_dir_all(&new_drafts)?;
        for entry in fs::read_dir(&old_drafts)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                return Err(io::Error::other("旧版草稿目录包含非普通文件"));
            }
            fs::copy(entry.path(), new_drafts.join(entry.file_name()))?;
        }
        let mut session = Session::load(&input)?;
        // Keep the original document paths. Only the writable recovery files move.
        for tab in &mut session.tabs {
            if let Some(draft) = &mut tab.draft {
                if draft.parent() != Some(old_drafts.as_path()) || !draft.is_absolute() {
                    return Err(io::Error::other("旧版草稿路径不属于本次验收会话"));
                }
                *draft = new_drafts.join(draft.file_name().unwrap());
            }
        }
        session.save(&output)?;
        for filename in ["settings.json", "recent.json"] {
            let path = input.join(filename);
            if path.try_exists()? {
                fs::copy(&path, output.join(filename))?;
            }
        }
        Ok(())
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = view.update(c, |s, c| match self.phase {
                Phase::Office | Phase::Selections => self.office(s, w, c),
                Phase::Files | Phase::Pdf => self.files(s, c),
            });
            self.finish_after_frame(
                view,
                w,
                result,
                std::time::Instant::now() + Duration::from_secs(45),
            );
        });
        w.refresh();
    }

    fn finish_after_frame(
        self,
        view: Entity<Workspace>,
        w: &mut Window,
        result: io::Result<()>,
        deadline: std::time::Instant,
    ) {
        w.on_next_frame(move |w, c| {
            if self.phase == Phase::Pdf
                && result.is_ok()
                && std::time::Instant::now() < deadline
                && view.read(c).tabs.iter().any(|t| t.pdf_copy.is_some())
            {
                self.finish_after_frame(view, w, result, deadline);
                return;
            }
            let result = result.and_then(|_| {
                if self.phase == Phase::Office {
                    view.update(c, |s, c| {
                        let md = self.tab(s, &self.directory.join("工作说明.md"))?;
                        if !s.tabs[md].dirty {
                            return Err(io::Error::other("编辑未产生 Markdown 草稿"));
                        }
                        s.checkpoint(md, c)
                    })?;
                }
                if self.phase == Phase::Files {
                    let s = view.read(c);
                    let i = s.active.ok_or_else(|| io::Error::other("缺少 PDF 标签"))?;
                    if !s.tabs[i].dirty || s.tabs[i].draft.as_ref().is_none_or(|p| !p.is_file()) {
                        return Err(io::Error::other("PDF 修改尚未写入草稿"));
                    }
                }
                if self.phase == Phase::Pdf {
                    self.check_pdf_copy(view.read(c))?;
                }
                Ok(())
            });
            let phase = match self.phase {
                Phase::Office => "office",
                Phase::Selections => "selections",
                Phase::Files => "files",
                Phase::Pdf => "pdf",
            };
            let message = result.map_or_else(|err| format!("{err}\n"), |_| "OK\n".into());
            if let Err(e) = fs::write(
                self.directory.join(format!("recovery-{phase}.txt")),
                message,
            ) {
                eprintln!("{e}");
            }
            c.quit();
        });
        w.refresh();
    }

    fn tab(&self, s: &Workspace, path: &Path) -> io::Result<usize> {
        s.tabs
            .iter()
            .position(|t| t.doc.path() == path)
            .ok_or_else(|| io::Error::other(format!("缺少恢复标签 · {}", path.display())))
    }

    fn copy(
        &self,
        s: &mut Workspace,
        i: usize,
        filename: &str,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        let t = &mut s.tabs[i];
        t.sync_editor(c)?;
        let text = t.editor.read(c).committed_value();
        let path = self.directory.join(filename);
        s.write_tab(i, Some(&path), text.as_ref(), c);
        if s.tabs[i].dirty || s.tabs[i].draft.is_some() || s.tabs[i].doc.path() != path {
            return Err(io::Error::other(&*s.status));
        }
        Ok(())
    }

    fn office(
        &self,
        s: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        let word = self.tab(s, &self.source.join("签署合同.docx"))?;
        let excel = self.tab(s, &self.source.join("采购报价.xlsx"))?;
        let md = self.tab(s, &self.source.join("工作说明.md"))?;
        let tab = &mut s.tabs[excel];
        let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &tab.grid) else {
            return Err(io::Error::other("缺少工作表"));
        };
        if grid.range != Some("B4:G5".parse()?)
            || book.display_cell(grid.sheet, "G29")?.text != "10,711.50"
            || !s.tabs[excel].dirty
            || !s.tabs[word].dirty
            || !matches!(&s.tabs[word].doc,WorkspaceFile::Word(d) if d.text(1)==Some("结算条款"))
        {
            return Err(io::Error::other("报价选区、改价或合同草稿恢复有误"));
        }
        if self.phase == Phase::Office {
            if s.active.map(|i| s.tabs[i].doc.path()) != self.office_active.as_deref() {
                return Err(io::Error::other("活动文档与上一版保存的会话不符"));
            }
            if s.active != Some(md) {
                s.open_path(self.directory.join("工作说明.md"), false, w, c);
            }
            let field = s.tabs[md].editor.clone();
            field.update(c, |input, c| {
                input.set_value(TEXT, w, c);
                input.restore_source_selection("交付😀".len(), 0, c);
            });

            s.open_path(self.directory.join("签署合同.docx"), false, w, c);
            s.edit_paragraph(word, 1, w, c);
            s.tabs[word]
                .editor
                .update(c, |input, c| input.restore_source_selection(12, 6, c));
            s.checkpoint(word, c)?;
            s.save_session(c);
        } else {
            let field = s.tabs[word].editor.read(c);
            let note = s.tabs[md].editor.read(c);
            if s.active != Some(word)
                || s.tabs[word].paragraph != Some(1)
                || !s.tabs[word].editor.focus_handle(c).is_focused(w)
                || field.source_selection() != (6..12)
                || field.cursor() != 6
                || note.value().as_str() != TEXT
                || note.source_selection() != (0.."交付😀".len())
                || note.cursor() != 0
                || !s.tabs[md].dirty
            {
                return Err(io::Error::other(
                    "文字草稿、活动段落、编辑焦点或反向选区恢复有误",
                ));
            }
            self.copy(s, word, "恢复合同.docx", c)?;
            self.copy(s, excel, "恢复报价.xlsx", c)?;
            self.copy(s, md, "恢复说明.md", c)?;
        }
        Ok(())
    }

    fn files(&self, s: &mut Workspace, c: &mut Context<Workspace>) -> io::Result<()> {
        let pdf = self.tab(s, &self.source.join("客户 附件.pdf"))?;
        let sheet = self.tab(s, &self.source.join("报价.xlsx"))?;
        let p = s.tabs[pdf]
            .pdf
            .as_ref()
            .ok_or_else(|| io::Error::other("附件没有阅读视图"))?;
        let reader = p.view.read(c);
        if s.active != Some(pdf)
            || reader.page != 2
            || p.page != 2
            || s.tabs[sheet].grid.as_ref().and_then(|g| g.range) != Some("E4:F5".parse()?)
            || !reader
                .document
                .annotations(1)?
                .iter()
                .any(|a| a.contents == "报价已核对")
        {
            return Err(io::Error::other(
                "PDF 页码、已有批注或已保存报价选区恢复有误",
            ));
        }
        if self.phase == Phase::Files {
            let md = self.tab(
                s,
                &self
                    .directory
                    .with_file_name("Finder 输入")
                    .join("初稿 #100%.md"),
            )?;
            if !s.tabs[md].dirty
                || s.tabs[md].editor.read(c).value().as_str() != "# 构建验收\n\n数量 43\n"
            {
                return Err(io::Error::other("未恢复 Markdown 草稿"));
            }
            let view = p.view.clone();
            let hit = reader
                .document
                .search("total", 10, || false)?
                .hits
                .into_iter()
                .find(|h| h.page == 2)
                .ok_or_else(|| io::Error::other("缺少第 2 页的检索结果"))?;
            if fs::read_to_string(s.tabs[md].doc.path())? == "# 外部修订\n\n数量 99\n" {
                let text = s.tabs[md].editor.read(c).committed_value();
                s.write_tab(md, None, text.as_ref(), c);
                if !s.tabs[md].dirty || s.tabs[md].draft.is_none() {
                    return Err(io::Error::other("外部修改未触发保存冲突"));
                }
            }
            self.copy(s, md, "恢复初稿.md", c)?;
            view.update(c, |v, c| v.mark_hit(hit, "交付复核", c));
        } else {
            if !s.tabs[pdf].dirty
                || !reader
                    .document
                    .annotations(2)?
                    .iter()
                    .any(|a| a.contents == "交付复核")
            {
                return Err(io::Error::other("PDF 草稿的批注未恢复"));
            }
            s.tabs[pdf].sync_editor(c)?;
            s.write_tab(pdf, Some(&self.directory.join("恢复附件.pdf")), "", c);
        }
        Ok(())
    }

    fn check_pdf_copy(&self, s: &Workspace) -> io::Result<()> {
        let target = self.directory.join("恢复附件.pdf");
        let tab = &s.tabs[self.tab(s, &target)?];
        if tab.dirty || tab.draft.is_some() {
            return Err(io::Error::other("另存 PDF 后仍有未提交草稿"));
        }
        let reopened = titora_core::PdfDocument::open(&target)?;
        if !reopened
            .annotations(1)?
            .iter()
            .any(|a| a.contents == "报价已核对")
            || !reopened
                .annotations(2)?
                .iter()
                .any(|a| a.contents == "交付复核")
        {
            return Err(io::Error::other("另存的 PDF 缺少已恢复的批注"));
        }
        Ok(())
    }
}
