//! Real-window integration, isolated profile and inputs. Never touches the clipboard.
use super::*;
use ribbon::{Command, Page, Target};
use std::time::Instant;
#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Italic,
    Data,
    FirstColumn,
}
struct Painted {
    waiting: Hit,
    center: Option<Point<Pixels>>,
}
impl Global for Painted {}
pub(super) fn observe(button: Stateful<Div>, cmd: Command, c: &App) -> AnyElement {
    if !c.has_global::<Painted>() {
        return button.into_any_element();
    }
    let kind = match cmd {
        Command::Clause(word_alignment::ClauseChange::Format(
            titora_core::WordEmphasis::Italic,
        )) => Hit::Italic,
        Command::Page(Page::Data) => Hit::Data,
        Command::Sheet(grid::RibbonAction::FirstColumn) => Hit::FirstColumn,
        _ => return button.into_any_element(),
    };
    div()
        .flex()
        .flex_shrink_0()
        .child(button)
        .on_children_prepainted(move |areas, _, app| {
            let probe = app.global_mut::<Painted>();
            if probe.waiting == kind {
                probe.center = areas.first().map(|b| b.center())
            }
        })
        .into_any_element()
}
fn expect(kind: Hit, c: &mut App) {
    c.set_global(Painted {
        waiting: kind,
        center: None,
    });
}
fn click(w: &Window, c: &App) -> io::Result<bool> {
    if !w.is_window_active() {
        return Ok(false);
    }
    let Some(p) = c.global::<Painted>().center else {
        return Ok(false);
    };
    composition_check::native_click(p, false, w)?;
    Ok(true)
}

pub(crate) struct OfficeToolsCheck {
    pub(crate) directory: PathBuf,
    step: usize,
    deadline: Instant,
    stale: Option<Target>,
    before: u64,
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
            stale: None,
            before: 0,
            deadline: Instant::now() + Duration::from_secs(45),
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            // Keep the deadline independent of frame callbacks. AppKit may
            // coalesce refreshes while a click or resize is being delivered.
            w.spawn(c, async move |cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(80))
                        .await;
                    let Ok(done) = cx.update(|w, c| {
                        let result = view.update(c, |s, c| self.advance(s, w, c));
                        if let Ok(false) = result
                            && Instant::now() < self.deadline
                        {
                            w.refresh();
                            return false;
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
                        true
                    }) else {
                        break;
                    };
                    if done {
                        break;
                    }
                }
            })
            .detach();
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
            7 if OFFICE.word_ribbon && OFFICE.sheet_ribbon && OFFICE.format => {
                if !w.is_window_active() {
                    c.activate(true);
                    w.activate_window();
                }
                s.select_document(word, w, c);
                s.tabs[word].review = None;
                s.sidebar_collapsed = true;
                s.edit_paragraph(word, 1, w, c);
                let start = "交付金额为".len();
                s.tabs[word]
                    .editor
                    .update(c, |f, c| f.restore_source_selection(start, start + 8, c));
                self.before = s.tabs[word].local_edits;
                expect(Hit::Italic, c);
            }
            8 | 10 | 12 => {
                if !click(w, c)? {
                    return Ok(false);
                }
            }
            9 => {
                if s.tabs[word].local_edits == self.before {
                    return Ok(false);
                }
                self.stale = Some(Target::capture(&s.tabs[word], c));
                s.pinned = Some(sheet);
                s.toggle_edit_groups(w, c);
                s.switch_group(true, w, c);
                if s.active != Some(sheet) {
                    return Err(io::Error::other("wrong active pane"));
                }
                s.run_ribbon(self.stale.unwrap(), Command::Page(Page::Insert), w, c);
                if s.tabs[sheet].ribbon_page != Page::Home {
                    return Err(io::Error::other("stale command crossed panes"));
                }
                expect(Hit::Data, c);
            }
            11 => {
                if s.tabs[sheet].ribbon_page != Page::Data {
                    return Ok(false);
                }
                self.before = s.tabs[sheet].local_edits;
                expect(Hit::FirstColumn, c);
            }
            13 => {
                if s.tabs[sheet].local_edits == self.before {
                    return Ok(false);
                }
                let WorkspaceFile::Excel(book) = &mut s.tabs[sheet].doc else {
                    unreachable!()
                };
                if book
                    .frozen_pane(0)?
                    .is_none_or(|p| p.columns != 1 || p.rows != 0)
                {
                    return Err(io::Error::other("freeze ribbon action failed"));
                }
                s.switch_group(false, w, c);
                if s.active != Some(word) || s.tabs[word].ribbon_page != Page::Home {
                    return Err(io::Error::other("word page not restored"));
                }
                s.switch_group(true, w, c);
                if s.tabs[sheet].ribbon_page != Page::Data {
                    return Err(io::Error::other("data page not restored"));
                }
                s.run_ribbon(Target::capture(&s.tabs[sheet], c), Command::Density, w, c);
                w.resize(size(px(600.), px(640.)));
            }
            14 => {
                if !s.ribbon.compact || s.ribbon.folded {
                    return Err(io::Error::other("compact mode failed"));
                }
                s.run_ribbon(Target::capture(&s.tabs[sheet], c), Command::Fold, w, c);
            }
            15 => {
                if !s.ribbon.folded {
                    return Err(io::Error::other("fold failed"));
                }
                s.run_ribbon(
                    Target::capture(&s.tabs[sheet], c),
                    Command::Page(Page::Formula),
                    w,
                    c,
                );
            }
            16 => {
                if s.ribbon.folded || s.tabs[sheet].ribbon_page != Page::Formula {
                    return Err(io::Error::other("expand failed"));
                }
                fs::write(self.directory.join("ribbon.txt"), "OK\n")?;
            }
            _ => return Ok(true),
        }
        self.step += 1;
        c.notify();
        Ok(false)
    }
}
