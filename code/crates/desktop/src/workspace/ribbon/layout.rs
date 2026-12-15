use super::*;

#[derive(Clone)]
pub(super) struct Item {
    label: &'static str,
    hint: &'static str,
    icon: IconName,
    cmd: Command,
    enabled: bool,
}
impl Item {
    pub(super) fn new(label: &'static str, icon: IconName, cmd: Command) -> Self {
        Self {
            label,
            hint: label,
            icon,
            cmd,
            enabled: true,
        }
    }
    pub(super) fn hint(mut self, hint: &'static str) -> Self {
        self.hint = hint;
        self
    }
    pub(super) fn when(mut self, can: bool) -> Self {
        self.enabled = can;
        self
    }
    fn glyph(&self) -> Icon {
        use grid::RibbonAction;
        use titora_core::WordEmphasis::*;
        let path = match self.cmd {
            Command::Clause(ClauseChange::Format(Bold)) => "brand/bold.svg",
            Command::Clause(ClauseChange::Format(Italic)) => "brand/italic.svg",
            Command::Clause(ClauseChange::Format(Underline)) => "brand/underline.svg",
            Command::Sheet(RibbonAction::Filter(_)) => "brand/filter.svg",
            Command::Sheet(RibbonAction::Fill) => "brand/fill.svg",
            Command::Sheet(RibbonAction::Paste) => "brand/clipboard.svg",
            Command::Sheet(RibbonAction::Csv) => "brand/grid.svg",
            Command::Amount => "brand/amount.svg",
            _ => return Icon::new(self.icon.clone()),
        };
        Icon::default().path(path)
    }

    fn width(&self, sz: f32, small: bool) -> f32 {
        let em = self
            .label
            .chars()
            .map(|ch| if ch.is_ascii() { 0.64 } else { 1. })
            .sum::<f32>();
        (em * sz + if small { 32. } else { 14. }).ceil().max(46.)
    }
}
pub(super) struct Group {
    name: &'static str,
    priority: u8,
    items: Vec<Item>,
    paired: bool,
}
impl Group {
    pub(super) fn new(name: &'static str, priority: u8, items: Vec<Item>) -> Self {
        Self {
            name,
            priority,
            items,
            paired: false,
        }
    }
    pub(super) fn pairs(mut self) -> Self {
        self.paired = true;
        self
    }
    fn columns(&self, compact: bool) -> usize {
        if self.paired && !compact { 2 } else { 1 }
    }
    fn widths(&self, compact: bool, sz: f32) -> impl Iterator<Item = f32> + '_ {
        self.items.chunks(self.columns(compact)).map(move |items| {
            items
                .iter()
                .map(|item| item.width(sz, compact || self.paired))
                .fold(0., f32::max)
        })
    }
    fn width(&self, compact: bool, sz: f32) -> f32 {
        self.widths(compact, sz).sum::<f32>() + 18.
    }
}

// Compute once per render over a handful of command groups. Keep order stable
// and reserve room for the overflow trigger only when necessary.
fn fit(groups: &[(u8, f32)], available: f32, more: f32) -> Vec<bool> {
    let mut show = vec![true; groups.len()];
    let used = groups.iter().map(|g| g.1).sum::<f32>();
    if used <= available {
        return show;
    }
    let mut order: Vec<_> = (0..groups.len()).collect();
    order.sort_unstable_by_key(|i| (groups[*i].0, *i));
    let mut remaining = available - more;
    for i in order {
        show[i] = groups[i].1 <= remaining;
        if show[i] {
            remaining -= groups[i].1;
        }
    }
    show
}

fn frame(title: &'static str, width: f32, compact: bool, c: &App, children: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(width))
        .border_r_1()
        .border_color(c.theme().border)
        .child(children)
        .when(!compact, |v| {
            v.child(
                div()
                    .mt_1()
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .text_color(c.theme().muted_foreground)
                    .max_w_full()
                    .truncate()
                    .child(title),
            )
        })
}

