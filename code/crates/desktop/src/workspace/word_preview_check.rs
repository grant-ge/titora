//! Exercise the preview's actual GPUI paint calls on a disposable illustrated contract.
use super::word_preview_images::PictureView;
use super::{performance_check::peak_rss, word_alignment::ClauseChange, *};
use gpui::EntityInputHandler;
use serde_json::{Value, json};
use std::{cell::RefCell, time::Instant};

struct Painted {
    view: PictureView,
    paragraph: usize,
    occurrence: usize,
    bounds: Bounds<Pixels>,
    image: Arc<RenderImage>,
}
#[derive(Default)]
struct Trace(RefCell<Vec<Painted>>);
impl Global for Trace {}
pub(super) fn painted(
    c: &App,
    view: PictureView,
    paragraph: usize,
    occurrence: usize,
    bounds: Bounds<Pixels>,
    image: &Arc<RenderImage>,
) {
    if let Some(trace) = c.try_global::<Trace>() {
        trace.0.borrow_mut().push(Painted {
            view,
            paragraph,
            occurrence,
            bounds,
            image: image.clone(),
        });
    }
}

pub(crate) struct WordPreviewCheck {
    pub(crate) directory: PathBuf,
    reopen: bool,
}
impl WordPreviewCheck {
    pub(crate) fn prepare(directory: PathBuf, source: PathBuf, reopen: bool) -> io::Result<Self> {
        if reopen {
            if !directory.join("pictures.json").is_file()
                || !directory.join("working.docx").is_file()
            {
                return Err(io::Error::other("缺少首次图片预览验收记录"));
            }
        } else {
            fs::create_dir(&directory)?;
            fs::copy(source, directory.join("working.docx"))?;
            fs::write(
                directory.join("replacement.jpg"),
                include_bytes!("../../../core/tests/fixtures/replacement-mark.jpg"),
            )?;
        }
        Ok(Self {
            directory: directory.canonicalize()?,
            reopen,
        })
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &Window, c: &mut App) {
        c.set_global(Trace::default());
        let window = w.window_handle();
        c.spawn(async move |c| {
            let result = self
                .exercise(view, window, c)
                .await
                .unwrap_or_else(|e| json!({"error": e.to_string()}));
            let path = self.directory.join(if self.reopen {
                "reopen.json"
            } else {
                "pictures.json"
            });
            if let Err(e) = fs::write(path, result.to_string()) {
                eprintln!("{e}");
            }
            let _ = c.update(|c| c.quit());
        })
        .detach();
    }

