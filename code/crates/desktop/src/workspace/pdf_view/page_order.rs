use super::*;

impl PdfViewer {
    pub(in crate::workspace) fn set_page_tools(&mut self, visible: bool, c: &mut Context<Self>) {
        self.show_pages = visible;
        if self.show_pages {
            self.cancel_txt();
            self.text.show_export = false;
            self.close_annotation_tools();
        }
        self.message.clear();
        c.notify();
    }
    pub(super) fn page_button(&self, mut nav: Div, c: &Context<Self>) -> Div {
        if self.document.allows_page_management() {
            nav = nav.child(self.action("page-tools", crate::tr("页面整理"), c, |v, c| {
                v.set_page_tools(!v.show_pages, c);
            }));
        }
        nav
    }
    fn page_edit(&mut self, result: io::Result<()>, page: usize, c: &mut Context<Self>) {
        if result.is_ok() {
            self.page = page;
            self.reset_navigation(c);
        }
        self.finish_change(result, true, c);
    }
    pub(in crate::workspace) fn rotate(&mut self, clockwise: bool, c: &mut Context<Self>) {
        let result = self.document.rotate_page(self.page, clockwise);
        self.page_edit(result, self.page, c);
    }
    pub(in crate::workspace) fn move_to(&mut self, to: usize, c: &mut Context<Self>) {
        if to == self.page {
            return;
        }
        let result = self.document.move_page(self.page, to);
        self.page_edit(result, to, c);
    }
    pub(in crate::workspace) fn undo(&mut self, c: &mut Context<Self>) {
        let anchor = self
            .peer
            .as_ref()
            .and_then(WeakEntity::upgrade)
            .and_then(|_| self.document.source_page(self.page).ok());
        if let Some(page) = self.document.undo_edit() {
            let page = anchor
                .and_then(|id| self.document.display_page(id))
                .unwrap_or(page);
            self.page_edit(Ok(()), page, c);
        }
    }
    pub(super) fn page_controls(&self, c: &Context<Self>) -> AnyElement {
        let mut row = div().flex().items_center().flex_wrap().gap_1();
        for (id, label, clockwise) in [
            ("rotate-left", crate::tr("左转 90°"), false),
            ("rotate-right", crate::tr("右转 90°"), true),
        ] {
            row = row.child(self.action(id, label, c, move |v, c| {
                v.rotate(clockwise, c);
            }));
        }
        if self.page > 1 {
            row = row.child(self.action("page-up", crate::tr("前移一页"), c, |v, c| {
                v.move_to(v.page - 1, c)
            }));
        }
        if self.page < self.document.page_count() {
            row = row.child(self.action("page-down", crate::tr("后移一页"), c, |v, c| {
                v.move_to(v.page + 1, c)
            }));
        }
        row = row
            .child(div().w(px(90.)).child(Input::new(&self.move_target)))
            .child(self.action("move-to", crate::tr("移至此页"), c, |v, c| {
                let input = v.move_target.read(c).value();
                match input.trim().parse::<usize>() {
                    Ok(to) => v.move_to(to, c),
                    Err(_) => {
                        v.message = ui_format!(
                            "请输入 1 至 {} 的目标页码",
                            "Enter a destination page from 1 to {}",
                            v.document.page_count()
                        );
                        c.notify();
                    }
                }
            }));
        if self.document.has_changes() {
            row = row.child(self.action("undo-page", crate::tr("撤销上次修改"), c, Self::undo));
        }
        row.into_any_element()
    }
}
