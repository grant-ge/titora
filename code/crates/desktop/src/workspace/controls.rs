//! Color and geometry for the workspace's custom command buttons.
//! GPUI accepts one hover and one active refinement per element.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Tone {
    Quiet,
    Secondary,
    Primary,
}

pub(super) fn button_base(id: impl Into<ElementId>, content: impl IntoElement) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .h(px(28.))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .rounded_md()
        .border_1()
        .child(content)
}

pub(super) fn face(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    tone: Tone,
    enabled: bool,
    c: &App,
) -> Stateful<Div> {
    let t = c.theme();
    let (bg, fg, border, hover, pressed) = match tone {
        Tone::Quiet => (
            gpui::transparent_black(),
            t.foreground,
            gpui::transparent_black(),
            t.secondary,
            t.accent,
        ),
        Tone::Secondary => (
            t.secondary,
            t.secondary_foreground,
            t.input,
            t.secondary_hover,
            t.secondary_active,
        ),
        Tone::Primary => (
            t.primary,
            t.primary_foreground,
            t.primary,
            t.primary_hover,
            t.primary_active,
        ),
    };
    let (hover_fg, pressed_fg) = match tone {
        Tone::Quiet => (t.secondary_foreground, t.accent_foreground),
        _ => (fg, fg),
    };
    let base = button_base(id, content);
    if !enabled {
        return base
            .bg(t.muted)
            .text_color(t.muted_foreground)
            .border_color(t.border);
    }
    base.cursor_pointer()
        .bg(bg)
        .text_color(fg)
        .border_color(border)
        .hover(move |s| s.bg(hover).text_color(hover_fg))
        .active(move |s| s.bg(pressed).text_color(pressed_fg))
}

pub(super) fn activate<T: 'static>(
    face: Stateful<Div>,
    c: &Context<T>,
    action: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> Stateful<Div> {
    let ring = c.theme().ring;
    let click = std::rc::Rc::new(action);
    let key = click.clone();
    face.tab_index(0)
        .on_action(c.listener(move |s, _: &crate::ActivateControl, w, c| key(s, w, c)))
        .on_click(c.listener(move |s, event: &ClickEvent, w, c| {
            if matches!(event, ClickEvent::Mouse(_)) {
                click(s, w, c);
            }
        }))
        .focus(move |s| {
            s.shadow(vec![BoxShadow {
                color: ring,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
            }])
        })
}

pub(super) fn sidebar_row(
    id: impl Into<ElementId>,
    selected: bool,
    enabled: bool,
    c: &App,
) -> Stateful<Div> {
    let t = c.theme();
    let hover = t.sidebar.blend(t.sidebar_foreground.opacity(0.065));
    let pressed = t.sidebar.blend(t.sidebar_foreground.opacity(0.10));
    div()
        .id(id)
        .flex()
        .items_center()
        .min_w_0()
        .rounded(px(4.))
        .text_color(t.sidebar_foreground)
        .border_l_2()
        .border_color(gpui::transparent_black())
        .when(selected, |row| {
            row.bg(t.sidebar.blend(t.sidebar_primary.opacity(0.14)))
                .border_color(t.sidebar_primary)
        })
        .when(enabled, |row| {
            row.cursor_pointer().when(!selected, |r| {
                r.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed))
            })
        })
}
