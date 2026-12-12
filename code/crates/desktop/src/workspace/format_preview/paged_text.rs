use super::*;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Find,
    GoTo,
}

const MAX_QUERY_BYTES: usize = 4096;

struct Prompt {
    mode: Mode,
    input: Entity<InputState>,
    _events: Subscription,
    message: String,
}

pub(in crate::workspace) struct TextPage {
    model: Arc<Projection>,
    pub(in crate::workspace) focus: FocusHandle,
    number: usize,
    text: SharedString,
    load: Option<Task<()>>,
    scroll: ScrollHandle,
    prompt: Option<Prompt>,
    search: Option<Task<()>>,
    highlight: Option<Range<usize>>,
    reveal: bool,
    from_bottom: bool,
}

// One lookahead window suffices for a bounded query. Never join EOF to byte zero.
// Only the first page is revisited, to wrap around to matches before the cursor.
fn find_next(
    count: usize,
    page: usize,
    offset: usize,
    query: &str,
    mut read: impl FnMut(usize) -> io::Result<String>,
) -> io::Result<Option<(usize, Range<usize>)>> {
    if page >= count || query.is_empty() || query.len() > MAX_QUERY_BYTES {
        return Ok(None);
    }
    let mut ahead = None;
    for step in 0..count + usize::from(offset > 0) {
        let index = (page + step) % count;
        let mut text = match ahead.take() {
            Some(next) => next,
            None => read(index)?,
        };
        let len = text.len();
        if index + 1 < count && query.len() > 1 {
            let next = read(index + 1)?;
            text.push_str(&next[..next.floor_char_boundary((query.len() - 1).min(next.len()))]);
            ahead = Some(next);
        }
        let start = if step == 0 {
            text.ceil_char_boundary(offset.min(len))
        } else {
            0
        };
        if let Some(at) = text[start..].find(query).map(|at| start + at)
            && at < len
            && (step != count || at < offset)
        {
            return Ok(Some((index, at..(at + query.len()).min(len))));
        }
    }
    Ok(None)
}

impl TextPage {
    pub(in crate::workspace) fn new(model: Arc<Projection>, c: &App) -> Self {
        Self {
            model,
            focus: c.focus_handle(),
            number: 0,
            text: SharedString::default(),
            load: None,
            scroll: Default::default(),
            prompt: None,
            search: None,
            highlight: None,
            reveal: false,
            from_bottom: false,
        }
    }

    fn count(&self) -> usize {
        let Projection::PagedText(source) = self.model.as_ref() else {
            unreachable!()
        };
        source.count()
    }

    pub(in crate::workspace) fn show(&mut self, page: usize, c: &mut Context<Self>) {
        if page >= self.count() {
            return;
        }
        self.search = None;
        if let Some(p) = &mut self.prompt {
            p.message.clear();
        }
        self.highlight = None;
        self.from_bottom = false;
        self.reveal = false;
        self.number = page;
        let model = self.model.clone();
        let task = c.background_executor().spawn(async move {
            let Projection::PagedText(source) = model.as_ref() else {
                unreachable!()
            };
            source.page(page)
        });
        self.load = Some(c.spawn(async move |view, c| {
            let text = task.await;
            let _ = view.update(c, |s, c| {
                s.text = text
                    .unwrap_or_else(|e| {
                        s.highlight = None;
                        e.to_string()
                    })
                    .into();
                s.scroll.set_offset(Default::default());
                s.reveal = s.highlight.is_some() || s.from_bottom;
                c.notify();
            });
        }));
        self.text = SharedString::default();
        c.notify();
    }

    fn dismiss(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.prompt = None;
        self.search = None;
        self.highlight = None;
        self.focus.focus(w);
        c.notify();
    }

    fn open(&mut self, mode: Mode, w: &mut Window, c: &mut Context<Self>) {
        self.search = None;
        self.highlight = None;
        let input = c.new(|c| {
            InputState::new(w, c).placeholder(match mode {
                Mode::GoTo => crate::tr("页码").to_owned(),
                Mode::Find => ui_format!("查找", "Find"),
            })
        });
        let events = c.subscribe_in(&input, w, |s, _, e: &InputEvent, w, c| match e {
            InputEvent::PressEnter { .. } => s.submit(w, c),
            InputEvent::Change => {
                s.search = None;
                s.highlight = None;
                if let Some(p) = &mut s.prompt {
                    p.message.clear();
                }
                c.notify();
            }
            _ => {}
        });
        input.focus_handle(c).focus(w);
        self.prompt = Some(Prompt {
            mode,
            input,
            _events: events,
            message: String::new(),
        });
        c.notify();
    }

