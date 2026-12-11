use super::*;
use serde_json::json;
use std::time::Instant;
use titora_core::Document;

const DRAFT: &str = "未保存的交接备注";
const EXTERNAL: &str = "交接原件已有外部修订";
const INCOMING: &str = "系统随后传入的独立文档";

pub(crate) struct RestoreCheck {
    pub(crate) directory: PathBuf,
    paths: [PathBuf; 4],
    incoming: Option<PathBuf>,
    draft: PathBuf,
    session_bytes: Vec<u8>,
}

impl RestoreCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        word: PathBuf,
        workbook: PathBuf,
        pdf: PathBuf,
        open_during_restore: bool,
    ) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let data = directory.join("state");
        let store = DraftStore::new(data.join("drafts"))?;
        let project = directory.join("客户项目");
        let nested = project.join("待交接");
        fs::create_dir_all(&nested)?;
        let note = nested.join("交接.md");
        fs::write(&note, "最初的交接备注")?;
        let (document, _) = Document::open(&note)?;
        let draft = store.checkpoint(None, &document, DRAFT)?;
        fs::write(&note, EXTERNAL)?;
        let incoming = open_during_restore.then(|| directory.join("系统传入.md"));
        if let Some(path) = &incoming {
            fs::write(path, INCOMING)?;
        }
        let paths = [
            word.canonicalize()?,
            workbook.canonicalize()?,
            pdf.canonicalize()?,
            note,
        ];
        let mut tabs = paths
            .iter()
            .map(|path| SavedTab {
                path: path.clone(),
                draft: None,
                grid: None,
                text_position: None,
            })
            .collect::<Vec<_>>();
        tabs[3].draft = Some(draft.clone());
        tabs[3].text_position = Some(TextBookmark {
            paragraph: None,
            bytes: DRAFT.len(),
            anchor: 0,
            caret: DRAFT.len(),
        });
        tabs[1].grid = Some(GridBookmark {
            sheet: "客户报价".into(),
            first_row: 24,
            first_column: 1,
            selected: Some("P24".into()),
        });
        // A missing entry must not shift the restored active, pinned or temporary document.
        tabs.insert(
            0,
            SavedTab {
                path: project.join("已移走.docx"),
                draft: None,
                grid: None,
                text_position: None,
            },
        );
        let session = Session {
            root: Some(project),
            expanded: vec![nested],
            tabs,
            pdf_pages: [(paths[2].clone(), 3)].into(),
            active: Some(4),
            pinned: Some(1),
            temporary: Some(3),
            ..Default::default()
        };
        session.save(&data)?;
        let session_bytes = fs::read(data.join("session.json"))?;
        Ok(Self {
            directory,
            paths,
            incoming,
            draft,
            session_bytes,
        })
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &mut Window) {
        let start = Instant::now();
        w.on_next_frame(move |w, c| {
            let loading_us = start.elapsed().as_micros();
            let before = view.update(c, |s, c| {
                if s.restoring.is_none()
                    || !s.tabs.is_empty()
                    || !s.may_close(c)
                    || fs::read(s.data.join("session.json"))? != self.session_bytes
                {
                    return Err(io::Error::other("恢复首帧未及时出现，或关闭会覆盖旧工作区"));
                }
                if let Some(path) = &self.incoming {
                    s.open_files(std::slice::from_ref(path), w, c);
                }
                Ok(())
            });
            if let Err(e) = before {
                self.finish(json!({"error": e.to_string()}), c);
                return;
            }
            Workspace::after_open(view, w, move |view, w, c| {
                let ready_us = start.elapsed().as_micros();
                let report = match self.verify(view.read(c), w, c) {
                    Ok(()) => json!({
                        "loadingFrameUs": loading_us, "restoredFrameUs": ready_us,
                        "restoredDocuments": 4, "queuedOpen": self.incoming.is_some(),
                        "protectedSavedSession": true, "savedPdfPage": 3,
                    }),
                    Err(e) => json!({"error": e.to_string()}),
                };
                self.finish(report, c);
            });
        });
        w.refresh();
    }

    fn verify(&self, s: &Workspace, w: &Window, c: &App) -> io::Result<()> {
        let expected = self
            .paths
            .iter()
            .chain(self.incoming.iter())
            .map(PathBuf::as_path);
        let tabs_match = s.tabs.iter().map(|t| t.doc.path()).eq(expected);
        let focused = if self.incoming.is_some() { 4 } else { 3 };
        if !tabs_match || s.pinned != Some(0) || s.active != Some(focused) {
            return Err(io::Error::other("工作区标签顺序、固定或活动文档错误"));
        }
        let saved_root = self.paths[3].parent().and_then(Path::parent);
        let active_root = self
            .incoming
            .as_deref()
            .and_then(Path::parent)
            .or(saved_root);
        if s.tree().map(|tree| tree.root.as_path()) != active_root
            || !s.folders.iter().any(|f| {
                Some(f.tree.root.as_path()) == saved_root
                    && f.tree.is_expanded(self.paths[3].parent().unwrap())
            })
            || !s.status.contains("已移走.docx")
            || !s.tabs[2].temporary
            || s.tabs[2]
                .pdf
                .as_ref()
                .map(|pdf| pdf.page)
                .or_else(|| s.tabs[2].deferred.as_ref()?.page)
                != Some(3)
            || s.tabs[1]
                .grid
                .as_ref()
                .and_then(|grid| grid.selected.as_deref())
                .or_else(|| {
                    s.tabs[1]
                        .deferred
                        .as_ref()?
                        .grid
                        .as_ref()?
                        .selected
                        .as_deref()
                })
                != Some("P24")
        {
            return Err(io::Error::other(
                "目录、缺失文件提示、PDF 页码或表格位置未恢复",
            ));
        }
        let note = &s.tabs[3];
        let input = note.editor.read(c);
        if !note.dirty
            || note.draft.as_ref() != Some(&self.draft)
            || input.committed_value().as_ref() != DRAFT
            || input.source_selection() != (0..DRAFT.len())
            || fs::read_to_string(&self.paths[3])? != EXTERNAL
            || !s.tabs[focused].editor.focus_handle(c).is_focused(w)
        {
            return Err(io::Error::other("草稿正文、磁盘原件、选区或键盘焦点不正确"));
        }
        if self.incoming.is_some() {
            if !s
                .recent
                .paths()
                .eq(self.incoming.iter().map(PathBuf::as_path))
            {
                return Err(io::Error::other("连续打开改变了用户最近记录"));
            }
        } else if fs::read(s.data.join("session.json"))? != self.session_bytes {
            return Err(io::Error::other("恢复过程改写了上次保存的会话"));
        }
        Ok(())
    }

    fn finish(&self, report: serde_json::Value, c: &mut App) {
        if let Err(e) = fs::write(
            self.directory.join("restore-background.json"),
            report.to_string(),
        ) {
            eprintln!("{e}");
        }
        c.quit();
    }
}
