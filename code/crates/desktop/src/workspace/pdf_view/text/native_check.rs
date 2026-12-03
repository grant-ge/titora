use super::*;

// Run against the packaged viewer with an isolated destination in lieu of a system file chooser.
impl PdfViewer {
    pub(in crate::workspace) fn verify_txt_step(
        &mut self,
        step: usize,
        dir: &Path,
        c: &mut Context<Self>,
    ) -> io::Result<bool> {
        let mixed = dir.join("报价与扫描件.txt");
        let scan = dir.join("仅扫描页.txt");
        match step {
            0 => {
                self.text.show_export = true;
                self.prepare_txt(2..=3, mixed, c);
            }
            1 | 3 => {
                if self.text.export_cancel.is_some() {
                    return Ok(false);
                }
                let Some((_, _, note)) = &self.text.pending else {
                    return Err(io::Error::other(format!(
                        "缺少 PDF 文字导出提示 · {}",
                        self.message
                    )));
                };
                if mixed.exists() || !note.contains("第 3 页没有可提取文字") {
                    return Err(io::Error::other(format!("核对页码有误或提前发布 · {note}")));
                }
                if step == 1 {
                    self.cancel_txt();
                    c.notify();
                } else {
                    fs::write(dir.join("缺页提示.txt"), note)?;
                    self.confirm_txt(c);
                }
            }
            2 => {
                if mixed.exists() {
                    return Err(io::Error::other("取消后仍生成了 TXT"));
                }
                self.prepare_txt(2..=3, mixed, c);
            }
            4 => {
                let output = fs::read_to_string(mixed)?;
                if !output.contains("215.00") || !output.ends_with("\n\x0c\n") {
                    return Err(io::Error::other("报价或扫描页的位置有误"));
                }
                self.prepare_txt(3..=3, scan, c);
            }
            5 => {
                if self.text.export_cancel.is_some() {
                    return Ok(false);
                }
                if scan.exists()
                    || self.text.pending.is_some()
                    || !self.message.contains("第 3 页没有可提取文字")
                {
                    return Err(io::Error::other("全扫描页的提示或交付文件错误"));
                }
                self.text.show_export = false;
                c.notify();
            }
            _ => unreachable!(),
        }
        Ok(true)
    }
}
