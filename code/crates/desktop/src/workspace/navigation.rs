use super::*;

/// A departure point, captured before a deliberate jump (never during scrolling).
pub(super) struct Place {
    pub path: PathBuf,
    text: Option<TextBookmark>,
    grid: Option<GridBookmark>,
    word_row: Option<(usize, f32)>,
    scroll: Point<Pixels>,
    #[cfg(any(windows, target_os = "macos"))]
    pdf: Option<titora_core::PdfViewPosition>,
    format_views: [titora_core::formats::ViewPosition; 2],
}

impl Place {
    pub(super) fn capture(t: &Tab, c: &App) -> Self {
        Self {
            path: t.doc.path().to_owned(),
            text: t.text_bookmark(c),
            grid: t.grid.as_ref().and_then(|g| g.bookmark(&t.doc)),
            word_row: t.word_scroll.as_ref().and_then(WordViewport::bookmark),
            scroll: t
                .word_scroll
                .as_ref()
                .map(WordViewport::offset)
                .or_else(|| t.grid.as_ref().map(|g| g.scroll_handle().offset()))
                .unwrap_or_else(|| t.editor.read(c).source_scroll_offset()),
            #[cfg(any(windows, target_os = "macos"))]
            pdf: t.pdf.as_ref().map(|p| p.view.read(c).position()),
            format_views: t.format_views,
        }
    }
    pub(super) fn push(stack: &mut Vec<Self>, place: Self) {
        if stack.len() >= 100 {
            stack.remove(0);
        }
        stack.push(place);
    }
}

impl Workspace {
    pub(super) fn remember_departure(&mut self, c: &App) {
        if !self.navigating
            && let Some(i) = self.active
        {
            Place::push(&mut self.history, Place::capture(&self.tabs[i], c));
        }
    }

    pub(super) fn navigate(&mut self, closed: bool, w: &mut Window, c: &mut Context<Self>) {
        if let Some(i) = self.active
            && let Err(e) = self.checkpoint(i, c)
        {
            self.status = e.to_string();
            c.notify();
            return;
        }
        let Some(place) = (if closed {
            self.recently_closed.pop()
        } else {
            self.history.pop()
        }) else {
            return;
        };
        self.navigating = !closed;
        self.open(place.path.clone(), w, c);
        self.navigating = false;
        if let Some(pending) = self.opening.pending.get_mut(&place.path) {
            pending.place = Some(place);
        } else {
            self.restore_place(place, w, c);
        }
    }

    pub(super) fn restore_place(&mut self, place: Place, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self
            .active
            .filter(|&i| self.tabs[i].doc.path() == place.path)
        else {
            return;
        };
        if let Err(e) = self.checkpoint(i, c) {
            self.status = e.to_string();
            c.notify();
            return;
        }
        if let Some(mark) = place.grid
            && let WorkspaceFile::Excel(book) = &self.tabs[i].doc
            && let Some(sheet) = book
                .sheets()
                .iter()
                .position(|s| s.name == mark.sheet && !s.hidden)
        {
            self.change_grid(
                i,
                sheet,
                mark.first_row,
                mark.first_column,
                mark.selected,
                w,
                c,
            );
        }
        let tab = &mut self.tabs[i];
        if let Some(mark) = place.text {
            Self::restore_text_bookmark(tab, mark, w, c);
        }
        if let Some(word) = &mut tab.word_scroll {
            word.restore(place.word_row, place.scroll);
        } else if let Some(grid) = &tab.grid {
            grid.scroll_handle().set_offset(place.scroll);
        } else {
            tab.editor
                .update(c, |field, c| field.restore_source_scroll(place.scroll, c));
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let (Some(pdf), Some(mark)) = (&tab.pdf, place.pdf) {
            pdf.view.update(c, |v, c| v.restore_position(mark, c));
        }
        tab.format_views = place.format_views;
        self.focus_document(w, c);
        self.save_session(c);
        c.notify();
    }

    pub(super) fn open_on_right(&mut self, path: PathBuf, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active else {
            self.open(path, w, c);
            return;
        };
        let left = self
            .edit_groups
            .filter(|g| g.right)
            .and_then(|g| g.peer)
            .unwrap_or(i);
        if self.tabs[left].doc.path() == path {
            self.select_document(left, w, c);
            self.split_source(w, c);
            return;
        }
        let anchor = self.tabs[left].identity.clone();
        self.tabs[left].temporary = false;
        self.open(path.clone(), w, c);
        if let Some(pending) = self.opening.pending.get_mut(&path) {
            pending.right_of = Some(anchor);
        } else if self.active.is_some_and(|i| self.tabs[i].doc.path() == path) {
            self.pair_on_right(&anchor, w, c);
        }
    }

    pub(super) fn pair_on_right(
        &mut self,
        anchor: &Arc<()>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(left) = self
            .tabs
            .iter()
            .position(|t| Arc::ptr_eq(&t.identity, anchor))
        else {
            return;
        };
        let Some(right) = self.active.filter(|&i| i != left) else {
            return;
        };
        self.end_source_views();
        self.preview = false;
        self.disk_preview = None;
        self.pinned = None;
        self.tabs[right].temporary = false;
        self.edit_groups = Some(edit_groups::Groups {
            peer: Some(left),
            right: true,
        });
        self.focus_document(w, c);
        self.save_session(c);
        c.notify();
    }
}
