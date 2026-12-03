use super::*;
use crate::folder_find::FolderFind;
use serde_json::{Value, json};
use std::time::Instant;

pub(crate) struct IndexUsageCheck {
    pub(crate) directory: PathBuf,
    source_bytes: u64,
    step: usize,
    deadline: Instant,
    samples: Vec<Value>,
}

impl IndexUsageCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        workbook: PathBuf,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let project = directory.join("项目");
        let current = project.join("当前");
        let archive = project.join("归档");
        fs::create_dir_all(&current)?;
        fs::create_dir(&archive)?;
        for i in 0..4096 {
            fs::File::create_new(archive.join(format!("报价-{i:04}.md")))?;
        }
        for i in 0..11 {
            fs::write(current.join(format!("报价-{i:02}.md")), "报价")?;
        }
        let source_bytes = fs::copy(workbook, current.join("报价.xlsx"))?;
        let other = directory.join("其他项目");
        fs::create_dir(&other)?;
        fs::write(other.join("说明.md"), "条款")?;
        fs::write(other.join("附件.bin"), "附件")?;
        initial.push(project);
        Ok(Self {
            directory,
            source_bytes,
            step: 0,
            deadline: Instant::now() + Duration::from_secs(45),
            samples: Vec::new(),
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w,c| {
            let result = if Instant::now() >= self.deadline {Err(io::Error::other("等待占用统计超时"))} else { self.advance(&view,w,c) };
            match result {
                Ok(ready) if !ready || self.step < 21 => {
                    if ready {self.step+=1;}
                    self.run(view,w);
                }
                result => {
                    let report=match result {
                        Ok(_) => json!({"samples":self.samples}),
                        Err(e)=>json!({"failedStep":self.step,"error":e.to_string(),"samples":self.samples}),
                    };
                    if let Err(e)=fs::write(self.directory.join("index-usage.json"),report.to_string()) {eprintln!("{e}");}
                    c.quit();
                }
            }
        });
        w.refresh();
    }

    fn advance(
        &mut self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        let ws = view.read(c);
        let project = self.directory.join("项目");
        let extra = project.join("补充");
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c)
        };
        let picker = || {
            ws.quick_open
                .as_ref()
                .and_then(|(p, _)| p.clone().downcast::<FolderFind>().ok())
                .ok_or_else(|| io::Error::other("搜索面板未打开"))
        };
        match self.step {
            0 => {
                view.update(c, |s, _| s.settings_page = preferences::Page::Files);
                key("secondary-,", w, c);
            }
            1 | 3 | 5 | 7 | 13 | 17 | 19 | 21 => {
                let Some(sample) = ws
                    .search_usage
                    .as_ref()
                    .and_then(|v| v.read(c).sample.as_ref())
                else {
                    return Ok(false);
                };
                let stats = sample.catalog;
                let bytes = *sample
                    .temporary_bytes
                    .as_ref()
                    .map_err(|error| io::Error::other(error.clone()))?;
                let (files, dirs, candidates, temp) = match self.step {
                    1 => (4108, 3, 4108, 0),
                    5 => (4110, 4, 13, 0),
                    13 => (4108, 3, 12, self.source_bytes),
                    21 => (2, 1, 1, 0),
                    _ => (4108, 3, 12, 0),
                };
                if !stats.finished
                    || (stats.files, stats.directories, stats.candidates, bytes)
                        != (files, dirs, candidates, temp)
                {
                    return Ok(false);
                }
                let (versions, memory) = sample.markdown_cache;
                if (matches!(self.step, 13 | 17) && (versions != 11 || memory == 0))
                    || (!matches!(self.step, 13 | 17) && (versions, memory) != (0, 0))
                {
                    return Ok(false);
                }
                self.samples.push(json!({"step":self.step,"files":files,"directories":dirs,"candidates":candidates,"catalogBytes":stats.estimated_catalog_bytes,"snapshotBytes":bytes,"markdownVersions":versions,"markdownCacheEstimatedBytes":memory}));
            }
            2 => view.update(c, |s, c| {
                s.exclude_search_directory(&project.join("归档"), w, c)
            }),
            4 => {
                fs::create_dir(&extra)?;
                fs::write(extra.join("说明.md"), "交接")?;
                fs::write(extra.join("附件.bin"), "附件")?;
            }
            6 => {
                fs::remove_file(extra.join("说明.md"))?;
                fs::remove_file(extra.join("附件.bin"))?;
                fs::remove_dir(&extra)?;
            }
            8 | 14 => {
                key("escape", w, c);
            }
            9 => {
                key("secondary-shift-f", w, c);
            }
            10 => picker()?
                .read(c)
                .input
                .clone()
                .update(c, |f, c| f.set_value("查无此报价编号", w, c)),
            11 => {
                if ws.index.as_ref().unwrap().search_snapshot_bytes()? != self.source_bytes {
                    return Ok(false);
                }
                let p = picker()?;
                let panel = p.read(c);
                if panel.control.is_none() {
                    return Ok(false);
                }
                panel.pause_button.focus(w);
                key("enter", w, c);
            }
            12 => {
                if !picker()?
                    .read(c)
                    .control
                    .as_ref()
                    .is_some_and(|s| s.progress().paused)
                {
                    return Ok(false);
                }
                key("secondary-,", w, c);
            }
            15 => {
                let p = picker()?;
                p.read(c).pause_button.focus(w);
                key("space", w, c);
            }
            16 => {
                if picker()?.read(c).control.is_some() {
                    return Ok(false);
                }
                key("secondary-,", w, c);
            }
            18 => {
                ws.settings_rows[4].focus(w);
                key("enter", w, c);
            }
            20 => view.update(c, |s, c| s.open(self.directory.join("其他项目"), w, c)),
            _ => unreachable!(),
        }
        Ok(true)
    }
}
