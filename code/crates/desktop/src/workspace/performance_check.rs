//! Measure an ordinary open and first edit in an already running native window.
use super::*;
use gpui::EntityInputHandler;
use serde_json::json;
use std::time::Instant;

pub(crate) struct PerformanceCheck {
    pub(crate) directory: PathBuf,
    source: PathBuf,
    reopen: bool,
}

#[cfg(target_os = "macos")]
pub(super) fn peak_rss() -> io::Result<u64> {
    let mut usage = std::mem::MaybeUninit::uninit();
    // Darwin reports ru_maxrss in bytes, for the entire process lifetime.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { usage.assume_init() }.ru_maxrss as u64)
}

#[cfg(windows)]
pub(super) fn peak_rss() -> io::Result<u64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let mut info = std::mem::MaybeUninit::<PROCESS_MEMORY_COUNTERS>::uninit();
    if unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            info.as_mut_ptr(),
            size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { info.assume_init() }.PeakWorkingSetSize as u64)
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

// Signal the normal folder search worker after its first cancellation check.
// Keep its disk-file path independent of the editor's cached document.
fn cancel_search(source: &Path) -> io::Result<serde_json::Value> {
    let root = source
        .parent()
        .ok_or_else(|| io::Error::other("缺少文件目录"))?;
    let path = source
        .strip_prefix(root)
        .map_err(io::Error::other)?
        .to_owned();
    let delay_ms = if source.extension().is_some_and(|ext| ext == "xlsx") {
        15
    } else {
        2
    };
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let signal = &cancel;
        let worker = scope.spawn(move || {
            let started = std::cell::Cell::new(false);
            let result = titora_core::folder_search::search(
                root,
                &[path],
                &mut Default::default(),
                "Titora absent search term",
                1,
                || {
                    if !started.replace(true) {
                        let _ = tx.send(());
                    }
                    signal.load(Ordering::Acquire)
                },
            );
            (Instant::now(), result)
        });
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(io::Error::other)?;
        std::thread::sleep(Duration::from_millis(delay_ms));
        let requested = Instant::now();
        cancel.store(true, Ordering::Release);
        let (finished, result) = worker
            .join()
            .map_err(|_| io::Error::other("搜索线程异常退出"))?;
        match result {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(
                json!({"cancelled": true, "requested_after_ms": delay_ms, "request_to_return_ms": millis(finished - requested)}),
            ),
            Ok(_) => Ok(
                json!({"cancelled": false, "requested_after_ms": delay_ms, "request_to_return_ms": null}),
            ),
            Err(e) => Err(e),
        }
    })
}

impl PerformanceCheck {
    pub(crate) fn prepare(directory: PathBuf, source: PathBuf, reopen: bool) -> io::Result<Self> {
        let source = source.canonicalize()?;
        if !source.is_file()
            || !matches!(
                source.extension().and_then(|v| v.to_str()),
                Some("md" | "xlsx" | "docx")
            )
        {
            return Err(io::Error::other("请选择 Markdown、XLSX 或 DOCX 性能样本"));
        }
        if reopen {
            let copy = directory.join("working.docx");
            if !source.extension().is_some_and(|ext| ext == "docx")
                || !copy.is_file()
                || !directory.join("measurement.json").is_file()
            {
                return Err(io::Error::other("缺少 Word 测量记录"));
            }
            return Ok(Self {
                directory: directory.canonicalize()?,
                source: copy.canonicalize()?,
                reopen,
            });
        }
        fs::create_dir(&directory)?;
        let source = if source.extension().is_some_and(|ext| ext == "docx") {
            let copy = directory.join("working.docx");
            fs::copy(source, &copy)?;
            copy.canonicalize()?
        } else {
            source
        };
        Ok(Self {
            directory: directory.canonicalize()?,
            source,
            reopen,
        })
    }

