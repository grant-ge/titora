use super::*;
use IconName as I;
use grid::RibbonAction::*;
fn action(label: &'static str, icon: I, cmd: grid::RibbonAction) -> Item {
    Item::new(label, icon, Command::Sheet(cmd))
}
impl Workspace {
    pub(super) fn sheet_groups(&self, i: usize, page: Page, s: &SheetTools) -> Vec<Group> {
        let Some(g) = self.tabs[i].grid.as_ref() else {
            return vec![];
        };
        let ready = g.formula.is_none();
        let range = g.range;
        let selected = range.is_some() && ready;
        let home = page == Page::Home;
        let mut groups = vec![];
        if home {
            groups.push(
                Group::new(
                    caption!("编辑", "Edit"),
                    3,
                    vec![
                        action(crate::tr("撤销"), I::Undo, Undo).when(s.undo && ready),
                        action(crate::tr("重做"), I::Redo, Redo).when(s.redo && ready),
                        action(crate::tr("复制值"), I::Copy, Copy).when(selected),
                        action(crate::tr("粘贴值"), I::Inbox, Paste).when(selected),
                    ],
                )
                .pairs(),
            );
        }
        if home || page == Page::Data {
            let sorting = if s.sortable {
                caption!("仅排序可见明细", "Sort visible details")
            } else {
                caption!(
                    "请先在筛选区域选择一列",
                    "Select a column in a filtered range"
                )
            };
            groups.push(Group::new(
                caption!("排序与筛选", "Sort and filter"),
                0,
                vec![
                    action(
                        caption!("筛选", "Filter"),
                        I::Settings2,
                        Filter(s.filter_col),
                    )
                    .hint(if s.filter_col.is_some() {
                        caption!("设置当前列筛选", "Filter current column")
                    } else {
                        crate::tr("从选区建立筛选")
                    })
                    .when(ready && (s.filter_col.is_some() || selected)),
                    action(caption!("升序", "Ascending"), I::SortAscending, Sort(false))
                        .when(ready && s.sortable)
                        .hint(sorting),
                    action(
                        caption!("降序", "Descending"),
                        I::SortDescending,
                        Sort(true),
                    )
                    .when(ready && s.sortable)
                    .hint(sorting),
                ],
            ));
        }
        if home || page == Page::Formula {
            let mut tools = vec![];
            if OFFICE.fill {
                tools.push(
                    action(
                        if s.filling {
                            crate::tr("取消填充")
                        } else {
                            caption!("向下填充", "Fill down")
                        },
                        I::ArrowDown,
                        Fill,
                    )
                    .hint(if s.filling {
                        crate::tr("取消填充")
                    } else {
                        crate::tr("向下填充公式…")
                    })
                    .when(s.filling || ready && s.fillable),
                );
            }
            if !home {
                tools.push(
                    action(crate::tr("编辑公式"), I::SquareTerminal, Formula)
                        .when(ready && range.is_some_and(|r| r.is_single())),
                );
            }
            if !tools.is_empty() {
                groups.push(Group::new(caption!("公式", "Formulas"), 1, tools))
            }
            if !home {
                groups.push(Group::new(
                    caption!("函数示例", "Examples"),
                    2,
                    vec![
                        action("IF", I::Info, Example("=IF(B2>0,B2,0)")),
                        action("IFERROR", I::Info, Example("=IFERROR(A2/B2,0)")),
                        action("XLOOKUP", I::Info, Example("=XLOOKUP(A2,D2:D20,E2:E20)")),
                    ],
                ))
            }
        }
        if home || page == Page::Data {
            let mut items = vec![
                action(caption!("插入行", "Insert row"), I::Plus, InsertRow).when(selected),
                action(caption!("插入列", "Insert column"), I::Plus, InsertColumn).when(selected),
                action(
                    caption!("隐藏行", "Hide rows"),
                    I::EyeOff,
                    RowVisibility(true),
                )
                .when(selected),
                action(
                    caption!("显示行", "Show rows"),
                    I::Eye,
                    RowVisibility(false),
                )
                .when(selected),
            ];
            if !home {
                items.push(
                    action(
                        caption!("隐藏列", "Hide columns"),
                        I::EyeOff,
                        ColumnVisibility(true),
                    )
                    .when(selected),
                );
                items.push(
                    action(
                        caption!("显示列", "Show columns"),
                        I::Eye,
                        ColumnVisibility(false),
                    )
                    .when(selected),
                );
            }
            groups.push(Group::new(crate::tr("行列"), 4, items).pairs());
        }
        if page != Page::Formula {
            let mut pane = vec![
                action(crate::tr("冻结首行"), I::PanelBottom, FirstRow).when(ready),
                action(crate::tr("冻结首列"), I::PanelLeft, FirstColumn).when(ready),
            ];
            if !home || s.frozen {
                pane.push(action(crate::tr("取消冻结"), I::Minus, Unfreeze).when(ready && s.frozen))
            }
            if !home {
                pane.push(
                    action(
                        caption!("按选区冻结", "Freeze at selection"),
                        I::Frame,
                        Freeze,
                    )
                    .when(ready && range.is_some_and(|r| r.top_left() != (1, 1))),
                )
            }
            groups.push(Group::new(caption!("窗格", "Panes"), 2, pane).pairs());
        }
        if OFFICE.amounts && page != Page::View {
            groups.push(money())
        }
        if home {
            groups.push(Group::new(
                caption!("交付", "Export"),
                6,
                vec![
                    action(caption!("工作表 CSV", "Sheet CSV"), I::File, Csv).when(ready),
                    Item::new(crate::tr("打印预览"), I::Eye, Command::Print).when(ready),
                ],
            ));
        } else if page == Page::Data {
            let mut opts = vec![action(crate::tr("整张工作表"), I::File, All).when(ready)];
            if OFFICE.csv {
                opts.push(action(crate::tr("仅可见行列"), I::Eye, Visible).when(ready));
                opts.push(action(crate::tr("选区内可见行列"), I::Frame, Selection).when(selected));
            }
            groups.push(Group::new(caption!("CSV 导出", "Export CSV"), 3, opts))
        }
        groups
    }
}
