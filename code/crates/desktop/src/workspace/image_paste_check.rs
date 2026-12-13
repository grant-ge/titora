//! Native clipboard acceptance, enabled explicitly on an unoccupied clipboard.
use super::*;
use std::time::Instant;
use titora_core::{Document, PreviewImages};

const ORIGINAL: &str = "替换这段说明";
const MARKUP: &str = "![图片](附件/图片-2.png)";
const PNG: &[u8] = include_bytes!("../../../core/tests/fixtures/registration.png");

pub(crate) struct ImagePasteCheck {
    pub(crate) directory: PathBuf,
    step: usize,
    started: Instant,
    clipboard: Option<i64>,
}

impl ImagePasteCheck {
    pub(crate) fn prepare(directory: PathBuf, initial: &mut Vec<PathBuf>) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let folder = directory.join("客户 报价 #1");
        fs::create_dir(&folder)?;
        fs::create_dir(folder.join("附件"))?;
        fs::write(folder.join("附件/图片.png"), b"existing customer file")?;
        let path = folder.join("交付说明.md");
        fs::write(&path, ORIGINAL)?;
        initial.push(path);
        Ok(Self {
            directory,
            step: 0,
            started: Instant::now(),
            clipboard: None,
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        Workspace::after_text_save_frame(view, w, move |view, w, c| {
            let result = self.advance(&view, w, c);
            match result {
                Ok(true) => self.run(view, w),
                done => {
                    if let Some(id) = self.clipboard {
                        clipboard_check::clear_if_owned(id);
                    }
                    let report = done
                        .map(|_| "OK\n".to_owned())
                        .unwrap_or_else(|e| format!("第 {} 步失败 · {e}\n", self.step));
                    if let Err(e) = fs::write(self.directory.join("image-paste.txt"), report) {
                        eprintln!("{e}");
                    }
                    c.quit();
                }
            }
        });
    }

    fn advance(
        &mut self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        let ws = view.read(c);
        if self.started.elapsed() > Duration::from_secs(25) {
            return Err(io::Error::other(format!(
                "等待图片粘贴超时 · {}",
                ws.status
            )));
        }
        let Some(tab) = ws.active.and_then(|i| ws.tabs.get(i)) else {
            return Ok(true);
        };
        let input = tab.editor.read(c);
        let key = |s: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(s).unwrap(), c);
        };
        match self.step {
            0 => {
                if !input.focus_handle(c).is_focused(w) {
                    return Ok(true);
                }
                if !clipboard_check::empty() {
                    return Err(io::Error::other("此专项需要空的系统剪贴板"));
                }
                c.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                    ImageFormat::Png,
                    PNG.to_vec(),
                )));
                self.clipboard = Some(clipboard_check::revision());
                key("secondary-a", w, c);
            }
            1 => {
                if self.clipboard != Some(clipboard_check::revision())
                    || input.source_selection() != (0..ORIGINAL.len())
                {
                    return Err(io::Error::other("剪贴板已变化或正文选区不匹配"));
                }
                key("secondary-v", w, c);
            }
            2 => {
                if input.value().as_str() != MARKUP {
                    return Ok(true);
                }
                if !ws.status.contains("附件/图片-2.png") {
                    return Err(io::Error::other("缺少附件位置提示"));
                }
                key("secondary-z", w, c);
            }
            3 => {
                if input.value().as_str() != ORIGINAL
                    || input.source_selection() != (0..ORIGINAL.len())
                {
                    return Err(io::Error::other("撤销未恢复正文和选区"));
                }
                key(
                    if cfg!(windows) {
                        "ctrl-y"
                    } else {
                        "cmd-shift-z"
                    },
                    w,
                    c,
                );
            }
            4 => {
                if input.value().as_str() != MARKUP {
                    return Err(io::Error::other("重做未恢复图片引用"));
                }
                key("secondary-s", w, c);
            }
            _ => {
                let path = tab.doc.path();
                if fs::read_to_string(path)? != MARKUP {
                    return Ok(true);
                }
                // Only move the isolated acceptance fixture. Reopen with a fresh document.
                let moved = self.directory.join("迁移 后 #2");
                fs::rename(path.parent().unwrap(), &moved)?;
                let (doc, text) = Document::open(&moved.join("交付说明.md"))?;
                let resources = PreviewImages::prepare(doc.path(), &text)?;
                if resources.file_for("附件/图片-2.png")
                    != Some(moved.join("附件/图片-2.png").as_path())
                    || !resources.issues.is_empty()
                {
                    return Err(io::Error::other("移动后预览未找到相对图片"));
                }
                doc.export_docx(&text, &moved.join("交付.docx"), Default::default())?;
                doc.export_markdown_pdf(
                    &text,
                    &moved.join("交付.pdf"),
                    Default::default(),
                    || false,
                )?;
                return Ok(false);
            }
        }
        self.step += 1;
        Ok(true)
    }
}
