//! Verify two reading positions against one annotated PDF and one draft.
use super::*;
use std::time::Instant;

const FILE: &str = "合同与附件.pdf";
const FIXTURE: &[u8] = include_bytes!("../../../core/tests/fixtures/page-review.pdf");

pub(crate) struct PdfViewsCheck {
    pub(crate) directory: PathBuf,
    reopen: bool,
    step: usize,
    txt_step: usize,
    deadline: Instant,
}

impl PdfViewsCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        let path = directory.join(FILE);
        if reopen {
            if fs::read_to_string(directory.join("pdf-views.txt"))? != "OK\n"
                || fs::read(&path)? != FIXTURE
            {
                return Err(io::Error::other("缺少已验收且被外部修订的 PDF"));
            }
        } else {
            fs::write(&path, FIXTURE)?;
            initial.extend([directory.clone(), path]);
        }
        Ok(Self {
            directory,
            reopen,
            step: 0,
            txt_step: 0,
            deadline: Instant::now() + Duration::from_secs(35),
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = if Instant::now() > self.deadline {
                let ws = view.read(c);
                let details = ws.active.and_then(|i| ws.tabs[i].pdf.as_ref()).map(|p| {
                    let v = p.view.read(c);
                    format!(
                        "页 {}，画布 {:?}，批注区域 {:?}，滚动上限 {:?}，批注 {:?}",
                        v.page,
                        v.scroll.bounds(),
                        v.annotation_bounds(),
                        v.scroll.max_offset(),
                        v.document.annotations(v.page)
                    )
                });
                Err(io::Error::other(format!(
                    "等待文件、页面或鼠标事件超时 {details:?}"
                )))
            } else {
                self.advance(&view, w, c)
            };
            match result {
                Ok(Some(false)) => {
                    self.step += 1;
                    self.run(view, w);
                }
                Ok(None) => self.run(view, w),
                done => {
                    let report = done.map_or_else(
                        |e| format!("第 {} 步 · {e}\n", self.step),
                        |_| "OK\n".into(),
                    );
                    let name = if self.reopen {
                        "pdf-views-reopen.txt"
                    } else {
                        "pdf-views.txt"
                    };
                    if let Err(e) = fs::write(self.directory.join(name), report) {
                        eprintln!("{e}");
                    }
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
    ) -> io::Result<Option<bool>> {
        let ws = view.read(c);
        let Some(i) = ws.active else { return Ok(None) };
        let t = &ws.tabs[i];
        let require = |ok: bool, why: &str| {
            if ok {
                Ok(())
            } else {
                Err(io::Error::other(why.to_owned()))
            }
        };
        if self.reopen && self.step == 1 {
            if t.pdf_copy.is_some() {
                return Ok(None);
            }
            require(
                !t.dirty
                    && t.draft.is_none()
                    && t.doc.path() == self.directory.join("恢复审阅.pdf"),
                &ws.status,
            )?;
            require(
                fs::read(self.directory.join(FILE))? == FIXTURE,
                "外部 PDF 被覆盖",
            )?;
            return Ok(Some(true));
        }
        require(
            ws.tabs.len() == 1 && t.doc.path() == self.directory.join(FILE),
            "标签或 PDF 路径有误",
        )?;
        let active = t
            .pdf
            .as_ref()
            .ok_or_else(|| io::Error::other("缺少活动阅读器"))?
            .view
            .clone();
        if !self.reopen && self.txt_step < 6 {
            if active.update(c, |v, c| {
                v.verify_txt_step(self.txt_step, &self.directory, c)
            })? {
                self.txt_step += 1;
            }
            return Ok(None);
        }
        let reader = active.read(c);
        let key = |k: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(k).unwrap(), c);
        };
        if self.step == 0 && !self.reopen {
            key("secondary-alt-shift-2", w, c);
            return Ok(Some(false));
        }
        let other = &t
            .pdf_peer
            .as_ref()
            .ok_or_else(|| io::Error::other("缺少第二个阅读器"))?
            .view;
        let positions = |right: bool, l: (usize, u8), r: (usize, u8)| {
            let a = reader.position();
            let b = other.read(c).position();
            let (left, second) = if right { (b, a) } else { (a, b) };
            require(
                ws.edit_groups
                    .is_some_and(|g| g.right == right && g.peer == Some(i))
                    && (left.page, left.zoom) == l
                    && (second.page, second.zoom) == r,
                "活动栏、页码或缩放错误",
            )
        };
        let marks = |page, tag: &str| {
            Ok::<_, io::Error>(
                reader
                    .document
                    .annotations(page)?
                    .iter()
                    .any(|m| m.contents == tag)
                    && other
                        .read(c)
                        .document
                        .annotations(page)?
                        .iter()
                        .any(|m| m.contents == tag),
            )
        };
        let highlight = |c: &mut App| {
            active.update(c, |v, c| {
                let hit = v
                    .document
                    .search("215.00", 1, || false)?
                    .hits
                    .into_iter()
                    .next()
                    .ok_or_else(|| io::Error::other("没有找到报价金额"))?;
                v.mark_hit(hit, "报价已复核", c);
                Ok::<_, io::Error>(())
            })
        };
        if self.reopen {
            positions(true, (2, 3), (3, 4))?;
            if !reader.bitmap_ready()? || !other.read(c).bitmap_ready()? {
                return Ok(None);
            }
            require(
                t.dirty && ws.store.as_ref().unwrap().entries()?.len() == 1,
                "未恢复唯一草稿",
            )?;
            require(
                marks(1, "报价已复核")? && marks(3, "附件签章待补")?,
                "恢复的批注或页序错误",
            )?;
            require(
                reader.position().offset[0] == -75. && other.read(c).position().offset[0] == -30.,
                "重启后两栏的横向阅读位置不符",
            )?;
            let copy = self.directory.join("恢复审阅.pdf");
            view.update(c, |s, c| {
                s.save(false, c);
                require(s.tabs[i].dirty, "没有检测到外部修改")?;
                s.write_tab(i, Some(&copy), "", c);
                Ok::<_, io::Error>(())
            })?;
            return Ok(Some(false));
        }
        match self.step {
            1 => {
                positions(false, (1, 2), (1, 2))?;
                active.update(c, |v, c| v.zoom_by(1, c));
                key("f8", w, c);
            }
            2 => {
                positions(true, (1, 3), (1, 2))?;
                active.update(c, |v, c| {
                    v.show_page(2, c);
                    v.zoom_by(2, c);
                });
            }
            3 => {
                positions(true, (1, 3), (2, 4))?;
                highlight(c)?;
                key("f8", w, c);
            }
            4 => {
                positions(false, (1, 3), (2, 4))?;
                require(marks(2, "报价已复核")?, "另一栏未收到批注")?;
                active.update(c, |v, c| v.undo(c));
            }
            5 => {
                positions(false, (1, 3), (2, 4))?;
                require(
                    !reader.document.has_changes()
                        && !other.read(c).document.has_changes()
                        && t.draft.is_none(),
                    "撤销后的两个阅读器或草稿不一致",
                )?;
                key("f8", w, c);
            }
            6 => {
                highlight(c)?;
                active.update(c, |v, c| v.move_to(1, c));
            }
            7 => {
                positions(true, (2, 3), (1, 4))?;
                key("f8", w, c);
            }
            8 => {
                positions(false, (2, 3), (1, 4))?;
                active.update(c, |v, c| v.undo(c));
            }
            9 => {
                positions(false, (1, 3), (2, 4))?;
                key("f8", w, c);
            }
            10 => {
                active.update(c, |v, c| v.move_to(1, c));
                key("f8", w, c);
            }
            11 => {
                positions(false, (2, 3), (1, 4))?;
                require(marks(1, "报价已复核")?, "批注没有跟随报价页")?;
                key("secondary-s", w, c);
            }
            12 => {
                require(!t.dirty && t.draft.is_none(), "保存后仍有草稿")?;
                key("f8", w, c);
            }
            13 => {
                active.update(c, |v, c| {
                    v.show_page(3, c);
                    v.start_note("附件签章待补", w, c);
                });
            }
            14 => {
                positions(true, (2, 3), (3, 4))?;
                if !reader.bitmap_ready()? || !other.read(c).bitmap_ready()? {
                    return Ok(None);
                }
                require(
                    reader.bitmap_png() != other.read(c).bitmap_png(),
                    "两栏绘制了同一张位图",
                )?;
                let canvas = reader.scroll.bounds();
                require(
                    canvas.size.width > px(120.) && canvas.size.height > px(64.),
                    "附件阅读区域太小",
                )?;
                let Some(surface) = reader.annotation_bounds() else {
                    return Ok(None);
                };
                let visible = surface.intersect(&canvas);
                if visible.size.width < px(50.) || visible.size.height < px(30.) {
                    return Ok(None);
                }
                let inside = visible.center();
                super::composition_check::native_click(inside, false, w)?;
            }
            15 => {
                if !marks(3, "附件签章待补")?
                    || !t.dirty
                    || !reader.bitmap_ready()?
                    || !other.read(c).bitmap_ready()?
                {
                    return Ok(None);
                }
                let max_right = reader.scroll.max_offset().width;
                let max_left = other.read(c).scroll.max_offset().width;
                if max_right < px(75.) || max_left < px(30.) {
                    return Ok(None);
                }
                reader.scroll.set_offset(point(px(-75.), px(0.)));
                other.read(c).scroll.set_offset(point(px(-30.), px(0.)));
            }
            16 => {
                require(
                    reader.position().offset[0] == -75.
                        && other.read(c).position().offset[0] == -30.,
                    "两栏滚动位置互相影响",
                )?;
                view.update(c, |s, c| s.checkpoint(i, c))?;
                return Ok(Some(true));
            }
            _ => unreachable!(),
        }
        Ok(Some(false))
    }
}
