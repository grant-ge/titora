mod format;
mod inline;
mod justified;
pub use justified::JustifiedText;
pub(crate) use justified::justify_line;
mod node;
mod style;
mod text_view;
mod utils;

use gpui::App;
pub use style::*;
pub use text_view::*;

pub(crate) fn init(cx: &mut App) {
    text_view::init(cx);
}

/// Dispatched to a host that handles navigation from a rendered text view.
#[derive(gpui::Action, Clone, PartialEq, Eq, serde::Deserialize)]
#[action(namespace = text, no_json)]
pub struct OpenTextLink {
    pub url: String,
}

/// A checkbox activated in a specific parsed Markdown revision.
#[derive(gpui::Action, Clone, PartialEq, Eq, serde::Deserialize)]
#[action(namespace = text, no_json)]
pub struct ToggleMarkdownTask {
    pub owner: u64,
    pub revision: u64,
    pub item_start: usize,
    pub checked: bool,
}

/// A GFM table cell activated in its parsed source revision.
#[derive(gpui::Action, Clone, PartialEq, Eq, serde::Deserialize)]
#[action(namespace = text, no_json)]
pub struct EditMarkdownCell {
    pub owner: u64,
    pub revision: u64,
    pub cell_start: usize,
}

/// Select the source of a block in the currently displayed Markdown revision.
#[derive(gpui::Action, Clone, PartialEq, Eq, serde::Deserialize)]
#[action(namespace = text, no_json)]
pub struct LocateMarkdownBlock {
    pub owner: u64,
    pub revision: u64,
    pub start: usize,
}

fn activate_link(target: &str, window: &mut gpui::Window, cx: &mut App) {
    let action = OpenTextLink {
        url: target.to_owned(),
    };
    if window.is_action_available(&action, cx) {
        window.dispatch_action(Box::new(action), cx);
    } else {
        cx.open_url(target);
    }
}
