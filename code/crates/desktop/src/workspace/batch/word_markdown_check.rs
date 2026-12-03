//! Drive single-file and directory reviews through the workspace event queue.
use super::*;
use gpui::AsyncApp;
use std::time::Instant;

const CONTRACT: &[u8] = include_bytes!("../../../../core/tests/fixtures/revised-contract.docx");
const FOOTNOTE: &[u8] = include_bytes!("../../../../core/tests/fixtures/footnote-contract.docx");
const REVISIONS: &str =
    "按接受修订后的正文导出，修订记录省略 · 正文第 2 段、表 1 第 1 行第 2 个单元格";

pub(crate) struct WordMarkdownCheck {
    pub(crate) directory: PathBuf,
}

impl WordMarkdownCheck {
    pub(crate) fn prepare(directory: PathBuf, initial: &mut Vec<PathBuf>) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let scope = directory.join("合同");
        fs::create_dir(&scope)?;
        let path = scope.join("修订协议.docx");
        fs::write(&path, CONTRACT)?;
        fs::write(scope.join("带脚注协议.docx"), FOOTNOTE)?;
        initial.extend([scope, path]);
        Ok(Self { directory })
    }

    pub(crate) fn run(self, view: Entity<Workspace>, cx: &mut App) {
        cx.spawn(async move |cx| {
            let result = self.exercise(&view, cx).await;
            let message = result.map_or_else(|e| e.to_string(), |_| "OK".to_owned());
            if let Err(e) = fs::write(self.directory.join("word-markdown.txt"), message) {
                eprintln!("{e}");
            }
            let _ = cx.update(|c| c.quit());
        })
        .detach();
    }

    async fn exercise(&self, view: &Entity<Workspace>, cx: &mut AsyncApp) -> io::Result<()> {
        let scope = self.directory.join("合同");
        let single = self.directory.join("单份交付.md");
        let deadline = Instant::now() + Duration::from_secs(45);
        enum Action {
            Back,
            Publish,
            CloseSource,
        }
        for action in [Action::Back, Action::Publish, Action::CloseSource] {
            let target = if matches!(action, Action::CloseSource) {
                self.directory.join("已关闭.md")
            } else {
                single.clone()
            };
            let mut reviewed = false;
            view.update(cx, |s, c| {
                let i = s.active.ok_or_else(|| io::Error::other("未打开合同"))?;
                s.export_word_markdown_to(i, target.clone(), c);
                Ok::<_, io::Error>(())
            })
            .map_err(io::Error::other)??;
            loop {
                let done = view
                    .update(cx, |s, c| {
                        if let Some(review) = &s.word_markdown_review {
                            if !review.notes.contains(REVISIONS)
                                || !review.notes.contains("段前分页设置省略 · 正文第 5 段")
                                || target.exists()
                            {
                                return Err(io::Error::other(format!(
                                    "单份转换的提示或发布时机不符 · {}",
                                    review.notes
                                )));
                            }
                            fs::write(
                                self.directory.join("单份提示.txt"),
                                review.notes.as_bytes(),
                            )?;
                            reviewed = true;
                            if matches!(action, Action::CloseSource) {
                                s.close_active(c);
                            }
                            s.answer_word_markdown(!matches!(action, Action::Back), c);
                            return Ok(false);
                        }
                        Ok(s.document_export_cancel.is_none())
                    })
                    .map_err(io::Error::other)??;
                if done {
                    break;
                }
                wait(cx, deadline).await?;
            }
            if !reviewed || target.exists() != matches!(action, Action::Publish) {
                return Err(io::Error::other("返回编辑或继续导出的结果不符"));
            }
        }
        view.update(cx, |s, c| s.begin_batch(scope.clone(), c))
            .map_err(io::Error::other)?;
        loop {
            let done = view
                .update(cx, |s, c| {
                    let b = s
                        .batch
                        .as_ref()
                        .ok_or_else(|| io::Error::other("缺少批量转换面板"))?;
                    if let Some((source, notes, _, _)) = &b.review {
                        let approve = source == &scope.join("修订协议.docx");
                        let expected = if approve {
                            REVISIONS
                        } else {
                            "脚注及其引用省略 · 正文第 2 段"
                        };
                        if !notes.contains(expected) || source.with_extension("md").exists() {
                            return Err(io::Error::other(format!(
                                "批量转换的提示或发布时机不符 · {notes}"
                            )));
                        }
                        fs::write(
                            self.directory.join(if approve {
                                "批量修订提示.txt"
                            } else {
                                "批量脚注提示.txt"
                            }),
                            notes.as_bytes(),
                        )?;
                        s.answer_batch_review(approve, c);
                    } else if b.finished {
                        if b.rows
                            .iter()
                            .filter(|r| matches!(r, Some(Progress::Written(_))))
                            .count()
                            != 1
                            || b.rows
                                .iter()
                                .filter(|r| matches!(r, Some(Progress::Skipped(_))))
                                .count()
                                != 1
                        {
                            return Err(io::Error::other(format!("批量结果不符 · {:?}", b.rows)));
                        }
                        return Ok(true);
                    } else if !b.loading && !b.running {
                        if b.entries.len() != 2 {
                            return Err(io::Error::other("缺少待转换合同"));
                        }
                        s.run_batch(c);
                    }
                    Ok(false)
                })
                .map_err(io::Error::other)??;
            if done {
                break;
            }
            wait(cx, deadline).await?;
        }
        let text = fs::read_to_string(&single)?;
        if fs::read_to_string(scope.join("修订协议.md"))? != text
            || scope.join("带脚注协议.md").exists()
            || fs::read(scope.join("修订协议.docx"))? != CONTRACT
            || fs::read(scope.join("带脚注协议.docx"))? != FOOTNOTE
            || !text.contains("7,250.50")
            || !text.contains("现场验收")
            || text.contains("6,800.00")
            || text.contains("邮寄")
        {
            return Err(io::Error::other("合同正文、原件或跳过的文件不符"));
        }
        Ok(())
    }
}
async fn wait(cx: &AsyncApp, deadline: Instant) -> io::Result<()> {
    if Instant::now() > deadline {
        return Err(io::Error::other("等待转换验收超时"));
    }
    cx.background_executor()
        .timer(Duration::from_millis(10))
        .await;
    Ok(())
}
