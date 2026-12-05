//! Exercise the formula field, grid history and Save handlers with a filtered quote.
use super::*;

pub(crate) struct MultiCriteriaCheck {
    pub(crate) directory: PathBuf,
    returned: Option<PathBuf>,
}

impl MultiCriteriaCheck {
    pub(crate) fn prepare(directory: PathBuf, initial: &mut Vec<PathBuf>) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let path = directory.join("项目报价.xlsx");
        fs::write(
            &path,
            include_bytes!("../../../../core/tests/fixtures/filtered-quote.xlsx"),
        )?;
        let mut book = Workbook::open(&path)?;
        for (addr, text) in [
            ("D1", "Amount"),
            ("E1", "Open amount"),
            ("G1", "Open count"),
            ("H1", "Mean price"),
            ("I1", "Status"),
            ("I2", "Open"),
            ("I3", "Open"),
            ("I4", "Pending"),
            ("I5", "Open"),
            ("I6", "Open"),
        ] {
            book.set_text(0, addr, text)?;
        }
        book.save()?;
        initial.push(path);
        Ok(Self {
            directory,
            returned: None,
        })
    }

    pub(crate) fn from_returned_file(
        directory: PathBuf,
        source: PathBuf,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        let source = source.canonicalize()?;
        fs::create_dir(&directory)?;
        initial.push(source.clone());
        Ok(Self {
            directory: directory.canonicalize()?,
            returned: Some(source),
        })
    }

    fn inspect_returned_quote(
        &self,
        source: &Path,
        ws: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        let i = ws
            .active
            .ok_or_else(|| io::Error::other("回传报价未打开"))?;
        ws.change_grid(i, 0, 2, 8, Some("H2:H6".into()), w, c);
        let tab = &mut ws.tabs[i];
        let range = tab.grid.as_ref().and_then(|g| g.range);
        if range != Some("H2:H6".parse()?) || tab.dirty || tab.doc.path() != source {
            return Err(io::Error::other("未选中原件的均价区域"));
        }
        let WorkspaceFile::Excel(book) = &mut tab.doc else {
            return Err(io::Error::other("需要工作簿"));
        };
        let copied = book.copy_visible_values(0, range.unwrap())?;
        fs::write(self.directory.join("选区.txt"), copied)?;
        book.csv_export(0)?
            .write(&self.directory.join("回传.csv"), CsvDelimiter::Comma, false)?;
        book.sheet_print_revision(0)
            .job(titora_core::SheetPrintOptions::default())(
            &self.directory.join("回传.pdf"),
            None,
            &|| false,
        )?;
        Ok(())
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &mut Window, c: &mut App) {
        w.defer(c, move |w, c| {
            let result = view.update(c, |s, c| match &self.returned {
                Some(source) => self.inspect_returned_quote(source, s, w, c),
                None => self.exercise(s, w, c),
            });
            let report = result.map_or_else(|e| e.to_string(), |_| "OK".into());
            if let Err(e) = fs::write(self.directory.join("multi-criteria.txt"), report) {
                eprintln!("{e}");
            }
            c.quit();
        });
    }

    fn exercise(
        &self,
        ws: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        let i = ws.active.ok_or_else(|| io::Error::other("报价未打开"))?;
        let select = |ws: &mut Workspace,
                      addr: &str,
                      w: &mut Window,
                      c: &mut Context<Workspace>|
         -> io::Result<()> {
            let (row, col) = Workbook::cell_position(addr)?;
            ws.change_grid(i, 0, row, col, Some(addr.into()), w, c);
            let range = ws.tabs[i].grid.as_ref().and_then(|g| g.range);
            if range != Some(addr.parse()?) {
                return Err(io::Error::other(&*ws.status));
            }
            Ok(())
        };
        for (addr, expr) in [
            ("E2", r#"=SUMIFS(D2:D6,C2:C6,"East",I2:I6,"Open")"#),
            ("G2", r#"=COUNTIFS(C2:C6,"E*",I2:I6,"Open")"#),
            ("H2", r#"=AVERAGEIFS(D2:D6,C2:C6,"East",I2:I6,"Open")"#),
            ("H4", r#"=AVERAGEIF(C2:C6,"East",D2)"#),
            ("H6", r#"=AVERAGEIFS(D2:D6,C2:C6,"North",I2:I6,"Open")"#),
        ] {
            select(ws, addr, w, c)?;
            ws.start_formula(i, w, c);
            let field = ws.tabs[i]
                .grid
                .as_ref()
                .and_then(|g| g.formula.as_ref())
                .ok_or_else(|| io::Error::other(&*ws.status))?
                .0
                .clone();
            field.update(c, |f, c| f.set_value(expr, w, c));
            ws.finish_formula(i, true, w, c);
            if ws.tabs[i].grid.as_ref().unwrap().formula.is_some() {
                return Err(io::Error::other(&*ws.status));
            }
        }
        for (stage, edit) in [
            ("初始汇总", None),
            ("改价", Some(("D2", "107"))),
            ("变更状态", Some(("I4", "Open"))),
            ("撤销状态", None),
        ] {
            if let Some((addr, value)) = edit {
                select(ws, addr, w, c)?;
                ws.paste_grid_text(i, value, w, c)?;
            } else if stage == "撤销状态" {
                ws.grid_history(i, false, w, c);
            }
            ws.save(false, c);
            let tab = &ws.tabs[i];
            if tab.dirty {
                return Err(io::Error::other(&*ws.status));
            }
            fs::copy(tab.doc.path(), self.directory.join(format!("{stage}.xlsx")))?;
            if stage == "变更状态" {
                let WorkspaceFile::Excel(book) = &tab.doc else {
                    return Err(io::Error::other("缺少工作簿"));
                };
                book.csv_export(0)?.write(
                    &self.directory.join("交付.csv"),
                    CsvDelimiter::Comma,
                    false,
                )?;
                book.sheet_print_revision(0)
                    .job(titora_core::SheetPrintOptions::default())(
                    &self.directory.join("交付.pdf"),
                    None,
                    &|| false,
                )?;
            }
        }
        Ok(())
    }
}
