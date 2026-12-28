use super::*;
use crate::folder_find::{FolderFind, Pick};
use std::collections::BTreeMap;
use titora_core::folder_search::{Hit, Location, SearchDocument};

impl Workspace {
    pub(super) fn find_in_folder(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.show_folder_find(None, w, c);
    }

    pub(super) fn refresh_folder_find_scope(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(picker) = self
            .quick_open
            .as_ref()
            .and_then(|(p, _)| p.clone().downcast::<FolderFind>().ok())
        else {
            return;
        };
        let picker = picker.read(c);
        let scope = self
            .tree()
            .and_then(|t| self.settings.search_exclusions(&t.root));
        if !picker.uses_exclusions(scope) {
            let query = picker.input.read(c).committed_value();
            self.quick_open = None;
            self.show_folder_find(Some(query), w, c);
        }
    }

    fn show_folder_find(
        &mut self,
        query: Option<SharedString>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.tree().is_none() {
            self.pick(true, w, c);
        }
        let Some(index) = self.scope_index() else {
            return;
        };
        let excluded = self
            .settings
            .search_exclusions(index.root())
            .cloned()
            .unwrap_or_default();
        let mut revisions = BTreeMap::new();
        for tab in &mut self.tabs {
            let Ok(relative) = tab.doc.path().strip_prefix(index.root()) else {
                continue;
            };
            if tab.deferred.is_some()
                || matches!(&tab.doc, WorkspaceFile::Text(d) if d.projection().is_some_and(|p| matches!(p.as_ref(), titora_core::formats::Projection::PagedText(_))))
                || excluded.excludes_file(relative)
            {
                continue;
            }
            if tab.dirty
                && let Err(e) = tab.sync_editor(c)
            {
                self.status = e.to_string();
                c.notify();
                return;
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if let Some(pdf) = &tab.pdf
                && let Some(snapshot) = pdf.view.read(c).recognized_snapshot()
            {
                revisions.insert(tab.doc.path().to_owned(), snapshot);
                continue;
            }
            let field = tab.editor.read(c);
            let text = field.text().clone();
            let committed = field.is_composing().then(|| field.committed_value());
            revisions.insert(
                tab.doc.path().to_owned(),
                SearchDocument::snapshot(&tab.doc, move || {
                    committed.map_or_else(|| text.to_string(), |v| v.to_string())
                }),
            );
        }
        let root = index.root().to_owned();
        let picker = c.new(|c| FolderFind::new(index, excluded, revisions, w, c));
        if let Some(query) = query {
            picker
                .read(c)
                .input
                .clone()
                .update(c, |f, c| f.set_value(query, w, c));
        }
        let events = c.subscribe_in(&picker, w, move |s, _, pick: &Pick, w, c| {
            s.quick_open = None;
            s.focus_document(w, c);
            if let Pick::Hit(hit, query) = pick {
                s.open_folder_hit(&root, hit, query, w, c);
            }
            c.notify();
        });
        self.quick_open = Some((picker.into(), events));
        c.notify();
    }

    fn open_folder_hit(
        &mut self,
        root: &Path,
        hit: &Hit,
        query: &str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let path = root.join(&hit.relative);
        if !path.canonicalize().is_ok_and(|p| p == path) || !path.is_file() {
            self.status = crate::tr("文件位置已变化，请重新搜索").into();
            return;
        }
        if self.active.is_some_and(|i| self.tabs[i].doc.path() == path) {
            self.remember_departure(c);
        }
        self.open(path.clone(), w, c);
        if let Some(i) = self.active.filter(|&i| self.tabs[i].doc.path() == path) {
            self.reveal_folder_hit(i, &hit.location, query, w, c);
            self.save_session(c);
        } else if let Some(pending) = self.opening.pending.get_mut(&path) {
            pending.hit = Some((hit.location.clone(), query.to_owned()));
        }
    }

    pub(super) fn reveal_folder_hit(
        &mut self,
        i: usize,
        location: &Location,
        query: &str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.narrow_preview = false;
        let tab = &mut self.tabs[i];
        match (&mut tab.doc, location) {
            (_, Location::TextPage { page }) => {
                let pane = usize::from(self.edit_groups.is_some_and(|g| g.right));
                if let Some(view) = &tab.text_pages[pane] {
                    tab.format_views[pane].source = false;
                    view.update(c, |v, c| v.show(*page, c));
                    return;
                }
            }
            (WorkspaceFile::Markdown(_), Location::Markdown { range, .. })
            | (WorkspaceFile::Text(_), Location::Text { range, .. }) => {
                let input = tab.editor.read(c);
                let text = input.text();
                if !input.is_composing()
                    && range.end <= text.len()
                    && text.is_char_boundary(range.start)
                    && text.is_char_boundary(range.end)
                    && text.slice(range.clone()).to_string() == query
                {
                    if let (Some(book), Location::Text { line, .. }) = (&tab.book, location) {
                        tab.format_views = Default::default();
                        book.update(c, |s, c| s.jump(line.saturating_sub(1), true, w, c));
                        return;
                    }
                    tab.markdown_reading = false;
                    tab.format_views[usize::from(self.edit_groups.is_some_and(|g| g.right))]
                        .source = true;
                    tab.editor
                        .update(c, |input, c| input.select_source_range(range.clone(), w, c));
                    return;
                }
            }
            (WorkspaceFile::Word(doc), Location::Word { paragraph, range }) => {
                if doc
                    .text(*paragraph)
                    .and_then(|text| text.get(range.clone()))
                    == Some(query)
                {
                    let editable =
                        doc.read_only_reason().is_none() && doc.paragraphs()[*paragraph].editable();
                    tab.scroll_to_word_paragraph(*paragraph);
                    if editable {
                        self.edit_paragraph(i, *paragraph, w, c);
                        let tab = &self.tabs[i];
                        if tab.paragraph == Some(*paragraph) {
                            tab.editor.update(c, |input, c| {
                                input.select_source_range(range.clone(), w, c)
                            });
                        }
                    } else {
                        self.status = ui_format!(
                            "第 {} 段 · 只读",
                            "Paragraph {} · Read-only",
                            paragraph + 1
                        );
                    }
                    return;
                }
            }
            (WorkspaceFile::Excel(book), Location::Excel { sheet, address }) => {
                if let Some(s) = book
                    .sheets()
                    .iter()
                    .position(|v| !v.hidden && &v.name == sheet)
                    && let Ok((r, k)) = titora_core::Workbook::cell_position(address)
                    && book
                        .display_cell(s, address)
                        .is_ok_and(|v| v.text.contains(query))
                {
                    self.change_grid(i, s, r, k, Some(address.clone()), w, c);
                    return;
                }
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            (
                WorkspaceFile::Pdf(_),
                Location::Recognized {
                    page,
                    index,
                    session,
                },
            ) => {
                if let Some(pdf) = &tab.pdf
                    && pdf.view.update(c, |v, c| {
                        v.reveal_recognized(*session, *index, *page, query, c)
                    })
                {
                    return;
                }
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            (
                WorkspaceFile::Pdf(_),
                Location::Pdf {
                    source_page,
                    digest,
                    ..
                },
            ) => {
                if let Some(pdf) = &tab.pdf
                    && let Some(page) = pdf
                        .view
                        .read(c)
                        .document
                        .resolve_search_page(digest, *source_page)
                {
                    pdf.view.update(c, |v, c| v.show_page(page, c));
                    return;
                }
            }
            _ => {}
        }
        self.status = crate::tr("正文已变化，请重新搜索").into();
    }
}
