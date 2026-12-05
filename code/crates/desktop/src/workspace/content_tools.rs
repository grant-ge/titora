use super::*;
use gpui_component::{Icon, Sizable, button::Button, menu::PopupMenu};

pub(super) const HEIGHT: Pixels = px(28.);

pub(super) fn bar(c: &App) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h(px(40.))
        .px_2()
        .gap_1()
        .bg(c.theme().sidebar)
        .border_b_1()
        .border_color(c.theme().border)
}

pub(super) fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id)
        .small()
        .compact()
        .outline()
        .h(HEIGHT)
        .label(label)
}

pub(super) fn icon_button(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    name: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .small()
        .outline()
        .size(HEIGHT)
        .icon(icon)
        .tooltip(name)
}

pub(super) fn menu(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    name: impl Into<SharedString>,
) -> Button {
    icon_button(id, icon, name).w(px(42.)).dropdown_caret(true)
}

pub(super) fn text_menu(
    id: impl Into<ElementId>,
    label: &'static str,
    name: &'static str,
) -> Button {
    button(id, label).dropdown_caret(true).tooltip(name)
}

pub(super) fn divider(c: &App) -> Div {
    div().w(px(1.)).h(px(16.)).mx_1().bg(c.theme().border)
}

pub(super) fn popup(menu: PopupMenu) -> PopupMenu {
    menu.min_w(px(168.)).item_height(HEIGHT)
}
