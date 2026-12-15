//! A comparison belongs to a pair of live documents, never to tab positions.
use super::*;
use titora_core::{WordDifference, WordFindIndex};
actions!(titora_compare, [CompareWord]);

type Stamp = (DocumentId, u64);
fn stamp(tab: &Tab) -> Stamp {
    (tab.document_id(), tab.local_edits)
}
pub(super) struct Comparison {
    token: Arc<()>,
    pair: [Stamp; 2],
    result: Option<Result<BodyDiff, String>>,
}
struct BodyDiff {
    sides: [WordFindIndex; 2],
    rows: Vec<WordDifference>,
    selected: usize,
    digits: bool,
    reverse: bool,
    visible: Vec<usize>,
}

impl BodyDiff {
    fn selected(&self) -> Option<&WordDifference> {
        self.rows.get(*self.visible.get(self.selected)?)
    }
    fn preview(&self, side: usize) -> String {
        let Some(row) = self.selected() else {
            return String::new();
        };
        let range = if side == 0 {
            row.old.clone()
        } else {
            row.new.clone()
        };
        if range.is_empty() {
            return "—".into();
        }
        let mut value = format!("¶{}–{}   ", range.start + 1, range.end);
        for n in range.clone().take(5) {
            if n != range.start {
                value.push_str("  ¶ ")
            }
            let text = self.sides[side].comparison_text(n).unwrap_or("");
            let mut chars = text.chars();
            value.extend(chars.by_ref().take(512));
            if chars.next().is_some() {
                value.push('…')
            }
        }
        if range.len() > 5 {
            value.push('…')
        }
        value
    }
}

