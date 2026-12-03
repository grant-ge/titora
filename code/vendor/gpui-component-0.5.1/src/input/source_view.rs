//! Synchronized committed text with independent selection, IME and viewport.
use super::*;

impl InputState {
    /// Connect a fresh multiline source view to this editor's rope and undo stack.
    pub fn link_source_view(&mut self, other: &Entity<Self>, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        let text = self
            .composition
            .as_ref()
            .map_or(&self.text, |ime| &ime.before)
            .clone();
        let history = self.history.clone();
        let selection = self
            .composition
            .as_ref()
            .map_or((self.selected_range, self.selection_reversed), |ime| {
                ime.selection
            });
        other.update(cx, |peer, c| {
            peer.text = text;
            peer.text_wrapper.set_default_text(&peer.text);
            peer._pending_update = true;
            peer.history = history;
            peer.source_peer = Some(owner);
            (peer.selected_range, peer.selection_reversed) = selection;
            c.notify();
        });
        self.source_peer = Some(other.downgrade());
    }

    pub(super) fn publish_source_edit(
        &self,
        range: Range<usize>,
        inserted: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(peer) = self.source_peer.as_ref().and_then(|weak| weak.upgrade()) else {
            return;
        };
        let owner = cx.entity_id();
        peer.update(cx, |p, c| {
            if p.source_peer
                .as_ref()
                .and_then(|weak| weak.upgrade())
                .is_none_or(|v| v.entity_id() != owner)
            {
                return;
            }
            if p.composition.is_some() {
                p.cancel_composition(window, c);
            }
            let before = p.selected_range;
            let map = |offset: usize, after_insert: bool| {
                if offset < range.start || (offset == range.start && !after_insert) {
                    offset
                } else if offset >= range.end {
                    offset - range.len() + inserted.len()
                } else {
                    range.start + inserted.len()
                }
            };
            p.text = self.text.clone();
            let start = map(before.start, true);
            let end = map(before.end, before.start == before.end);
            p.selected_range = (start..end.max(start)).into();
            p.last_selected_range = Some(p.selected_range);
            p.selected_word_range = None;
            p.text_wrapper
                .update(&p.text, &range, &Rope::from(inserted), c);
            p.mode.update_auto_grow(&p.text_wrapper);
            p.update_search(c);
            p.update_preferred_column();
            c.notify();
        });
    }

    pub fn source_scroll_offset(&self) -> Point<Pixels> {
        self.deferred_scroll_offset
            .unwrap_or_else(|| self.scroll_handle.offset())
    }

    pub fn restore_source_scroll(&mut self, offset: Point<Pixels>, cx: &mut Context<Self>) {
        self.deferred_scroll_offset = Some(offset);
        cx.notify();
    }
}
