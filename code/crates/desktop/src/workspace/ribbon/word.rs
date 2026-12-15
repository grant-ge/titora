use super::*;
use titora_core::WordEmphasis;
impl Workspace {
    pub(super) fn word_groups(
        &self,
        i: usize,
        page: Page,
        with_styles: bool,
        t: Target,
    ) -> Vec<Group> {
        use ClauseChange as Op;
        use Command::*;
        use IconName as I;
        use WordEmphasis as F;
        let tab = &self.tabs[i];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return Vec::new();
        };
        let mut groups = Vec::new();
        let para = tab.paragraph;
        let editable = doc.read_only_reason().is_none();
        let selected = editable
            && t.selection.0 != t.selection.1
            && para.is_some_and(|p| doc.paragraphs().get(p).is_some_and(|p| p.editable()));
        let formats = caption!("文字格式", "Text");
        if page == super::Page::Home && OFFICE.format {
            groups.push(
                Group::new(
                    formats,
                    0,
                    [
                        (caption!("宋体", "SimSun"), I::CaseSensitive, F::Song),
                        (caption!("14 磅", "14 pt"), I::ALargeSmall, F::Size14),
                        (caption!("加粗", "Bold"), I::CaseSensitive, F::Bold),
                        (caption!("斜体", "Italic"), I::CaseSensitive, F::Italic),
                        (
                            caption!("下划线", "Underline"),
                            I::ALargeSmall,
                            F::Underline,
                        ),
                        (caption!("红色", "Red"), I::Palette, F::Red),
                    ]
                    .into_iter()
                    .map(|(label, icon, f)| {
                        Item::new(label, icon, Clause(Op::Format(f))).when(selected)
                    })
                    .collect(),
                )
                .pairs(),
            );
        }
        if page == super::Page::Home && !with_styles {
            groups.push(Group::new(
                caption!("段落", "Paragraph"),
                1,
                vec![Item::new(
                    caption!("样式与对齐", "Styles and alignment"),
                    I::Menu,
                    Page(super::Page::Paragraph),
                )],
            ));
        }
        if page == super::Page::Home {
            let undo = doc.clause_undo_info();
            let redo = doc.clause_redo_info();
            groups.push(
                Group::new(
                    caption!("段落操作", "Paragraph edits"),
                    4,
                    vec![
                        Item::new(crate::tr("撤销"), I::Undo, Clause(Op::Undo))
                            .hint(undo.map_or(crate::tr("撤销"), |(_, l)| crate::tr(l)))
                            .when(undo.is_some() && para.is_some()),
                        Item::new(crate::tr("重做"), I::Redo, Clause(Op::Redo))
                            .hint(redo.map_or(crate::tr("重做"), |(_, l)| crate::tr(l)))
                            .when(redo.is_some() && para.is_some()),
                    ],
                )
                .pairs(),
            );
        }
        if matches!(page, super::Page::Insert | super::Page::Home) {
            let mut edits = vec![
                Item::new(
                    caption!("插入段落", "Add paragraph"),
                    I::Plus,
                    Clause(Op::Insert),
                )
                .when(para.is_some_and(|p| doc.can_insert_clause_after(p))),
            ];
            if page == super::Page::Insert {
                edits.push(
                    Item::new(crate::tr("删除当前段落"), I::Minus, Clause(Op::Delete))
                        .when(para.is_some_and(|p| doc.can_delete_clause(p))),
                );
                groups.push(Group::new(
                    caption!("表格", "Table"),
                    2,
                    vec![
                        Item::new(crate::tr("在下方插入行"), I::Plus, Clause(Op::InsertRow))
                            .when(para.is_some_and(|p| doc.can_insert_table_row_after(p))),
                        Item::new(crate::tr("删除当前行"), I::Minus, Clause(Op::DeleteRow))
                            .when(para.is_some_and(|p| doc.can_delete_table_row(p))),
                    ],
                ));
                groups.push(Group::new(
                    caption!("图片", "Pictures"),
                    3,
                    vec![
                        Item::new(caption!("段内图片", "Inline pictures"), I::Eye, Pictures)
                            .when(tab.alignment.as_ref().is_some_and(|a| a.pictures.is_some())),
                    ],
                ));
            }
            groups.push(Group::new(caption!("段落", "Paragraph"), 3, edits));
        }
        if page == super::Page::Review || page == super::Page::Home {
            let mut tools = vec![];
            if OFFICE.review {
                tools.push(Item::new(
                    caption!("修订", "Revisions"),
                    I::BookOpen,
                    Review,
                ));
                if page == super::Page::Review {
                    tools.push(
                        Item::new(crate::tr("上一处"), I::ChevronLeft, Navigate("prev"))
                            .when(t.review.is_some()),
                    );
                    tools.push(
                        Item::new(crate::tr("下一处"), I::ChevronRight, Navigate("next"))
                            .when(t.review.is_some()),
                    );
                }
            }
            if OFFICE.compare {
                let can = self.comparison_pair().is_some();
                tools.push(
                    Item::new(caption!("比较", "Compare"), I::PanelRight, Compare)
                        .hint(if can {
                            crate::tr("比较双栏正文")
                        } else {
                            caption!(
                                "请在双栏中打开两份 Word 文档",
                                "Open two Word files in separate panes"
                            )
                        })
                        .when(can),
                );
            }
            if !tools.is_empty() {
                groups.push(Group::new(caption!("审阅", "Review"), 1, tools))
            }
            if OFFICE.review && OFFICE.resolve && page == super::Page::Review {
                let p = t.review.unwrap_or_default();
                groups.push(Group::new(
                    caption!("本段整组", "Paragraph revisions"),
                    2,
                    vec![
                        Item::new(
                            caption!("接受整组", "Accept group"),
                            I::Check,
                            Clause(Op::Resolve(p, true)),
                        )
                        .when(editable && t.review.is_some()),
                        Item::new(
                            caption!("拒绝整组", "Reject group"),
                            I::Close,
                            Clause(Op::Resolve(p, false)),
                        )
                        .when(editable && t.review.is_some()),
                    ],
                ))
            }
            if OFFICE.amounts {
                groups.push(money())
            }
        }
        if !matches!(page, super::Page::Insert | super::Page::Paragraph) {
            groups.push(Group::new(
                caption!("编辑", "Edit"),
                2,
                vec![Item::new(
                    caption!("查找替换", "Find & replace"),
                    I::Search,
                    Find,
                )],
            ));
        }
        groups
    }
}
