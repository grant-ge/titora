use super::*;
use gpui_component::checkbox::Checkbox;
use titora_core::{TextFilter, TextFilterOptions};

pub(in crate::workspace) struct FilterPanel {
    choices: TextFilterOptions,
    table: Option<titora_core::CellRange>,
    _query_changes: Subscription,
    sheet: usize,
    pub(in crate::workspace) column: usize,
    pub(in crate::workspace) value: Entity<InputState>,
    pub(in crate::workspace) restore_unknown: bool,
}

impl Workspace {
    pub(in crate::workspace) fn create_grid_filter(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let result = (|| -> io::Result<String> {
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            let range = grid
                .range
                .ok_or_else(|| io::Error::other(crate::tr("请选择表头及明细行")))?;
            let sheet = grid.sheet;
            let changed = book.create_filter_area(sheet, range)?;
            self.finish_grid_edit(index, sheet, range, changed, w, c)?;
            Ok(ui_format!(
                "筛选区域 {range} · 第 {} 行为表头",
                "Filter range {range} · header on row {}",
                range.top_left().0
            ))
        })();
        self.status = result.unwrap_or_else(|e| e.to_string());
        c.notify();
    }

    pub(in crate::workspace) fn toggle_filter(
        &mut self,
        index: usize,
        column: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let tab = &mut self.tabs[index];
        if let Err(err) = tab.sync_editor(c) {
            self.status = err.to_string();
            c.notify();
            return;
        }
        let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
            return;
        };
        let table = match book.table_filter_at(grid.sheet, grid.cursor.0, grid.cursor.1) {
            Ok(t) => t.map(|t| t.range),
            Err(err) => {
                self.status = err.to_string();
                c.notify();
                return;
            }
        };
        if grid
            .filter_panel
            .as_ref()
            .is_some_and(|p| p.sheet == grid.sheet && p.column == column && p.table == table)
        {
            grid.filter_panel = None;
            grid.focus.focus(w);
        } else {
            let options = match table {
                Some(range) => book.table_filter_options(grid.sheet, range, column),
                None => book.text_filter_options(grid.sheet, column),
            };
            let choices = match options {
                Ok(options) => options,
                Err(err) => {
                    self.status = err.to_string();
                    c.notify();
                    return;
                }
            };
            let value = c.new(|cx| {
                InputState::new(w, cx)
                    .placeholder_label(if choices.numeric {
                        || crate::tr("如 >=7 或 >=7 && <10")
                    } else {
                        || crate::tr("搜索或输入完整值")
                    })
                    .default_value(choices.comparison.clone().unwrap_or_default())
                    .validate(|value, _| !value.chars().any(char::is_control))
            });
            let query_changes =
                c.subscribe_in(
                    &value,
                    w,
                    |s, field, event: &InputEvent, w, c| match event {
                        InputEvent::Change => c.notify(),
                        InputEvent::PressEnter { .. } => {
                            if let Some(index) = s.tabs.iter().position(|t| {
                                t.grid
                                    .as_ref()
                                    .and_then(|g| g.filter_panel.as_ref())
                                    .is_some_and(|p| p.value == *field)
                            }) {
                                s.submit_filter_value(index, w, c);
                            }
                        }
                        _ => {}
                    },
                );
            value.focus_handle(c).focus(w);
            grid.filter_panel = Some(FilterPanel {
                choices,
                table,
                _query_changes: query_changes,
                sheet: grid.sheet,
                column,
                value,
                restore_unknown: table.is_some(),
            });
        }
        c.notify();
    }

    pub(in crate::workspace) fn submit_filter_value(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.tabs[index]
            .grid
            .as_ref()
            .and_then(|g| g.filter_panel.as_ref())
        else {
            return;
        };
        let text = panel.value.read(c).value().to_string();
        let action = if panel.choices.numeric {
            TextFilter::Number(text)
        } else {
            TextFilter::Equals(text)
        };
        self.apply_filter(index, action, w, c);
    }

    pub(in crate::workspace) fn apply_filter(
        &mut self,
        index: usize,
        action: TextFilter,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let result = (|| -> io::Result<String> {
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            let panel = grid
                .filter_panel
                .as_ref()
                .filter(|p| p.sheet == grid.sheet)
                .ok_or_else(|| io::Error::other(crate::tr("请打开列筛选")))?;
            let sheet = panel.sheet;
            let column = panel.column;
            let (range, changed) = if let Some(range) = panel.table {
                (
                    range,
                    book.set_table_filter(sheet, range, column, action, panel.restore_unknown)?,
                )
            } else {
                let range = book
                    .visibility(sheet)?
                    .filter
                    .ok_or_else(|| io::Error::other(crate::tr("当前工作表没有筛选区域")))?;
                (
                    range,
                    book.set_text_filter(sheet, column, action, panel.restore_unknown)?,
                )
            };
            let header = range.top_left().0;
            let visible = book.visibility(sheet)?;
            let count = visible.rows.count_through(range.bottom_right().0)
                - visible.rows.count_through(header);
            let row = visible.rows.nearest(header).unwrap_or(header);
            let col = visible.columns.nearest(column).unwrap_or(column);
            let selection = format!("{}{row}", column_label(col)).parse()?;
            grid.filter_panel = None;
            self.finish_grid_edit(index, sheet, selection, changed, w, c)?;
            Ok(ui_format!(
                "{} 列筛选 · {count} 行明细可见",
                "{} column filters · {count} visible rows",
                column_label(column)
            ))
        })();
        self.status = result.unwrap_or_else(|e| e.to_string());
        c.notify();
    }

    pub(super) fn filter_controls(
        index: usize,
        grid: &GridState,
        c: &mut Context<Self>,
    ) -> Option<Div> {
        let panel = grid
            .filter_panel
            .as_ref()
            .filter(|p| p.sheet == grid.sheet)?;
        let value = panel.value.clone();
        let query = value.read(c).value().to_lowercase();
        let mut items = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .px_2()
            .py_1();
        if panel.choices.numeric {
            for (n, (op, label)) in [
                ("=", crate::tr("等于")),
                ("<>", crate::tr("不等于")),
                (">", crate::tr("大于")),
                (">=", crate::tr("至少")),
                ("<", crate::tr("小于")),
                ("<=", crate::tr("至多")),
            ]
            .into_iter()
            .enumerate()
            {
                let value = value.clone();
                items = items.child(
                    Button::new(("filter-operator", n))
                        .small()
                        .outline()
                        .label(label)
                        .on_click(c.listener(move |_, _, w, c| {
                            let text = value.read(c).value();
                            let amount = text.trim().trim_start_matches(['<', '>', '=']).trim();
                            let next = if amount.parse::<f64>().is_ok() {
                                format!("{op}{amount}")
                            } else {
                                op.to_owned()
                            };
                            value.update(c, |i, c| i.set_value(next, w, c));
                            value.focus_handle(c).focus(w);
                        })),
                );
            }
        } else {
            let matches = panel
                .choices
                .choices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.to_lowercase().contains(&query));
            let mut more = false;
            for (n, (id, label)) in matches.take(13).enumerate() {
                if n == 12 {
                    more = true;
                    break;
                }
                let label = label.clone();
                items = items.child(
                    Checkbox::new(("filter-choice", id))
                        .small()
                        .label(label.clone())
                        .checked(panel.choices.selected.contains(&label))
                        .on_click(c.listener(move |s, checked: &bool, _, c| {
                            if let Some(panel) = s.tabs[index]
                                .grid
                                .as_mut()
                                .and_then(|g| g.filter_panel.as_mut())
                            {
                                if *checked {
                                    panel.choices.selected.insert(label.clone());
                                } else {
                                    panel.choices.selected.remove(&label);
                                }
                            }
                            c.notify();
                        })),
                );
            }
            if more {
                items = items.child(crate::tr("输入文字可缩小候选范围"));
            }
            if panel.choices.has_blank || panel.choices.blank {
                items = items.child(
                    Checkbox::new(("filter-empty", index))
                        .small()
                        .label(crate::tr("空白"))
                        .checked(panel.choices.blank)
                        .on_click(c.listener(move |s, checked: &bool, _, c| {
                            if let Some(panel) = s.tabs[index]
                                .grid
                                .as_mut()
                                .and_then(|g| g.filter_panel.as_mut())
                            {
                                panel.choices.blank = *checked;
                            }
                            c.notify();
                        })),
                );
            }
        }
        let mut bar = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_2()
            .py_1()
            .items_center()
            .child(ui_format!("{} 列", "Column {}", column_label(panel.column)))
            .child(
                div()
                    .w(px(if panel.choices.numeric { 200. } else { 145. }))
                    .child(Input::new(&value)),
            )
            .child(
                Button::new(("filter-apply", index))
                    .small()
                    .label(if panel.choices.numeric {
                        crate::tr("应用数值条件")
                    } else {
                        crate::tr("仅此文本")
                    })
                    .on_click(c.listener(move |s, _, w, c| s.submit_filter_value(index, w, c))),
            );
        if !panel.choices.numeric {
            let count = panel.choices.selected.len() + usize::from(panel.choices.blank);
            bar = bar.child(
                Button::new(("filter-selected", index))
                    .small()
                    .label(ui_format!(
                        "应用勾选（{count}）",
                        "Apply selection ({count})"
                    ))
                    .on_click(c.listener(move |s, _, w, c| {
                        if let Some(panel) = s.tabs[index]
                            .grid
                            .as_ref()
                            .and_then(|g| g.filter_panel.as_ref())
                        {
                            let action = TextFilter::Selected {
                                values: panel.choices.selected.clone(),
                                blank: panel.choices.blank,
                            };
                            s.apply_filter(index, action, w, c);
                        }
                    })),
            );
        }
        for (id, label, action) in [
            ("filter-again", crate::tr("重新应用"), TextFilter::Reapply),
            ("filter-clear", crate::tr("清除此列"), TextFilter::Clear),
        ] {
            bar = bar.child(
                Button::new((id, index))
                    .small()
                    .outline()
                    .label(label)
                    .on_click(
                        c.listener(move |s, _, w, c| s.apply_filter(index, action.clone(), w, c)),
                    ),
            );
        }
        let restore = panel.restore_unknown;
        Some(
            div().flex().flex_col().child(items).child(
                bar.child(
                    Button::new(("filter-ownership", index))
                        .small()
                        .outline()
                        .label(if restore {
                            crate::tr("原文件隐藏行：允许恢复旧条件排除的行")
                        } else {
                            crate::tr("原文件隐藏行：保留来源不明的行")
                        })
                        .on_click(c.listener(move |s, _, _, c| {
                            if let Some(panel) = s.tabs[index]
                                .grid
                                .as_mut()
                                .and_then(|g| g.filter_panel.as_mut())
                            {
                                panel.restore_unknown = !panel.restore_unknown;
                            }
                            c.notify();
                        })),
                ),
            ),
        )
    }
}
