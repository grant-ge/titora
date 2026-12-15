use super::*;
use titora_core::FormulaFill;

struct Target {
    doc: DocumentId,
    revision: u64,
    sheet: usize,
    range: CellRange,
}
impl Target {
    fn current(&self, s: &Workspace, c: &App) -> io::Result<usize> {
        let stale = || io::Error::other(crate::tr("工作表已变化，请重新填充"));
        let i = s.active.ok_or_else(stale)?;
        let tab = &s.tabs[i];
        if tab.document_id() != self.doc
            || tab.local_edits != self.revision
            || tab
                .grid
                .as_ref()
                .is_none_or(|g| g.range != Some(self.range) || g.sheet != self.sheet)
            || tab.editor.read(c).is_composing()
        {
            return Err(stale());
        }
        Ok(i)
    }
    fn apply(
        &self,
        plan: FormulaFill,
        s: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) -> io::Result<usize> {
        let i = self.current(s, c)?;
        let tab = &mut s.tabs[i];
        tab.sync_editor(c)?;
        let WorkspaceFile::Excel(book) = &mut tab.doc else {
            return Err(io::Error::other(crate::tr("请选择工作表")));
        };
        let count = plan.apply(book)?;
        s.finish_grid_edit(i, self.sheet, self.range, true, w, c)?;
        Ok(count)
    }
    fn confirm(
        self,
        plan: FormulaFill,
        s: &mut Workspace,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) {
        let range = self.range;
        if plan.changes() == 0 {
            s.status = ui_format!("{range} 无需填充", "No changes needed in {range}");
            return;
        }
        let description = ui_format!(
            "{range} · 将修改 {} 格，其中覆盖已有内容 {} 格，跳过隐藏的 {} 格。可整步撤销。",
            "{range} · Change {} cells, replacing {} nonempty cells and skipping {} hidden cells. Undo in one step.",
            plan.changes(),
            plan.overwritten(),
            plan.hidden()
        );
        let dialog = s
            .message_dialog
            .clone()
            .set_title(crate::tr("向下填充公式…"))
            .set_description(description)
            .set_buttons(MessageButtons::OkCancel)
            .show();
        s.status.clear();
        dialogs::run_in(w, c, dialog, move |s, choice, w, c| {
            if choice != MessageDialogResult::Ok {
                return;
            }
            s.status = match self.apply(plan, s, w, c) {
                Ok(count) => {
                    ui_format!("已向下填充 {count} 个公式", "Filled {count} formulas down")
                }
                Err(err) => err.to_string(),
            };
            c.notify();
        });
    }
}

impl Workspace {
    pub(super) fn fill_down(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        let tab = &mut self.tabs[index];
        if tab
            .grid
            .as_mut()
            .is_some_and(|g| g.fill_request.take().is_some())
        {
            self.status = crate::tr("已取消填充").into();
            c.notify();
            return;
        }
        let result = (|| -> io::Result<_> {
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&tab.doc, &tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            let range = grid
                .range
                .ok_or_else(|| io::Error::other(crate::tr("请选择单元格或区域")))?;
            Ok((book.fill_request(grid.sheet, range)?, range, grid.sheet))
        })();
        let (request, range, sheet) = match result {
            Ok(v) => v,
            Err(err) => {
                self.status = err.to_string();
                c.notify();
                return;
            }
        };
        let doc = tab.document_id();
        let revision = tab.local_edits;
        let owner = Arc::new(());
        let token = Arc::downgrade(&owner);
        tab.grid.as_mut().unwrap().fill_request = Some(owner);
        let task = c.background_executor().spawn(async move {
            static FILLS: async_lock::Semaphore = async_lock::Semaphore::new(1);
            let _permit = FILLS.acquire().await;
            let result = request.prepare(|| token.strong_count() == 0);
            (token, result)
        });
        self.status = crate::tr("正在检查填充范围…").into();
        c.notify();
        let target = Target {
            doc,
            revision,
            sheet,
            range,
        };
        c.spawn_in(w, async move |view, c| {
            let (token, result) = task.await;
            let _ = view.update_in(c, |s, w, c| {
                if token.strong_count() == 0 {
                    return;
                }
                let Some(tab) = s.tabs.iter_mut().find(|t| t.document_id() == doc) else {
                    return;
                };
                let Some(grid) = tab.grid.as_mut() else {
                    return;
                };
                grid.fill_request = None;
                match target.current(s, c).and(result) {
                    Ok(plan) => target.confirm(plan, s, w, c),
                    Err(err) => s.status = err.to_string(),
                }
                c.notify();
            });
        })
        .detach();
    }
}
