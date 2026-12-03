use super::*;
use gpui::EntityInputHandler;
use std::time::Instant;

const NAME: &str = "写作验收.md";
const SOURCE: &str = concat!(
    "采购复核 · [合同😀](../合同/一稿.md#条款) 见附件。\n\n签署 ***Alpha😀*** 以及 `*代码*`，~~旧值~~。\n\n```md\n**原文**\n```\n\n",
    "长段起点 核对投标文件、签署日期和客户报价，核对投标文件、签署日期和客户报价，",
    "再次核对同一份投标文件的付款条件、合同条款与交付数量，核对最终金额后签署 **Zulu**。\n",
);
fn bytes(source: &str) -> Vec<u8> {
    format!("\u{feff}{}", source.replace('\n', "\r\n")).into_bytes()
}
pub(crate) struct MarkdownWritingCheck {
    pub(crate) directory: PathBuf,
    reopen: bool,
    step: u8,
    hit: Option<Point<Pixels>>,
    deadline: Instant,
}
impl MarkdownWritingCheck {
    pub(crate) fn prepare(
        dir: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&dir)?;
        }
        let directory = dir.canonicalize()?;
        if reopen {
            if fs::read_to_string(directory.join("writing.txt"))? != "OK\n" {
                return Err(io::Error::other("首阶段未通过"));
            }
        } else {
            fs::write(directory.join(NAME), bytes(SOURCE))?;
            initial.push(directory.join(NAME));
        }
        Ok(Self {
            directory,
            reopen,
            step: 0,
            hit: None,
            deadline: Instant::now() + Duration::from_secs(40),
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = if Instant::now() > self.deadline {
                {
                    let ws = view.read(c);
                    let caret = ws.active.map(|i| ws.tabs[i].editor.read(c).cursor());
                    Err(io::Error::other(format!(
                        "等待排版或焦点超时，光标 {caret:?}，点击 {:?}，窗口 {:?}",
                        self.hit,
                        w.viewport_size()
                    )))
                }
            } else {
                self.advance(&view, w, c)
            };
            match result {
                Ok(next) if next != Some(true) => {
                    if next == Some(false) {
                        self.step += 1;
                    }
                    self.run(view, w);
                }
                done => {
                    let report = done
                        .map_or_else(|e| format!("步骤 {} · {e}\n", self.step), |_| "OK\n".into());
                    if let Err(err) = fs::write(
                        self.directory.join(if self.reopen {
                            "writing-reopen.txt"
                        } else {
                            "writing.txt"
                        }),
                        report,
                    ) {
                        eprintln!("{err}");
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
        let tab = &ws.tabs[i];
        let editor = tab.editor.clone();
        let f = editor.read(c);
        let text = f.committed_value();
        let start = SOURCE.find("***").unwrap();
        let revised = SOURCE.replace("Alpha😀", "核价😀");
        let width = |start, len| {
            f.range_to_bounds(&(start..start + len))
                .map(|b| b.size.width)
        };
        let key = |s: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(s).unwrap(), c);
        };
        let check = |ok, msg| {
            if ok {
                Ok(())
            } else {
                Err(io::Error::other(msg))
            }
        };
        let path = self.directory.join(NAME);
        if self.reopen {
            match self.step {
                0 => {
                    if width(start, 3).is_none() {
                        return Ok(None);
                    }
                    check(
                        !ws.settings.writing.inline_layout && width(start, 3) > Some(px(0.)),
                        "源码偏好未恢复",
                    )?;
                    check(
                        text.as_str() == revised && fs::read(&path)? == bytes(&revised),
                        "重开后文件不同",
                    )?;
                    editor.update(c, |f, c| f.select_source_range(0..0, w, c));
                    key("f7", w, c);
                }
                1 => {
                    if width(start, 3) != Some(px(0.)) {
                        return Ok(None);
                    }
                    check(
                        !tab.dirty && ws.settings.writing.inline_layout,
                        "显示切换修改了文件",
                    )?;
                    view.update(c, |s, c| {
                        s.change_settings(
                            |p| {
                                p.writing.size = 20;
                                p.interface.theme = crate::settings::Appearance::Dark;
                            },
                            w,
                            c,
                        )
                    });
                    w.resize(size(px(520.), px(650.)));
                }
                2 => {
                    if w.viewport_size().width > px(540.) {
                        return Ok(None);
                    }
                    let after = revised.find("Zulu").unwrap() + "Zulu**。".len();
                    editor.update(c, |input, c| input.select_source_range(after..after, w, c));
                }
                3 => {
                    if w.viewport_size().width > px(540.) {
                        return Ok(None);
                    }
                    let front = revised.find("长段起点").unwrap();
                    let end = revised.find("Zulu").unwrap();
                    let Some(first) = f.range_to_bounds(&(front..front + 3)) else {
                        return Ok(None);
                    };
                    let Some(word) = f.range_to_bounds(&(end + 1..end + 2)) else {
                        return Ok(None);
                    };
                    if word.top() <= first.bottom() || width(end - 2, 2) != Some(px(0.)) {
                        return Ok(None);
                    }
                    let ime = word.center();
                    if self.hit.replace(ime) != Some(ime) {
                        return Ok(None);
                    }
                    let ix =
                        editor.update(c, |input, c| input.character_index_for_point(ime, w, c));
                    let expected = revised[..end + 1].encode_utf16().count();
                    check(ix == Some(expected), "换行后输入法命中的 UTF-16 位置错误")?;
                    super::composition_check::native_click(word.center(), false, w)?;
                }
                4 => {
                    let end = revised.find("Zulu").unwrap();
                    if width(end - 2, 2).is_none_or(|length| length <= px(0.)) {
                        return Ok(None);
                    }
                    check(
                        (end..=end + 4).contains(&f.cursor()) && !tab.dirty,
                        "换行后光标错位",
                    )?;
                    w.resize(size(px(1400.), px(850.)));
                    key("secondary-alt-shift-2", w, c);
                }
                5 => {
                    if tab.source_peer.is_none() || w.viewport_size().width < px(1300.) {
                        return Ok(None);
                    }
                    editor.update(c, |input, c| input.select_source_range(0..0, w, c));
                }
                6 => {
                    let label = revised.find("合同😀").unwrap();
                    let address = revised.find("../合同").unwrap();
                    if width(address, 3) != Some(px(0.)) {
                        return Ok(None);
                    }
                    let Some(b) = f.range_to_bounds(&(label..label + "合".len())) else {
                        return Ok(None);
                    };
                    if b.size.width <= px(0.) || self.hit.replace(b.center()) != Some(b.center()) {
                        return Ok(None);
                    }
                    super::composition_check::native_click(b.center(), false, w)?;
                }
                7 => {
                    let address = revised.find("../合同").unwrap();
                    if width(address, 3).is_none_or(|v| v <= px(0.)) {
                        return Ok(None);
                    }
                    let pos = revised.find("一稿").unwrap();
                    let peer = tab.source_peer.as_ref().unwrap().editor.read(c);
                    check(
                        peer.range_to_bounds(&(address..address + 3))
                            .is_some_and(|b| b.size.width == px(0.)),
                        "另一栏也展开了链接",
                    )?;
                    editor.update(c, |f, c| {
                        f.select_source_range(pos..pos + "一稿".len(), w, c);
                        f.replace_text_in_range(None, "终稿", w, c);
                    });
                }
                8 => {
                    let updated = revised.replace("一稿", "终稿");
                    let peer = tab.source_peer.as_ref().unwrap().editor.read(c);
                    check(
                        text.as_str() == updated && peer.committed_value().as_str() == updated,
                        "修改后的相对地址未同步",
                    )?;
                    key("f8", w, c);
                }
                9 => key("secondary-z", w, c),
                10 => {
                    let peer = tab.source_peer.as_ref().unwrap().editor.read(c);
                    check(
                        text.as_str() == revised && peer.committed_value().as_str() == revised,
                        "跨栏撤销链接修改失败",
                    )?;
                    key("secondary-shift-z", w, c);
                }
                11 => key("secondary-s", w, c),
                12 => {
                    check(
                        fs::read(&path)? == bytes(&revised.replace("一稿", "终稿")),
                        "地址保存改变了其他源文或换行",
                    )?;
                    return Ok(Some(true));
                }
                _ => unreachable!(),
            }
            return Ok(Some(false));
        }
        match self.step {
            0 => {
                if width(start, 3) != Some(px(0.)) {
                    return Ok(None);
                }
                let code = SOURCE.find("`*代码").unwrap();
                let fence = SOURCE.find("**原文").unwrap();
                check(
                    width(code, 1) == Some(px(0.))
                        && width(code + 1, 1) > Some(px(0.))
                        && width(fence, 2) > Some(px(0.)),
                    "代码字面量被错误折叠",
                )?;
                let hit = f
                    .range_to_bounds(&(start + 4..start + 5))
                    .ok_or_else(|| io::Error::other("缺少字形位置"))?;
                super::composition_check::native_click(hit.center(), false, w)?;
            }
            1 => {
                if width(start, 3).is_none_or(|v| v <= px(0.)) {
                    return Ok(None);
                }
                check(
                    (start + 3..start + 8).contains(&f.cursor()),
                    "点击后源码光标偏移",
                )?;
                editor.update(c, |f, c| f.select_source_range(start + 3..start + 8, w, c));
                editor.update(c, |f, c| {
                    f.replace_and_mark_text_in_range(None, "he", Some(2..2), w, c)
                });
                key("f7", w, c);
            }
            2 => {
                check(
                    ws.settings.writing.inline_layout
                        && f.is_composing()
                        && text.as_str() == SOURCE,
                    "预编辑期间修改了正文或模式",
                )?;
                editor.update(c, |f, c| f.replace_text_in_range(None, "核价", w, c));
            }
            3 => {
                check(
                    text.as_str() == revised,
                    "中文提交后邻接标记或 emoji 有变化",
                )?;
                key("secondary-z", w, c);
            }
            4 => {
                check(text.as_str() == SOURCE, "撤销未恢复源码")?;
                key("secondary-shift-z", w, c);
            }
            5 => {
                check(text.as_str() == revised, "重做错误")?;
                key("secondary-s", w, c);
                editor.update(c, |f, c| f.select_source_range(0..0, w, c));
            }
            6 => {
                if width(start, 3) != Some(px(0.)) {
                    return Ok(None);
                }
                check(fs::read(&path)? == bytes(&revised), "BOM、换行或格式有变化")?;
                key("f7", w, c);
            }
            7 => {
                if ws.settings.writing.inline_layout || width(start, 3).is_none_or(|v| v <= px(0.))
                {
                    return Ok(None);
                }
                check(
                    !tab.dirty && text.as_str() == revised,
                    "源码切换影响了编辑状态",
                )?;
                return Ok(Some(true));
            }
            _ => unreachable!(),
        }
        Ok(Some(false))
    }
}
