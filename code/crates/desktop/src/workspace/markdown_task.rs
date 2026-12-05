use super::*;
use gpui_component::text::ToggleMarkdownTask;
use titora_core::MarkdownTask;

impl Workspace {
    pub(super) fn toggle_preview_task(
        &mut self,
        action: &ToggleMarkdownTask,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.editable_preview(action.owner, action.revision) {
            return;
        }
        let tab = &self.tabs[self.active.unwrap()];
        let text = tab.editor.read(c).text();
        let start = action.item_start;
        if start >= text.len() || !text.is_char_boundary(start) {
            return;
        }
        if let Some(task) =
            MarkdownTask::from_item(start, text.slice(start..).bytes(), action.checked)
        {
            self.apply_task(task, w, c);
        }
    }

    pub(super) fn toggle_task_line(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(tab) = self.active.map(|i| &self.tabs[i]) else {
            return;
        };
        if !matches!(tab.doc, WorkspaceFile::Markdown(_)) {
            return;
        }
        let editor = tab.editor.clone();
        let input = editor.read(c);
        if !input.focus_handle(c).is_focused(w) || input.is_composing() {
            return;
        }
        let caret = input.cursor();
        let revision = tab.local_edits;
        let rope = input.text().clone();
        let apply = move |s: &mut Self,
                          result: io::Result<Option<MarkdownTask>>,
                          w: &mut Window,
                          c: &mut Context<Self>| {
            if !s
                .active
                .map(|i| &s.tabs[i])
                .is_some_and(|t| t.editor == editor && t.local_edits == revision)
                || editor.read(c).cursor() != caret
                || !editor.read(c).focus_handle(c).is_focused(w)
            {
                return;
            }
            match result {
                Ok(Some(task)) => s.apply_task(task, w, c),
                Ok(None) => s.status = crate::tr("光标所在行没有 Markdown 任务").into(),
                Err(e) => s.status = e.to_string(),
            }
            c.notify();
        };
        if rope.len() <= 64 * 1024 {
            apply(self, MarkdownTask::on_line(&rope.to_string(), caret), w, c);
        } else {
            let work = c
                .background_executor()
                .spawn(async move { MarkdownTask::on_line(&rope.to_string(), caret) });
            c.spawn_in(w, async move |view, c| {
                let result = work.await;
                let _ = view.update_in(c, |s, w, c| apply(s, result, w, c));
            })
            .detach();
        }
    }

    fn apply_task(&mut self, task: MarkdownTask, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        let editor = self.tabs[i].editor.clone();
        let replacement = if task.checked { " " } else { "x" };
        let changed = editor.update(c, |f, c| {
            f.apply_source_edit(task.offset..task.offset + 1, replacement, 0..1, w, c)
        });
        if changed {
            self.status = if task.checked {
                crate::tr("任务已重新打开")
            } else {
                crate::tr("任务已完成")
            }
            .into();
            editor.focus_handle(c).focus(w);
        }
        c.notify();
    }
}
