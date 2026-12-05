use super::*;
use titora_core::PdfBookmark;

#[derive(Default)]
pub(super) struct Outline {
    pub(super) open: bool,
    loading: bool,
    revision: u64,
    entries: Option<Arc<Vec<PdfBookmark>>>,
}

impl PdfViewer {
    pub(super) fn toggle_outline(&mut self, c: &mut Context<Self>) {
        self.outline.open = !self.outline.open;
        c.notify();
        self.load_outline(c);
    }
    fn load_outline(&mut self, c: &mut Context<Self>) {
        if !self.outline.open || self.outline.entries.is_some() || self.outline.loading {
            return;
        }
        self.outline.loading = true;
        let revision = self.outline.revision;
        let document = self.document.clone();
        let task = c
            .background_executor()
            .spawn(async move { document.outline() });
        c.spawn(async move |view, c| {
            let found = task.await;
            let _ = view.update(c, |v, c| {
                if revision != v.outline.revision {
                    return;
                }
                v.outline.loading = false;
                match found {
                    Ok(entries) => v.outline.entries = Some(Arc::new(entries)),
                    Err(e) => {
                        v.outline.open = false;
                        v.message = e.to_string();
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(super) fn outline_panel(&self, c: &Context<Self>) -> AnyElement {
        let Some(entries) = self.outline.entries.clone() else {
            return div().child(crate::tr("正在读取目录…")).into_any_element();
        };
        if entries.is_empty() {
            return div()
                .child(crate::tr("此 PDF 没有内置目录"))
                .into_any_element();
        }
        let view = c.weak_entity();
        let height = px(26. * entries.len().min(6) as f32);
        uniform_list("pdf-outline", entries.len(), move |range, _, _| {
            range
                .map(|i| {
                    let entry = &entries[i];
                    let row = div()
                        .id(("bookmark", i))
                        .h(px(26.))
                        .pl(px(8. + entry.depth.min(16) as f32 * 12.))
                        .overflow_hidden()
                        .child(entry.title.clone());
                    if let Some(page) = entry.page {
                        let view = view.clone();
                        row.cursor_pointer().on_click(move |_, _, c| {
                            let _ = view.update(c, |v, c| {
                                v.page = page;
                                v.invalidate(c);
                            });
                        })
                    } else {
                        row
                    }
                })
                .collect()
        })
        .h(height)
        .w_full()
        .into_any_element()
    }
    pub(super) fn reset_navigation(&mut self, c: &mut Context<Self>) {
        self.cancel_txt();
        self.cancel_search();
        self.text.results = None;
        self.outline.revision += 1;
        self.outline.entries = None;
        self.outline.loading = false;
        self.load_outline(c);
    }
}
