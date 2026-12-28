//! Form filling is a copy-only transaction, separate from the annotation log.
use super::*;
#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn titora_form_page(
        reader: *mut c_void,
        page: usize,
        json: *const u8,
        size: usize,
    ) -> *const c_void;
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct PdfField {
    pub name: String,
    pub kind: String,
    pub page: usize,
    pub option: String,
    pub value: String,
    pub locked: bool,
    pub required: bool,
}
fn unsupported() -> io::Error {
    io::Error::other(crate::i18n::tr(
        "没有可填写字段，或此 PDF 表单暂不支持安全另存",
    ))
}
fn check(cancel: &impl Fn() -> bool) -> io::Result<()> {
    if cancel() {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}
#[cfg(target_os = "macos")]
fn scan(
    reader: &Reader,
    pages: usize,
    values: Option<&[PdfField]>,
    cancel: &impl Fn() -> bool,
) -> io::Result<Vec<PdfField>> {
    let mut fields = Vec::new();
    for page in 1..=pages {
        check(cancel)?;
        let json = if let Some(values) = values {
            let entries = values
                .iter()
                .filter(|v| v.page == page)
                .map(|v| &v.value)
                .collect::<Vec<_>>();
            if entries.is_empty() {
                continue;
            }
            serde_json::to_vec(&entries)?
        } else {
            Vec::new()
        };
        let bytes = take_bytes(unsafe {
            titora_form_page(reader.0.as_ptr(), page - 1, json.as_ptr(), json.len())
        })
        .map_err(|_| unsupported())?;
        fields.extend(serde_json::from_slice::<Vec<PdfField>>(&bytes)?);
        if fields.len() > 64 {
            return Err(unsupported());
        }
    }
    if fields.is_empty() {
        return Err(unsupported());
    }
    Ok(fields)
}
fn validate(fields: &[PdfField]) -> io::Result<()> {
    for f in fields {
        let group = || fields.iter().filter(|g| g.name == f.name);
        if f.value.len() > 4096
            || f.value.chars().any(char::is_control)
            || group().any(|g| g.kind != f.kind || (f.kind != "radio" && g.value != f.value))
            || match &*f.kind {
                "text" => f.required && f.value.trim().is_empty(),
                "check" => !matches!(f.value.as_str(), "1" | "0") || (f.required && f.value != "1"),
                "radio" => {
                    let count = group().filter(|g| g.value == "1").count();
                    !matches!(f.value.as_str(), "1" | "0")
                        || count > 1
                        || (f.required && count == 0)
                }
                _ => true,
            }
        {
            return Err(io::Error::other(crate::ui_format!(
                "请检查必填项、同名字段和格式 · {}",
                "Check required, linked and valid fields · {}",
                f.name
            )));
        }
    }
    Ok(())
}
#[cfg(target_os = "macos")]
impl PdfDocument {
    pub fn form_fields(&self, cancel: impl Fn() -> bool) -> io::Result<Vec<PdfField>> {
        check(&cancel)?;
        if !self.annotatable || !self.copyable || self.pages > 500 {
            return Err(unsupported());
        }
        let reader = self.ordered_reader(&cancel)?;
        scan(&reader, self.pages, None, &cancel)
    }
    pub fn export_filled_form(
        &self,
        path: &Path,
        fields: &[PdfField],
        cancel: impl Fn() -> bool,
    ) -> io::Result<()> {
        check(&cancel)?;
        if !self.annotatable || !self.copyable || self.pages > 500 || fields.len() > 64 {
            return Err(unsupported());
        }
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
        {
            return Err(io::Error::other(crate::i18n::tr("请使用 .pdf 扩展名")));
        }
        validate(fields)?;
        let reader = self.ordered_reader(&cancel)?;
        let mut originals = scan(&reader, self.pages, None, &cancel)?;
        for (source, target) in originals.iter_mut().zip(fields) {
            if !source.locked {
                source.value.clone_from(&target.value)
            }
        }
        if originals != fields {
            return Err(unsupported());
        }
        scan(&reader, self.pages, Some(fields), &cancel)?;
        let path = std::path::absolute(path)?;
        let staged =
            NamedTempFile::new_in(path.parent().ok_or_else(unsupported)?)?.into_temp_path();
        reader.write_for_delivery(&staged, &cancel)?;
        check(&cancel)?;
        let (reopened, count, _) = Reader::open(&staged)?;
        if count != self.pages
            || reader.outline()? != reopened.outline()?
            || scan(&reopened, count, None, &cancel)? != fields
        {
            return Err(io::Error::other(crate::i18n::tr(
                "表单重开校验未通过，未生成副本",
            )));
        }
        for i in 0..count {
            check(&cancel)?;
            reader.verify_page(&reopened, i)?
        }
        fs::File::open(&staged)?.sync_all()?;
        check(&cancel)?;
        staged.persist_noclobber(path)?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
#[path = "linux_form.rs"]
mod linux;
