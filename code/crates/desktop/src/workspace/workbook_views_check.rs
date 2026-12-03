//! Exercise a single quotation through two independent worksheet views.
use super::*;
use docone_core::CellValue;

const FILE: &str = "采购报价.xlsx";
const FIXTURE: &[u8] = include_bytes!("../../../core/tests/fixtures/print-quote.xlsx");

pub(crate) struct WorkbookViewsCheck {
    pub(crate) directory: PathBuf,
    step: u8,
    reopen: bool,
}
impl WorkbookViewsCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        let source = directory.join(FILE);
        if reopen {
            if fs::read_to_string(directory.join("workbook-views.txt"))? != "OK\n"
                || fs::read(&source)? != FIXTURE
            {
                return Err(io::Error::other("缺少初次验收或外部修订的测试原件"));
            }
        } else {
            fs::write(&source, FIXTURE)?;
            initial.extend([directory.clone(), source]);
        }
        Ok(Self {
            directory,
            reopen,
            step: 0,
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| match self.advance(&view, w, c) {
            Ok(false) => {
                self.step += 1;
                self.run(view, w);
                return;
            }
            result => {
                let report = result.map_or_else(
                    |e| format!("第 {} 步 · {e}\n", self.step),
                    |_| "OK\n".into(),
                );
                let name = if self.reopen {
                    "workbook-views-reopen.txt"
                } else {
                    "workbook-views.txt"
                };
                if let Err(e) = fs::write(self.directory.join(name), report) {
                    eprintln!("{e}");
                }
                c.quit();
            }
        });
        w.refresh();
    }
    fn advance(&self, view: &Entity<Workspace>, w: &mut Window, c: &mut App) -> io::Result<bool> {
        let ws = view.read(c);
        let i = ws.active.ok_or_else(|| io::Error::other("缺少报价标签"))?;
        let t = &ws.tabs[i];
        let require = |ok: bool, reason: &str| {
            if ok {
                Ok(())
            } else {
                Err(io::Error::other(reason.to_string()))
            }
        };
        require(
            ws.tabs.len() == 1 && t.doc.path() == self.directory.join(FILE),
            "标签或保存目标错误",
        )?;
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
        };
        let change = |sheet, addr: &str, w: &mut Window, c: &mut App| {
            view.update(c, |s, c| {
                s.change_grid(i, sheet, 1, 1, Some(addr.into()), w, c)
            });
        };
        let editor = t.editor.clone();
        let enter = |value: &str, w: &mut Window, c: &mut App| {
            editor.update(c, |f, c| f.set_value(value.to_owned(), w, c));
        };
        let positions = |right: bool, left_addr: &str, right_addr: &str, sheet: usize| {
            let g = t.grid.as_ref().unwrap();
            let p = t
                .source_peer
                .as_ref()
                .and_then(|p| p.grid.as_ref())
                .ok_or_else(|| io::Error::other("第二个报价视图缺失"))?;
            let (l, r) = if right { (p, g) } else { (g, p) };
            require(
                ws.edit_groups
                    .is_some_and(|g| g.peer == Some(i) && g.right == right)
                    && (l.sheet, r.sheet) == (0, sheet)
                    && l.selected.as_deref() == Some(left_addr)
                    && r.selected.as_deref() == Some(right_addr),
                "活动栏、工作表或两侧选区错误",
            )
        };
        let total = |n: &str, c: &mut App| {
            view.update(c, |s, _| {
                let WorkspaceFile::Excel(book) = &mut s.tabs[i].doc else {
                    unreachable!()
                };
                for (sheet, addr) in [(1, "B1"), (0, "G29")] {
                    let cell = book.cell(sheet, addr)?;
                    if !matches!(&cell, CellValue::Formula { cached: Some(v), .. } if v == n) {
                        return Err(io::Error::other(format!(
                            "{sheet}!{addr} 应为 {n}，实际为 {cell:?}"
                        )));
                    }
                }
                Ok(())
            })
        };
        if self.reopen {
            positions(true, "E4", "B1", 1)?;
            require(
                t.dirty && t.draft.is_some() && ws.store.as_ref().unwrap().entries()?.len() == 1,
                "恢复草稿数量有误",
            )?;
            let peer = t.source_peer.as_ref().unwrap().grid.as_ref().unwrap();
            let peer = peer.bookmark(&t.doc).unwrap();
            require(
                (peer.first_row, peer.first_column) == (4, 5),
                "左侧视口未恢复",
            )?;
            total("11651.25", c)?;
            let target = self.directory.join("恢复报价.xlsx");
            view.update(c, |s, c| {
                s.save(false, c);
                require(s.tabs[i].dirty, "外部修改未阻止覆盖")?;
                s.write_tab(i, Some(&target), "", c);
                require(
                    !s.tabs[i].dirty && s.tabs[i].doc.path() == target,
                    "报价恢复另存失败",
                )
            })?;
            require(
                fs::read(self.directory.join(FILE))? == FIXTURE,
                "外部报价被覆盖",
            )?;
            return Ok(true);
        }
        match self.step {
            0 => change(0, "E4", w, c),
            1 => key("secondary-alt-shift-2", w, c),
            2 => enter("-", w, c),
            3 => key("f8", w, c),
            4 => {
                positions(false, "E4", "E4", 0)?;
                require(
                    editor.read(c).value().as_str() == "-" && ws.status.contains("有效数值"),
                    "切栏丢弃了未完成的数量",
                )?;
                total("8100.5", c)?;
            }
            5 => {
                positions(false, "E4", "E4", 0)?;
                enter("4", w, c);
            }
            6 => key("f8", w, c),
            7 => {
                positions(true, "E4", "E4", 0)?;
                require(
                    t.editor.read(c).value().as_str() == "4",
                    "第二栏的同一单元格仍显示旧数量",
                )?;
                change(1, "B1", w, c);
            }
            8 => {
                positions(true, "E4", "B1", 1)?;
                total("10801", c)?;
                key("f8", w, c);
            }
            9 => change(0, "F4", w, c),
            10 => enter("1250.25", w, c),
            11 => {
                let p = t.source_peer.as_ref().unwrap().grid.as_ref().unwrap();
                let handle = p.scroll_handle();
                let row = handle
                    .bounds_for_item(1)
                    .ok_or_else(|| io::Error::other("汇总栏第一行未绘制"))?;
                let position = point(
                    handle.bounds().left() + px(52. + 1.5 * 112.),
                    row.center().y + handle.offset().y,
                );
                total("10401", c)?;
                super::composition_check::native_click(position, false, w)?;
            }
            12 => {
                positions(true, "F4", "B1", 1)?;
                key("secondary-z", w, c);
            }
            13 => {
                positions(true, "F4", "B1", 1)?;
                total("10801", c)?;
                key("secondary-shift-z", w, c);
            }
            14 => {
                positions(true, "F4", "B1", 1)?;
                total("10401", c)?;
                key("secondary-s", w, c);
            }
            15 => {
                require(!t.dirty && t.draft.is_none(), "保存后仍有草稿")?;
                key("f8", w, c);
            }
            16 => {
                positions(false, "F4", "B1", 1)?;
                view.update(c, |s, c| s.change_grid(i, 0, 4, 5, Some("E4".into()), w, c));
            }
            17 => enter("5", w, c),
            18 => {
                total("11651.25", c)?;
                key("f8", w, c);
            }
            19 => {
                positions(true, "E4", "B1", 1)?;
                view.update(c, |s, c| s.checkpoint(i, c))?;
                return Ok(true);
            }
            _ => unreachable!(),
        }
        Ok(false)
    }
}