impl Workspace {
    #[cfg(all(feature = "native-checks", target_os = "macos"))]
    pub(super) fn compared_rows(&self) -> Option<usize> {
        self.comparison
            .as_ref()?
            .result
            .as_ref()?
            .as_ref()
            .ok()
            .map(|d| d.rows.len())
    }
    pub(super) fn comparison_pair(&self) -> Option<[usize; 2]> {
        let current = self.active?;
        let other = match self.edit_groups {
            Some(groups) => groups.peer?,
            None if self.preview => self.pinned?,
            _ => return None,
        };
        (current != other
            && [other, current]
                .iter()
                .all(|&i| matches!(self.tabs[i].doc, WorkspaceFile::Word(_))))
        .then_some([other, current])
    }
    fn comparison_matches(&self, pair: [Stamp; 2]) -> bool {
        self.comparison_pair().is_some_and(|indices| {
            let stamps = indices.map(|i| stamp(&self.tabs[i]));
            pair == stamps || pair == [stamps[1], stamps[0]]
        })
    }
    pub(super) fn invalidate_comparison(&mut self) {
        if self
            .comparison
            .as_ref()
            .is_some_and(|state| !self.comparison_matches(state.pair))
        {
            self.comparison = None;
        }
    }
    pub(super) fn compare_word(&mut self, c: &mut Context<Self>) {
        let Some(indices) = self.comparison_pair() else {
            self.status = ui_format!(
                "请在双栏中打开两份 Word 文档",
                "Open two Word files in separate panes"
            );
            c.notify();
            return;
        };
        for i in indices {
            if self.tabs[i].editor.read(c).is_composing() {
                return;
            }
            if let Err(e) = self.tabs[i].sync_editor(c) {
                self.status = e.to_string();
                c.notify();
                return;
            }
        }
        let pair = indices.map(|i| stamp(&self.tabs[i]));
        let sides = indices.map(|i| match &self.tabs[i].doc {
            WorkspaceFile::Word(doc) => doc.find_index(),
            _ => unreachable!(),
        });
        let token = Arc::new(());
        let weak = Arc::downgrade(&token);
        self.comparison = Some(Comparison {
            token,
            pair,
            result: None,
        });
        let job = c.background_executor().spawn(async move {
            static LIMIT: async_lock::Semaphore = async_lock::Semaphore::new(1);
            let _permit = LIMIT.acquire().await;
            let result = sides[0]
                .compare_body(&sides[1], || weak.strong_count() == 0)
                .map(|rows| BodyDiff {
                    visible: (0..rows.len()).collect(),
                    rows,
                    sides,
                    selected: 0,
                    digits: false,
                    reverse: false,
                })
                .map_err(|e| e.to_string());
            (weak, result)
        });
        c.spawn(async move |view, c| {
            let (weak, result) = job.await;
            let _ = view.update(c, |s, c| {
                if !s.comparison_matches(pair) {
                    return;
                }
                if let Some(state) = &mut s.comparison
                    && weak.ptr_eq(&Arc::downgrade(&state.token))
                {
                    state.result = Some(result);
                    s.navigate_difference("first", c);
                    c.notify();
                }
            });
        })
        .detach();
        c.notify();
    }
    fn navigate_difference(&mut self, action: &str, c: &mut Context<Self>) {
        if action == "close-diff" {
            self.comparison = None;
            c.notify();
            return;
        }
        self.invalidate_comparison();
        let Some(state) = &mut self.comparison else {
            return;
        };
        let Some(Ok(diff)) = &mut state.result else {
            return;
        };
        let n = diff.visible.len().max(1);
        match action {
            "diff-prev" => diff.selected = (diff.selected + n - 1) % n,
            "diff-next" => diff.selected = (diff.selected + 1) % n,
            "diff-flip" => diff.reverse = !diff.reverse,
            "diff-digits" => {
                diff.digits = !diff.digits;
                diff.visible = (0..diff.rows.len())
                    .filter(|&i| !diff.digits || diff.rows[i].numeric)
                    .collect();
                diff.selected = 0;
            }
            _ => {}
        }
        if let Some(row) = diff.selected() {
            for (id, range) in state.pair.into_iter().zip([&row.old, &row.new]) {
                let Some(tab) = self.tabs.iter().find(|t| stamp(t) == id) else {
                    continue;
                };
                let mut paragraph = range.start;
                if range.is_empty() && tab.word_row_index(paragraph).is_none() {
                    paragraph = paragraph.saturating_sub(1)
                }
                tab.scroll_to_word_paragraph(paragraph);
                if let (Some(preview), Some(row)) =
                    (&tab.word_preview_scroll, tab.word_row_index(paragraph))
                {
                    preview.reveal(row)
                }
            }
        }
        c.notify();
    }
    pub(super) fn comparison_panel(&self, c: &Context<Self>) -> Option<Div> {
        let state = self.comparison.as_ref()?;
        let button = |action: &'static str, label: String| {
            content_tools::button(action, label)
                .on_click(c.listener(move |s, _, _, c| s.navigate_difference(action, c)))
        };
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(button("close-diff", crate::tr("收起").into()));
        let mut panel = div().bg(c.theme().sidebar).px_2().py_1().flex_shrink_0();
        let diff = match &state.result {
            Some(Err(e)) => return Some(panel.child(bar.child(e.clone()))),
            None => {
                return Some(panel.child(bar.child(ui_format!(
                    "正在比较最终正文…",
                    "Comparing final body text…"
                ))));
            }
            Some(Ok(diff)) => diff,
        };
        bar = bar
            .child(button("diff-prev", crate::tr("上一处").into()))
            .child(format!(
                "{} / {}",
                if diff.visible.is_empty() {
                    0
                } else {
                    diff.selected + 1
                },
                diff.visible.len()
            ))
            .child(button("diff-next", crate::tr("下一处").into()))
            .child(button("diff-flip", ui_format!("交换新旧", "Swap sides")))
            .child(button(
                "diff-digits",
                if diff.digits {
                    ui_format!("全部差异", "Show all")
                } else {
                    ui_format!("仅含数字", "With numbers")
                },
            ))
            .child(ui_format!(
                "仅比较最终正文文字，未比较格式、图片及页眉页脚",
                "Final body text only, excluding formatting, images, headers and footers"
            ));
        panel = panel.child(bar);
        if diff.selected().is_some() {
            let mut texts = div().id("diff-detail").h(px(74.)).overflow_y_scroll();
            for (n, label) in [ui_format!("旧", "Old"), ui_format!("新", "New")]
                .into_iter()
                .enumerate()
            {
                let side = n ^ (diff.reverse as usize);
                let tab = self.tabs.iter().find(|t| stamp(t) == state.pair[side])?;
                texts = texts.child(div().child(format!(
                    "{label} · {}   {}",
                    name(tab.doc.path()),
                    diff.preview(side)
                )));
            }
            panel = panel.child(texts);
        } else {
            panel = panel.child(ui_format!(
                "当前范围未发现差异",
                "No differences in this scope"
            ))
        }
        Some(panel)
    }
}