    fn submit(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let count = self.count();
        let Some(p) = &mut self.prompt else { return };
        let query = p.input.read(c).value();
        if p.mode == Mode::GoTo {
            if let Ok(n) = query.trim().parse::<usize>()
                && (1..=count).contains(&n)
            {
                self.dismiss(w, c);
                self.show(n - 1, c);
            } else {
                p.message = ui_format!("请输入 1–{count}", "Enter 1–{count}");
                c.notify();
            }
            return;
        }
        if query.is_empty() || query.len() > MAX_QUERY_BYTES {
            p.message = ui_format!("请输入 1–4096 字节", "Enter 1–4096 bytes");
            c.notify();
            return;
        }
        let page = self.number;
        let offset = self.highlight.as_ref().map_or(0, |r| r.end);
        let model = self.model.clone();
        let lifetime = Arc::new(());
        let cancelled = Arc::downgrade(&lifetime);
        let task = c.background_executor().spawn(async move {
            let Projection::PagedText(source) = model.as_ref() else {
                unreachable!()
            };
            find_next(count, page, offset, &query, |i| {
                if cancelled.strong_count() == 0 {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                source.page(i)
            })
        });
        p.message = ui_format!("查找中…", "Searching…");
        self.search = Some(c.spawn(async move |view, c| {
            let _keep_alive = lifetime;
            let result = task.await;
            let _ = view.update(c, |s, c| {
                let Some(p) = &mut s.prompt else { return };
                match result {
                    Ok(Some((page, range))) => {
                        p.message.clear();
                        s.show(page, c);
                        s.highlight = Some(range);
                    }
                    Ok(None) => p.message = ui_format!("未找到", "Not found"),
                    Err(e) => p.message = e.to_string(),
                }
                c.notify();
            });
        }));
        c.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        if m.platform || m.control || m.alt {
            return;
        }
        if key == "escape" && self.prompt.is_some() {
            if self.prompt.as_ref().unwrap().input.read(c).is_composing() {
                return;
            }
            self.dismiss(w, c);
        } else if self.focus.is_focused(w) {
            let down = matches!(key, "down" | "pagedown");
            match key {
                "home" => self.show(0, c),
                "end" => {
                    self.show(self.count() - 1, c);
                    self.from_bottom = true;
                }
                "left" if self.number > 0 => self.show(self.number - 1, c),
                "right" => self.show(self.number + 1, c),
                "up" | "down" | "pageup" | "pagedown" => {
                    let step = if key.starts_with("page") {
                        (self.scroll.bounds().size.height - px(32.)).max(px(24.))
                    } else {
                        px(24.)
                    };
                    let y = self.scroll.offset().y;
                    let next = (y + if down { -step } else { step })
                        .clamp(-self.scroll.max_offset().height, px(0.));
                    if next != y {
                        self.scroll.set_offset(point(px(0.), next));
                    } else if down {
                        self.show(self.number + 1, c);
                    } else if self.number > 0 {
                        self.show(self.number - 1, c);
                        self.from_bottom = true;
                    }
                }
                _ => return,
            }
        } else {
            return;
        }
        w.prevent_default();
        c.stop_propagation();
        c.notify();
    }
}

impl Render for TextPage {
    fn render(&mut self, w: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        if self.load.is_none() {
            self.show(0, c);
        }
        let n = self.number;
        let count = self.count();
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .child(ui_format!("大文件只读", "Read only"));
        for (label, target) in [
            ("‹", n.checked_sub(1)),
            ("›", (n + 1 < count).then_some(n + 1)),
        ] {
            let face = controls::face(label, label, Tone::Quiet, target.is_some(), c);
            bar = bar.child(if let Some(target) = target {
                controls::activate(face, c, move |s, w, c| {
                    s.dismiss(w, c);
                    s.show(target, c);
                })
                .key_context("TitoraCommand")
            } else {
                face
            });
            if label == "‹" {
                bar = bar.child(
                    controls::activate(
                        controls::face(
                            "goto",
                            format!("{} / {}", n + 1, count),
                            Tone::Secondary,
                            true,
                            c,
                        ),
                        c,
                        |s, w, c| s.open(Mode::GoTo, w, c),
                    )
                    .key_context("TitoraCommand"),
                );
            }
        }
        bar = bar.child(
            controls::activate(
                controls::face("find", ui_format!("查找", "Find"), Tone::Quiet, true, c),
                c,
                |s, w, c| s.open(Mode::Find, w, c),
            )
            .key_context("TitoraCommand"),
        );
        let highlight = self
            .highlight
            .clone()
            .filter(|r| self.text.get(r.clone()).is_some());
        let text = StyledText::new(self.text.clone()).with_highlights(highlight.clone().map(|r| {
            (
                r,
                HighlightStyle {
                    background_color: Some(c.theme().primary),
                    color: Some(c.theme().primary_foreground),
                    ..Default::default()
                },
            )
        }));
        if std::mem::take(&mut self.reveal) {
            let layout = text.layout().clone();
            let handle = self.scroll.clone();
            let bottom = self.from_bottom;
            let id = c.entity_id();
            w.on_next_frame(move |_, c| {
                let max = handle.max_offset().height;
                if bottom {
                    handle.set_offset(point(px(0.), -max));
                } else if let Some(r) = highlight
                    && let Some(pos) = layout.position_for_index(r.start)
                {
                    let y = pos.y
                        - handle.bounds().top()
                        - handle.offset().y
                        - handle.bounds().size.height * 0.35;
                    handle.set_offset(point(px(0.), -y.clamp(px(0.), max)));
                }
                c.notify(id);
            });
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .key_context("TitoraPagedText")
            .on_action(c.listener(|s, _: &crate::FindPagedText, w, c| s.open(Mode::Find, w, c)))
            .on_action(c.listener(|s, _: &crate::GoToTextPage, w, c| s.open(Mode::GoTo, w, c)))
            .capture_key_down(c.listener(Self::key))
            .child(bar)
            .when_some(self.prompt.as_ref(), |v, p| {
                v.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .child(div().min_w_0().flex_1().child(Input::new(&p.input)))
                        .child(div().truncate().child(p.message.clone()))
                        .child(
                            controls::activate(
                                controls::face(
                                    "submit",
                                    if p.mode == Mode::Find {
                                        ui_format!("下一个", "Next")
                                    } else {
                                        ui_format!("跳转", "Go")
                                    },
                                    Tone::Secondary,
                                    true,
                                    c,
                                ),
                                c,
                                Self::submit,
                            )
                            .key_context("TitoraCommand"),
                        )
                        .child(
                            controls::activate(
                                controls::face("dismiss", "×", Tone::Quiet, true, c),
                                c,
                                Self::dismiss,
                            )
                            .key_context("TitoraCommand"),
                        ),
                )
            })
            .child(
                div()
                    .id("paged-text")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .on_mouse_down(MouseButton::Left, c.listener(|s, _, w, _| s.focus.focus(w)))
                    .track_scroll(&self.scroll)
                    .p_4()
                    .child(text),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::find_next;
    use std::io;
    #[test]
    fn search_preserves_utf8_boundaries_and_wraps_without_joining_eof() {
        let read = |i: usize| Ok(["河岸河", "岸水位", "终点"][i].to_string());
        assert_eq!(find_next(3, 0, 6, "河岸", read).unwrap(), Some((0, 6..9)));
        assert_eq!(find_next(3, 0, 9, "河岸", read).unwrap(), Some((0, 0..6)));
        assert_eq!(find_next(3, 2, 0, "水位", read).unwrap(), Some((1, 3..9)));
        assert_eq!(find_next(3, 2, 0, "点河", read).unwrap(), None);
        assert_eq!(find_next(0, 0, 1, "河", read).unwrap(), None);
        assert_eq!(find_next(3, 0, 0, &"x".repeat(4097), read).unwrap(), None);
        assert!(find_next(3, 0, 0, "河", |_| Err(io::ErrorKind::Interrupted.into())).is_err());
    }
}
