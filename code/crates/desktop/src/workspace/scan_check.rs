//! Native open, rapid page navigation and two-process annotation recovery on a scanned PDF.
use super::performance_check::peak_rss;
use super::*;
use serde_json::{Value, json};
use std::time::Instant;

const NOTE: &str = "扫描末页已核对";
enum Stage {
    Open,
    FirstPage,
    LastPage,
    Draft,
    Restore,
    Saving,
}

pub(crate) struct ScanCheck {
    pub(crate) directory: PathBuf,
    source: PathBuf,
    stage: Stage,
    started: Instant,
    metrics: Value,
}

impl ScanCheck {
    pub(crate) fn prepare(directory: PathBuf, source: PathBuf, reopen: bool) -> io::Result<Self> {
        let source = source.canonicalize()?;
        if !source.is_file() {
            return Err(io::Error::other("扫描样本需要是本地 PDF 文件"));
        }
        if reopen {
            let report: Value = serde_json::from_slice(&fs::read(directory.join("scan.json"))?)?;
            if report["draft_metadata_bytes"].as_u64().is_none()
                || directory.join("reviewed.pdf").exists()
                || directory.join("restored.json").exists()
            {
                return Err(io::Error::other("需要尚未恢复的扫描件验收会话"));
            }
        } else {
            fs::create_dir(&directory)?;
        }
        Ok(Self {
            directory: directory.canonicalize()?,
            source,
            stage: if reopen { Stage::Restore } else { Stage::Open },
            started: Instant::now(),
            metrics: json!({}),
        })
    }

    fn report_path(&self) -> PathBuf {
        self.directory
            .join(if matches!(self.stage, Stage::Restore | Stage::Saving) {
                "restored.json"
            } else {
                "scan.json"
            })
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &mut Window, c: &mut App) {
        // A locked desktop can stop scheduling frames altogether.
        let report = self.report_path();
        let timeout = c.background_executor().timer(Duration::from_secs(90));
        c.spawn(async move |c| {
            timeout.await;
            let _ = c.update(|c| {
                if !report.exists() {
                    let message =
                        json!({"error":"等待页面或原生窗口刷新超过 90 秒，请检查桌面是否已解锁"});
                    if let Err(err) = fs::write(report, message.to_string()) {
                        eprintln!("{err}");
                    }
                    c.quit();
                }
            });
        })
        .detach();
        self.next_frame(view, w);
    }

    fn next_frame(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = self.advance(&view, w, c);
            match result {
                Ok(false) => self.next_frame(view, w),
                done => {
                    if let Err(error) = done {
                        self.metrics["error"] = json!(error.to_string());
                    }
                    if let Err(err) = fs::write(self.report_path(), self.metrics.to_string()) {
                        eprintln!("{err}");
                    }
                    c.quit();
                }
            }
        });
        w.refresh();
    }

    fn sample(&mut self, key: &str) -> io::Result<()> {
        self.metrics[key] = json!({"ms": self.started.elapsed().as_secs_f64() * 1000.,
                                  "peak_rss_bytes": peak_rss()?});
        Ok(())
    }

    fn advance(
        &mut self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        if matches!(self.stage, Stage::Open) {
            self.started = Instant::now();
            self.metrics["baseline_peak_rss_bytes"] = json!(peak_rss()?);
            view.update(c, |s, c| s.open(self.source.clone(), w, c));
            self.stage = Stage::FirstPage;
            return Ok(false);
        }
        let ws = view.read(c);
        let Some(i) = ws.active else { return Ok(false) };
        let tab = &ws.tabs[i];
        if matches!(self.stage, Stage::Saving) {
            if tab.pdf_copy.is_some() {
                let frames = self.metrics["pending_save_frames"].as_u64().unwrap_or(0);
                self.metrics["pending_save_frames"] = json!(frames + 1);
                return Ok(false);
            }
            if tab.dirty
                || tab.draft.is_some()
                || tab.doc.path() != self.directory.join("reviewed.pdf")
            {
                return Err(io::Error::other(format!("另存恢复副本失败：{}", ws.status)));
            }
            self.sample("save_copy")?;
            return Ok(true);
        }
        let pdf = tab
            .pdf
            .as_ref()
            .filter(|_| tab.doc.path() == self.source)
            .ok_or_else(|| io::Error::other("活动标签不是扫描样本"))?
            .view
            .clone();
        let reader = pdf.read(c);
        if matches!(self.stage, Stage::FirstPage) && self.metrics["opened"].is_null() {
            self.sample("opened")?;
        }
        if !reader.bitmap_ready()? {
            return Ok(false);
        }
        let pages = reader.document.page_count();
        if pages < 4 {
            return Err(io::Error::other("连续跳页需要至少四页"));
        }
        match self.stage {
            Stage::FirstPage => {
                if reader.page != 1 {
                    return Err(io::Error::other("没有从首页开始"));
                }
                self.sample("first_raster")?;
                self.metrics["pages"] = json!(pages);
                self.metrics["file_bytes"] = json!(fs::metadata(&self.source)?.len());
                fs::write(
                    self.directory.join("first.png"),
                    reader.bitmap_png().unwrap(),
                )?;
                self.started = Instant::now();
                pdf.update(c, |v, c| {
                    for page in [2, pages - 1, pages / 2, 3, pages] {
                        v.show_page(page, c);
                    }
                });
                self.stage = Stage::LastPage;
            }
            Stage::LastPage => {
                self.sample("jump_to_last_raster")?;
                if reader.page != pages {
                    return Err(io::Error::other("末次跳页没有生效"));
                }
                fs::write(
                    self.directory.join("jump.png"),
                    reader.bitmap_png().unwrap(),
                )?;
                self.started = Instant::now();
                pdf.update(c, |v, c| {
                    v.place_note(docone_core::PagePoint { x: 0.76, y: 0.82 }, NOTE, c)
                });
                self.stage = Stage::Draft;
            }
            Stage::Draft | Stage::Restore => {
                let marks = reader.document.annotations(pages)?;
                let draft = tab.draft.as_ref().filter(|p| p.is_file());
                if reader.page != pages
                    || !tab.dirty
                    || draft.is_none()
                    || marks.iter().filter(|m| m.contents == NOTE).count() != 1
                {
                    return Err(io::Error::other("末页、草稿或批注不符"));
                }
                if matches!(self.stage, Stage::Draft) {
                    self.sample("annotation_and_draft")?;
                    let draft = draft.unwrap();
                    self.metrics["draft_metadata_bytes"] = json!(fs::metadata(draft)?.len());
                    self.metrics["draft_snapshot_bytes"] =
                        json!(fs::metadata(draft.with_extension("pdfbase"))?.len());
                } else {
                    self.sample("restored_raster_and_note")?;
                    fs::write(
                        self.directory.join("restored.png"),
                        reader.bitmap_png().unwrap(),
                    )?;
                    let copy = self.directory.join("reviewed.pdf");
                    self.started = Instant::now();
                    view.update(c, |s, c| s.write_tab(i, Some(&copy), "", c));
                    self.sample("save_request_returned")?;
                    self.metrics["pending_save_frames"] = json!(0);
                    self.stage = Stage::Saving;
                    return Ok(false);
                }
                return Ok(true);
            }
            Stage::Open | Stage::Saving => unreachable!(),
        }
        Ok(false)
    }
}
