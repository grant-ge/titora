//! Reopen files saved by desktop Office and send edited copies back through
//! the same grid, paragraph editor and Save As operation as a user.
use super::*;

pub(crate) struct OfficeReturnCheck {
    pub(crate) directory: PathBuf,
    quote: PathBuf,
    contract: PathBuf,
}

impl OfficeReturnCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        quote: PathBuf,
        contract: PathBuf,
    ) -> io::Result<Self> {
        let quote = quote.canonicalize()?;
        let contract = contract.canonicalize()?;
        fs::create_dir(&directory)?;
        Ok(Self {
            directory: directory.canonicalize()?,
            quote,
            contract,
        })
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &mut Window, c: &mut App) {
        view.update(c, |s, c| s.open(self.quote.clone(), w, c));
        Workspace::after_open(view, w, move |view, w, c| {
            if let Err(error) = view.update(c, |s, c| self.edit_quote(s, w, c)) {
                self.finish(Err(error), c);
                return;
            }
            view.update(c, |s, c| s.open(self.contract.clone(), w, c));
            Workspace::after_open(view, w, move |view, w, c| {
                let result = view.update(c, |s, c| self.edit_contract(s, w, c));
                self.finish(result, c);
            });
        });
    }

    fn finish(&self, result: io::Result<()>, c: &mut App) {
        let text = result.map_or_else(|e| format!("{e}\n"), |_| "OK\n".to_owned());
        if let Err(e) = fs::write(self.directory.join("return.txt"), text) {
            eprintln!("{e}");
        }
        c.quit();
    }

    fn edit_quote(
        &self,
        s: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        let i = s.active.ok_or_else(|| io::Error::other(&*s.status))?;
        let WorkspaceFile::Excel(book) = &mut s.tabs[i].doc else {
            return Err(io::Error::other("未打开 Excel 改价副本"));
        };
        if book.path() != self.quote || book.cell(0, "C2")? != docone_core::CellValue::Number(100.)
        {
            return Err(io::Error::other("Excel 改价副本的单价有误"));
        }
        s.change_grid(i, 0, 1, 1, Some("C2".into()), w, c);
        s.paste_grid_text(i, "105", w, c)?;
        self.save_copy(s, i, "报价复核.xlsx", c)
    }

    fn edit_contract(
        &self,
        s: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        let i = s.active.ok_or_else(|| io::Error::other(&*s.status))?;
        let WorkspaceFile::Word(word) = &s.tabs[i].doc else {
            return Err(io::Error::other("未打开 Word 修订副本"));
        };
        if word.path() != self.contract {
            return Err(io::Error::other("未激活 Word 修订副本"));
        }
        let p = (0..word.paragraphs().len())
            .find(|&p| word.text(p) == Some("验收 48 台"))
            .ok_or_else(|| io::Error::other("缺少 Word 修改的验收数量"))?;
        s.edit_paragraph(i, p, w, c);
        if s.tabs[i].paragraph != Some(p) {
            return Err(io::Error::other("条款未进入编辑状态"));
        }
        s.tabs[i].editor.update(c, |field, c| {
            field.replace_text_in_range(Some(3..5), "50", w, c)
        });
        self.save_copy(s, i, "合同复核.docx", c)
    }

    fn save_copy(
        &self,
        s: &mut Workspace,
        i: usize,
        name: &str,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        let target = self.directory.join(name);
        let tab = &mut s.tabs[i];
        tab.sync_editor(c)?;
        let text = tab.editor.read(c).committed_value();
        s.write_tab(i, Some(&target), text.as_ref(), c);
        if s.tabs[i].doc.path() != target {
            return Err(io::Error::other(&*s.status));
        }
        Ok(())
    }
}
