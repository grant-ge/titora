//! Session-only evidence. One format owns each locator. No source file is edited.
use super::*;
use titora_core::{AmountCheck, AmountEvidence, check_amounts};
actions!(titora_amounts, [AddAmount]);

#[derive(Clone)]
enum Location {
    Word(usize, std::ops::Range<usize>),
    Excel(usize, String),
    Pdf(usize),
}
pub(super) struct Entry {
    owner: DocumentId,
    revision: u64,
    label: String,
    location: Location,
    raw: String,
    confirmed: bool,
    reliable: bool,
    ocr: Option<std::sync::Weak<()>>,
}

impl Tab {
    fn capture_amount(&mut self, c: &App) -> io::Result<Entry> {
        let invalid = || {
            io::Error::other(ui_format!(
                "请选择一个金额单元格、一段金额文字或 PDF 当前页上的金额搜索结果",
                "Select a single amount cell, a text amount or a matching PDF amount on this page"
            ))
        };
        if self.editor.read(c).is_composing() {
            return Err(invalid());
        }
        self.sync_editor(c)?;
        let owner = self.document_id();
        let mut reliable = true;
        let mut ocr = None;
        let (raw, label, location) = match &mut self.doc {
            WorkspaceFile::Word(doc) => {
                let p = self.paragraph.ok_or_else(invalid)?;
                let range = self.editor.read(c).source_selection();
                let raw = doc
                    .text(p)
                    .and_then(|s| s.get(range.clone()))
                    .filter(|s| !s.is_empty() && s.len() <= 128)
                    .ok_or_else(invalid)?;
                (
                    raw.to_owned(),
                    format!("¶{}", p + 1),
                    Location::Word(p, range),
                )
            }
            WorkspaceFile::Excel(book) => {
                let grid = self.grid.as_ref().ok_or_else(invalid)?;
                let addr = grid
                    .selected
                    .as_ref()
                    .filter(|_| grid.range.is_some_and(|r| r.is_single()))
                    .ok_or_else(invalid)?;
                let sheet = grid.sheet;
                let cell = book.cell(sheet, addr)?;
                let value = match cell {
                    titora_core::CellValue::Number(n) => n.to_string(),
                    titora_core::CellValue::Text(s) => s,
                    titora_core::CellValue::Formula {
                        cached: Some(s), ..
                    } => {
                        reliable = false;
                        s
                    }
                    _ => return Err(invalid()),
                };
                (
                    value,
                    format!("{}!{addr}", book.sheets()[sheet].name),
                    Location::Excel(sheet, addr.clone()),
                )
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            WorkspaceFile::Pdf(_) => {
                let view = self.pdf.as_ref().ok_or_else(invalid)?.view.read(c);
                let (value, token) = view.amount_candidate(c).ok_or_else(invalid)?;
                ocr = token;
                let source = if ocr.is_some() {
                    "OCR"
                } else {
                    crate::tr("搜索")
                };
                (
                    value,
                    format!("{source} · p.{}", view.page),
                    Location::Pdf(view.page),
                )
            }
            _ => return Err(invalid()),
        };
        if raw.trim().is_empty() || raw.len() > 128 || raw.contains(['\n', '\r']) {
            return Err(invalid());
        }
        let label = format!(
            "{} · {label} · v{}",
            name(self.doc.path()),
            self.local_edits
        );
        Ok(Entry {
            owner,
            revision: self.local_edits,
            label,
            location,
            raw,
            confirmed: false,
            reliable,
            ocr,
        })
    }
}
impl Workspace {
    pub(super) fn add_amount(&mut self, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        if self.amounts.len() >= 8 {
            self.status = ui_format!("每组最多核对 8 项", "Compare up to 8 amounts");
            c.notify();
            return;
        }
        match self.tabs[i].capture_amount(c) {
            Ok(entry) => {
                self.tabs[i].temporary = false;
                self.amounts.push(entry);
                self.status.clear()
            }
            Err(e) => self.status = e.to_string(),
        }
        c.notify();
    }
    fn source_index(&self, entry: &Entry) -> Option<usize> {
        if entry.ocr.as_ref().is_some_and(|t| t.strong_count() == 0) {
            return None;
        }
        self.tabs
            .iter()
            .position(|t| t.document_id() == entry.owner && t.local_edits == entry.revision)
    }
    pub(super) fn discard_expired_recognition(&mut self) {
        self.amounts
            .retain(|e| e.ocr.as_ref().is_none_or(|weak| weak.strong_count() > 0));
    }
    pub(super) fn forget_amounts(&mut self, id: DocumentId) {
        self.amounts.retain(|e| e.owner != id)
    }
    fn reveal_amount(&mut self, n: usize, w: &mut Window, c: &mut Context<Self>) {
        let Some(item) = self.amounts.get(n) else {
            return;
        };
        let Some(i) = self.source_index(item) else {
            return;
        };
        let location = item.location.clone();
        self.select_document(i, w, c);
        if self.active != Some(i) {
            return;
        }
        self.materialize(i, w, c);
        match location {
            Location::Word(p, range) => {
                self.edit_paragraph(i, p, w, c);
                let tab = &self.tabs[i];
                if tab.paragraph == Some(p) {
                    tab.editor.update(c, |f, c| {
                        f.restore_source_selection(range.start, range.end, c);
                    })
                }
                tab.scroll_to_word_paragraph(p);
            }
            Location::Excel(sheet, addr) => {
                if let Ok((row, col)) = titora_core::Workbook::cell_position(&addr) {
                    self.change_grid(i, sheet, row, col, Some(addr), w, c)
                }
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Location::Pdf(page) => {
                if let Some(pdf) = &self.tabs[i].pdf {
                    pdf.view.update(c, |v, c| v.show_page(page, c))
                }
            }
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            Location::Pdf(_) => {}
        }
        c.notify();
    }
    pub(super) fn amount_panel(&self, c: &Context<Self>) -> Option<Div> {
        if self.amounts.is_empty() {
            return None;
        }
        let rows = self
            .amounts
            .iter()
            .map(|entry| AmountEvidence {
                raw: &entry.raw,
                current: self.source_index(entry).is_some(),
                confirmed: entry.confirmed && entry.reliable,
            })
            .collect::<Vec<_>>();
        let status = match check_amounts(&rows) {
            AmountCheck::Stale => ui_format!(
                "来源已变化，请移除后重选",
                "Stale source. Remove and select again."
            ),
            AmountCheck::Pending => ui_format!(
                "待确认 · 仅支持人民币总额，精确到分",
                "Pending · CNY totals to cents only"
            ),
            AmountCheck::Equal => ui_format!("金额一致", "Amounts agree"),
            AmountCheck::Difference(n) => ui_format!(
                "最高与最低相差 {}.{:02} 元",
                "Difference CNY {}.{:02}",
                n / 100,
                n % 100
            ),
        };
        let mut list = div().id("amount-list").max_h(px(148.)).overflow_y_scroll();
        for (n, (entry, state)) in self.amounts.iter().zip(rows).enumerate() {
            let mut row = div().flex().items_center().flex_wrap().gap_1().child(
                content_tools::button(("amount-remove", n), ui_format!("移除", "Remove")).on_click(
                    c.listener(move |s, _, _, c| {
                        if n < s.amounts.len() {
                            s.amounts.remove(n);
                            c.notify()
                        }
                    }),
                ),
            );
            if state.current {
                row = row.child(
                    content_tools::button(("amount-locate", n), ui_format!("定位", "Locate"))
                        .on_click(c.listener(move |s, _, w, c| s.reveal_amount(n, w, c))),
                );
                if entry.reliable {
                    let label = if entry.confirmed {
                        ui_format!("撤回确认", "Unconfirm")
                    } else if entry.ocr.is_some() {
                        ui_format!("已核原图及口径", "Image and basis verified")
                    } else {
                        ui_format!(
                            "确认完整金额、人民币及含税口径",
                            "Confirm full CNY amount and tax basis"
                        )
                    };
                    row = row.child(
                        content_tools::button(("amount-confirm", n), label).on_click(c.listener(
                            move |s, _, _, c| {
                                if let Some(item) = s.amounts.get_mut(n) {
                                    item.confirmed = !item.confirmed;
                                    c.notify()
                                }
                            },
                        )),
                    );
                } else {
                    row = row.child(ui_format!(
                        "公式结果待独立复核",
                        "Formula result needs independent review"
                    ))
                }
            } else {
                row = row.child(ui_format!("已失效", "Stale"))
            }
            list = list.child(row.child(format!("{}   {}", entry.label, entry.raw)));
        }
        Some(
            div()
                .px_2()
                .py_1()
                .bg(c.theme().sidebar)
                .flex_shrink_0()
                .child(
                    div().flex().items_center().gap_2().child(status).child(
                        content_tools::button(
                            "clear-amounts",
                            ui_format!("清空核对", "Clear comparison"),
                        )
                        .on_click(c.listener(|s, _, _, c| {
                            s.amounts.clear();
                            c.notify()
                        })),
                    ),
                )
                .child(list),
        )
    }
}
