use super::*;
use image::{ImageFormat as RasterFormat, ImageReader};
use std::io::{Cursor, Write};
use tempfile::NamedTempFile;

struct StagedImage {
    directory: PathBuf,
    file: NamedTempFile,
    extension: &'static str,
}

impl StagedImage {
    fn prepare(document: &Path, image: &gpui::Image) -> io::Result<Self> {
        let (format, extension) = match image.format {
            gpui::ImageFormat::Png => (RasterFormat::Png, "png"),
            gpui::ImageFormat::Jpeg => (RasterFormat::Jpeg, "jpg"),
            gpui::ImageFormat::Tiff => (RasterFormat::Tiff, "png"),
            gpui::ImageFormat::Bmp => (RasterFormat::Bmp, "png"),
            _ => {
                return Err(io::Error::other(crate::tr(
                    "请复制 PNG、JPEG、BMP 或 TIFF 图片",
                )));
            }
        };
        let reader = Cursor::new(&image.bytes);
        let pixels = if format == RasterFormat::Bmp && !image.bytes.starts_with(b"BM") {
            image::codecs::bmp::BmpDecoder::new_without_file_header(reader).and_then(|decoder| {
                use image::ImageDecoder;
                let mut limits = image::Limits::default();
                limits.reserve(decoder.total_bytes())?;
                image::DynamicImage::from_decoder(decoder)
            })
        } else {
            ImageReader::with_format(reader, format).decode()
        }
        .map_err(|e| {
            io::Error::other(ui_format!(
                "剪贴板图片无法读取：{e}",
                "Could not read clipboard image: {e}"
            ))
        })?;
        let parent = document
            .parent()
            .ok_or_else(|| io::Error::other(crate::tr("文档缺少父目录")))?;
        let directory = parent.join("附件");
        match fs::create_dir(&directory) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        if !fs::symlink_metadata(&directory)?.is_dir() || directory.canonicalize()? != directory {
            return Err(io::Error::other(crate::tr(
                "请将文档同级的“附件”留作本地文件夹",
            )));
        }
        let mut file = NamedTempFile::new_in(&directory)?;
        if matches!(format, RasterFormat::Png | RasterFormat::Jpeg) {
            file.write_all(&image.bytes)?;
        } else {
            pixels
                .write_to(file.as_file_mut(), RasterFormat::Png)
                .map_err(io::Error::other)?;
        }
        file.as_file().sync_all()?;
        Ok(Self {
            directory,
            file,
            extension,
        })
    }

    fn publish(self) -> io::Result<String> {
        let mut file = self.file;
        for number in 1..=u32::MAX {
            let name = if number == 1 {
                format!("图片.{}", self.extension)
            } else {
                format!("图片-{number}.{}", self.extension)
            };
            match file.persist_noclobber(self.directory.join(&name)) {
                Ok(_) => return Ok(format!("附件/{name}")),
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => file = e.file,
                Err(e) => return Err(e.error),
            }
        }
        Err(io::Error::other(crate::tr(
            "附件目录中没有可用的图片文件名",
        )))
    }
}

