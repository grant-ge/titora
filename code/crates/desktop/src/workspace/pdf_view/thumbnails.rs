//! The page strip owns a small moving window, never a bitmap per document page.
use super::*;
use std::{collections::BTreeMap, ops::RangeInclusive};

const EDGE: usize = 144;
const CAP: usize = 5;
// One compressed and one decoded copy per slot, including an in-flight result.
pub(super) const RESERVED: u64 = 2 << 20;

fn pages(current: usize, count: usize) -> RangeInclusive<usize> {
    let start = current
        .saturating_sub(CAP / 2)
        .max(1)
        .min(count.saturating_sub(CAP - 1).max(1));
    start..=(start + CAP - 1).min(count)
}

#[derive(Default)]
pub(super) struct Strip {
    source: Option<PdfDocument>,
    slots: BTreeMap<usize, Option<Arc<gpui::Image>>>,
    pending: Option<(usize, Arc<AtomicBool>)>,
}
impl Strip {
    pub(super) fn clear(&mut self, c: &mut App) {
        if let Some((_, token)) = &self.pending {
            token.store(true, Ordering::Relaxed);
        }
        for image in std::mem::take(&mut self.slots).into_values().flatten() {
            image.remove_asset(c);
        }
        self.source = None;
    }
}

impl PdfViewer {
    pub(super) fn prepare_strip(&mut self, c: &mut Context<Self>) {
        let strip = &mut self.strip;
        if !self.show_pages || self.budget < RESERVED * 2 {
            strip.clear(c);
            return;
        }
        if !strip
            .source
            .as_ref()
            .is_some_and(|s| self.document.same_revision(s))
        {
            strip.clear(c);
            strip.source = Some(self.document.clone());
        }
        let visible = pages(self.page, self.document.page_count());
        strip.slots.retain(|page, image| {
            if visible.contains(page) {
                return true;
            }
            if let Some(image) = image.take() {
                image.remove_asset(c);
            }
            false
        });
        if let Some((page, token)) = &strip.pending {
            if !visible.contains(page) {
                token.store(true, Ordering::Relaxed);
            }
            return;
        }
        if self.render_cancel.is_some() || self.requested != Some(self.generation) {
            return;
        }
        let Some(page) = visible
            .filter(|p| !strip.slots.contains_key(p))
            .min_by_key(|p| p.abs_diff(self.page))
        else {
            return;
        };
        let token = Arc::new(AtomicBool::new(false));
        strip.pending = Some((page, token.clone()));
        let doc = self.document.clone();
        let queue = resources::raster_queue(c);
        let task = c.background_executor().spawn(async move {
            let _permit = queue.acquire().await;
            #[cfg(target_os = "macos")]
            let result = doc.render_cancellable(page, EDGE, None, &token);
            #[cfg(any(windows, target_os = "linux"))]
            let result = doc.render_cancellable(page, EDGE, token.clone());
            (doc, result, token)
        });
        c.spawn(async move |v, c| {
            let (doc, result, token) = task.await;
            let _ = v.update(c, |v, c| {
                v.strip.pending = None;
                if !token.load(Ordering::Relaxed)
                    && v.document.same_revision(&doc)
                    && v.show_pages
                    && v.budget >= RESERVED * 2
                    && pages(v.page, v.document.page_count()).contains(&page)
                {
                    let image = result
                        .ok()
                        .filter(|r| {
                            r.png.len() <= 256 * 1024
                                && r.width as usize <= EDGE
                                && r.height as usize <= EDGE
                        })
                        .map(|r| Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, r.png)));
                    v.strip.slots.insert(page, image);
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(super) fn strip_view(&self, c: &Context<Self>) -> AnyElement {
        let mut row = div()
            .id("pdf-thumbnails")
            .flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .overflow_x_scroll();
        for page in pages(self.page, self.document.page_count()) {
            let preview = div()
                .w(px(56.))
                .h(px(62.))
                .flex()
                .items_center()
                .justify_center();
            let preview = match self.strip.slots.get(&page) {
                Some(Some(image)) => preview.child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                ),
                Some(None) => preview.child("—"),
                None => preview.child("…"),
            };
            row = row.child(
                div()
                    .id(("page-thumbnail", page))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .cursor_pointer()
                    .rounded_sm()
                    .border_1()
                    .border_color(if page == self.page {
                        c.theme().primary
                    } else {
                        c.theme().border
                    })
                    .child(preview)
                    .child(page.to_string())
                    .on_click(c.listener(move |v, _, _, c| v.show_page(page, c))),
            );
        }
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{CAP, EDGE, RESERVED, pages};
    #[test]
    fn bounded_at_start_middle_and_end() {
        for count in [1usize, 2, 5, 6, 1000, 1_000_000] {
            for p in [1, count.div_ceil(2), count] {
                let visible = pages(p, count);
                assert!(visible.contains(&p));
                assert_eq!(visible.count(), count.min(CAP));
            }
        }
        assert!((CAP * (EDGE * EDGE * 4 + 256 * 1024)) as u64 <= RESERVED);
    }
}