    fn edit(
        &self,
        ws: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<()> {
        let index = ws
            .active
            .filter(|&index| ws.tabs[index].doc.path() == self.source)
            .ok_or_else(|| io::Error::other(format!("样本未打开 · {}", ws.status)))?;
        match &ws.tabs[index].doc {
            WorkspaceFile::Markdown(_) => ws.tabs[index].editor.update(c, |input, c| {
                input.replace_text_in_range(Some(0..0), "实测", w, c);
            }),
            WorkspaceFile::Excel(_) => {
                ws.change_grid(index, 0, 1, 1, Some("A1".into()), w, c);
                ws.paste_grid_text(index, "7250", w, c)?;
            }
            _ => return Err(io::Error::other("样本格式不符")),
        }
        Ok(())
    }

    fn verify_edit(ws: &mut Workspace, c: &mut Context<Workspace>) -> io::Result<()> {
        let tab = &mut ws.tabs[ws.active.ok_or_else(|| io::Error::other("没有活动标签"))?];
        let accepted = tab.dirty
            && match &mut tab.doc {
                WorkspaceFile::Markdown(_) => {
                    tab.editor.read(c).committed_value().starts_with("实测")
                }
                WorkspaceFile::Excel(book) => book.display_cell(0, "A1")?.text == "7250",
                _ => false,
            };
        if accepted {
            Ok(())
        } else {
            Err(io::Error::other("首笔编辑未生效"))
        }
    }

    fn visible_word_row(scroll: &WordViewport, row: usize) -> io::Result<()> {
        let bounds = scroll.bounds();
        if scroll
            .row_bounds(row)
            .is_some_and(|r| r.top() < bounds.bottom() && r.bottom() > bounds.top())
        {
            Ok(())
        } else {
            Err(io::Error::other(format!("正文行 {row} 未进入视口")))
        }
    }

    fn word_views(
        &self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<[usize; 2]> {
        w.refresh();
        w.draw(c).clear();
        let ws = view.read(c);
        let tab = ws
            .active
            .and_then(|i| ws.tabs.get(i))
            .filter(|t| t.doc.path() == self.source)
            .ok_or_else(|| io::Error::other("缺少工作副本"))?;
        let peer = tab
            .source_peer
            .as_ref()
            .ok_or_else(|| io::Error::other("缺少合同副栏"))?;
        let mut rows = [0; 2];
        for (side, (paragraph, scroll)) in [
            (tab.paragraph, &tab.word_scroll),
            (peer.paragraph, &peer.word_scroll),
        ]
        .into_iter()
        .enumerate()
        {
            rows[side] = paragraph
                .and_then(|p| tab.word_row_index(p))
                .ok_or_else(|| io::Error::other("缺少合同段落定位"))?;
            Self::visible_word_row(scroll.as_ref().unwrap(), rows[side])?;
        }
        Ok(rows)
    }

    fn verify_word_reopen(
        &self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<serde_json::Value> {
        let measured: serde_json::Value =
            serde_json::from_slice(&fs::read(self.directory.join("measurement.json"))?)?;
        let rows = self.word_views(view, w, c)?;
        if measured["split_visible_rows"] != json!(rows) {
            return Err(io::Error::other("重启后的两个可见段落与保存前不符"));
        }
        Ok(json!({ "split_visible_rows": rows }))
    }

    fn measure_word(
        &self,
        view: Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
        start: Instant,
        opened: Duration,
        baseline: u64,
    ) -> io::Result<serde_json::Value> {
        let open_rss = peak_rss()?;
        w.refresh();
        w.draw(c).clear();
        let scene = start.elapsed();
        let scene_rss = peak_rss()?;
        let edit = Instant::now();
        let (index, paragraph, expected) = view.update(c, |ws, c| -> io::Result<_> {
            let index = ws
                .active
                .filter(|&i| ws.tabs[i].doc.path() == self.source)
                .ok_or_else(|| io::Error::other(format!("样本未打开 · {}", ws.status)))?;
            let WorkspaceFile::Word(doc) = &ws.tabs[index].doc else {
                return Err(io::Error::other("需要 Word 文档"));
            };
            let paragraphs = doc.paragraphs();
            let paragraph = (paragraphs.len() / 2..paragraphs.len())
                .chain(0..paragraphs.len() / 2)
                .find(|&i| paragraphs[i].editable() && doc.text(i).is_some_and(|s| !s.is_empty()))
                .ok_or_else(|| io::Error::other("没有可编辑的正文"))?;
            let expected = format!("实测{}", doc.text(paragraph).unwrap());
            ws.edit_paragraph(index, paragraph, w, c);
            if ws.tabs[index].paragraph != Some(paragraph) {
                return Err(io::Error::other("段落未选中"));
            }
            ws.tabs[index].scroll_to_word_paragraph(paragraph);
            ws.tabs[index].editor.update(c, |input, c| {
                input.replace_text_in_range(Some(0..0), "实测", w, c)
            });
            Ok((index, paragraph, expected))
        })?;
        w.refresh();
        w.draw(c).clear();
        let edited = edit.elapsed();
        let edit_rss = peak_rss()?;
        let save = view.update(c, |ws, c| -> io::Result<_> {
            let tab = &mut ws.tabs[index];
            Self::visible_word_row(tab.word_scroll.as_ref().unwrap(), tab.word_row_index(paragraph).unwrap())?;
            tab.sync_editor(c)?;
            if !matches!(&tab.doc, WorkspaceFile::Word(doc) if doc.text(paragraph) == Some(expected.as_str())) {
                return Err(io::Error::other("首笔输入未写入段落"));
            }
            let start = Instant::now();
            ws.save(false, c);
            let elapsed = start.elapsed();
            if ws.tabs[index].dirty || ws.status.starts_with("保存失败") {
                return Err(io::Error::other(format!("保存未完成 · {}", ws.status)));
            }
            Ok(elapsed)
        })?;
        let saved_rss = peak_rss()?;
        // Measure split-view navigation and session restoration separately from the timings.
        view.update(c, |ws, c| -> io::Result<()> {
            ws.split_source(w, c);
            ws.switch_group(true, w, c);
            let WorkspaceFile::Word(doc) = &ws.tabs[index].doc else {
                unreachable!()
            };
            let last = doc
                .paragraphs()
                .iter()
                .rposition(|p| p.editable())
                .ok_or_else(|| io::Error::other("没有可编辑的末段"))?;
            ws.edit_paragraph(index, last, w, c);
            ws.tabs[index].scroll_to_word_paragraph(last);
            Ok(())
        })?;
        let rows = self.word_views(&view, w, c)?;
        view.update(c, |ws, c| ws.save_session(c));
        Ok(json!({
            "split_visible_rows": rows,
            "paragraph_index": paragraph, "open_call_ms": millis(opened),
            "open_to_drawn_scene_ms": millis(scene), "first_edit_and_draw_ms": millis(edited),
            "save_call_ms": millis(save), "baseline_peak_rss_bytes": baseline,
            "opened_peak_rss_bytes": open_rss, "drawn_peak_rss_bytes": scene_rss,
            "edited_peak_rss_bytes": edit_rss, "saved_peak_rss_bytes": saved_rss,
        }))
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &mut Window, c: &mut App) {
        if self.source.extension().is_some_and(|ext| ext == "docx") {
            let baseline = peak_rss();
            let start = Instant::now();
            if !self.reopen {
                view.update(c, |ws, c| ws.open(self.source.clone(), w, c));
            }
            let opened = start.elapsed();
            Workspace::after_open(view, w, move |view, w, c| {
                let (name, result) = if self.reopen {
                    ("word-reopen.json", self.verify_word_reopen(&view, w, c))
                } else {
                    (
                        "measurement.json",
                        baseline.and_then(|rss| self.measure_word(view, w, c, start, opened, rss)),
                    )
                };
                let report = result.unwrap_or_else(|e| json!({"error": e.to_string()}));
                if let Err(e) = fs::write(self.directory.join(name), report.to_string()) {
                    eprintln!("{e}");
                }
                c.quit();
            });
            return;
        }
        w.on_next_frame(move |w, c| {
            let baseline = peak_rss();
            let start = Instant::now();
            view.update(c, |ws, c| ws.open(self.source.clone(), w, c));
            let opened = start.elapsed();
            let opened_peak = peak_rss();
            Workspace::after_open(view, w, move |view, w, c| {
                let first_frame = start.elapsed();
                let first_frame_peak = peak_rss();
                let edited = view.update(c, |ws, c| self.edit(ws, w, c));
                let input_returned = start.elapsed();
                let input_peak = peak_rss();
                w.on_next_frame(move |_, c| {
                    let first_edit = start.elapsed();
                    let result = (|| -> io::Result<_> {
                        edited?;
                        let edited_peak = peak_rss()?;
                        view.update(c, Self::verify_edit)?;
                        let cancellation = cancel_search(&self.source)?;
                        Ok(json!({
                            "file": self.source.file_name().unwrap().to_string_lossy(),
                            "file_bytes": fs::metadata(&self.source)?.len(),
                            "open_call_ms": millis(opened),
                            "open_to_verified_edit_frame_ms": millis(first_edit),
                            "baseline_peak_rss_bytes": baseline?,
                            "opened_peak_rss_bytes": opened_peak?,
                            "first_frame_ms": millis(first_frame),
                            "first_frame_peak_rss_bytes": first_frame_peak?,
                            "input_returned_ms": millis(input_returned),
                            "input_peak_rss_bytes": input_peak?,
                            "edited_peak_rss_bytes": edited_peak,
                            "search": cancellation,
                            "after_search_peak_rss_bytes": peak_rss()?,
                        }))
                    })();
                    let report = result.unwrap_or_else(|err| json!({"error": err.to_string()}));
                    let path = self.directory.join("measurement.json");
                    if let Err(e) = fs::write(path, report.to_string()) {
                        eprintln!("{e}");
                    }
                    c.quit();
                });
                w.refresh();
            });
            w.refresh();
        });
        w.refresh();
    }
}
