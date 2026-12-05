//! Exercise the same paragraph editor and toolbar handlers as the interactive contract workflow.
use super::{word_alignment::ClauseChange, *};

enum Case {
    Clause,
    Table,
    RestoreTable,
    Picture,
    RestorePicture,
}

pub(crate) struct ClauseCheck {
    pub(crate) directory: PathBuf,
    step: u8,
    case: Case,
    started: std::time::Instant,
}

impl ClauseCheck {
    pub(crate) fn prepare(
        dir: PathBuf,
        initial: &mut Vec<PathBuf>,
        mode: &str,
        recover: bool,
    ) -> io::Result<Self> {
        let picture = mode == "--verify-word-picture";
        let started = std::time::Instant::now();
        if recover {
            let directory = dir.canonicalize()?;
            let report = if picture { "picture.txt" } else { "row.txt" };
            if fs::read_to_string(directory.join(report))? != "OK\n" {
                return Err(io::Error::other("请先完成同一目录的编辑专项"));
            }
            return Ok(Self {
                directory,
                step: 0,
                started,
                case: if picture {
                    Case::RestorePicture
                } else {
                    Case::RestoreTable
                },
            });
        }
        fs::create_dir(&dir)?;
        let directory = dir.canonicalize()?;
        let p = directory.join("采购合同.docx");
        let (source, case): (&[u8], Case) = match mode {
            "--verify-word-row" => (
                include_bytes!("../../../core/tests/fixtures/table-contract.docx"),
                Case::Table,
            ),
            "--verify-word-picture" => {
                fs::write(
                    directory.join("新印记.jpg"),
                    include_bytes!("../../../core/tests/fixtures/replacement-mark.jpg"),
                )?;
                (
                    include_bytes!("../../../core/tests/fixtures/shared-pictures.docx"),
                    Case::Picture,
                )
            }
            _ => (
                include_bytes!("../../../core/tests/fixtures/numbered-contract.docx"),
                Case::Clause,
            ),
        };
        fs::write(&p, source)?;
        initial.push(p);
        Ok(Self {
            directory,
            step: 0,
            case,
            started,
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = view.update(c, |ws, c| self.advance(ws, w, c));
            let report = match result {
                Ok(false) => {
                    self.step += 1;
                    return self.run(view, w);
                }
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        && self.started.elapsed().as_secs() < 30 =>
                {
                    return self.run(view, w);
                }
                Ok(true) => "OK\n".into(),
                Err(e) => format!("第 {} 步失败 · {e}\n", self.step + 1),
            };
            if let Err(e) = fs::write(
                self.directory.join(match self.case {
                    Case::Table => "row.txt",
                    Case::Clause => "clause.txt",
                    Case::RestoreTable => "row-recovery.txt",
                    Case::Picture => "picture.txt",
                    Case::RestorePicture => "picture-recovery.txt",
                }),
                report,
            ) {
                eprintln!("{e}");
            }
            c.quit();
        });
        w.refresh();
    }
    fn advance(
        &self,
        ws: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<bool> {
        match self.case {
            Case::Picture => return self.advance_picture(ws, w, c),
            Case::RestorePicture => return self.restore_picture(ws, c),
            Case::Table => return self.advance_row(ws, w, c),
            Case::RestoreTable => return self.restore_table(ws, c),
            Case::Clause => {}
        }
        let i = ws.active.ok_or_else(|| io::Error::other("没有活动合同"))?;
        let tab = &ws.tabs[i];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return Err(io::Error::other("当前标签不是合同"));
        };
        match self.step {
            0 => ws.edit_paragraph(i, 1, w, c),
            1 => ws.change_clause(ClauseChange::Insert, w, c),
            2 => {
                if tab.paragraph != Some(2)
                    || !tab.editor.focus_handle(c).is_focused(w)
                    || doc.paragraphs()[2].list_label() != Some("2.")
                {
                    return Err(io::Error::other("新增条款选区、编号或焦点不符"));
                }
                tab.editor.update(c, |f, c| f.set_value("验收 42 台", w, c));
            }
            3 => {
                ws.tabs[i].sync_editor(c)?;
                let WorkspaceFile::Word(doc) = &ws.tabs[i].doc else {
                    unreachable!()
                };
                self.export(doc, "交付")?;
                ws.save(false, c);
            }
            4 | 6 | 8 | 11 | 13 | 15 => {
                if tab.dirty {
                    return Err(io::Error::other(ws.status.clone()));
                }
                let stage = match self.step {
                    4 => "新增",
                    6 => "撤销",
                    8 => "重做",
                    11 => "删除原条款",
                    13 => "还原原条款",
                    _ => "重做删除",
                };
                fs::copy(doc.path(), self.directory.join(format!("{stage}.docx")))?;
                match self.step {
                    4 | 11 => ws.change_clause(ClauseChange::Undo, w, c),
                    6 | 13 => ws.change_clause(ClauseChange::Redo, w, c),
                    8 => ws.edit_paragraph(i, 1, w, c),
                    _ => return Ok(true),
                }
            }
            9 => ws.change_clause(ClauseChange::Delete, w, c),
            10 | 12 | 14 => {
                let expected = if self.step == 12 {
                    "交付设备"
                } else {
                    "验收 42 台"
                };
                if tab.paragraph != Some(1)
                    || !tab.editor.focus_handle(c).is_focused(w)
                    || doc.text(1) != Some(expected)
                    || doc.paragraphs()[1].list_label() != Some("1.")
                {
                    return Err(io::Error::other("删除或还原后首条的焦点、文字或编号不符"));
                }
                if self.step == 10 {
                    self.export(doc, "删条款")?;
                }
                ws.save(false, c);
            }
            5 | 7 => ws.save(false, c),
            _ => unreachable!(),
        }
        Ok(false)
    }
    fn advance_picture(
        &self,
        ws: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<bool> {
        let i = ws.active.ok_or_else(|| io::Error::other("没有活动合同"))?;
        let tab = &ws.tabs[i];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return Err(io::Error::other("当前标签不是合同"));
        };
        match self.step {
            0 => ws.edit_paragraph(i, 3, w, c),
            1 => ws.load_word_picture(3, 1, self.directory.join("新印记.jpg"), w, c),
            2 => {
                if ws.status == "正在读取替换图片…" {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                if !tab.dirty
                    || doc.inline_picture_loader(3, 1)?()?.as_ref()
                        != include_bytes!("../../../core/tests/fixtures/replacement-mark.jpg")
                {
                    return Err(io::Error::other(format!("所选图片未替换 · {}", ws.status)));
                }
                let ready = tab.alignment.as_ref().and_then(|a| a.pictures.as_ref()).is_some_and(|strip|
                    matches!(strip.thumbnails.as_slice(), [Some(first), Some(second)] if first.bytes != second.bytes));
                if !ready {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                self.export(doc, "印章")?;
                ws.save(false, c);
            }
            3 | 5 | 7 => {
                if tab.dirty {
                    return Err(io::Error::other(ws.status.clone()));
                }
                let name = match self.step {
                    3 => "替换",
                    5 => "撤销换图",
                    _ => "重做换图",
                };
                fs::copy(doc.path(), self.directory.join(format!("{name}.docx")))?;
                match self.step {
                    3 => ws.change_clause(ClauseChange::Undo, w, c),
                    5 => ws.change_clause(ClauseChange::Redo, w, c),
                    _ => ws.edit_paragraph(i, 1, w, c),
                }
            }
            4 | 6 => ws.save(false, c),
            8 => {
                tab.editor
                    .update(c, |f, c| f.set_value("交付设备 42 台", w, c));
            }
            9 => {
                ws.checkpoint(i, c)?;
                if ws.tabs[i].draft.is_none() {
                    return Err(io::Error::other("未写入图片草稿"));
                }
                return Ok(true);
            }
            _ => unreachable!(),
        }
        Ok(false)
    }
    fn restore_picture(&self, ws: &mut Workspace, c: &mut Context<Workspace>) -> io::Result<bool> {
        let i = ws
            .active
            .ok_or_else(|| io::Error::other("未恢复合同标签"))?;
        let tab = &ws.tabs[i];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return Err(io::Error::other("未恢复合同"));
        };
        if !tab.dirty
            || doc.text(1) != Some("交付设备 42 台")
            || doc.inline_picture_loader(3, 1)?()?.as_ref()
                != include_bytes!("../../../core/tests/fixtures/replacement-mark.jpg")
        {
            return Err(io::Error::other("未恢复更换的印章与条款文字"));
        }
        ws.save(false, c);
        if !ws.tabs[i].dirty || ws.tabs[i].draft.is_none() {
            return Err(io::Error::other("原件替换未触发保存冲突"));
        }
        let target = self.directory.join("恢复印章.docx");
        let text = ws.tabs[i].editor.read(c).committed_value();
        ws.write_tab(i, Some(&target), text.as_ref(), c);
        if ws.tabs[i].dirty || ws.tabs[i].doc.path() != target {
            return Err(io::Error::other(ws.status.clone()));
        }
        Ok(true)
    }
    fn advance_row(
        &self,
        ws: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<bool> {
        let i = ws.active.ok_or_else(|| io::Error::other("没有活动合同"))?;
        let tab = &ws.tabs[i];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return Err(io::Error::other("当前标签不是合同"));
        };
        match self.step {
            0 => ws.edit_paragraph(i, 6, w, c),
            1 => ws.change_clause(ClauseChange::InsertRow, w, c),
            2 => {
                if tab.paragraph != Some(7)
                    || !tab.editor.focus_handle(c).is_focused(w)
                    || doc.text(7) != Some("")
                {
                    return Err(io::Error::other("新行首格的焦点或初始内容有误"));
                }
                tab.editor.update(c, |f, c| f.set_value("配件", w, c));
            }
            3 => ws.edit_paragraph(i, 8, w, c),
            4 => {
                tab.editor.update(c, |f, c| f.set_value("80.50", w, c));
            }
            5 => {
                ws.tabs[i].sync_editor(c)?;
                let WorkspaceFile::Word(doc) = &ws.tabs[i].doc else {
                    unreachable!()
                };
                self.export(doc, "明细")?;
                ws.save(false, c);
            }
            6 | 8 | 10 | 13 | 15 | 17 => {
                if tab.dirty {
                    return Err(io::Error::other(ws.status.clone()));
                }
                let name = match self.step {
                    6 => "插行",
                    8 => "撤销插行",
                    10 => "重做插行",
                    13 => "删行",
                    15 => "撤销删行",
                    _ => "重做删行",
                };
                fs::copy(doc.path(), self.directory.join(format!("{name}.docx")))?;
                match self.step {
                    6 | 13 => ws.change_clause(ClauseChange::Undo, w, c),
                    8 | 15 => ws.change_clause(ClauseChange::Redo, w, c),
                    10 => ws.edit_paragraph(i, 6, w, c),
                    _ => ws.edit_paragraph(i, 8, w, c),
                }
            }
            11 => ws.change_clause(ClauseChange::DeleteRow, w, c),
            12 | 14 | 16 => {
                let expected = if self.step == 14 { "1,200.00" } else { "80.50" };
                if tab.paragraph != Some(6)
                    || doc.text(6) != Some(expected)
                    || !tab.editor.focus_handle(c).is_focused(w)
                {
                    return Err(io::Error::other("删行后所选金额或焦点有误"));
                }
                if self.step == 12 {
                    self.export(doc, "删除明细")?;
                }
                ws.save(false, c);
            }
            7 | 9 => {
                let expected = if self.step == 7 {
                    (6, "1,200.00")
                } else {
                    (7, "配件")
                };
                if tab.paragraph != Some(expected.0)
                    || doc.text(expected.0) != Some(expected.1)
                    || !tab.editor.focus_handle(c).is_focused(w)
                {
                    return Err(io::Error::other("撤销或重做后的焦点或内容有误"));
                }
                ws.save(false, c);
            }
            18 => ws.change_clause(ClauseChange::DeleteRow, w, c),
            19 => {
                if tab.paragraph != Some(6) || doc.text(6) != Some("80.50") {
                    return Err(io::Error::other("删除末行后未返回上一行金额"));
                }
                tab.editor.update(c, |f, c| f.set_value("88.50", w, c));
            }
            20 => {
                ws.checkpoint(i, c)?;
                if !ws.tabs[i].dirty || ws.tabs[i].draft.is_none() {
                    return Err(io::Error::other("未保留未保存的明细草稿"));
                }
                return Ok(true);
            }
            _ => unreachable!(),
        }
        Ok(false)
    }
    fn restore_table(&self, ws: &mut Workspace, c: &mut Context<Workspace>) -> io::Result<bool> {
        let i = ws
            .active
            .ok_or_else(|| io::Error::other("未恢复合同标签"))?;
        let tab = &ws.tabs[i];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return Err(io::Error::other("恢复标签不是合同"));
        };
        if !tab.dirty
            || doc.text(5) != Some("配件")
            || doc.text(6) != Some("88.50")
            || doc.text(7) != Some("签署人：甲方")
        {
            return Err(io::Error::other("恢复后的明细行、金额或相邻签字页有误"));
        }
        ws.save(false, c);
        if !ws.tabs[i].dirty || ws.tabs[i].draft.is_none() {
            return Err(io::Error::other("外部修改未触发保存冲突"));
        }
        let target = self.directory.join("恢复明细.docx");
        let text = ws.tabs[i].editor.read(c).committed_value();
        ws.write_tab(i, Some(&target), text.as_ref(), c);
        if ws.tabs[i].dirty || ws.tabs[i].doc.path() != target {
            return Err(io::Error::other(ws.status.clone()));
        }
        Ok(true)
    }
    fn export(&self, doc: &titora_core::WordDocument, stem: &str) -> io::Result<()> {
        doc.export_body_pdf(&self.directory.join(format!("{stem}.pdf")))?;
        doc.markdown_export()?
            .prepare(
                &self.directory.join(format!("{stem}.md")),
                &Default::default(),
                || false,
            )?
            .publish(|| false)
            .map(|_| ())
    }
}
