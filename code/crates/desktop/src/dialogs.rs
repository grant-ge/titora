use gpui::{Context, Window};
use std::future::Future;

// Native panels must finish outside a GPUI update. AppKit may service GPUI
// tasks while a panel is visible, so a blocking runModal reenters AppCell.
pub fn run<T: 'static, R: 'static>(
    cx: &mut Context<T>,
    response: impl Future<Output = R> + 'static,
    apply: impl FnOnce(&mut T, R, &mut Context<T>) + 'static,
) {
    cx.spawn(async move |view, cx| {
        let result = response.await;
        let _ = view.update(cx, |view, cx| apply(view, result, cx));
    })
    .detach();
}

pub fn run_in<T: 'static, R: 'static>(
    window: &mut Window,
    cx: &mut Context<T>,
    response: impl Future<Output = R> + 'static,
    apply: impl FnOnce(&mut T, R, &mut Window, &mut Context<T>) + 'static,
) {
    cx.spawn_in(window, async move |view, cx| {
        let result = response.await;
        let _ = view.update_in(cx, |view, window, cx| apply(view, result, window, cx));
    })
    .detach();
}