impl Workspace {
    pub(super) fn command_row(
        &self,
        groups: Vec<Group>,
        style: Option<(f32, Option<Div>)>,
        target: Target,
        width: f32,
        tint: Hsla,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let compact = self.ribbon.compact;
        let sz = crate::settings::control_size(c).clamp(12., 16.);
        let widths: Vec<_> = groups
            .iter()
            .map(|g| (g.priority, g.width(compact, sz)))
            .collect();
        let menu_width = if titora_core::i18n::english() {
            94.
        } else {
            78.
        };
        let show = fit(
            &widths,
            width - 16. - style.as_ref().map_or(0., |s| s.0),
            menu_width,
        );
        let mut row = div()
            .id("office-command-row")
            .flex()
            .items_center()
            .flex_shrink_0()
            .px_1()
            .h(px(if compact { 43. } else { 94. }))
            .border_b_1()
            .border_color(c.theme().border)
            .bg(c.theme().background)
            .text_size(px(sz))
            .overflow_x_scroll();
        if let Some((width, controls)) = style {
            let content = div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(if compact { 28. } else { 60. }))
                .child(controls.unwrap_or_else(|| {
                    div().text_color(c.theme().muted_foreground).child(caption!(
                        "选择段落以设置样式和对齐",
                        "Select a paragraph to format"
                    ))
                }));
            row = row.child(frame(
                caption!("样式与段落", "Styles and alignment"),
                width,
                compact,
                c,
                content,
            ));
        }
        let mut hidden = Vec::new();
        for (n, g) in groups.into_iter().enumerate() {
            if !show[n] {
                hidden.push(g);
                continue;
            }
            let mut body = div().flex().items_center().justify_center();
            let small = compact || g.paired;
            let mut button_index = n * 100;
            for (items, width) in g
                .items
                .chunks(g.columns(compact))
                .zip(g.widths(compact, sz))
            {
                let mut column = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .h(px(if compact { 28. } else { 60. }))
                    .gap_1();
                for item in items {
                    button_index += 1;
                    let action = item.cmd;
                    let icon = item
                        .glyph()
                        .size(px(if small { 15. } else { 21. }))
                        .text_color(if item.enabled {
                            tint
                        } else {
                            c.theme().muted_foreground
                        });
                    let face = div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .when(!small, |v| v.flex_col())
                        .child(icon)
                        .child(item.label);
                    let hint = item.hint;
                    let button = self
                        .command_button(
                            ("office-action", button_index),
                            face,
                            Tone::Quiet,
                            item.enabled,
                            c,
                            move |s, w, c| s.run_ribbon(target, action, w, c),
                        )
                        .when(!item.enabled, |v| {
                            v.bg(transparent_black())
                                .border_color(transparent_black())
                                .opacity(0.64)
                        })
                        .px_0()
                        .w(px(width))
                        .h(px(if small { 28. } else { 60. }))
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .tooltip(move |w, c| {
                            gpui_component::tooltip::Tooltip::new(hint).build(w, c)
                        });
                    #[cfg(all(feature = "native-checks", target_os = "macos"))]
                    let button = office_tools_check::observe(button, action, c);
                    column = column.child(button);
                }
                body = body.child(column);
            }
            row = row.child(frame(g.name, widths[n].1, compact, c, body));
        }
        if !hidden.is_empty() {
            let owner = c.weak_entity();
            row = row.child(
                content_tools::text_menu(
                    "office-overflow",
                    crate::tr("更多"),
                    caption!("更多命令", "More commands"),
                )
                .dropdown_menu_with_anchor(Corner::TopRight, move |m, _, _| {
                    let mut m = content_tools::popup(m).scrollable(true);
                    for (n, g) in hidden.iter().enumerate() {
                        if n != 0 {
                            m = m.separator()
                        }
                        for item in &g.items {
                            let owner = owner.clone();
                            let action = item.cmd;
                            m = m.item(
                                PopupMenuItem::new(item.label)
                                    .icon(item.glyph())
                                    .disabled(!item.enabled)
                                    .on_click(move |_, w, c| {
                                        let owner = owner.clone();
                                        w.defer(c, move |w, c| {
                                            let _ = owner.update(c, |s, c| {
                                                s.run_ribbon(target, action, w, c)
                                            });
                                        });
                                    }),
                            );
                        }
                    }
                    m
                }),
            );
        }
        row
    }
}
#[cfg(test)]
mod tests {
    use super::fit;
    #[test]
    fn groups_fit_without_reordering_or_unnecessary_overflow() {
        let specs = [(3, 120.), (1, 100.), (3, 120.), (2, 60.)];
        assert_eq!(fit(&specs, 400., 75.), [true, true, true, true]);
        assert_eq!(fit(&specs, 399., 75.), [true, true, false, true]);
        assert_eq!(fit(&specs, 235., 75.), [false, true, false, true]);
        assert_eq!(fit(&specs, 175., 75.), [false, true, false, false]);
        assert_eq!(fit(&specs, 135., 75.), [false, false, false, true]);
        for limit in 75..650 {
            let visible = fit(&specs, limit as f32, 75.);
            let cost = specs
                .iter()
                .zip(&visible)
                .filter(|(_, v)| **v)
                .map(|(g, _)| g.1)
                .sum::<f32>()
                + if visible.contains(&false) { 75. } else { 0. };
            assert!(cost <= limit as f32);
        }
    }
}
