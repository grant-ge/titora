//! Exercise the native PDF engine with the display locked or in a build worker.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod native {
    use serde_json::{Value, json};
    use std::{
        fs, io,
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };
    use titora_core::{
        DraftStore, PagePoint, PdfDocument, PdfRaster, SavedTab, Session, WorkspaceFile,
    };

    const NOTE: &str = "扫描末页已核对";

    fn raster(doc: &PdfDocument, page: usize, cancel: Arc<AtomicBool>) -> io::Result<PdfRaster> {
        #[cfg(any(windows, target_os = "linux"))]
        return doc.render_cancellable(page, 1440, cancel);
        #[cfg(target_os = "macos")]
        doc.render_cancellable(page, 1440, None, &cancel)
    }

    fn elapsed(start: Instant) -> f64 {
        start.elapsed().as_secs_f64() * 1000.
    }

    fn review(source: &Path, dir: &Path, interrupt: bool) -> io::Result<Value> {
        fs::create_dir(dir)?;
        let start = Instant::now();
        let mut doc = PdfDocument::open(source)?;
        let open_ms = elapsed(start);
        let last = doc.page_count();
        if last < 3 {
            return Err(io::Error::other("需要至少三页"));
        }
        let first = raster(&doc, 1, Arc::default())?;
        let first_ms = elapsed(start);
        fs::write(dir.join("first.png"), first.png)?;

        // Give the obsolete render a head start before requesting the last page.
        let cancel = Arc::new(AtomicBool::new(false));
        let (elapsed_stale, stopped, jump_ms, bitmap) = thread::scope(|scope| -> io::Result<_> {
            let (tx, rx) = mpsc::sync_channel(0);
            let flag = cancel.clone();
            let book = &doc;
            let worker = scope.spawn(move || {
                tx.send(()).unwrap();
                raster(book, 2, flag)
            });
            rx.recv().map_err(io::Error::other)?;
            thread::sleep(Duration::from_millis(8));
            let jump = Instant::now();
            cancel.store(interrupt, Ordering::Relaxed);
            let stopped = match worker
                .join()
                .map_err(|_| io::Error::other("绘制线程退出"))?
            {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => true,
                Ok(_) => false,
                Err(e) => return Err(e),
            };
            let elapsed_stale = elapsed(jump);
            let bitmap = raster(&doc, last, Arc::default())?;
            Ok((elapsed_stale, stopped, elapsed(jump), bitmap))
        })?;
        fs::write(dir.join("jump.png"), bitmap.png)?;
        let start = Instant::now();
        doc.add_note(last, PagePoint { x: 0.76, y: 0.82 }, NOTE)?;
        let store = DraftStore::new(dir.join("drafts"))?;
        let draft = store.checkpoint_pdf(None, &doc)?;
        Session {
            tabs: vec![SavedTab {
                path: source.to_owned(),
                draft: Some(draft.clone()),
                grid: None,
                text_position: None,
            }],
            active: Some(0),
            pdf_pages: [(source.to_owned(), last)].into(),
            ..Session::default()
        }
        .save(dir)?;
        Ok(
            json!({"pages":last,"file_bytes":fs::metadata(source)?.len(),"open_ms":open_ms,
            "first_raster_ms":first_ms,"wait_for_stale_ms":elapsed_stale,"stale_interrupted":stopped,
            "jump_to_last_raster_ms":jump_ms,"annotation_and_checkpoint_ms":elapsed(start),
            "draft_metadata_bytes":fs::metadata(&draft)?.len(),"draft_snapshot_bytes":fs::metadata(draft.with_extension("pdfbase"))?.len()}),
        )
    }

    fn restore(source: &Path, dir: &Path) -> io::Result<Value> {
        let target = dir.join("reviewed.pdf");
        if target.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "恢复副本已存在",
            ));
        }
        let start = Instant::now();
        let store = DraftStore::new(dir.join("drafts"))?;
        let session = Session::load(dir)?;
        let mut restored = session.restore_tabs(Some(&store));
        if !restored.warnings.is_empty() || restored.tabs.len() != 1 || restored.active != Some(0) {
            return Err(io::Error::other(format!(
                "未恢复唯一活动标签 {:?}",
                restored.warnings
            )));
        }
        let tab = restored.tabs.pop().unwrap();
        let WorkspaceFile::Pdf(mut doc) = tab.document else {
            return Err(io::Error::other("恢复格式有误"));
        };
        let page = doc.page_count();
        if doc.path() != source
            || tab.draft.is_none()
            || session.pdf_pages.get(source) != Some(&page)
            || !doc.has_changes()
            || doc
                .annotations(page)?
                .iter()
                .filter(|m| m.contents == NOTE)
                .count()
                != 1
        {
            return Err(io::Error::other("末页批注或恢复位置有误"));
        }
        let img = raster(&doc, page, Arc::default())?;
        let restore_ms = elapsed(start);
        fs::write(dir.join("restored.png"), img.png)?;
        let start = Instant::now();
        doc.save_as(&target)?;
        Ok(json!({"restore_ms":restore_ms,"save_copy_ms":elapsed(start)}))
    }

    pub fn run() -> io::Result<()> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let [mode, source, dir] = args.as_slice() else {
            return Err(io::Error::other(
                "用法: scan_review finish|cancel|restore SOURCE RUN_DIR",
            ));
        };
        let source = Path::new(source).canonicalize()?;
        let dir = Path::new(dir);
        let (name, report) = match mode.to_str() {
            Some("finish") => ("engine.json", review(&source, dir, false)?),
            Some("cancel") => ("engine.json", review(&source, dir, true)?),
            Some("restore") => ("restore-engine.json", restore(&source, dir)?),
            _ => return Err(io::Error::other("未知阶段")),
        };
        fs::write(dir.join(name), serde_json::to_vec_pretty(&report)?)?;
        Ok(())
    }
}

fn main() -> std::io::Result<()> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    return native::run();
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    Err(std::io::Error::other("需要 macOS 或 Windows 原生 PDF 引擎"))
}
