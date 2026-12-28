//! Only visible panes keep rendered surfaces. Models, edits, bookmarks and
//! search state have independent lifetimes and survive a pane being hidden.
use super::*;

const WINDOW_BYTES: u64 = 192 << 20;
const READER_BYTES: u64 = 96 << 20;

fn per_view(visible: usize) -> u64 {
    (WINDOW_BYTES / visible.max(1) as u64).min(READER_BYTES)
}

// Limit concurrent temp-file writes across windows, independently of rendering.
// Release the permit before the UI verifies ownership and publishes the result.
pub(super) fn prepare_write<T: Send + 'static>(
    executor: &gpui::BackgroundExecutor,
    prepare: impl FnOnce() -> T + Send + 'static,
) -> Task<T> {
    static WRITERS: async_lock::Semaphore = async_lock::Semaphore::new(2);
    executor.spawn(async move {
        let _permit = WRITERS.acquire().await;
        prepare()
    })
}

struct RasterQueue(Arc<async_lock::Semaphore>);
impl Global for RasterQueue {}
impl Default for RasterQueue {
    fn default() -> Self {
        Self(Arc::new(async_lock::Semaphore::new(2)))
    }
}
pub(super) fn raster_queue(c: &mut App) -> Arc<async_lock::Semaphore> {
    c.default_global::<RasterQueue>().0.clone()
}

impl Workspace {
    pub(super) fn update_visual_resources(&mut self, c: &mut Context<Self>) {
        let panes = [
            self.active,
            self.pinned,
            self.edit_groups.and_then(|g| g.peer),
        ];
        let visible = |i| panes.contains(&Some(i));
        let views = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, _)| visible(*i))
            .map(|(_, t)| {
                let count = usize::from(t.book.is_some());
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                let count =
                    count + usize::from(t.pdf.is_some()) + usize::from(t.pdf_peer.is_some());
                count
            })
            .sum();
        let bytes = per_view(views);
        for (i, tab) in self.tabs.iter().enumerate() {
            let budget = if visible(i) { bytes } else { 0 };
            if let Some(book) = &tab.book
                && book.read(c).budget != budget
            {
                book.update(c, |b, c| b.set_budget(budget, c));
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            for pdf in tab.pdf.iter().chain(tab.pdf_peer.iter()) {
                if pdf.view.read(c).budget != budget {
                    pdf.view.update(c, |v, c| v.set_budget(budget, c));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{READER_BYTES, WINDOW_BYTES, per_view};
    #[test]
    fn visible_views_share_a_bounded_pool() {
        assert_eq!(per_view(1), READER_BYTES);
        for views in 1..=8 {
            assert!(per_view(views) * views as u64 <= WINDOW_BYTES);
        }
    }
}
