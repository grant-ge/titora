//! Startup switches only affect new actions. Recovery, undo, readers and
//! calculation are deliberately independent of the desktop rollout.
use std::sync::LazyLock;

pub(super) struct Office {
    pub word_ribbon: bool,
    pub sheet_ribbon: bool,
    pub csv: bool,
    pub batch_csv: bool,
    pub fill: bool,
    pub review: bool,
    pub resolve: bool,
    pub compare: bool,
    pub format: bool,
    pub thumbnails: bool,
    pub ranges: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub ocr: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub forms: bool,
    pub amounts: bool,
}

pub(super) static OFFICE: LazyLock<Office> =
    LazyLock::new(|| Office::parse(&std::env::var("TITORA_DISABLE_OFFICE").unwrap_or_default()));

impl Office {
    fn parse(disabled: &str) -> Self {
        let enabled = |name| {
            !disabled
                .split(',')
                .map(str::trim)
                .any(|v| v == "all" || v == name)
        };
        Self {
            word_ribbon: enabled("word-ribbon"),
            sheet_ribbon: enabled("sheet-ribbon"),
            csv: enabled("csv"),
            batch_csv: enabled("batch-csv"),
            fill: enabled("fill"),
            review: enabled("review"),
            resolve: enabled("resolve"),
            compare: enabled("compare"),
            format: enabled("format"),
            thumbnails: enabled("thumbnails"),
            ranges: enabled("ranges"),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            ocr: enabled("ocr"),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            forms: enabled("forms"),
            amounts: enabled("amounts"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Office;

    #[test]
    fn selective_rollback_preserves_independent_commands() {
        let a = Office::parse("batch-csv, resolve,format, ranges");
        assert!(a.csv && a.fill && a.review && a.compare && a.thumbnails && a.amounts);
        assert!(!a.batch_csv && !a.resolve && !a.format && !a.ranges);
        let b = Office::parse("all");
        assert!(!b.sheet_ribbon && !b.word_ribbon);
        let c = Office::parse("word-ribbon");
        assert!(c.sheet_ribbon && !c.word_ribbon && c.review && c.fill);
        assert!(!b.csv && !b.fill && !b.review && !b.thumbnails && !b.amounts && !b.compare);
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        assert!(a.ocr && a.forms && !b.ocr && !b.forms);
    }
}
