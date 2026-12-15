//! Real-window integration, isolated profile and inputs. Never touches the clipboard.
use super::*;
use std::time::Instant;
pub(crate) struct OfficeToolsCheck {
    pub(crate) directory: PathBuf,
    step: usize,
    deadline: Instant,
}
impl OfficeToolsCheck {
    pub(crate) fn prepare(directory: PathBuf, initial: &mut Vec<PathBuf>) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        initial.push(directory.clone());
        for (name, bytes) in [
            (
                "quote.xlsx",
                include_bytes!("../../../core/tests/fixtures/filtered-quote.xlsx").as_slice(),
            ),
            (
                "form.pdf",
                include_bytes!("../../../core/tests/fixtures/review-form.pdf").as_slice(),
            ),
            (
                "base.docx",
                include_bytes!("../../../core/tests/fixtures/keep-contract.docx").as_slice(),
            ),
            (
                "revised.docx",
                include_bytes!("../../../core/tests/fixtures/revised-contract.docx").as_slice(),
            ),
        ] {
            let path = directory.join(name);
            fs::write(&path, bytes)?;
            initial.push(path);
        }
        Ok(Self {
            directory,
            step: 0,
            deadline: Instant::now() + Duration::from_secs(45),
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = view.update(c, |s, c| self.advance(s, w, c));
            if let Ok(false) = result
                && Instant::now() < self.deadline
            {
                self.run(view, w);
                return;
            }
            let text = match result {
                Ok(true) => "OK\n".to_owned(),
                other => format!(
                    "stage {} · {other:?} · {}\n",
                    self.step,
                    view.read(c).status
                ),
            };
            if let Err(e) = fs::write(self.directory.join("office-tools.txt"), text) {
                eprintln!("{e}")
            }
            c.quit();
        });
        w.refresh();
    }
    fn advance(
        &mut self,
        s: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<bool> {
        let index = |file: &str| {
            s.tabs
                .iter()
                .position(|t| t.doc.path() == self.directory.join(file))
        };
        let (Some(word), Some(base), Some(sheet), Some(pdf)) = (
            index("revised.docx"),
            index("base.docx"),
            index("quote.xlsx"),
            index("form.pdf"),
        ) else {
            return Ok(false);
        };
        match self.step {
            0 => {
                s.select_document(word, w, c);
                s.preview = true;
                s.pinned = Some(base);
                s.open_review(c);
                s.compare_word(c);
            }
            1 => {
                if s.tabs[word].review.as_ref().is_none_or(|r| r.count() != 4)
                    || s.compared_rows().unwrap_or_default() == 0
                {
                    return Ok(false);
                }
                if s.tabs[word].dirty || s.tabs[base].dirty {
                    return Err(io::Error::other("read-only comparison changed a file"));
                }
                s.change_clause(word_alignment::ClauseChange::Resolve(1, true), w, c);
            }
            2 => {
                if !s.tabs[word].dirty || s.comparison.is_some() {
                    return Err(io::Error::other("revision did not expire comparison"));
                }
                s.change_clause(word_alignment::ClauseChange::Resolve(3, false), w, c);
                let WorkspaceFile::Word(doc) = &s.tabs[word].doc else {
                    unreachable!()
                };
                if doc.text(3) != Some("邮寄") {
                    return Err(io::Error::other("delivery change was not rejected"));
                }
                s.edit_paragraph(word, 1, w, c);
                let start = "交付金额为".len();
                s.tabs[word]
                    .editor
                    .update(c, |f, c| f.restore_source_selection(start, start + 8, c));
                s.add_amount(c);
                if s.amounts.len() != 1 {
                    return Err(io::Error::other("missing Word amount"));
                }
                s.change_clause(
                    word_alignment::ClauseChange::Format(titora_core::WordEmphasis::Bold),
                    w,
                    c,
                );
                s.preview = false;
                s.pinned = None;
                s.select_document(sheet, w, c);
            }
            3 => {
                s.change_grid(sheet, 0, 2, 4, Some("D2".into()), w, c);
                s.add_amount(c);
                if s.amounts.len() != 2 {
                    return Err(io::Error::other("missing cell amount"));
                }
                let WorkspaceFile::Excel(book) = &mut s.tabs[sheet].doc else {
                    unreachable!()
                };
                let text = book.copy_visible_values(0, "A2:C4".parse()?)?;
                if text != "Valve\tEast\r\nBolt\tEast" {
                    return Err(io::Error::other("hidden values copied"));
                }
                s.change_grid(sheet, 0, 2, 5, Some("E2".into()), w, c);
                s.paste_grid_text(sheet, &text, w, c)?;
                s.open_csv_options(sheet, c);
            }
            4 => {
                let WorkspaceFile::Excel(book) = &mut s.tabs[sheet].doc else {
                    unreachable!()
                };
                if book.copy_visible_values(0, "E2:G4".parse()?)? != "Valve\tEast\r\nBolt\tEast" {
                    return Err(io::Error::other("visible paste failed"));
                }
                s.select_document(pdf, w, c);
            }
            5 => {
                let view = &s.tabs[pdf].pdf.as_ref().unwrap().view;
                if view.read(c).budget == 0 {
                    return Ok(false);
                }
                view.update(c, |v, c| {
                    v.set_page_tools(true, c);
                    v.check_recognition(w, c)
                });
            }
            6 => {
                let viewer = s.tabs[pdf].pdf.as_ref().unwrap().view.read(c);
                if !viewer.check_form(c) || viewer.recognized_snapshot().is_none() {
                    return Ok(false);
                }
            }
            _ => return Ok(true),
        }
        self.step += 1;
        c.notify();
        Ok(false)
    }
}
