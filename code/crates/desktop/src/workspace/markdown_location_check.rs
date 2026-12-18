use super::*;
use crate::settings::{Appearance, apply_theme};
use gpui::EntityInputHandler;
use gpui_component::text::LocateMarkdownBlock;
use std::time::Instant;

const NAME: &str = "长文报价.md";
const REPEAT: &str = "核对重复金额 **42 元** 和交付日期。";

pub(crate) struct MarkdownLocationCheck {
    pub(crate) directory: PathBuf,
    source: String,
    heading: usize,
    paragraph: usize,
    scrolled: usize,
    old: Option<LocateMarkdownBlock>,
    #[cfg(windows)]
    shift: Option<super::native_pointer_check::HeldShift>,
    step: usize,
    deadline: Instant,
}

impl MarkdownLocationCheck {
    pub(crate) fn prepare(dir: PathBuf, initial: &mut Vec<PathBuf>) -> io::Result<Self> {
        fs::create_dir(&dir)?;
        let directory = dir.canonicalize()?;
        let mut source = String::from("# 中文报价复核\n\n![印章](印章.png)\n\n");
        for i in 0..200 {
            source.push_str(&format!(
                "## 第 {i} 章 😀\n\n{REPEAT}\n\n|项目|金额|\n|---|---:|\n|附件|42|\n\n"
            ));
        }
        let heading = source.find("## 第 151 章").unwrap();
        let paragraph = heading + source[heading..].find(REPEAT).unwrap();
        fs::write(
            directory.join("印章.png"),
            include_bytes!("../../../core/tests/fixtures/registration.png"),
        )?;
        fs::write(directory.join(NAME), &source)?;
        initial.push(directory.join(NAME));
        Ok(Self {
            directory,
            source,
            heading,
            paragraph,
            scrolled: 0,
            old: None,
            #[cfg(windows)]
            shift: None,
            step: 0,
            deadline: Instant::now() + Duration::from_secs(45),
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = if Instant::now() > self.deadline {
                let ws = view.read(c);
                let caret = ws.active.map(|i| ws.tabs[i].editor.read(c).cursor());
                let top = ws
                    .markdown_pane
                    .as_ref()
                    .and_then(|p| p.read(c).rendered.as_ref()?.source_at(None, c))
                    .map(|a| a.start);
                Err(io::Error::other(format!(
                    "等待窗口超时 · 光标 {caret:?}，顶部 {top:?}，窄窗预览 {}，焦点 {:?}",
                    ws.narrow_preview,
                    w.context_stack()
                )))
            } else {
                self.advance(&view, w, c)
            };
            match result {
                Ok(done) if done != Some(true) => {
                    if done == Some(false) {
                        self.step += 1;
                    }
                    self.run(view, w);
                }
                done => {
                    let report = done
                        .map_or_else(|e| format!("步骤 {} · {e}\n", self.step), |_| "OK\n".into());
                    if let Err(err) = fs::write(self.directory.join("location.txt"), report) {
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
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
        };
        let caret = editor.read(c).cursor();
        let pane = ws.markdown_pane.as_ref().map(|pane| pane.read(c));
        let rendered = pane.and_then(|p| p.rendered.as_ref());
        let top = rendered.and_then(|r| r.source_at(None, c)).map(|a| a.start);
        match self.step {
            0 => {
                apply_theme(Appearance::Light, w, c);
                key("f6", w, c);
            }
            1 => {
                if top != Some(0) {
                    return Ok(None);
                }
                let pos = self.heading + 3;
                editor.update(c, |input, c| input.select_source_range(pos..pos, w, c));
            }
            2 => {
                if top != Some(self.heading) {
                    return Ok(None);
                }
                let pane = pane.unwrap();
                let area = pane.viewport.bounds();
                let hit = (1..f32::from(area.size.height) as i32)
                    .step_by(3)
                    .map(|y| area.origin + point(px(16.), px(y as f32)))
                    .find(|p| {
                        rendered
                            .unwrap()
                            .source_at(Some(*p), c)
                            .is_some_and(|a| a.start == self.paragraph)
                    });
                if let Some(pos) = hit {
                    #[cfg(windows)]
                    {
                        self.shift = Some(super::native_pointer_check::HeldShift::press()?);
                    }
                    super::composition_check::native_click(pos, true, w)?;
                } else {
                    return Ok(None);
                }
            }
            3 => {
                if caret != self.paragraph || !editor.focus_handle(c).is_focused(w) {
                    return Ok(None);
                }
                #[cfg(windows)]
                self.shift.take();
                super::native_pointer_check::native_wheel(
                    pane.unwrap().viewport.bounds().center(),
                    -24,
                    w,
                )?;
            }
            4 => {
                let Some(top) = top.filter(|p| *p > self.paragraph) else {
                    return Ok(None);
                };
                if caret != self.paragraph {
                    return Err(io::Error::other("浏览预览移动了源码光标"));
                }
                self.scrolled = top;
                super::composition_check::native_click(
                    point(w.viewport_size().width - px(24.), px(20.)),
                    false,
                    w,
                )?;
            }
            5 => {
                if !ws.markdown_reading() || top.is_none() {
                    return Ok(None);
                }
                if !ws.preview
                    || caret != self.paragraph
                    || top != Some(self.scrolled)
                    || editor.focus_handle(c).is_focused(w)
                    || ws.editable_preview(editor.entity_id().as_u64(), tab.local_edits)
                {
                    return Err(io::Error::other("阅读时丢失预览位置、移动光标或仍能编辑"));
                }
                if pane.unwrap().viewport.bounds().size.width < px(650.) {
                    return Ok(None);
                }
                key("secondary-shift-r", w, c);
            }
            6 => {
                if ws.markdown_reading() || !editor.focus_handle(c).is_focused(w) {
                    return Ok(None);
                }
                if !ws.preview || top != Some(self.scrolled) || caret != self.paragraph {
                    return Err(io::Error::other("返回分栏后阅读位置或源码光标错误"));
                }
                key("secondary-shift-r", w, c);
            }
            7 => {
                if !ws.markdown_reading() {
                    return Ok(None);
                }
                key("shift-f6", w, c);
            }
            8 => {
                if caret != self.scrolled {
                    return Ok(None);
                }
                view.update(c, |s, c| {
                    s.settings.writing.size = 20;
                    s.settings.interface.theme = Appearance::Dark;
                    apply_theme(Appearance::Dark, w, c);
                    c.notify();
                });
                w.resize(size(px(590.), px(480.)));
            }
            9 => {
                if w.viewport_size().width > px(600.) {
                    return Ok(None);
                }
                let pos = self.heading + 3;
                editor.update(c, |input, c| input.select_source_range(pos..pos, w, c));
                key("f6", w, c);
            }
            10 => {
                if !ws.narrow_preview || top != Some(self.heading) {
                    return Ok(None);
                }
                self.old = rendered.and_then(|r| r.source_at(None, c));
                key("shift-f6", w, c);
            }
            11 => {
                if ws.narrow_preview || caret != self.heading {
                    return Ok(None);
                }
                if tab.dirty || fs::read(self.directory.join(NAME))? != self.source.as_bytes() {
                    return Err(io::Error::other("定位后原文件或编辑状态发生变化"));
                }
                editor.update(c, |input, c| {
                    input.replace_and_mark_text_in_range(None, "修", Some(1..1), w, c)
                });
                key("secondary-shift-r", w, c);
                key("f6", w, c);
            }
            12 => {
                if !editor.read(c).is_composing()
                    || ws.narrow_preview
                    || ws.markdown_reading()
                    || editor.read(c).committed_value().as_str() != self.source
                {
                    return Err(io::Error::other("输入法预编辑期间定位改变了文档或当前栏"));
                }
                editor.update(c, |input, c| {
                    input.replace_text_in_range(None, "修订", w, c)
                });
            }
            13 => {
                let old = self.old.as_ref().unwrap();
                if old.revision == tab.local_edits {
                    return Ok(None);
                }
                w.dispatch_action(Box::new(old.clone()), c);
            }
            14 => {
                if caret != self.heading + "修订".len()
                    || fs::read(self.directory.join(NAME))? != self.source.as_bytes()
                {
                    return Err(io::Error::other(
                        "旧版预览移动了已修订源码的光标或修改了磁盘文件",
                    ));
                }
                w.dispatch_action(Box::new(crate::TogglePreview), c);
            }
            15 => {
                if ws.preview || pane.is_some() {
                    return Ok(None);
                }
                key("secondary-shift-r", w, c);
            }
            16 => {
                if !ws.markdown_reading() || top.is_none() {
                    return Ok(None);
                }
                if ws.preview
                    || !tab.dirty
                    || pane.unwrap().display.as_ref() != Some(&editor.read(c).committed_value())
                    || fs::read(self.directory.join(NAME))? != self.source.as_bytes()
                {
                    return Err(io::Error::other("单栏阅读未显示当前草稿或改写了磁盘文件"));
                }
                super::composition_check::native_click(
                    point(w.viewport_size().width - px(24.), px(20.)),
                    false,
                    w,
                )?;
            }
            17 => {
                if ws.markdown_reading() || !editor.focus_handle(c).is_focused(w) {
                    return Ok(None);
                }
                if ws.preview || caret != self.heading + "修订".len() {
                    return Err(io::Error::other("返回单栏编辑后光标或布局错误"));
                }
                key("secondary-z", w, c);
            }
            18 => {
                if editor.read(c).committed_value().as_str() != self.source {
                    return Err(io::Error::other("组合输入撤销后源文不同"));
                }
                return Ok(Some(true));
            }
            _ => unreachable!(),
        }
        Ok(Some(false))
    }
}
