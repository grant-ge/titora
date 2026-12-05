use super::*;
use titora_core::{FormatEdit, InlineFormat};

impl Workspace {
    pub(super) fn format_controls_visible(
        editor: &Entity<InputState>,
        w: &mut Window,
        c: &mut App,
    ) -> bool {
        let state = editor.read(c);
        state.focus_handle(c).is_focused(w)
            && !state.source_selection().is_empty()
            && !state.is_composing()
    }

    pub(super) fn format_markdown(
        &mut self,
        style: InlineFormat,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else {
            return;
        };
        if !matches!(tab.doc, WorkspaceFile::Markdown(_))
            || !Self::format_controls_visible(&tab.editor, w, c)
        {
            return;
        }
        let editor = tab.editor.clone();
        let input = editor.read(c);
        let selection = input.source_selection();
        let snapshot = input.text().clone();
        let revision = tab.local_edits;
        let range = selection.clone();
        let apply = move |s: &mut Self,
                          w: &mut Window,
                          c: &mut Context<Self>,
                          result: io::Result<FormatEdit>| {
            if !s
                .active
                .and_then(|i| s.tabs.get(i))
                .is_some_and(|t| t.editor == editor && t.local_edits == revision)
                || !Self::format_controls_visible(&editor, w, c)
                || editor.read(c).source_selection() != selection
            {
                return;
            }
            match result {
                Ok(edit) => {
                    if editor.update(c, |input, c| {
                        input.apply_source_edit(edit.range, &edit.text, edit.selection, w, c)
                    }) {
                        s.status = crate::tr("已更新选区格式").into();
                        c.notify();
                    }
                }
                Err(err) => {
                    s.status = err.to_string();
                    c.notify();
                }
            }
        };
        // Whole-document context matters for fences, links and nested delimiter runs.
        if snapshot.len() <= 64 * 1024 {
            apply(self, w, c, style.toggle(&snapshot.to_string(), range));
        } else {
            let work = c
                .background_executor()
                .spawn(async move { style.toggle(&snapshot.to_string(), range) });
            c.spawn_in(w, async move |view, c| {
                let result = work.await;
                let _ = view.update_in(c, |s, w, c| apply(s, w, c, result));
            })
            .detach();
        }
    }
}
