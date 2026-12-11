//! Exercise the settings controls through GPUI's key dispatch in a real window.
use super::*;
use crate::settings::{Appearance, Typeface, control_size};
use std::collections::VecDeque;

const FILE: &str = "设置验收.md";
const INITIAL: &str = "# 设置验收\n";
const SAVED: &str = "doc";

enum Step {
    Key(&'static str),
    Check(&'static str),
    Narrow,
}

pub(crate) struct PreferencesCheck {
    pub(crate) directory: PathBuf,
    reopen: bool,
    steps: VecDeque<Step>,
}

impl PreferencesCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        let document = directory.join(FILE);
        let mut steps = VecDeque::new();
        use Step::{Check, Key};
        if reopen {
            if fs::read_to_string(directory.join("edit.txt"))? != "OK\n"
                || fs::read_to_string(document)? != SAVED
            {
                return Err(io::Error::other("首轮设置验收未完成"));
            }
            steps.extend([
                Check("恢复"),
                Key("secondary-,"),
                Check("首项"),
                Step::Narrow,
            ]);
            steps.extend((0..3).map(|_| Key("tab")));
            steps.extend([Key("enter"), Check("窄窗写作页")]);
            steps.extend((0..16).map(|_| Key("tab")));
            steps.extend([
                Key("enter"),
                Key("tab"),
                Key("tab"),
                Key("enter"), // 编辑显示 · 源码
                Check("末行可见"),
                Key("tab"),
                Key("enter"),
                Check("本页默认值"),
                Key("tab"),
                Check("随包声明"),
                Key("tab"),
                Check("末项"),
                Key("enter"),
                Check("编辑焦点"),
            ]);
        } else {
            fs::write(&document, INITIAL)?;
            initial.extend([directory.clone(), document]);
            steps.extend([
                Check("编辑焦点"),
                Key("secondary-,"),
                Check("首项"),
                Key("shift-tab"),
                Check("末项"),
                Key("tab"),
                Check("首项"),
            ]);
            steps.extend((0..6).map(|_| Key("tab")));
            steps.extend([
                Key("enter"),
                Check("浅色"),
                Key("tab"),
                Key("space"),
                Check("深色"),
            ]);
            steps.extend((0..3).map(|_| Key("tab")));
            steps.push_back(Key("enter")); // 界面字体 · 宋体
            steps.extend((0..3).map(|_| Key("tab")));
            steps.extend([
                Key("enter"),
                Check("字号与字体"),
                Key("escape"),
                Check("编辑焦点"),
                Key("secondary-,"),
                Key("tab"),
                Key("enter"),
                Check("布局页"),
            ]);
            steps.extend((0..5).map(|_| Key("tab")));
            steps.push_back(Key("enter")); // 侧栏位置 · 右侧
            steps.extend((0..3).map(|_| Key("tab")));
            steps.extend([
                Key("enter"),
                Check("布局"),
                Key("escape"),
                Check("编辑焦点"),
                Key("secondary-a"),
                Key("d"),
                Key("o"),
                Key("c"),
                Key("secondary-s"),
                Check("保存"),
            ]);
        }
        Ok(Self {
            directory,
            reopen,
            steps,
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, cx| {
            let result = match self.steps.pop_front() {
                Some(Step::Narrow) => {
                    w.resize(size(px(510.), px(370.)));
                    Ok(())
                }
                Some(Step::Key(key)) => {
                    let keystroke = Keystroke::parse(key).expect("设置验收按键");
                    w.dispatch_keystroke(keystroke, cx);
                    Ok(())
                }
                Some(Step::Check(label)) => self.check(label, view.read(cx), w, cx),
                None => return self.finish(Ok(()), cx),
            };
            if let Err(err) = result {
                self.finish(Err(err), cx);
            } else {
                self.run(view, w);
            }
        });
        w.refresh();
    }

    fn check(&self, label: &str, s: &Workspace, w: &Window, c: &App) -> io::Result<()> {
        let settings = &s.settings;
        let active = s.active.and_then(|i| s.tabs.get(i));
        let editor = active.is_some_and(|tab| {
            tab.doc.path() == self.directory.join(FILE) && tab.editor.focus_handle(c).is_focused(w)
        });
        let typography = settings.interface.font == Typeface::Serif
            && control_size(c) == 15.
            && settings.interface.size == 15;
        let sidebar = s.directory_scroll.0.borrow().base_handle.bounds();
        let viewport_width = w.viewport_size().width;
        let right_edge_matches =
            (sidebar.origin.x + sidebar.size.width - viewport_width).abs() <= px(1.);
        let layout = settings.layout.sidebar_right
            && settings.layout.width == 288
            && (sidebar.size.width - px(288.)).abs() <= px(2.)
            && right_edge_matches;
        let dark = settings.interface.theme == Appearance::Dark && c.theme().is_dark();
        let ok = match label {
            "编辑焦点" => !s.show_settings && editor,
            "首项" => s.show_settings && s.settings_first.is_focused(w),
            "随包声明" => {
                s.settings_notices.is_focused(w)
                    && fs::read_to_string(preferences::bundled_notices()?)?
                        .contains(concat!("Titora ", env!("CARGO_PKG_VERSION")))
            }
            "末项" => s.show_settings && s.settings_last.is_focused(w),
            "浅色" => settings.interface.theme == Appearance::Light && !c.theme().is_dark(),
            "深色" => dark,
            "字号与字体" => typography && dark,
            "布局页" => s.show_settings && s.settings_page == preferences::Page::Layout,
            "布局" => layout && typography && dark && Settings::load(&s.data)? == *settings,
            "窄窗写作页" => {
                s.show_settings
                    && s.settings_page == preferences::Page::Writing
                    && viewport_width < px(550.)
            }
            "末行可见" => {
                let viewport = s.settings_scroll.bounds();
                s.settings_scroll.bounds_for_item(6).is_some_and(|row| {
                    let bottom = row.bottom() + s.settings_scroll.offset().y;
                    bottom <= viewport.bottom() + px(1.) && bottom > viewport.top()
                }) && s.settings_scroll.offset().y < px(0.)
                    && settings.writing.width == 800
                    && !settings.writing.inline_layout
                    && Settings::load(&s.data)? == *settings
            }
            "本页默认值" => {
                settings.writing == Default::default()
                    && typography
                    && dark
                    && settings.layout.sidebar_right
                    && settings.layout.width == 288
            }
            "保存" => fs::read_to_string(self.directory.join(FILE))? == SAVED,
            "恢复" => {
                editor
                    && layout
                    && typography
                    && dark
                    && s.tree().is_some_and(|t| t.root == self.directory)
                    && active.is_some_and(|tab| tab.editor.read(c).value().as_str() == SAVED)
            }
            _ => unreachable!(),
        };
        if ok {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "设置验收未通过 · {label}，面板 {}，目录实测 {sidebar:?}，视口宽 {viewport_width:?}，当前设置 {settings:?}",
                s.show_settings
            )))
        }
    }

    fn finish(self, result: io::Result<()>, cx: &mut App) {
        let name = if self.reopen {
            "reopen.txt"
        } else {
            "edit.txt"
        };
        let text = result
            .map(|_| "OK\n".to_owned())
            .unwrap_or_else(|e| format!("{e}\n"));
        if let Err(e) = fs::write(self.directory.join(name), text) {
            eprintln!("无法记录设置验收：{e}");
        }
        cx.quit();
    }
}
