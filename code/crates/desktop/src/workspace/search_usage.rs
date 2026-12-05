use gpui::{prelude::*, *};
use gpui_component::ActiveTheme;
use std::{sync::Arc, time::Duration};
use titora_core::{FileIndex, IndexUsage, preferences::SearchExclusions};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Sample {
    pub(super) catalog: IndexUsage,
    pub(super) markdown_cache: (usize, usize),
    pub(super) temporary_bytes: Result<u64, String>,
}

pub(super) struct SearchUsage {
    index: Arc<FileIndex>,
    excluded: SearchExclusions,
    pub(super) sample: Option<Sample>,
    _refresh: Task<()>,
}

impl SearchUsage {
    pub(super) fn matches(
        &self,
        index: &Arc<FileIndex>,
        excluded: Option<&SearchExclusions>,
    ) -> bool {
        Arc::ptr_eq(index, &self.index)
            && match excluded {
                Some(scope) => scope == &self.excluded,
                None => self.excluded.directories().is_empty(),
            }
    }

    pub(super) fn new(
        index: Arc<FileIndex>,
        excluded: SearchExclusions,
        c: &mut Context<Self>,
    ) -> Self {
        let worker = index.clone();
        let scope = Arc::new(excluded.clone());
        let refresh = c.spawn(async move |view, c| {
            let mut previous: Option<IndexUsage> = None;
            loop {
                let index = worker.clone();
                let scope = scope.clone();
                let sample = c
                    .background_executor()
                    .spawn(async move {
                        let catalog = previous
                            .filter(|s| s.revision == index.revision())
                            .unwrap_or_else(|| index.usage(&scope));
                        Sample {
                            catalog,
                            markdown_cache: index.markdown_cache_usage(),
                            temporary_bytes: index
                                .search_snapshot_bytes()
                                .map_err(|e| e.to_string()),
                        }
                    })
                    .await;
                previous = Some(sample.catalog);
                if view
                    .update(c, |view, c| {
                        if view.sample.as_ref() != Some(&sample) {
                            view.sample = Some(sample);
                            c.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                c.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
            }
        });
        Self {
            index,
            excluded,
            sample: None,
            _refresh: refresh,
        }
    }
}

pub(super) fn byte_label(value: u64) -> String {
    for (unit, bytes) in [("GiB", 1u64 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)] {
        if value >= bytes {
            return format!("{:.1} {unit}", value as f64 / bytes as f64);
        }
    }
    format!("{value} B")
}

impl Render for SearchUsage {
    fn render(&mut self, w: &mut Window, c: &mut Context<Self>) -> impl IntoElement {
        let size = crate::settings::control_size(c);
        let stacked = w.viewport_size().width < px(550.);
        let mut panel = div()
            .border_t_1()
            .border_color(c.theme().border)
            .mt_2()
            .pt_2()
            .flex()
            .flex_col()
            .gap_1()
            .text_size(px(size))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::tr("当前工作区的索引占用")),
            );
        let Some(sample) = self.sample.as_ref() else {
            return panel.child(crate::tr("正在统计…"));
        };
        let stats = sample.catalog;
        let mut catalog = ui_format!(
            "{} 个文件 · {} 个目录",
            "{} files · {} folders",
            stats.files,
            stats.directories
        );
        if !stats.finished {
            catalog.push_str(crate::tr(" · 扫描中"));
        }
        if stats.skipped > 0 {
            catalog.push_str(&ui_format!(" · 跳过 {} 项", " · {} skipped", stats.skipped));
        }
        for (label, value) in [
            (crate::tr("文件名索引"), catalog),
            (
                crate::tr("正文搜索范围"),
                ui_format!("{} 份候选文档", "{} candidate documents", stats.candidates),
            ),
            (
                crate::tr("索引内存估算"),
                byte_label(stats.estimated_catalog_bytes as u64),
            ),
            (
                crate::tr("Markdown 搜索缓存"),
                ui_format!(
                    "{} 个文件版本 · 约 {}",
                    "{} file versions · about {}",
                    sample.markdown_cache.0,
                    byte_label(sample.markdown_cache.1 as u64)
                ),
            ),
            (
                crate::tr("正文持久索引"),
                crate::tr("0 B · 正文按需读取").into(),
            ),
            (
                crate::tr("搜索临时快照"),
                match &sample.temporary_bytes {
                    Ok(bytes) => byte_label(*bytes),
                    Err(error) => ui_format!("读取失败 · {error}", "Read failed · {error}"),
                },
            ),
        ] {
            panel = panel.child(
                div()
                    .min_h(px(28.))
                    .flex()
                    .when(stacked, |row| row.flex_col().py_1())
                    .when(!stacked, |row| row.items_center())
                    .gap_2()
                    .child(div().w(px(126.)).flex_shrink_0().child(label))
                    .child(value),
            );
        }
        panel.child(div().text_size(px(size - 1.)).text_color(c.theme().muted_foreground)
            .child(crate::tr("文件名索引估算包括目录项、路径和检索键。Markdown 搜索缓存仅保存在内存中。临时快照按文件长度合计，读取 Word、Excel 或 PDF 时使用。")))
    }
}
