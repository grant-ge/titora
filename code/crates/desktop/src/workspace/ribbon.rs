//! One command surface per window. The selected page belongs to a document,
//! while density and folding follow the window. No document I/O in layout.
use super::*;
use gpui_component::{
    Icon, IconName,
    menu::{DropdownMenu, PopupMenuItem},
};
use titora_core::CellRange;
use word_alignment::ClauseChange;
macro_rules! caption {
    ($zh:literal,$en:literal) => {
        if titora_core::i18n::english() {
            $en
        } else {
            $zh
        }
    };
}
mod layout;
mod sheet;
mod word;
use layout::{Group, Item};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Page {
    #[default]
    Home,
    Insert,
    Review,
    Paragraph,
    Formula,
    Data,
    View,
}
impl Page {
    fn name(self) -> &'static str {
        match self {
            Self::Home => caption!("开始", "Home"),
            Self::Insert => caption!("插入", "Insert"),
            Self::Review => caption!("审阅", "Review"),
            Self::Paragraph => caption!("段落", "Paragraph"),
            Self::Formula => caption!("公式", "Formulas"),
            Self::Data => caption!("数据", "Data"),
            Self::View => caption!("视图", "View"),
        }
    }
}
#[derive(Default)]
pub(super) struct State {
    pub(super) compact: bool,
    pub(super) folded: bool,
}
/// Derived from the same visible sheet and table as the grid, rather than
/// reparsing a worksheet or repeating visibility checks from the toolbar.
pub(super) struct SheetTools {
    pub menu: Option<Div>,
    pub filter_col: Option<usize>,
    pub sortable: bool,
    pub frozen: bool,
    pub filling: bool,
    pub fillable: bool,
    pub undo: bool,
    pub redo: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Command {
    Page(Page),
    Density,
    Fold,
    Split,
    Deliver,
    Print,
    Amount,
    Clause(ClauseChange),
    Review,
    Navigate(&'static str),
    Compare,
    Find,
    Pictures,
    Sheet(grid::RibbonAction),
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct CellTarget {
    sheet: usize,
    cursor: (usize, usize),
    range: Option<CellRange>,
    formula: Option<EntityId>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Target {
    doc: DocumentId,
    revision: u64,
    editor: EntityId,
    paragraph: Option<usize>,
    selection: (usize, usize),
    cell: Option<CellTarget>,
    review: Option<usize>,
    page: Page,
}
impl Target {
    pub(super) fn capture(t: &Tab, c: &App) -> Self {
        let selected = if t.alignment.is_some() {
            t.editor.read(c).source_selection()
        } else {
            0..0
        };
        Self {
            doc: t.document_id(),
            revision: t.local_edits,
            editor: t.editor.entity_id(),
            paragraph: t.paragraph,
            selection: (selected.start, selected.end),
            cell: t.grid.as_ref().map(|g| CellTarget {
                sheet: g.sheet,
                cursor: g.cursor,
                range: g.range,
                formula: g.formula.as_ref().map(|f| f.0.entity_id()),
            }),
            review: t
                .review
                .as_ref()
                .and_then(|r| r.selected_paragraph(t.local_edits)),
            page: t.ribbon_page,
        }
    }
}

impl Workspace {
    pub(super) fn run_ribbon(
        &mut self,
        target: Target,
        cmd: Command,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(i) = self.active else { return };
        let t = &self.tabs[i];
        if self.ribbon_blocked()
            || Target::capture(t, c) != target
            || t.editor.read(c).is_composing()
        {
            return;
        }
        use Command::*;
        match cmd {
            Page(p) => {
                self.tabs[i].ribbon_page = p;
                self.ribbon.folded = false;
            }
            Density => {
                self.ribbon.compact = !self.ribbon.compact;
                self.ribbon.folded = false;
            }
            Fold => self.ribbon.folded = !self.ribbon.folded,
            Split => self.toggle_edit_groups(w, c),
            Print => {
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                self.open_paper(w, c);
            }
            Deliver => self.toggle_delivery(w, c),
            Amount => self.add_amount(c),
            Clause(ClauseChange::Resolve(p, accept)) => self.resolve_group(p, accept, w, c),
            Clause(op) => self.change_clause(op, w, c),
            Compare => self.compare_word(c),
            Review => self.open_review(c),
            Navigate(action) => self.move_review(action, c),
            Find => self.open_word_find(w, c),
            Pictures => {
                if let Some(a) = self.tabs[i].alignment.as_mut() {
                    a.show_pictures = !a.show_pictures;
                }
            }
            Sheet(action) => self.ribbon_sheet_action(i, action, w, c),
        }
        c.notify()
    }
    pub(super) fn ribbon_blocked(&self) -> bool {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if self.paper.is_some() {
            return true;
        }
        self.show_settings
            || self.quick_open.is_some()
            || self.link_panel.is_some()
            || self.batch.as_ref().is_some_and(|b| b.visible)
            || self.reference_review.is_some()
            || self.word_markdown_review.is_some()
    }
    pub(super) fn office_ribbon(
        &mut self,
        i: usize,
        width: f32,
        mut grid: Option<SheetTools>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> Option<Div> {
        use Page::*;
        let word = match &self.tabs[i].doc {
            WorkspaceFile::Word(_) if OFFICE.word_ribbon => true,
            WorkspaceFile::Excel(_) if OFFICE.sheet_ribbon && grid.is_some() => false,
            _ => return None,
        };
        if word {
            self.watch_word_selection(i, c);
            if !self.ribbon.folded {
                self.prepare_word_pictures(i, c);
            }
        }
        let pages = if word {
            [Home, Insert, Review, View]
        } else {
            [Home, Formula, Data, View]
        };
        let page = self.tabs[i].ribbon_page;
        let target = Target::capture(&self.tabs[i], c);
        let compact = self.ribbon.compact;
        let folded = self.ribbon.folded;
        let size = crate::settings::control_size(c);
        let tint = if c.theme().is_dark() {
            if word { rgb(0x97befc) } else { rgb(0x7ddabc) }
        } else if word {
            rgb(0x355f9f)
        } else {
            rgb(0x176b53)
        };
        let mut tabs = div()
            .id("office-pages")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .overflow_x_scroll();
        for p in pages
            .into_iter()
            .chain((page == Paragraph).then_some(Paragraph))
        {
            let b = self
                .keyboard_button(("office-tab", p as usize), p.name(), c, move |s, w, c| {
                    s.run_ribbon(target, Command::Page(p), w, c)
                })
                .rounded_none()
                .px(px(if width < 540. { 5. } else { 12. }))
                .h(px(34.))
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .when(p == page, |b| {
                    b.border_b_2()
                        .border_color(tint)
                        .border_t_0()
                        .border_l_0()
                        .border_r_0()
                        .text_color(tint)
                        .font_weight(FontWeight::SEMIBOLD)
                });
            #[cfg(all(feature = "native-checks", target_os = "macos"))]
            let b = office_tools_check::observe(b, Command::Page(p), c);
            tabs = tabs.child(b);
        }
        let mut header = content_tools::bar(c).h(px(38.)).child(tabs);
        if let Some(menu) = grid.as_mut().and_then(|t| t.menu.take()) {
            header = header.child(menu);
        }
        for (id, icon, name, cmd) in [
            (
                "office-density",
                IconName::LayoutDashboard,
                if compact {
                    caption!("标准模式", "Standard ribbon")
                } else {
                    caption!("简洁模式", "Compact ribbon")
                },
                Command::Density,
            ),
            (
                "office-fold",
                if folded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronUp
                },
                if folded {
                    caption!("展开功能区", "Expand ribbon")
                } else {
                    caption!("收起功能区", "Collapse ribbon")
                },
                Command::Fold,
            ),
        ] {
            header = header.child(
                content_tools::icon_button(id, icon, name)
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(c.listener(move |s, _, w, c| s.run_ribbon(target, cmd, w, c))),
            );
        }
        let mut panel = div()
            .id("office-ribbon")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .key_context("TitoraToolbar")
            .text_size(px(size))
            .child(header);
        if !folded {
            let with_styles = word
                && (page == Paragraph
                    || page == Home && width >= if compact { 840. } else { 610. });
            let mut groups = if let Some(data) = grid {
                self.sheet_groups(i, page, &data)
            } else {
                self.word_groups(i, page, with_styles, target)
            };
            if page == View {
                groups.push(Group::new(
                    caption!("窗口", "Window"),
                    2,
                    vec![
                        Item::new(crate::tr("双栏编辑"), IconName::PanelRight, Command::Split),
                        Item::new(
                            caption!("简洁模式", "Compact"),
                            IconName::LayoutDashboard,
                            Command::Density,
                        ),
                        Item::new(
                            caption!("收起", "Collapse"),
                            IconName::ChevronUp,
                            Command::Fold,
                        ),
                    ],
                ));
                groups.push(output());
            }
            let style_width: f32 = if compact { 314. } else { 264. };
            let styles = with_styles
                .then(|| {
                    self.word_alignment_controls(
                        i,
                        if compact || width < 440. { 400. } else { 650. },
                        w,
                        c,
                    )
                })
                .flatten();
            let style = with_styles.then_some((style_width.min((width - 12.).max(0.)), styles));
            panel = panel.child(self.command_row(groups, style, target, width, tint.into(), c));
            if word
                && let (WorkspaceFile::Word(doc), Some(p), Some(a)) = (
                    &self.tabs[i].doc,
                    self.tabs[i].paragraph,
                    &self.tabs[i].alignment,
                )
                && a.show_pictures
                && let Some(strip) = &a.pictures
            {
                panel = panel.child(self.word_picture_controls(strip, doc, p, c));
            }
        }
        Some(div().child(panel).flex_shrink_0())
    }
}
fn output() -> Group {
    Group::new(
        caption!("输出", "Output"),
        5,
        vec![
            Item::new(crate::tr("打印预览"), IconName::Eye, Command::Print),
            Item::new(crate::tr("交付"), IconName::ExternalLink, Command::Deliver),
        ],
    )
}
fn money() -> Group {
    Group::new(
        caption!("核对", "Check"),
        5,
        vec![
            Item::new(
                caption!("金额核对", "Compare amounts"),
                IconName::CaseSensitive,
                Command::Amount,
            )
            .hint(caption!("加入金额核对", "Compare selected amount")),
        ],
    )
}
