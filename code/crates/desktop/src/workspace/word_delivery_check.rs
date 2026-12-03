//! Export a disposable copy through the Markdown review and paper preview used by the desktop.
use super::*;
use serde_json::{Value, json};
use std::time::Instant;

pub(crate) struct WordDeliveryCheck {
    pub(crate) directory: PathBuf,
    interrupt: bool,
}

impl WordDeliveryCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        source: PathBuf,
        interrupt: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let copy = directory.join("source.docx");
        fs::copy(source, &copy)?;
        initial.push(copy);
        Ok(Self {
            directory,
            interrupt,
        })
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &Window, c: &mut App) {
        let window = w.window_handle();
        c.spawn(async move |c| {
            let report = self
                .exercise(view, window, c)
                .await
                .unwrap_or_else(|e| json!({"error":e.to_string()}));
            if let Err(e) = fs::write(self.directory.join("delivery.json"), report.to_string()) {
                eprintln!("{e}");
            }
            let _ = c.update(|c| c.quit());
        })
        .detach();
    }

    async fn exercise(
        &self,
        view: Entity<Workspace>,
        window: AnyWindowHandle,
        c: &mut AsyncApp,
    ) -> io::Result<Value> {
        let markdown = self.directory.join("合同.md");
        let pdf = self.directory.join("合同.pdf");
        let mut notes = String::new();
        view.update(c, |s, c| {
            let i = s.active.ok_or_else(|| io::Error::other("未打开验收合同"))?;
            if s.tabs[i].doc.path() != self.directory.join("source.docx") {
                return Err(io::Error::other("未选中工作副本"));
            }
            s.export_word_markdown_to(i, markdown.clone(), c);
            Ok(())
        })
        .map_err(io::Error::other)??;
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let busy = view
                .update(c, |s, c| {
                    if let Some(review) = &s.word_markdown_review {
                        notes = review.notes.to_string();
                        s.answer_word_markdown(true, c);
                    }
                    s.document_export_cancel.is_some()
                })
                .map_err(io::Error::other)?;
            if !busy {
                break;
            }
            wait(deadline, c).await?;
        }
        if !markdown.is_file() {
            return Err(io::Error::other(
                view.update(c, |s, _| s.status.clone())
                    .map_err(io::Error::other)?,
            ));
        }
        c.update_window(window, |_, w, c| view.update(c, |s, c| s.open_paper(w, c)))
            .map_err(io::Error::other)?;
        if self.interrupt {
            c.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            c.update_window(window, |_, w, c| {
                view.update(c, |s, c| {
                    let preview = s
                        .paper
                        .as_ref()
                        .ok_or_else(|| io::Error::other("未打开排印预览"))?;
                    if preview.full.is_some() || !preview.error.is_empty() {
                        return Err(io::Error::other("排印预览已经结束，未覆盖中途关闭"));
                    }
                    s.close_paper(w, c);
                    s.open_paper(w, c);
                    Ok(())
                })
            })
            .map_err(io::Error::other)??;
        }
        let mut requested = false;
        loop {
            let pages = c
                .update_window(window, |_, w, c| {
                    w.refresh();
                    w.draw(c).clear();
                    view.update(c, |s, c| {
                        let p = s
                            .paper
                            .as_ref()
                            .ok_or_else(|| io::Error::other(s.status.clone()))?;
                        if !p.error.is_empty() {
                            return Err(io::Error::other(p.error.clone()));
                        }
                        if !p.ready(c) {
                            return Ok(None);
                        }
                        if requested {
                            if !pdf.is_file() {
                                return Err(io::Error::other(s.status.clone()));
                            }
                            return Ok(p.full.as_ref().map(|full| full.doc.page_count()));
                        }
                        s.set_paper_target(pdf.clone(), w, c);
                        s.export_paper(pdf.clone(), None, false, c);
                        requested = true;
                        Ok(None)
                    })
                })
                .map_err(io::Error::other)??;
            if let Some(pages) = pages {
                return Ok(
                    json!({"preview_pages":pages,"markdown_review":notes,"reopened_during_print":self.interrupt}),
                );
            }
            wait(deadline, c).await?;
        }
    }
}

async fn wait(deadline: Instant, c: &AsyncApp) -> io::Result<()> {
    if Instant::now() > deadline {
        return Err(io::Error::other("等待合同转换超时"));
    }
    c.background_executor()
        .timer(Duration::from_millis(20))
        .await;
    Ok(())
}