    async fn exercise(
        &self,
        view: Entity<Workspace>,
        window: AnyWindowHandle,
        c: &mut AsyncApp,
    ) -> io::Result<Value> {
        let path = self.directory.join("working.docx");
        let (index, paragraph) = c
            .update_window(window, |_, w, c| {
                view.update(c, |ws, c| {
                    ws.open(path.clone(), w, c);
                    let index = ws.active.ok_or_else(|| io::Error::other("没有合同标签"))?;
                    let tab = &ws.tabs[index];
                    let WorkspaceFile::Word(doc) = &tab.doc else {
                        return Err(io::Error::other("不是合同"));
                    };
                    if doc.path() != path {
                        return Err(io::Error::other("工作副本未打开"));
                    }
                    let paragraph = doc
                        .paragraphs()
                        .iter()
                        .position(|p| p.inline_picture_count() == 2)
                        .ok_or_else(|| io::Error::other("样本须包含同段的两枚印章"))?;
                    if !ws.preview {
                        ws.toggle_preview(c);
                    }
                    ws.edit_paragraph(index, paragraph, w, c);
                    ws.tabs[index].scroll_to_word_paragraph(paragraph);
                    Ok((index, paragraph))
                })
            })
            .map_err(io::Error::other)??;

        let png = bgra(include_bytes!(
            "../../../core/tests/fixtures/registration.png"
        ))?;
        let jpg = bgra(include_bytes!(
            "../../../core/tests/fixtures/replacement-mark.jpg"
        ))?;
        let mut metrics = json!({"paragraph": paragraph, "steps": []});
        if paragraph > 256 {
            let started = Instant::now();
            loop {
                let photo = c.update_window(window, |_, w,c| -> io::Result<_> {
                    let tab = &view.read(c).tabs[index];
                    let WorkspaceFile::Word(doc) = &tab.doc else { unreachable!() };
                    let (_, width, height) = doc.paragraphs()[0].inline_picture(0)
                        .ok_or_else(|| io::Error::other("长合同首页缺少设备图片"))?;
                    tab.word_preview_scroll.as_ref().unwrap().reveal(1);
                    c.global::<Trace>().0.borrow_mut().clear();
                    w.refresh();
                    w.draw(c).clear();
                    let trace = c.global::<Trace>().0.borrow();
                    let Some(hit) = trace.iter().find(|hit| hit.view == PictureView::Preview && hit.paragraph == 0) else { return Ok(None); };
                    let viewport = view.read(c).tabs[index].word_preview_scroll.as_ref().unwrap().bounds();
                    let actual = hit.bounds;
                    if actual.left() < viewport.left() - px(1.) || actual.right() > viewport.right() + px(1.)
                        || (f32::from(actual.size.width) / f32::from(actual.size.height) - (width/height) as f32).abs() > 0.02 {
                        return Err(io::Error::other(format!("首页图片越界或变形 · {actual:?}, {viewport:?}")));
                    }
                    Ok(Some(json!({"original_width_px":width*4./3., "drawn_width_px":f32::from(actual.size.width),
                        "drawn_height_px":f32::from(actual.size.height),"viewport_width_px": f32::from(viewport.size.width),
                        "live_bitmaps": view.read(c).tabs[index].preview_images.live_bitmaps()})))
                }).map_err(io::Error::other)??;
                if let Some(photo) = photo {
                    metrics["first_photo"] = photo;
                    break;
                }
                if started.elapsed() > Duration::from_secs(15) {
                    return Err(io::Error::other("首页图片未绘制"));
                }
                c.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
        }
        let cache = view
            .update(c, |ws, _| ws.tabs[index].preview_images.clone())
            .map_err(io::Error::other)?;
        let mut stages = vec!["find", "open"];
        if !self.reopen {
            stages.extend([
                "before",
                "composition",
                "commit",
                "after",
                "replace",
                "undo",
                "redo",
                "save",
            ]);
        }
        for stage in stages {
            c.update_window(window, |_, w, c| {
                view.update(c, |ws, c| match stage {
                    "find" => {
                        ws.open_word_find(w, c);
                        ws.tabs[index]
                            .word_find
                            .as_ref()
                            .unwrap()
                            .query
                            .update(c, |f, c| f.set_value("验收方", w, c));
                        let tab = &ws.tabs[index];
                        tab.word_preview_scroll
                            .as_ref()
                            .unwrap()
                            .reveal(tab.word_row_index(paragraph).unwrap());
                    }
                    "open" => {
                        ws.close_word_find(w, c);
                        let tab = &ws.tabs[index];
                        tab.word_preview_scroll
                            .as_ref()
                            .unwrap()
                            .reveal(tab.word_row_index(paragraph).unwrap());
                    }
                    "before" => ws.tabs[index].editor.update(c, |field, c| {
                        field.replace_text_in_range(Some(3..4), "", w, c);
                        let len = field.value().encode_utf16().count();
                        field.replace_text_in_range(Some(0..len), "", w, c);
                        field.replace_and_mark_text_in_range(Some(3..4), "删", None, w, c);
                        field.replace_text_in_range(Some(0..0), "\u{fffc}", w, c);
                        field.replace_text_in_range(Some(3..3), "📦", w, c);
                    }),
                    "composition" => ws.tabs[index].editor.update(c, |field, c| {
                        field.replace_and_mark_text_in_range(Some(6..6), "核", None, w, c);
                    }),
                    "commit" => ws.tabs[index].editor.update(c, |field, c| {
                        field.replace_text_in_range(None, "已核", w, c);
                    }),
                    "after" => ws.tabs[index].editor.update(c, |field, c| {
                        let end = field.value().encode_utf16().count();
                        field.replace_text_in_range(Some(end..end), "签收", w, c);
                    }),
                    "replace" => ws.load_word_picture(
                        paragraph,
                        1,
                        self.directory.join("replacement.jpg"),
                        w,
                        c,
                    ),
                    "undo" => ws.change_clause(ClauseChange::Undo, w, c),
                    "redo" => ws.change_clause(ClauseChange::Redo, w, c),
                    "save" => ws.save(false, c),
                    _ => unreachable!(),
                })
            })
            .map_err(io::Error::other)?;
            let replaced = self.reopen || matches!(stage, "replace" | "redo" | "save");
            let start = Instant::now();
            loop {
                let result = c.update_window(window, |_, w, c| {
                    c.global::<Trace>().0.borrow_mut().clear();
                    w.refresh();
                    w.draw(c).clear();
                    let trace = c.global::<Trace>().0.borrow();
                    let picture = |n| trace.iter().find(|hit| hit.view == PictureView::Preview && hit.paragraph == paragraph && hit.occurrence == n);
                    let (Some(a),Some(b)) = (picture(0),picture(1)) else { return Ok(None); };
                    if a.image.as_bytes(0) != Some(png.as_slice()) || b.image.as_bytes(0) != Some(if replaced { jpg.as_slice() } else { png.as_slice() }) {
                        return Ok(None);
                    }
                    if Arc::ptr_eq(&a.image,&b.image) == replaced || a.bounds.right() >= b.bounds.left()
                        || a.bounds.top() != b.bounds.top() || a.bounds.size != size(px(24.),px(12.))
                        || a.bounds.size != b.bounds.size {
                        return Err(io::Error::other(format!("图片复用、次序或原图框尺寸不符 · {:?} {:?}",a.bounds,b.bounds)));
                    }
                    let input_view = if stage == "find" { PictureView::Editor } else { PictureView::Input };
                    let other = |n| trace.iter().find(|hit| hit.view == input_view && hit.paragraph == paragraph && hit.occurrence == n);
                    let (Some(left), Some(right)) = (other(0), other(1)) else { return Ok(None); };
                    if !Arc::ptr_eq(&a.image,&left.image) || !Arc::ptr_eq(&b.image,&right.image) { return Ok(None); }
                    let slots = [left.bounds, right.bounds];
                    if slots.iter().any(|bounds| bounds.size != size(px(24.), px(12.))) {return Err(io::Error::other(format!("印章原始图框在编辑栏中发生变化 {slots:?}")));}
                    if slots[0].right() >= slots[1].left() { return Err(io::Error::other("编辑栏内图片次序错误")); }
                    let first_x = a.bounds.left();
                    let second_x = b.bounds.left();
                    let preview_bounds = a.bounds;
                    drop(trace);
                    let tab = &view.read(c).tabs[index];
                    let field = tab.editor.clone();
                    if stage == "find" {
                        let Some(hit) = tab.word_find.as_ref().and_then(|f| f.current()) else { return Ok(None); };
                        let WorkspaceFile::Word(doc) = &tab.doc else { unreachable!() };
                        if hit.paragraph != paragraph || doc.text(paragraph).and_then(|t| t.get(hit.range.clone())) != Some("验收方") {
                            return Err(io::Error::other("图后查找命中错误"));
                        }
                    } else {
                        let value = field.read(c).value();
                        let expected = match stage {
                            "open" if !self.reopen => "交付方\u{fffc}验收方\u{fffc}",
                            "before" => "交付方📦\u{fffc}验收方\u{fffc}",
                            "composition" => "交付方📦\u{fffc}核验收方\u{fffc}",
                            "commit" => "交付方📦\u{fffc}已核验收方\u{fffc}",
                            _ => "交付方📦\u{fffc}已核验收方\u{fffc}签收",
                        };
                        if value.as_str() != expected {return Err(io::Error::other(format!("阶段 {stage} 文字不符 {value}")));}
                        if stage == "open" && value.get(field.read(c).source_selection()) != Some("验收方") {
                            return Err(io::Error::other("查找结果没有在编辑段落内选中"));
                        }
                        if stage == "composition" && field.read(c).committed_value().as_str() != "交付方📦\u{fffc}验收方\u{fffc}" {
                            return Err(io::Error::other("输入法组合文字提前提交"));
                        }
                        for ((offset,_), bounds) in value.match_indices('\u{fffc}').zip(slots) {
                            let rect = field.read(c).range_to_bounds(&(offset..offset+3))
                                .ok_or_else(|| io::Error::other("缺少图片光标范围"))?;
                            let native = field.update(c, |f,c| f.character_index_for_point(bounds.center(),w,c));
                            if !rect.contains(&bounds.center()) || native != Some(value[..offset].encode_utf16().count()) {
                                return Err(io::Error::other(format!("{stage} 图片与原生输入位置不符 {bounds:?}, {rect:?}, {native:?}")));
                            }
                        }
                    }
                    let ws = view.read(c);
                    if stage == "save" && (ws.tabs[index].dirty || ws.status.starts_with("保存失败")) {
                        return Err(io::Error::other(ws.status.clone()));
                    }
                    Ok(Some(json!({"stage":stage, "shared_bitmap":!replaced,
                        "first_x":f32::from(first_x), "second_x":f32::from(second_x), "editor_width":f32::from(slots[0].size.width),
                        "y":f32::from(preview_bounds.top()), "width":f32::from(preview_bounds.size.width), "height":f32::from(preview_bounds.size.height),
                        "live_bitmaps":ws.tabs[index].preview_images.live_bitmaps(), "peak_rss_bytes":peak_rss()?})))
                }).map_err(io::Error::other)??;
                if let Some(result) = result {
                    metrics["steps"].as_array_mut().unwrap().push(result);
                    break;
                }
                if start.elapsed() > Duration::from_secs(15) {
                    return Err(io::Error::other(format!("等待 {stage} 绘制预期像素超时")));
                }
                c.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
        }
        if paragraph > 256 {
            view.update(c, |ws, _| {
                let tab = &ws.tabs[index];
                let WorkspaceFile::Word(doc) = &tab.doc else {
                    unreachable!()
                };
                let first = doc
                    .paragraphs()
                    .windows(100)
                    .position(|group| group.iter().all(|p| p.inline_picture_count() == 0))
                    .ok_or_else(|| io::Error::other("样本须包含连续的无图片正文"))?;
                tab.word_preview_scroll
                    .as_ref()
                    .unwrap()
                    .reveal(tab.word_row_index(first + 25).unwrap());
                tab.scroll_to_word_paragraph(first + 25);
                Ok::<_, io::Error>(())
            })
            .map_err(io::Error::other)??;
            let held = released(&cache, window, c).await?;
            metrics["after_scroll_live_bitmaps"] = json!(held);
            if held > 0 {
                return Err(io::Error::other("离开图片所在区域后仍持有位图"));
            }
        }
        view.update(c, |ws, c| ws.toggle_preview(c))
            .map_err(io::Error::other)?;
        c.update_window(window, |_, w, c| {
            view.update(c, |ws, c| {
                ws.tabs[index].scroll_to_word_paragraph(paragraph);
                ws.split_source(w, c);
                ws.switch_group(true, w, c);
                ws.tabs[index].scroll_to_word_paragraph(paragraph);
            })
        })
        .map_err(io::Error::other)?;
        let started = Instant::now();
        loop {
            let painted = c
                .update_window(window, |_, w, c| {
                    c.global::<Trace>().0.borrow_mut().clear();
                    w.refresh();
                    w.draw(c).clear();
                    let tab = &view.read(c).tabs[index];
                    let shared_text = tab.source_peer.as_ref().is_some_and(|p| {
                        p.editor.read(c).value().as_str() == tab.editor.read(c).value().as_str()
                    });
                    let trace = c.global::<Trace>().0.borrow();
                    [0, 1].iter().all(|&n| {
                        let hits = trace
                            .iter()
                            .filter(|p| {
                                p.view == PictureView::Input
                                    && p.paragraph == paragraph
                                    && p.occurrence == n
                            })
                            .collect::<Vec<_>>();
                        hits.len() == 2
                            && hits[0].bounds.left() != hits[1].bounds.left()
                            && Arc::ptr_eq(&hits[0].image, &hits[1].image)
                    }) && shared_text
                })
                .map_err(io::Error::other)?;
            if painted {
                break;
            }
            if started.elapsed() > Duration::from_secs(15) {
                return Err(io::Error::other("双栏未显示同段的两枚印章"));
            }
            c.background_executor()
                .timer(Duration::from_millis(12))
                .await;
        }
        metrics["shared_editors"] = json!(2);
        if !self.reopen {
            let original = "交付方📦\u{fffc}已核验收方\u{fffc}签收";
            let justified = view
                .update(c, |ws, _| {
                    let WorkspaceFile::Word(doc) = &ws.tabs[index].doc else {
                        unreachable!()
                    };
                    doc.effective_alignment(paragraph).ok()
                        == Some(titora_core::WordAlignment::Justify)
                })
                .map_err(io::Error::other)?;
            let insertion = if justified {
                "分栏复核金额".repeat(16)
            } else {
                "复核".into()
            };
            let offset = if justified {
                original.find("验收方").unwrap()
            } else {
                original.len()
            };
            let mut changed = original.to_string();
            changed.insert_str(offset, &insertion);
            let index_utf16 = original[..offset].encode_utf16().count();
            c.update_window(window, |_, w, c| {
                view.read(c).tabs[index]
                    .editor
                    .clone()
                    .update(c, |field, c| {
                        field.replace_text_in_range(
                            Some(index_utf16..index_utf16),
                            &insertion,
                            w,
                            c,
                        )
                    });
            })
            .map_err(io::Error::other)?;
            for (step, expected) in [
                ("switch", changed.as_str()),
                ("undo", original),
                ("redo", changed.as_str()),
                ("undo", original),
            ] {
                c.update_window(window, |_, w, c| {
                    view.update(c, |ws, c| match step {
                        "switch" => ws.switch_group(false, w, c),
                        "undo" => ws.change_clause(ClauseChange::Undo, w, c),
                        "redo" => ws.change_clause(ClauseChange::Redo, w, c),
                        _ => unreachable!(),
                    });
                })
                .map_err(io::Error::other)?;
                let result = c
                    .update_window(window, |_, w, c| {
                        w.refresh();
                        w.draw(c).clear();
                        let tab = &view.read(c).tabs[index];
                        let WorkspaceFile::Word(doc) = &tab.doc else {
                            unreachable!()
                        };
                        doc.text(paragraph) == Some(expected)
                            && tab.editor.read(c).value().as_str() == expected
                            && tab
                                .source_peer
                                .as_ref()
                                .is_some_and(|p| p.editor.read(c).value().as_str() == expected)
                    })
                    .map_err(io::Error::other)?;
                if justified && step == "switch" {
                    let wrapped_rows = c
                        .update_window(window, |_, w, c| -> io::Result<_> {
                            c.global::<Trace>().0.borrow_mut().clear();
                            w.refresh();
                            w.draw(c).clear();
                            let field = view.read(c).tabs[index].editor.clone();
                            let offsets: Vec<_> =
                                changed.match_indices('\u{fffc}').map(|(i, _)| i).collect();
                            let rects = offsets
                                .iter()
                                .map(|&i| {
                                    field
                                        .read(c)
                                        .range_to_bounds(&(i..i + 3))
                                        .ok_or_else(|| io::Error::other("缺少自动换行后的图框"))
                                })
                                .collect::<io::Result<Vec<_>>>()?;
                            let trace = c.global::<Trace>().0.borrow();
                            for (n, rect) in rects.iter().enumerate() {
                                if !trace.iter().any(|h| {
                                    h.view == PictureView::Input
                                        && h.occurrence == n
                                        && h.paragraph == paragraph
                                        && rect.contains(&h.bounds.center())
                                }) {
                                    return Err(io::Error::other("换行后的图片与插入点范围不一致"));
                                }
                            }
                            drop(trace);
                            for (&i, rect) in offsets.iter().zip(&rects) {
                                let utf16 = field.update(c, |f, c| {
                                    f.character_index_for_point(rect.center(), w, c)
                                });
                                if utf16 != Some(changed[..i].encode_utf16().count()) {
                                    return Err(io::Error::other("两端对齐换行后图片命中错误"));
                                }
                            }
                            Ok((rects[1].top() - rects[0].top()) / rects[0].size.height)
                        })
                        .map_err(io::Error::other)??;
                    if wrapped_rows < 1. {
                        return Err(io::Error::other("未覆盖图片之间的自动换行"));
                    }
                    metrics["wrapped_row_distance"] = json!(wrapped_rows);
                }
                if !result {
                    return Err(io::Error::other(format!("含图段落跨栏 {step} 文字不同步")));
                }
            }
            view.update(c, |ws, c| ws.save(false, c))
                .map_err(io::Error::other)?;
            if view
                .update(c, |ws, _| ws.tabs[index].dirty)
                .map_err(io::Error::other)?
            {
                return Err(io::Error::other("双栏修改后保存失败"));
            }
            metrics["cross_pane_undo_redo"] = json!(true);
        }

        view.update(c, |ws, c| ws.close_active(c))
            .map_err(io::Error::other)?;
        let held = released(&cache, window, c).await?;
        if held > 0 {
            return Err(io::Error::other("关闭合同后仍持有图片"));
        }
        metrics["after_close_live_bitmaps"] = json!(held);
        Ok(metrics)
    }
}
async fn released(
    cache: &super::word_preview_images::Pictures,
    window: AnyWindowHandle,
    c: &mut AsyncApp,
) -> io::Result<usize> {
    for _ in 0..3 {
        c.update_window(window, |_, w, c| {
            c.global::<Trace>().0.borrow_mut().clear();
            w.refresh();
            w.draw(c).clear();
        })
        .map_err(io::Error::other)?;
        c.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
    Ok(cache.live_bitmaps())
}
fn bgra(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut bytes = image::load_from_memory(data)
        .map_err(io::Error::other)?
        .into_rgba8()
        .into_raw();
    for pixel in bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(bytes)
}