impl Workspace {
    pub(super) fn paste_markdown_image(
        &mut self,
        editor: Entity<InputState>,
        image: Arc<gpui::Image>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else {
            return;
        };
        if !matches!(tab.doc, WorkspaceFile::Markdown(_)) || tab.editor != editor {
            return;
        }
        let input = editor.read(c);
        if input.is_composing() {
            self.status = crate::tr("请先确认输入法中的文字，再粘贴图片").into();
            c.notify();
            return;
        }
        let selection = input.source_selection();
        let revision = tab.local_edits;
        let document = tab.doc.path().to_owned();
        let path = document.clone();
        let work = c
            .background_executor()
            .spawn(async move { StagedImage::prepare(&path, &image) });
        self.status = crate::tr("正在准备图片到文档同级的“附件”目录…").into();
        c.notify();
        c.spawn_in(w, async move |view, c| {
            let staged = work.await;
            let _ = view.update_in(c, |s, w, c| {
                let current = s.active.and_then(|i| s.tabs.get(i));
                if !current.is_some_and(|t| {
                    t.editor == editor && t.doc.path() == document && t.local_edits == revision
                }) || !editor.read(c).focus_handle(c).is_focused(w)
                    || editor.read(c).is_composing()
                    || editor.read(c).source_selection() != selection
                {
                    s.status = crate::tr("编辑位置已变化，请在目标位置重新粘贴图片").into();
                } else {
                    s.status = match staged.and_then(StagedImage::publish) {
                        Ok(relative) => {
                            let markup = format!("![图片]({relative})");
                            let end = markup.len();
                            if editor.update(c, |input, c| {
                                input.apply_source_edit(selection, &markup, end..end, w, c)
                            }) {
                                ui_format!("图片已存入 {relative}", "Image saved to {relative}")
                            } else {
                                ui_format!(
                                    "图片已存入 {relative}，请在正文中插入引用",
                                    "Image saved to {relative}. Insert a reference in the document."
                                )
                            }
                        }
                        Err(error) => {
                            ui_format!("粘贴图片失败：{error}", "Could not paste image: {error}")
                        }
                    };
                }
                c.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Cursor, RasterFormat, StagedImage, fs};

    const PNG: &[u8] = include_bytes!("../../../core/tests/fixtures/registration.png");
    const JPEG: &[u8] = include_bytes!("../../../core/tests/fixtures/registration.jpg");

    #[test]
    fn publish_preserves_originals_and_handles_competing_pastes() {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().canonicalize().unwrap().join("合同 #1.md");
        let img = gpui::Image::from_bytes(gpui::ImageFormat::Jpeg, JPEG.to_vec());
        let first = StagedImage::prepare(&doc, &img).unwrap();
        let second = StagedImage::prepare(&doc, &img).unwrap();
        fs::write(first.directory.join("图片.jpg"), b"original").unwrap();
        let names = [second.publish().unwrap(), first.publish().unwrap()];
        assert_eq!(names, ["附件/图片-2.jpg", "附件/图片-3.jpg"]);
        for name in names {
            assert_eq!(fs::read(dir.path().join(name)).unwrap(), JPEG);
        }
        assert_eq!(
            fs::read(dir.path().join("附件/图片.jpg")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn clipboard_bitmaps_keep_their_pixels_when_converted_to_png() {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().canonicalize().unwrap().join("原件.md");
        let pixels = image::load_from_memory(PNG).unwrap();
        for (format, clipboard) in [
            (RasterFormat::Tiff, gpui::ImageFormat::Tiff),
            (RasterFormat::Bmp, gpui::ImageFormat::Bmp),
        ] {
            let mut encoded = Cursor::new(Vec::new());
            pixels.write_to(&mut encoded, format).unwrap();
            let img = gpui::Image::from_bytes(clipboard, encoded.into_inner());
            let name = StagedImage::prepare(&doc, &img).unwrap().publish().unwrap();
            let data = fs::read(dir.path().join(name)).unwrap();
            assert_eq!(image::guess_format(&data).unwrap(), RasterFormat::Png);
            assert_eq!(
                image::load_from_memory(&data).unwrap().to_rgba8(),
                pixels.to_rgba8()
            );
        }
    }

    #[test]
    fn packed_windows_bitmaps_decode_without_a_bmp_file_header() {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().canonicalize().unwrap().join("截图.md");
        for header in [40_u32, 124] {
            let mut dib = vec![0; header as usize];
            dib[0..4].copy_from_slice(&header.to_le_bytes());
            dib[4..8].copy_from_slice(&1_i32.to_le_bytes());
            dib[8..12].copy_from_slice(&1_i32.to_le_bytes());
            dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
            dib[14..16].copy_from_slice(&24_u16.to_le_bytes());
            dib.extend_from_slice(&[3, 2, 1, 0]); // One BGR pixel, padded to four bytes.
            let img = gpui::Image::from_bytes(gpui::ImageFormat::Bmp, dib);
            let path = StagedImage::prepare(&doc, &img).unwrap().publish().unwrap();
            let png = image::open(dir.path().join(path)).unwrap().to_rgba8();
            assert_eq!(png.get_pixel(0, 0).0, [1, 2, 3, 255]);
        }
    }

    #[test]
    fn invalid_image_and_cancelled_stage_never_publish_an_attachment() {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().canonicalize().unwrap().join("原件.md");
        let invalid = gpui::Image::from_bytes(gpui::ImageFormat::Png, b"invalid".to_vec());
        assert!(StagedImage::prepare(&doc, &invalid).is_err());
        assert!(!dir.path().join("附件").exists());
        drop(
            StagedImage::prepare(
                &doc,
                &gpui::Image::from_bytes(gpui::ImageFormat::Png, PNG.to_vec()),
            )
            .unwrap(),
        );
        assert_eq!(fs::read_dir(dir.path().join("附件")).unwrap().count(), 0);
    }
}
