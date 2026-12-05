use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};
pub struct Picture {
    pub file: File,
    pub ext: &'static str,
    pub width: u32,
    pub height: u32,
}
impl Picture {
    pub fn open(path: &Path) -> io::Result<Self> {
        if !path.metadata()?.is_file() {
            return Err(io::Error::other(crate::i18n::tr("图片必须是普通文件")));
        }
        let mut r = BufReader::new(File::open(path)?);
        let mut sig = [0; 24];
        r.read_exact(&mut sig)?;
        let (ext, width, height) =
            if sig.starts_with(b"\x89PNG\r\n\x1a\n") && &sig[8..16] == b"\0\0\0\rIHDR" {
                (
                    "png",
                    u32::from_be_bytes(sig[16..20].try_into().unwrap()),
                    u32::from_be_bytes(sig[20..24].try_into().unwrap()),
                )
            } else if sig.starts_with(&[0xff, 0xd8]) {
                r.seek(SeekFrom::Start(2))?;
                let (w, h) = jpeg_size(&mut r)?;
                ("jpeg", w, h)
            } else {
                return Err(io::Error::other(crate::i18n::tr(
                    "仅支持本地 PNG 和 JPEG 图片",
                )));
            };
        if width == 0 || height == 0 {
            return Err(io::Error::other(crate::i18n::tr("图片尺寸无效")));
        }
        if ext == "png" {
            r.seek(SeekFrom::End(-12))?;
            let mut end = [0; 12];
            r.read_exact(&mut end)?;
            if &end != b"\0\0\0\0IEND\xae\x42\x60\x82" {
                return Err(io::Error::other(crate::i18n::tr("PNG 缺少结束块")));
            }
        }
        let mut file = r.into_inner();
        file.rewind()?;
        Ok(Self {
            file,
            ext,
            width,
            height,
        })
    }
}
fn jpeg_size(r: &mut BufReader<File>) -> io::Result<(u32, u32)> {
    loop {
        let mut marker = [0; 2];
        r.read_exact(&mut marker)?;
        if marker[0] != 0xff {
            break;
        }
        while marker[1] == 0xff {
            r.read_exact(&mut marker[1..])?;
        }
        match marker[1] {
            0xd9 | 0xda => break,
            0xd0..=0xd7 | 0x01 => continue,
            _ => {}
        }
        let mut len = [0; 2];
        r.read_exact(&mut len)?;
        let len = u16::from_be_bytes(len);
        if len < 2 {
            break;
        }
        if matches!(marker[1],0xc0..=0xc3|0xc5..=0xc7|0xc9..=0xcb|0xcd..=0xcf) {
            if len < 8 {
                break;
            }
            let mut frame = [0; 5];
            r.read_exact(&mut frame)?;
            return Ok((
                u16::from_be_bytes([frame[3], frame[4]]).into(),
                u16::from_be_bytes([frame[1], frame[2]]).into(),
            ));
        }
        r.seek_relative(i64::from(len) - 2)?;
    }
    Err(io::Error::other(crate::i18n::tr("无法读取 JPEG 尺寸")))
}
pub fn drawing(id: usize, rel: &str, alt: &str, cx: u64, cy: u64) -> String {
    format!(
        r#"<w:r><w:drawing><wp:inline><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{id}" name="Picture {id}" descr="{alt}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="Picture {id}" descr="{alt}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}
