//! Translate application-owned messages. Document text and paths are never looked up.
use crate::preferences::Language;
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);
pub fn set_language(language: Language) {
    ENGLISH.store(language == Language::English, Ordering::Relaxed);
}
pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}
pub fn tr(source: &str) -> &str {
    if !english() {
        return source;
    }
    match source {
        "没有可填写字段，或此 PDF 表单暂不支持安全另存" => {
            "No fields or unsupported PDF form"
        }
        "表单重开校验未通过，未生成副本" => {
            "Form verification failed. No copy created."
        }
        "填表…" => "Fill form…",
        "另存表单副本…" => "Save filled copy…",
        "识别本页" => "Recognize page",
        "识别无文字页" => "Recognize image-only pages",
        "清除识别结果" => "Clear OCR results",
        "取消识别" => "Cancel OCR",
        "本地文字识别失败" => "Local OCR failed",
        " · 未完成" => " · incomplete",
        "修订内容过多，请缩小文档后再审阅" => {
            "Too many revisions. Review a smaller document."
        }
        "文字格式或修订" => "Text formatting or revisions",
        "此操作仅支持单段普通文字或一组简单修订" => {
            "Select plain text in one paragraph or one simple revision group"
        }
        "超出局部排版或修订处理上限" => {
            "Document or edit count exceeds the inline editing limit"
        }
        "审阅修订" => "Review revisions",
        "正文过长，无法比较" => "Body text exceeds the comparison limit",
        "比较双栏正文" => "Compare pane text",
        "正在读取文字修订…" => "Reading text revisions…",
        "没有找到正文中的文字增删" => "No body text insertions or deletions found",
        "审阅内容已过期，请重新打开" => "Review is out of date. Reopen it.",
        "仅列出正文文字增删" => "Body text insertions and deletions only",
        "所有作者" => "All authors",
        "未署名" => "Unknown author",
        "请选择至少两行，首行为公式" => {
            "Select at least two rows, starting with formulas"
        }
        "请选择可编辑的工作表" => "Select an editable worksheet",
        "没有可填充的可见单元格" => "No visible cells to fill",
        "填充范围过大，请分区操作" => "Fill range too large. Select a smaller area.",
        "工作表已变化，请重新填充" => "Worksheet changed. Try filling again.",
        "不能填充隐藏的首行、合并区域、受保护或组合公式工作表" => {
            "Cannot fill a hidden source row, merged cells, protected sheets or grouped formulas"
        }
        "向下填充公式…" => "Fill formulas down…",
        "正在检查填充范围…" => "Checking fill range…",
        "取消填充" => "Cancel fill",
        "已取消填充" => "Fill cancelled",
        "表格或导出范围已变，请重新预览" => {
            "Worksheet or export scope changed. Preview again."
        }
        "正在检查 CSV 导出范围…" => "Checking CSV export scope…",
        "预览并导出…" => "Preview and export…",
        "CSV 范围过大，请缩小选区" => "CSV range too large. Select a smaller area.",
        "没有可导出的可见数据" => "No visible data to export",
        "仅可见行列" => "Visible rows and columns",
        "选区内可见行列" => "Visible cells in selection",
        "仅导出可见行列" => "Export visible rows and columns",
        "导出整表" => "Export entire sheet",
        " · 只读" => " · Read-only",
        " · 扫描中" => " · scanning",
        "0 B · 正文按需读取" => "0 B · Text is read on demand",
        "1.5 倍" => "1.5×",
        "1.75 倍" => "1.75×",
        "2 倍" => "2×",
        "A4 · 22 mm · 标准" => "A4 · 22 mm · Standard",
        "CSV 导出正在进行中" => "A CSV export is already in progress",
        "Markdown 写作" => "Markdown writing",
        "Markdown 排印" => "Markdown print layout",
        "Markdown 搜索缓存" => "Markdown search cache",
        "PDF 排印预览" => "PDF Print Preview",
        "PDF 正在另存，请稍候" => "Saving a PDF copy. Please wait.",
        "PNG 或 JPEG" => "PNG or JPEG",
        "UTF-8 文本" => "UTF-8 text",
        "UTF-8（带 BOM）" => "UTF-8 with BOM",
        "Word 文档" => "Word document",
        "Word 文档…" => "Word document…",
        "titora 文档" => "Titora documents",
        "· 磁盘变化" => "· Changed on disk",
        "· 预览" => "· Preview",
        "〔图片〕" => "[Image]",
        "一页宽" => "Fit to one page wide",
        "上一个文档" => "Previous Document",
        "上一处" => "Previous match",
        "上一页" => "Previous page",
        "上次意外退出" => "Unexpected exit",
        "上次编辑" => "Last session",
        "上移" => "Move up",
        "下一个文档" => "Next Document",
        "下一处" => "Next match",
        "下一页" => "Next page",
        "下移" => "Move down",
        "不等于" => "Does not equal",
        "两端对齐" => "Justify",
        "临时预览" => "Open preview tab",
        "文本预览（只读）" => "Text preview (read-only)",
        "只读源码" => "Read-only source",
        "在新窗口查看 CSS 样式示例" => "Open CSS specimen in new window",
        "在新窗口预览 HTML 页面" => "Preview HTML page in new window",
        "主题" => "Theme",
        "交付说明" => "Delivery notes",
        "仅导出正文" => "Export body only",
        "仅导出正文，省略批注" => "Export body only, omitting comments",
        "仅此文本" => "Only this text",
        "从选区建立筛选" => "Create filter from selection",
        "任务已完成" => "Task completed",
        "任务已重新打开" => "Task reopened",
        "侧栏位置" => "Sidebar position",
        "侧栏宽度" => "Sidebar width",
        "保存" => "Save",
        "保存 TXT…" => "Save TXT…",
        "保存并打开…" => "Save and open…",
        "保留分页并导出" => "Keep page breaks and export",
        "保留文件排版" => "Keep original layout",
        "保留草稿并关闭" => "Keep drafts and close",
        "保留链接并继续" => "Keep links and continue",
        "光标所在位置没有 Markdown 表格单元格" => {
            "The cursor is outside a Markdown table cell"
        }
        "光标所在行没有 Markdown 任务" => "No Markdown task on the current line",
        "全选" => "Select All",
        "全部替换" => "Replace all",
        "全部用磁盘版本" => "Use files on disk",
        "全部页 · UTF-8" => "All pages · UTF-8",
        "全部页，如 2-5" => "All pages, e.g. 2-5",
        "公式须以 = 开头" => "A formula must start with =",
        "关闭" => "Close",
        "关闭 titora" => "Close Titora",
        "在右侧打开" => "Open on the Right",
        "关闭目录" => "Close Folder",
        "全部保存并关闭" => "Save All and Close",
        "放弃修改并关闭" => "Discard Changes and Close",
        "返回文件树" => "Back to files",
        "返回上一位置" => "Go Back",
        "重新打开关闭的文件" => "Reopen Closed File",
        "关闭文档" => "Close Document",
        "关闭查找" => "Close find",
        "关闭磁盘对照" => "Close comparison",
        "写作和预览使用正文字体，源码模式使用等宽字体。" => {
            "Writing and preview use the body font. Source mode uses a monospace font."
        }
        "冻结选区上方和左侧" => "Freeze above and to the left",
        "冻结首列" => "Freeze first column",
        "冻结首行" => "Freeze top row",
        "分号" => "Semicolon",
        "分栏预览" => "Split preview",
        "阅读" => "Read",
        "阅读模式" => "Reading mode",
        "切换 Markdown 阅读模式" => "Toggle Markdown Reading Mode",
        "切换分栏预览" => "Toggle Split Preview",
        "切换即时排版与源码" => "Toggle Formatted Markdown and Source",
        "切换文档" => "Switch document",
        "切换本行 Markdown 任务" => "Toggle Markdown Task on This Line",
        "切换编辑栏" => "Switch Editor Pane",
        "切栏" => "Switch",
        "列表　保留编号" => "Lists　Keep numbering",
        "列表　统一圆点" => "Lists　Use bullets",
        "刚刚记录" => "Saved just now",
        "删除" => "Delete",
        "删除当前段落" => "Delete paragraph",
        "删除当前行" => "Delete row",
        "删除段落" => "Delete paragraph",
        "删除草稿…" => "Delete draft…",
        "删除表格行" => "Delete row",
        "删除选中列" => "Delete selected columns",
        "删除选中行" => "Delete selected rows",
        "制表符" => "Tab",
        "刷新占用" => "Refresh usage",
        "刷新图片" => "Refresh image",
        "前移一页" => "Move back one page",
        "剪切" => "Cut",
        "剪贴板位图长度无效" => "Invalid clipboard bitmap length",
        "剪贴板没有文本" => "No text on the clipboard",
        "加粗" => "Bold",
        "包含文件打印区域外的可见单元格。" => {
            "Include visible cells outside the file's print area."
        }
        "升序" => "ascending",
        "单元格已修改" => "Cell edited",
        "单击目录文件" => "Single-click a file",
        "即时排版" => "Formatted",
        "原件、已打开的标签和恢复草稿会保留。" => {
            "Originals, open tabs and recovery drafts will be kept."
        }
        "原位置已不是文件，可另选文件或移除这条记录。" => {
            "The original location is no longer a file. Choose another file or remove this entry."
        }
        "原文件已移动或删除，可另选文件或移除这条记录。" => {
            "The original file moved or was deleted. Choose another file or remove this entry."
        }
        "原文件已移除 · 当前标签仍可另存" => {
            "Original file removed · you can save this tab as a copy"
        }
        "原文件隐藏行：保留来源不明的行" => {
            "Hidden rows: preserve rows with unknown origin"
        }
        "原文件隐藏行：允许恢复旧条件排除的行" => {
            "Hidden rows: allow rows hidden by previous filters to reappear"
        }
        "原文已关闭或已更改，请重新检查引用" => {
            "The source closed or changed. Check references again."
        }
        "原文或活动标签已改变，请重新打开预览" => {
            "The source or active tab changed. Reopen the preview."
        }
        "原文版本或标签已改变，请重新导出并核对格式差异" => {
            "The source or active tab changed. Export again and review the differences."
        }
        "双栏编辑" => "Split Editor",
        "双栏编辑此文件" => "Split This Document",
        "取消" => "Cancel",
        "取消 CSV 导出" => "Cancel CSV export",
        "取消冻结" => "Unfreeze panes",
        "取消剩余任务" => "Cancel remaining tasks",
        "取消固定" => "Unpin",
        "取消导出" => "Cancel export",
        "取消搜索" => "Cancel search",
        "取消文字导出" => "Cancel text export",
        "取消文档导出" => "Cancel document export",
        "取消最终正文" => "Cancel final text",
        "取消正在打开的文件" => "Cancel Opening File",
        "另存为…" => "Save As…",
        "另存本地副本" => "Save local copy",
        "只读" => "Read-only",
        "可保留" => "Can keep",
        "右侧" => "Right",
        "右对齐" => "Align right",
        "右转 90°" => "Rotate right 90°",
        "合并编辑栏" => "Merge editor panes",
        "后移一页" => "Move forward one page",
        "向右翻页" => "Page right",
        "向左翻页" => "Page left",
        "启动时" => "On startup",
        "回收站" => "Recycle Bin",
        "固定对照文档" => "Pin comparison document",
        "固定或取消固定对照文档" => "Pin or Unpin Comparison Document",
        "固定标签" => "Pin tab",
        "图片" => "Image",
        "图片内容相同" => "Images are identical",
        "在 Finder 中显示" => "Show in Finder",
        "在下方插入段落" => "Insert paragraph below",
        "在下方插入行" => "Insert row below",
        "在文件夹中查找" => "Find in Folder",
        "在文件夹中查找…" => "Find in Folder…",
        "在文件资源管理器中显示" => "Show in File Explorer",
        "在选区上方插入一行" => "Insert row above",
        "在选区左侧插入一列" => "Insert column to the left",
        "在页面文字上按住并拖动" => "Drag across text on the page",
        "在预览中定位源码光标" => "Show Source Cursor in Preview",
        "地址超出当前工作表数据范围" => "Address is outside this sheet's data range",
        "备注" => "Note",
        "复制" => "Copy",
        "复制值" => "Copy values",
        "复制全部裁切位置" => "Copy all clipped locations",
        "外观" => "Appearance",
        "大于" => "Greater than",
        "大纲" => "Outline",
        "失败" => "Failed",
        "如 >=7 或 >=7 && <10" => "For example, >=7 or >=7 && <10",
        "宋体" => "Serif",
        "完成" => "Done",
        "检查更新…" => "Check for Updates…",
        "启用 Finder 文件夹快速操作…" => "Enable Finder Folder Quick Action…",
        "Kindle 阅读支持…" => "Kindle Reading Support…",
        "官方网站" => "Titora Website",
        "定位" => "Show in folder",
        "定位源码" => "Go to source",
        "定位预览顶部的源码" => "Go to Source for Preview Position",
        "客户资料 / 合同修订稿.docx" => "Client files / Revised contract.docx",
        "宽松" => "Spacious",
        "对照" => "Compare",
        "对齐" => "Alignment",
        "导出 .md…" => "Export .md…",
        "导出 DOCX…" => "Export DOCX…",
        "导出 Markdown" => "Export Markdown",
        "导出 Markdown PDF" => "Export Markdown as PDF",
        "导出 PDF…" => "Export PDF…",
        "导出 ▾" => "Export ▾",
        "导出…" => "Export…",
        "导出可编辑 Word 文档" => "Export editable Word document",
        "导出当前工作表的值" => "Export values from the current sheet",
        "导出当前文件页码" => "Pages to export",
        "导出页码" => "Pages to export",
        "导出预览中的 PDF" => "Export preview as PDF",
        "导航" => "Navigation",
        "小于" => "Less than",
        "尚未打开文件夹" => "No folder open",
        "居中" => "Center",
        "工作区布局" => "Workspace layout",
        "工作区搜索缓存" => "Workspace search cache",
        "工作表 CSV…" => "Sheet as CSV…",
        "工作表排印" => "Worksheet layout",
        "工作表没有可见单元格" => "No visible cells on this sheet",
        "左侧" => "Left",
        "左对齐" => "Align left",
        "左转 90°" => "Rotate left 90°",
        "已保存" => "Saved",
        "已关闭文档，并取消此次另存" => "Document closed. Save As canceled.",
        "已删除段落" => "Deleted paragraph",
        "已删除表格行" => "Deleted table row",
        "已取消" => "Canceled",
        "已取消 Markdown 导出" => "Markdown export canceled",
        "已取消冻结窗格" => "Unfroze panes",
        "已取消打开" => "Open canceled",
        "已取消文字导出" => "Text export canceled",
        "已取消文档导出" => "Document export canceled",
        "已取消范围排印" => "Range printing canceled",
        "已打开只读磁盘快照" => "Opened read-only disk snapshot",
        "已打开文件用编辑版本" => "Use current edits for open files",
        "已按输出位置更新链接，请确认后导出" => {
            "Updated links for the output location. Confirm to export."
        }
        "已插入段落" => "Inserted paragraph",
        "已插入表格行" => "Inserted table row",
        "已撤销替换" => "Replacement undone",
        "已暂停" => "Paused",
        "已更新表格单元格" => "Table cell updated",
        "已更新选区格式" => "Selection formatting updated",
        "已更新链接" => "Link updated",
        "已替换所选图片" => "Selected image replaced",
        "已返回编辑" => "Returned to editor",
        "已重做替换" => "Replacement redone",
        "已重新载入磁盘版本" => "Reloaded from disk",
        "应用" => "Apply",
        "应用中…" => "Applying…",
        "应用于所有文件夹。拖动分隔线可单独调整当前工作区。" => {
            "Applies to all folders. Drag the divider to adjust the current workspace."
        }
        "应用于目录、标签和工具栏。" => "Applies to the file tree, tabs and toolbars.",
        "应用修改" => "Apply changes",
        "应用数值条件" => "Apply numeric condition",
        "废纸篓" => "Trash",
        "开始转换" => "Start conversion",
        "强调" => "Italic",
        "当前工作区改用默认比例" => "Use default split for this workspace",
        "当前工作区的索引占用" => "Workspace index usage",
        "当前工作表没有筛选区域" => "This sheet has no filter range",
        "当前文档没有可排印的内容" => "No printable content in this document",
        "待重算" => "Recalculation pending",
        "快速打开" => "Quick Open",
        "快速打开…" => "Quick Open…",
        "恢复上次工作区" => "Restore last workspace",
        "恢复副本" => "Recovery copy",
        "恢复本页默认值" => "Reset this page",
        "恢复目录不可用" => "Recovery folder unavailable",
        "恢复草稿" => "Recovery drafts",
        "恢复草稿…" => "Recover Drafts…",
        "所选文档转 PDF" => "Convert selection to PDF",
        "打开 Markdown 文档可查看标题大纲" => {
            "Open a Markdown document to see its outline"
        }
        "打开 Markdown、Word、Excel 文件或工作文件夹。" => {
            "Open a Markdown, Word or Excel file, or a workspace folder."
        }
        "打开 Markdown、Word、Excel、PDF 文件或工作文件夹。" => {
            "Open a Markdown, Word, Excel or PDF file, or a workspace folder."
        }
        "打开右侧文件…" => "Open file in right pane…",
        "打开文件" => "Open file",
        "打开文件…" => "Open File…",
        "打开文件夹…" => "Open Folder…",
        "打开的版本" => "Open version",
        "批注" => "Annotation",
        "批注内容" => "Annotation text",
        "批量转换…" => "Batch Convert…",
        "找不到应用资源" => "Application resources not found",
        "找不到程序目录" => "Application folder not found",
        "拖选高亮" => "Drag to highlight",
        "按列宽换行" => "Wrap to column width",
        "按文档分节与页边距排印" => "Use document sections and margins",
        "按文档分节与页边距排印 · 超出版心或单元格的行内图片等比缩小" => {
            "Use document sections and margins. Scale oversized inline images to fit."
        }
        "按最终正文排印" => "Print final text",
        "按最终正文预览" => "Preview final text",
        "排印" => "Print",
        "排印 PDF…" => "Print to PDF…",
        "排印范围" => "Print range",
        "排印页数与 PDF 页数不一致" => "Preview and PDF page counts differ",
        "排印预览…" => "Print Preview…",
        "排除子目录…" => "Exclude subfolder…",
        "提取 TXT…" => "Extract text…",
        "插入段落" => "Insert paragraph",
        "插入表格行" => "Insert row",
        "插入链接" => "Insert link",
        "搜索" => "Search",
        "搜索 PDF 文字" => "Search PDF text",
        "搜索临时快照" => "Temporary search snapshots",
        "搜索已取消" => "Search canceled",
        "搜索或输入完整值" => "Search or enter an exact value",
        "搜索段落样式" => "Search paragraph styles",
        "撤销" => "Undo",
        "撤销上次修改" => "Undo last change",
        "撤销单元格操作" => "Undo cell edit",
        "撤销替换" => "Undo replacement",
        "支持行内 Markdown，竖线会自动转义。" => {
            "Inline Markdown is supported. Vertical bars are escaped automatically."
        }
        "收起" => "Collapse",
        "收起图片工具" => "Hide image tools",
        "收起导航" => "Hide navigation",
        "收起查找" => "Close find",
        "收起预览" => "Hide preview",
        "改为源文件旁" => "Save alongside originals",
        "放大" => "Zoom in",
        "放弃修改" => "Discard changes",
        "放置备注" => "Place note",
        "数据" => "Data",
        "数据 · 筛选与排序" => "Data · Filter and sort",
        "整张工作表" => "Entire worksheet",
        "文件" => "File",
        "格式插件" => "Format plugins",
        "管理格式插件…" => "Manage format plugins…",
        "打开匹配的文件时，Titora 会使用已安装的格式插件。" => {
            "Titora uses installed format plugins when you open a matching file."
        }
        "文件与搜索" => "Files & search",
        "文件位置已变化，请重新搜索" => "File location changed. Search again.",
        "文件名索引" => "File name index",
        "文件名索引估算包括目录项、路径和检索键。Markdown 搜索缓存仅保存在内存中。临时快照按文件长度合计，读取 Word、Excel 或 PDF 时使用。" => {
            "The file name estimate includes directory entries, paths and search keys. The Markdown cache stays in memory. Temporary snapshots for Word, Excel and PDF are measured by file size."
        }
        "文件已移动或重载，请重新另存" => {
            "The file moved or reloaded. Save a copy again."
        }
        "文件打印区域" => "File print area",
        "文字修订" => "Tracked changes",
        "文末列出批注、回复及行内图片，标明作者与原文位置" => {
            "List comments, replies and inline images at the end with author and source location"
        }
        "文档中还没有标题" => "No headings in this document",
        "文档大纲" => "Document Outline",
        "文档已更改，请重新打开链接编辑" => {
            "The document changed. Reopen the link editor."
        }
        "文档已继续编辑，请重新确认载入磁盘版本" => {
            "The document has changed again. Confirm reload."
        }
        "文档没有可搜索的文字层" => "This document has no searchable text layer",
        "文档缺少父目录" => "Document has no parent folder",
        "文档默认样式" => "Document default",
        "新建 Excel 工作簿…" => "New Excel workbook…",
        "新建 Markdown 文档…" => "New Markdown document…",
        "新建 Word 文档…" => "New Word document…",
        "新建…" => "New…",
        "新建文件夹…" => "New folder…",
        "新建文档" => "New document",
        "新文件夹" => "New folder",
        "无匹配" => "No matches",
        "无标题" => "Untitled",
        "无法定位应用数据目录" => "Could not locate the application data folder",
        "无法打开 titora 窗口" => "Could not open the Titora window",
        "无法打开系统预览" => "Could not open system preview",
        "无法访问恢复目录" => "Cannot access recovery folder",
        "无法预览此图片格式" => "Preview unavailable for this image format",
        "明细已按所选顺序排列" => "Rows already match the selected order",
        "显示" => "Show",
        "显示地址框中的列" => "Show columns in address box",
        "显示地址框中的行" => "Show rows in address box",
        "显示文字" => "Display text",
        "暂停搜索" => "Pause search",
        "更多" => "More",
        "更多表格工具" => "More sheet tools",
        "替换" => "Replace",
        "替换 Word 正文…" => "Replace in Word Document…",
        "替换为" => "Replace with",
        "替换图片" => "Replace image",
        "最近打开" => "Recent files",
        "最近打开…" => "Recent Files…",
        "最近打开记录" => "Recent files",
        "最近记录已变化，请重新核对" => "Recent files changed. Review the list again.",
        "有未保存的文档。保留草稿后，下次打开 titora 可继续编辑。" => {
            "You have unsaved documents. Keep drafts to continue editing next time you open Titora."
        }
        "未保存的编辑版本" => "Unsaved edits",
        "未找到匹配文字" => "No matching text",
        "未知的预览图片" => "Unknown preview image",
        "本机数据" => "Local data",
        "本次交付包括合同修订稿及最终报价单。" => {
            "This delivery includes the revised contract and final quotation."
        }
        "本次排印的文字换行" => "Text wrapping for this printout",
        "本页没有可搜索的文字层" => "This page has no searchable text layer",
        "查找 Word 正文…" => "Find in Word Document…",
        "查找…" => "Find…",
        "查找中…" => "Finding…",
        "查找文字（区分大小写）" => "Find text (case-sensitive)",
        "查找正文" => "Find in text",
        "查看" => "View",
        "查看恢复草稿…" => "Review recovery drafts…",
        "查看段内图片…" => "View inline images…",
        "查看磁盘版本" => "View disk version",
        "标准" => "Standard",
        "样式" => "Style",
        "格式" => "Format",
        "横向" => "Landscape",
        "正在写入 Markdown 及附件…" => "Writing Markdown and attachments…",
        "正在准备图片到文档同级的“附件”目录…" => {
            "Preparing image in the adjacent “附件” folder…"
        }
        "正在准备文件列表" => "Preparing file list",
        "正在取消 CSV 导出" => "Canceling CSV export",
        "正在取消导出…" => "Canceling export…",
        "正在取消批量转换…" => "Canceling batch conversion…",
        "正在取消文档导出" => "Canceling document export",
        "正在导出 Markdown…" => "Exporting Markdown…",
        "正在恢复上次工作区…" => "Restoring previous workspace…",
        "正在排印…" => "Preparing pages…",
        "正在搜索" => "Searching",
        "正在搜索…" => "Searching…",
        "正在暂停" => "Pausing",
        "正在更新大纲…" => "Updating outline…",
        "正在更新预览…" => "Updating preview…",
        "正在检查 Markdown 引用…" => "Checking Markdown references…",
        "正在检查并提取所选页的文字…" => {
            "Checking and extracting text from selected pages…"
        }
        "正在生成 PDF…" => "Generating PDF…",
        "正在绘制页面…" => "Rendering page…",
        "正在统计…" => "Calculating…",
        "正在读取图片…" => "Loading image…",
        "正在读取替换图片…" => "Reading replacement image…",
        "正在读取本页批注…" => "Loading annotations…",
        "正在读取目录…" => "Loading outline…",
        "正在读取目录和目标文件…" => "Reading folder and output files…",
        "正在读取页面…" => "Loading page…",
        "正在转换" => "Converting",
        "正在转换 Word 正文和图片…" => "Converting Word text and images…",
        "正在输出 PDF…" => "Writing PDF…",
        "正文字体" => "Body font",
        "正文字号" => "Body font size",
        "正文宽度" => "Text width",
        "正文已变化，请重新搜索" => "Document changed. Search again.",
        "正文批注" => "Document comments",
        "正文持久索引" => "Persistent text index",
        "正文排印" => "Document body",
        "正文搜索范围" => "Content search scope",
        "正文行高" => "Line height",
        "正文视图 · 单击普通段落或表格文字进行编辑" => {
            "Click a paragraph or table cell to edit its text"
        }
        "此 PDF 没有内置目录" => "This PDF has no outline",
        "此范围内没有可转换的文件" => "No files to convert in this selection",
        "此验收需要 macOS 或 Windows 桌面" => "This check requires macOS or Windows",
        "段落" => "Paragraph",
        "段落　标准" => "Paragraphs　Standard",
        "段落　紧凑" => "Paragraphs　Compact",
        "段落已改变，请重新选择图片" => "Paragraph changed. Select the image again.",
        "段落文字" => "Paragraph text",
        "没有匹配的文件" => "No matching files",
        "没有可显示的工作表" => "No visible worksheets",
        "浅色" => "Light",
        "浏览文件…" => "Browse files…",
        "深色" => "Dark",
        "清除 Markdown 搜索缓存" => "Clear Markdown search cache",
        "清除此列" => "Clear this column",
        "清除缓存" => "Clear cache",
        "清除记录…" => "Clear history…",
        "清除选择" => "Clear selection",
        "源文已变化。可复制当前输入，再重新打开单元格。" => {
            "The source changed. Copy your input and reopen the cell."
        }
        "源码" => "Source",
        "版式" => "Layout",
        "用系统查看器打开" => "Open in system viewer",
        "用系统默认应用打开" => "Open with default app",
        "界面字体" => "Interface font",
        "界面字号" => "Interface font size",
        "界面语言" => "Interface language",
        "目录" => "Contents",
        "目录单击行为适用于所有工作区。正文搜索的排除目录随当前工作区保存。" => {
            "Click behavior applies to all workspaces. Search exclusions are saved per workspace."
        }
        "目录行高" => "File tree spacing",
        "目标已在标签中打开，请重新预览" => {
            "The destination is open in a tab. Refresh the preview."
        }
        "目标页码" => "Destination page",
        "确定" => "OK",
        "确认" => "Confirm",
        "确认清除" => "Clear",
        "确认覆盖已有文件" => "Replace existing files?",
        "磁盘占用按文件长度统计，草稿包含恢复所需的快照与图片。" => {
            "Disk usage uses file sizes. Drafts include recovery snapshots and images."
        }
        "磁盘快照 · 只读" => "Disk snapshot · Read-only",
        "磁盘文件已更新" => "File changed on disk",
        "磁盘文件已更新 · 本地修改已保留" => {
            "File changed on disk · local edits kept"
        }
        "磁盘版本" => "Disk version",
        "移入回收站…" => "Move to Recycle Bin…",
        "移入废纸篓…" => "Move to Trash…",
        "移动到工作区文件夹" => "Move to workspace folder",
        "移动到文件夹…" => "Move to folder…",
        "移至此页" => "Move to this page",
        "移除" => "Remove",
        "移除所选记录" => "Remove selected entry",
        "移除批注附录" => "Remove comment appendix",
        "移除排除" => "Remove exclusion",
        "移除链接" => "Remove link",
        "空白" => "Blank",
        "窗格设置相同" => "Pane settings already match",
        "第三方声明" => "Third-party notices",
        "等于" => "Equals",
        "等宽" => "Monospace",
        "粘贴" => "Paste",
        "粘贴值" => "Paste values",
        "系统" => "System",
        "索引内存估算" => "Estimated index memory",
        "紧凑" => "Compact",
        "纵向" => "Portrait",
        "纸张　A4" => "Paper　A4",
        "纸张　Letter" => "Paper　Letter",
        "纸张方向" => "Orientation",
        "继续导出" => "Continue export",
        "继续搜索" => "Resume search",
        "继续编辑" => "Continue editing",
        "继续转换此文件" => "Convert this file",
        "编辑" => "Edit",
        "编辑 Markdown 表格单元格…" => "Edit Markdown Table Cell…",
        "编辑中" => "Editing",
        "编辑位置已变化，请在目标位置重新粘贴图片" => {
            "The editing position changed. Paste again at the intended position."
        }
        "编辑公式" => "Edit formula",
        "编辑显示" => "Editor mode",
        "编辑链接" => "Edit link",
        "缩小" => "Zoom out",
        "缩放" => "Scale",
        "网址、相对路径或 #标题" => "URL, relative path or #heading",
        "至多" => "At most",
        "至少" => "At least",
        "行列" => "Rows & cols",
        "行列与窗格" => "Rows, columns and panes",
        "表格　Markdown 表格" => "Tables　Markdown tables",
        "表格　逐行字段" => "Tables　Fields by row",
        "表格行" => "Table row",
        "视图" => "View",
        "设置" => "Settings",
        "设置 · 有文字裁切" => "Settings · Text clipped",
        "设置…" => "Settings…",
        "请先完成当前输入，再定位引用" => {
            "Finish entering text before locating the reference"
        }
        "请先确认当前段落的输入" => "Finish editing the current paragraph first",
        "请先确认输入法中的文字，再粘贴图片" => {
            "Finish composing text before pasting an image"
        }
        "请在网格中选择单元格" => "Select a cell in the grid",
        "请复制 PNG、JPEG、BMP 或 TIFF 图片" => "Copy a PNG, JPEG, BMP or TIFF image first",
        "请完成当前输入法组词后再定位章节" => {
            "Finish composing text before navigating to a section"
        }
        "请完成当前输入法组词后再查看大纲" => {
            "Finish composing text before opening the outline"
        }
        "请将文档同级的“附件”留作本地文件夹" => {
            "Keep the “附件” folder beside the document as a local folder"
        }
        "请打开列筛选" => "Open a column filter first",
        "请核对 Word 转 Markdown 的格式差异" => {
            "Review formatting differences before exporting Markdown"
        }
        "请核对缺少文字的页码。" => "Review pages with missing text.",
        "请输入单页或连续页码，例如 2-5" => "Enter a page or range, for example 2-5",
        "请输入搜索文字" => "Enter text to find",
        "请选择单个单元格" => "Select a single cell",
        "请选择单元格或区域" => "Select a cell or range",
        "请选择可编辑的数值、普通公式或空白单元格" => {
            "Select an editable number, formula, or empty cell"
        }
        "请选择工作表" => "Select a worksheet",
        "请选择带筛选区域的明细表" => "Select a detail sheet with a filter range",
        "请选择报价明细" => "Select a quote line",
        "请选择是否按最终正文排印" => "Choose whether to print the final text",
        "请选择标题下方或编号右侧的单元格" => {
            "Select a cell below the headers or to the right of the row labels"
        }
        "请选择表头及明细行" => "Select a header and data rows",
        "读取期间已有新的编辑，已保留本地版本" => {
            "Edited during reload. Local version kept."
        }
        "跟随文件" => "Use file settings",
        "跟随样式" => "Use style alignment",
        "跟随系统" => "System",
        "跳转" => "Go",
        "跳过" => "Skipped",
        "跳过此文件" => "Skip this file",
        "输入备注内容，再点击页面上的位置" => {
            "Enter a note, then click a position on the page"
        }
        "输入文件名或相对路径" => "Enter a file name or relative path",
        "输入文字可缩小候选范围" => "Type to narrow the list",
        "输入要在文件夹中查找的文字" => "Search for text in this folder",
        "输出位置" => "Output location",
        "输出到源文件旁" => "Save alongside originals",
        "返回编辑" => "Back to editing",
        "还没有最近打开的文档" => "No recent documents",
        "追加 PDF…" => "Append PDF…",
        "退出 Titora" => "Quit Titora",
        "选区外的标题链接仅保留文字。" => {
            "Links to headings outside the selection are exported as text."
        }
        "选择位置…" => "Choose location…",
        "选择保存位置…" => "Choose save location…",
        "选择图片子目录的存放位置" => "Choose where to store the image subfolder",
        "选择待转换目录" => "Choose a folder to convert",
        "选择文件" => "Choose a file",
        "选择替换图片" => "Choose replacement image",
        "选择正文搜索要排除的子目录" => {
            "Choose a subfolder to exclude from content searches"
        }
        "选择要打开的文档" => "Choose a document",
        "选择集中输出目录" => "Choose output folder",
        "逗号" => "Comma",
        "重做" => "Redo",
        "重做单元格操作" => "Redo cell edit",
        "重做替换" => "Redo replacement",
        "重名改名" => "Rename duplicates",
        "重名覆盖" => "Replace duplicates",
        "重名跳过" => "Skip duplicates",
        "重命名…" => "Rename…",
        "重新应用" => "Reapply",
        "重新载入" => "Reload",
        "重新载入磁盘版本" => "Reload disk version",
        "重新预览" => "Refresh preview",
        "重试失败及取消项" => "Retry failed and canceled items",
        "重试此项" => "Retry",
        "链接…" => "Link…",
        "链接地址" => "Link address",
        "附上批注" => "Include comments",
        "附件目录中没有可用的图片文件名" => {
            "No available image file name in the attachments folder"
        }
        "降序" => "descending",
        "随 Markdown 文件" => "Alongside Markdown file",
        "随文件存放" => "Save beside file",
        "隐藏" => "Hide",
        "隐藏地址框中的列" => "Hide columns in address box",
        "隐藏地址框中的行" => "Hide rows in address box",
        "需修复" => "Needs repair",
        "页码" => "Page",
        "页码范围" => "Page range",
        "页面整理" => "Organize pages",
        "预览" => "Preview",
        "预览图片不可用" => "Preview image unavailable",
        "首张可见表" => "First visible sheet",
        "验收入口需要独立目录与有效的阶段参数" => {
            "This check requires a separate directory and a valid stage"
        }
        "高亮" => "Highlight",
        "高亮当前匹配" => "Highlight current match",
        "黑体" => "Sans serif",
        "默认分栏比例" => "Default split ratio",
        " · 已解决" => " · Resolved",
        " · 待处理" => " · Open",
        "10% 缩放仍无法容纳指定打印区域" => "Print area does not fit at 10% scale",
        "CSV 导出已取消" => "CSV export canceled",
        "CSV 检查已取消" => "CSV inspection canceled",
        "Titora 暂不支持此文件格式" => "Titora does not support this file format",
        "Markdown 使用原图尺寸，Word 图框尺寸省略" => {
            "Markdown uses original image dimensions. Word frame size omitted."
        }
        "Markdown 导出已取消" => "Markdown export canceled",
        "Markdown 嵌套超过 128 层" => "Markdown nesting exceeds 128 levels",
        "Markdown 排印已取消" => "Markdown printing canceled",
        "Markdown 目标文件已存在" => "Markdown destination already exists",
        "Markdown 解析器初始化失败" => "Could not initialize Markdown parser",
        "Markdown 路径无效" => "Invalid Markdown path",
        "Markdown 预览排版失败" => "Markdown preview layout failed",
        "Office 部件清单不完整" => "Incomplete Office part manifest",
        "Office 部件清单根元素无效" => "Invalid Office part manifest root",
        "Office 部件清单结束标签无效" => "Invalid Office part manifest end tag",
        "PDF 写入失败" => "Could not write PDF",
        "PDF 字形与页内结构不一致" => "PDF glyphs do not match the page structure",
        "PDF 导出已取消" => "PDF export canceled",
        "PDF 批注列表无效" => "Invalid PDF annotation list",
        "PDF 批注处理失败" => "PDF annotation processing failed",
        "PDF 搜索已取消" => "PDF search canceled",
        "PDF 文字读取已取消" => "PDF text reading canceled",
        "PDF 文字长度发生变化" => "PDF text length changed",
        "PDF 没有页面" => "PDF contains no pages",
        "PDF 目录层级无效" => "Invalid PDF outline hierarchy",
        "PDF 目录标题长度无效" => "Invalid PDF outline title length",
        "PDF 草稿与原始快照不一致" => "PDF draft does not match its original snapshot",
        "PDF 草稿来源页无效" => "Invalid source page in PDF draft",
        "PDF 超出文字引擎寻址范围" => "PDF exceeds the text engine's addressable range",
        "PDF 跳转坐标无效" => "Invalid PDF destination coordinates",
        "PDF 阅读线程已退出" => "PDF reader thread stopped",
        "PDF 限制文字复制" => "PDF restricts text copying",
        "PDF 需要密码" => "PDF requires a password",
        "PDF 页面处理失败" => "PDF page processing failed",
        "PDF 页面导出已取消" => "PDF page export canceled",
        "PDF 页面尺寸无效" => "Invalid PDF page dimensions",
        "PNG 缺少结束块" => "Missing PNG end chunk",
        "Word XML 嵌套过深" => "Word XML nesting too deep",
        "Word 列表层级超出范围" => "Word list level out of range",
        "Word 字段保留已保存的显示结果，字段指令省略" => {
            "Word fields retain their saved display values. Field instructions omitted."
        }
        "Word 字符样式继承成环" => "Cycle in Word character style inheritance",
        "Word 导出已取消" => "Word export canceled",
        "Word 段落样式继承成环" => "Cycle in Word paragraph style inheritance",
        "Word 编号最多支持九层嵌套" => "Word numbering supports up to nine levels",
        "Word 表格需要 1 至 63 列" => "Word tables must have 1–63 columns",
        "Word 路径无效" => "Invalid Word path",
        "Word 部件关系标识重复" => "Duplicate Word part relationship ID",
        "XML 标签不匹配" => "XML tag mismatch",
        "一列最多可组合两个数值条件" => {
            "A column supports at most two numeric conditions"
        }
        "一次编辑仅支持单个段落中的普通文字" => {
            "Edit plain text within a single paragraph at a time"
        }
        "不支持 DTD" => "DTDs are unsupported",
        "不支持外部关联部件" => "External package relationships are unsupported",
        "不支持带 DTD 的 Office XML" => "Office XML with a DTD is unsupported",
        "不支持的关联部件路径" => "Unsupported related part path",
        "不支持的单元格类型" => "Unsupported cell type",
        "不支持的正文部件路径" => "Unsupported main document part path",
        "不支持该计算配置" => "Unsupported calculation settings",
        "不能把文件夹移入自身或其子目录" => {
            "A folder cannot be moved into itself or its descendants"
        }
        "书签颜色无效" => "Invalid bookmark color",
        "仅列隐藏" => "Hidden columns only",
        "仅导出正文，页眉页脚省略" => {
            "Exporting the body only. Headers and footers omitted."
        }
        "仅支持本地 PNG 和 JPEG 图片" => "Only local PNG and JPEG images are supported",
        "仅正文" => "Body only",
        "仅行隐藏" => "Hidden rows only",
        "代码段内的绘图对象省略" => "Drawings in code blocks omitted",
        "代码段内的链接仅保留显示文字" => "Only link text is kept in code blocks",
        "保存期间原件已更改" => "Original changed during save",
        "保护设置的开关无效" => "Invalid protection flag",
        "保留新增表格行，修订记录省略" => {
            "Inserted table rows retained without revision history"
        }
        "修改将使数字签名失效" => "Editing would invalidate the digital signature",
        "修改将使数字签名失效，此版本暂不编辑已签名文件" => {
            "Editing would invalidate the signature. Signed documents are read-only."
        }
        "值筛选" => "Value filter",
        "公式单元格缺少起始标签" => "Formula cell start tag missing",
        "公式取结果，样式和其他工作表将省略。" => {
            " Formulas are exported as values. Styles and other sheets are omitted."
        }
        "公式待重算" => "Formula needs recalculation",
        "共享字符串表不完整" => "Incomplete shared string table",
        "关系缺少目标" => "Relationship has no target",
        "关系缺少编号" => "Relationship has no ID",
        "关联部件关系重复" => "Duplicate part relationship",
        "关联部件标识重复" => "Duplicate related part ID",
        "关联部件类型错误" => "Incorrect related part type",
        "关联部件缺少路径" => "Related part path missing",
        "关联部件超出包根目录" => "Related part lies outside package root",
        "关联部件路径无效" => "Invalid related part path",
        "其他筛选缺少有效范围" => "Another filter has no valid range",
        "兼容性替代内容" => "Alternate compatibility content",
        "内容超过单页可排印高度" => "Content exceeds printable page height",
        "写入后 PDF 页数发生变化" => "PDF page count changed after writing",
        "冻结区必须保留至少一行和一列可滚动单元格" => {
            "Leave at least one scrollable row and column outside frozen panes"
        }
        "冻结行数无效" => "Invalid number of frozen rows",
        "分节及其页眉页脚版式省略" => "Section layout, headers and footers omitted",
        "列号超出工作表范围" => "Column index outside worksheet",
        "列定义范围无效" => "Invalid column definition range",
        "列定义顺序或范围无效" => "Invalid column definition order or range",
        "列宽范围无效" => "Invalid column width range",
        "列显示草稿涉及受保护的工作表" => {
            "Column visibility draft involves a protected sheet"
        }
        "列范围无效" => "Invalid column range",
        "列表嵌套超过可排印宽度" => "List nesting exceeds printable width",
        "删除修订" => "Deleted text revision",
        "剪贴板中的引号未闭合" => "Unclosed quote in clipboard text",
        "剪贴板各行的列数不一致" => "Clipboard rows have different column counts",
        "动态筛选" => "Dynamic filter",
        "匹配包含不可修改的内容" => "Match includes read-only content",
        "匹配顺序无效" => "Invalid match order",
        "单元格值 XML 无效" => "Invalid XML cell value",
        "单元格内容须为一行 Markdown" => "Cell content must be a single line of Markdown",
        "单元格列宽不足" => "Column too narrow for cell",
        "单元格地址超出范围" => "Cell address out of range",
        "单元格宽度不足以容纳正文" => "Cell too narrow for text",
        "单元格已变化，请重新打开" => "Cell changed. Open it again.",
        "单元格文本含不支持的字符或超过 32767 个 UTF-16 单元" => {
            "Cell text contains unsupported characters or exceeds 32,767 UTF-16 units"
        }
        "单元格样式索引无效" => "Invalid cell style index",
        "单元格缺少列号" => "Cell column number missing",
        "单元格缺少列地址" => "Cell column address missing",
        "单元格顺序无效" => "Invalid cell order",
        "单列或重复标题超过可打印宽度" => {
            "A column or repeated header exceeds printable width"
        }
        "单行或重复标题超过可打印高度" => {
            "A row or repeated header exceeds printable height"
        }
        "原件已在外部更改，请另存为副本" => {
            "Original changed externally. Save a copy."
        }
        "原路径已不是普通文件" => "Original path is no longer a regular file",
        "受影响的列定义含扩展内容" => "Affected column definitions contain extensions",
        "可见数据区域" => "Visible data",
        "合并单元格展开，内容保留在起始格" => {
            "Merged cells expanded, retaining content in the first cell"
        }
        "合并单元格跨越分页边界" => "Merged cell crosses a page break",
        "同一嵌入字体的字符映射冲突" => {
            "Conflicting character mappings in an embedded font"
        }
        "含结构化表或默认隐藏行的工作表暂不支持建立普通筛选区域" => {
            "Cannot create a regular filter on a sheet with a table or default hidden rows"
        }
        "含结构化表的工作表暂时保留文件中的筛选视图" => {
            "Keeping the file's filter view for this sheet with tables"
        }
        "图标筛选" => "Icon filter",
        "图片 XML 不完整" => "Incomplete image XML",
        "图片使用原始文件，裁剪效果省略" => "Original image used without cropping",
        "图片内容为空" => "Image is empty",
        "图片占位符数量与原件不符" => {
            "Image placeholder count differs from the original"
        }
        "图片尺寸无效" => "Invalid image dimensions",
        "图片尺寸重复" => "Duplicate image dimensions",
        "图片必须是普通文件" => "Image must be a regular file",
        "图片必须是本地文件" => "Image must be a local file",
        "图片所属的文字段无效" => "Invalid image text run",
        "图片目录无效" => "Invalid image folder",
        "图片缺少嵌入资源" => "Embedded image resource missing",
        "图片缺少行内尺寸或嵌入关系" => {
            "Image missing inline dimensions or embedded relationship"
        }
        "图片草稿位置无效" => "Invalid draft image position",
        "图片草稿位置超出正文" => "Draft image position outside document body",
        "图片草稿标识无效" => "Invalid draft image ID",
        "图片超过预览读取预算" => "Image exceeds preview size limit",
        "图片路径无效" => "Invalid image path",
        "图表或其他绘图对象省略" => "Chart or other drawing omitted",
        "地址超出工作表范围" => "Address outside worksheet",
        "复制区域超过单次剪贴板容量，请缩小选区" => {
            "Copy range exceeds clipboard limit. Select a smaller range."
        }
        "复制页面或批注失败" => "Could not copy pages or annotations",
        "外部格式内容块" => "External content block",
        "外部链接图片未嵌入 Word，请先嵌入后导出" => {
            "Linked image is not embedded in Word. Embed it before exporting."
        }
        "多条批注使用相同的段落标识，无法确认回复归属" => {
            "Comments share a paragraph ID. Cannot identify the parent of the reply."
        }
        "字号无效" => "Invalid font size",
        "字符串 XML 不完整" => "Incomplete string XML",
        "孤立的页码域指令" => "Orphaned page number instruction",
        "定义名称中的表名无效" => "Invalid sheet name in defined name",
        "定义名称引用外部或未知工作表" => {
            "Defined name refers to an external or unknown sheet"
        }
        "导出时不按工作表的筛选条件省略行。" => {
            " Rows excluded by sheet filters are included."
        }
        "导出页面树发生变化" => "Exported page tree changed",
        "尾注及其引用省略" => "Endnotes and references omitted",
        "尾注引用" => "Endnote reference",
        "嵌入对象（OLE）" => "Embedded object (OLE)",
        "嵌套的页眉段落" => "Nested header paragraph",
        "嵌套表格" => "Nested table",
        "工作区根目录不能执行此操作" => {
            "This operation is unavailable for the workspace root"
        }
        "工作簿受保护或数值无效" => "Workbook is protected or value is invalid",
        "工作簿含多个计算链" => "Workbook contains multiple calculation chains",
        "工作簿含组合公式，无法可靠更新全部公式缓存" => {
            "Grouped formulas prevent reliable updates to all cached results"
        }
        "工作簿已有此表的筛选名称，请先在 Excel 中核对此区域" => {
            "Workbook already has a filter name for this sheet. Check the range in Excel."
        }
        "工作簿或工作表已受保护" => "Workbook or sheet is protected",
        "工作簿结构不完整" => "Incomplete workbook structure",
        "工作簿缺少工作表目录" => "Workbook has no sheet list",
        "工作簿缺少结束标签" => "Workbook closing tag missing",
        "工作簿缺少视图插入位置" => "No insertion point for workbook view",
        "工作簿色调超出有效范围" => "Workbook tint out of range",
        "工作表不存在" => "Worksheet not found",
        "工作表不完整" => "Incomplete worksheet",
        "工作表中的结构化表标识重复" => "Duplicate table ID on sheet",
        "工作表关联了批注、表格或图形，暂不移动明细" => {
            "Cannot move rows linked to comments, tables or drawings"
        }
        "工作表区域的行列格式不一致" => {
            "Range uses inconsistent row and column formats"
        }
        "工作表单元格坐标重复" => "Duplicate cell coordinates",
        "工作表名称重复" => "Duplicate worksheet name",
        "工作表含扩展对象，无法核实其行位置，已保留原顺序" => {
            "Cannot verify row positions of extended objects. Original order kept."
        }
        "工作表含组合公式，无法可靠更新公式缓存" => {
            "Workbook contains grouped formulas whose cached values cannot be reliably updated"
        }
        "工作表含组合公式，无法安全移动明细" => {
            "Grouped formulas prevent safe row moves"
        }
        "工作表含重复列定义" => "Duplicate column definitions",
        "工作表已受保护，无法修改工作表结构" => {
            "Cannot change the structure of a protected sheet"
        }
        "工作表已有筛选区域" => "Sheet already has a filter range",
        "工作表打印尺寸无效" => "Invalid worksheet print dimensions",
        "工作表根节点无效" => "Invalid worksheet root node",
        "工作表没有可排印的单元格" => "No printable cells on this worksheet",
        "工作表没有名称" => "Worksheet has no name",
        "工作表筛选缺少有效范围" => "Sheet filter has no valid range",
        "工作表缺少关联标识" => "Worksheet relationship ID missing",
        "工作表缺少窗格插入位置" => "No insertion point for sheet panes",
        "工作表缺少行数据" => "Sheet contains no row data",
        "工作表行号越界" => "Row number outside worksheet",
        "工作表行序无效" => "Invalid worksheet row order",
        "工作表行标签无效" => "Invalid worksheet row tag",
        "工作表行顺序无效" => "Invalid worksheet row order",
        "工作表重复引用同一部件" => "Multiple sheets reference the same part",
        "工作表默认隐藏全部行，保留原表的筛选视图" => {
            "Sheet hides all rows by default. Keeping original filter view."
        }
        "工作表默认隐藏全部行，保留文件中的筛选视图" => {
            "Sheet hides all rows by default. Keeping the file's filter view."
        }
        "带引号的单元格后缺少分隔符" => "Missing delimiter after quoted cell",
        "引用检查已取消" => "Reference check canceled",
        "当前位置没有链接" => "No link at this position",
        "当前平台不支持此转换" => "This conversion is unavailable on this platform",
        "当前平台的回收站尚未接入" => "Trash is unavailable on this platform",
        "当前排印无法还原自定义脚注分隔文字或图形" => {
            "Custom footnote separator text or graphics cannot be printed"
        }
        "当前没有隐藏单元格的数据需要导出。" => {
            " No hidden cells contain data to export."
        }
        "当前脚注排印支持连续十进制编号与页底位置" => {
            "Footnotes require continuous decimal numbering at the bottom of the page"
        }
        "当前行宽无法排下文字或行内图片" => {
            "Text or inline image does not fit this line"
        }
        "当前迭代可编辑 Markdown 文件" => "Choose a Markdown file to edit",
        "当前需要显式单元格坐标" => "Explicit cell coordinates are required",
        "总页数域反复改变分页，无法确定版式" => {
            "Page-count field changes pagination repeatedly"
        }
        "总页数过大" => "Too many pages",
        "恢复副本内容与草稿不匹配" => "Recovery copy does not match the draft",
        "恢复图片与草稿摘要不符" => "Recovered image does not match draft digest",
        "恢复草稿的段落文字与格式不一致" => {
            "Recovered paragraph text does not match its formatting"
        }
        "所选列含扩展内容，无法改写列定义" => {
            "Selected column has extensions that prevent rewriting its definition"
        }
        "所选工作表不可用" => "Selected worksheet unavailable",
        "所选条目已变化，请重新选择" => "Selected item changed. Select it again.",
        "所选范围没有可高亮文字" => "No text to highlight in the selection",
        "所选页边距未留下足够的正文宽度" => {
            "Margins leave too little room for body text"
        }
        "所选页面含交互表单，暂时无法保留字段关系" => {
            "Selected pages contain forms whose field relationships cannot be preserved"
        }
        "手动分页转换为换行" => "Manual page breaks converted to line breaks",
        "手动显隐范围无效" => "Invalid manual visibility range",
        "手动显隐记录无效" => "Invalid manual visibility record",
        "手动行显隐记录重复" => "Duplicate manual row visibility record",
        "打印区域没有可见行或列" => "No visible rows or columns in print area",
        "打印范围应引用当前工作表中的固定地址" => {
            "Print range must use absolute references to the current sheet"
        }
        "打印范围无效" => "Invalid print range",
        "扩展条件" => "Extended condition",
        "批注不能包含空字符" => "Annotations cannot contain null characters",
        "批注中的 drawing 缺少图像" => "Comment drawing has no image",
        "批注位置超出页面" => "Annotation lies outside the page",
        "批注包含隐藏文字，无法生成批注附录" => {
            "Comment contains hidden text. Cannot generate the appendix."
        }
        "批注及批注范围省略" => "Comments and comment ranges omitted",
        "批注回复关系循环或父对话缺少正文引用" => {
            "Cyclic reply chain or parent thread without a reference in the body"
        }
        "批注回复找不到父批注" => "Parent comment not found",
        "批注回复记录找不到对应段落" => "No matching paragraph for reply record",
        "批注回复记录缺少段落标识" => "Reply record lacks a paragraph ID",
        "批注已锁定" => "Annotation locked",
        "批注文字或图片缺少所属段落" => {
            "Comment text or image has no owning paragraph"
        }
        "批注标记缺少编号" => "Comment marker has no ID",
        "批注段落标识无效" => "Invalid comment paragraph ID",
        "批注状态记录重复" => "Duplicate comment status record",
        "批注编号重复" => "Duplicate comment ID",
        "批注缺少编号" => "Comment ID missing",
        "批注范围起点重复" => "Duplicate comment range start",
        "批注解决状态无效" => "Invalid resolved status",
        "批量转换已取消" => "Batch conversion canceled",
        "找不到原单元格" => "Original cell not found",
        "找不到来源页" => "Source page not found",
        "找不到该批注" => "Annotation not found",
        "拖选范围内没有连续文字" => "No continuous text in selection",
        "按当前筛选结果排印。" => " Current filters apply.",
        "按接受修订后的正文导出，修订记录省略" => {
            "Export reflects accepted changes. Revision history omitted."
        }
        "按最终版本省略已删除的表格行" => {
            "Deleted table rows omitted from final version"
        }
        "排印已取消" => "Printing canceled",
        "排名筛选" => "Top values filter",
        "排序草稿涉及受保护的工作表" => "Sort draft involves a protected sheet",
        "排序草稿缺少原筛选区域" => "Original filter range missing from sort draft",
        "排序草稿超出明细区域" => "Sort draft exceeds data range",
        "插入修订" => "Inserted text revision",
        "插入后地址超出工作表范围" => "Address outside worksheet after insertion",
        "插列会挤出 XFD 列的列设置" => "Insertion would push column settings beyond XFD",
        "插列后公式引用超出 XFD 列" => "Column insertion would move a reference past XFD",
        "数学公式" => "Math equation",
        "整行引用无效" => "Invalid whole-row reference",
        "文件不是 UTF-8 编码" => "File is not UTF-8",
        "文件为只读" => "File is read-only",
        "文件为只读，请另存副本" => "File is read-only. Save a copy.",
        "文件位置再次变化，请等待目录刷新" => {
            "File moved again. Wait for folder refresh."
        }
        "文件使用混合换行" => "File has mixed line endings",
        "文件扩展名已更改，可另存本地副本" => {
            "File extension changed. Save a local copy."
        }
        "文件类型与正文部件不符" => "File type does not match main document part",
        "文字提取已取消" => "Text extraction canceled",
        "文字起始标签无效" => "Invalid start tag in text",
        "文末分节设置" => "Final section settings",
        "文档中没有此段落样式" => "Paragraph style not found in the document",
        "文档样式含 DTD" => "Document styles contain a DTD",
        "文档样式存在循环引用" => "Cycle in document style references",
        "文档缺少列表层级定义" => "List level definition missing",
        "文档缺少列表编号定义" => "List numbering definition missing",
        "无效共享字符串索引" => "Invalid shared string index",
        "无效单元格地址" => "Invalid cell address",
        "无效布尔值" => "Invalid Boolean value",
        "无效的 PDF 批注内容" => "Invalid PDF annotation content",
        "无效的 PDF 裁切框" => "Invalid PDF crop box",
        "无效的 Word 表格列数" => "Invalid number of columns in Word table",
        "无效的合并单元格" => "Invalid merged cell",
        "无效的导出页码范围" => "Invalid export page range",
        "无效的布尔公式结果" => "Invalid Boolean formula result",
        "无效的排印页码范围" => "Invalid print page range",
        "无效的页面尺寸" => "Invalid page dimensions",
        "无有效范围的筛选需保留原有的行状态" => {
            "A filter without a valid range must keep the original row state"
        }
        "无法保留书签动作" => "Could not preserve bookmark action",
        "无法修改此批注，请检查选区、批注位置或锁定状态" => {
            "Cannot edit annotation. Check the selection, position and lock state."
        }
        "无法写入 PDF" => "Could not write PDF",
        "无法创建 PDF" => "Could not create PDF",
        "无法创建 PDF 输出" => "Could not create PDF output",
        "无法创建用于文字读取的页面副本" => {
            "Could not create a page copy for text extraction"
        }
        "无法定位图片关系属性" => "Could not locate image relationship attribute",
        "无法定位脚注所在行" => "Could not locate footnote reference line",
        "无法定位选区文字" => "Could not locate selected text",
        "无法导入所选 PDF 页面" => "Could not import selected PDF pages",
        "无法建立排印文字标记索引" => "Could not index print text markers",
        "无法排印此页边距或纸张单位" => "Unsupported margins or paper units",
        "无法旋转 PDF 页面" => "Could not rotate PDF page",
        "无法显示非有限数值" => "Cannot display a non-finite value",
        "无法移除指向未选页面的链接" => "Could not remove links to excluded pages",
        "无法编辑的文本格式" => "Unsupported text format for editing",
        "无法解析 Markdown" => "Could not parse Markdown",
        "无法解析 Word 超链接关系" => "Could not resolve Word hyperlink relationship",
        "无法识别工作表引用的结构化表" => {
            "Cannot identify the table referenced by the sheet"
        }
        "无法读取 JPEG 尺寸" => "Could not read JPEG dimensions",
        "无法读取 PDF 批注" => "Could not read PDF annotation",
        "无法读取 PDF 批注内容" => "Could not read annotation content",
        "无法读取 PDF 文字层或文档需要密码" => {
            "Could not read PDF text layer, or the document requires a password"
        }
        "无法读取 PDF 目录" => "Could not read PDF outline",
        "无法读取 PDF 目录标题" => "Could not read PDF outline title",
        "无法读取 PDF 网页链接" => "Could not read PDF web link",
        "无法读取 PDF 页内链接" => "Could not read PDF internal link",
        "无法读取 PDF 页面" => "Could not read PDF page",
        "无法读取导出 PDF 的对象目录" => "Could not read exported PDF object catalog",
        "无法读取替代文字对应的字形" => "Could not read glyphs for replacement text",
        "无法读取表单预览" => "Could not read form preview",
        "无法读取页面字符" => "Could not read page characters",
        "无法读取页面批注" => "Could not read page annotations",
        "无法读取页面文字" => "Could not read page text",
        "无法读取页面方向" => "Could not read page rotation",
        "无法读取页面裁切框" => "Could not read page crop box",
        "无法调整 PDF 页序" => "Could not reorder PDF pages",
        "无法调整工作表地址" => "Could not adjust sheet address",
        "无法载入 PDF 对象" => "Could not load PDF object",
        "日期组" => "Date group",
        "旧式图形（VML）" => "Legacy graphic (VML)",
        "明细含带额外计算属性的公式，无法保留其行语义" => {
            "Cannot preserve row semantics for formulas with extra calculation attributes"
        }
        "暂不支持图片填充偏移" => "Image fill offsets unsupported",
        "暂不支持图片描边" => "Image strokes unsupported",
        "暂不支持图片效果边距" => "Image effect margins unsupported",
        "暂不支持多栏排印" => "Multi-column printing is unsupported",
        "暂不支持异形图片" => "Non-rectangular images unsupported",
        "暂不支持旋转或翻转的图片" => "Rotated or flipped images unsupported",
        "暂不支持此图片的定位、特效或形状" => {
            "Unsupported image positioning, effect or shape"
        }
        "暂不支持表格内的手动分页" => {
            "Manual page breaks inside tables are unsupported"
        }
        "暂不支持裁剪图片" => "Cropped images unsupported",
        "暂不支持装订边" => "Gutter margins are unsupported",
        "暂不支持该分节页码格式" => "Unsupported section page number format",
        "暂不支持跨行或被打印范围截断的合并单元格" => {
            "Merged cells spanning rows or crossing print boundaries are unsupported"
        }
        "暂不支持这种分节方式" => "Unsupported section break",
        "暂不支持链接或多重图像来源" => "Linked or multiple image sources unsupported",
        "暂不支持零行距排印" => "Zero line spacing is unsupported for printing",
        "暂不能随工作表结构修改更新此工作簿定义名称" => {
            "Cannot update this defined name after a structural change"
        }
        "替换记录属于其他文档" => "Replacement belongs to another document",
        "最终排印与已核定的各节页数不符" => {
            "Final layout does not match verified section page counts"
        }
        "最终正文" => "Final text",
        "未命名书签" => "Untitled bookmark",
        "未找到 Office 正文部件" => "Office document part not found",
        "未找到图片关系" => "Image relationship not found",
        "未找到所选的行内图片" => "Selected inline image not found",
        "未找到文档引用的部件" => "Referenced document part not found",
        "未找到正文结束位置" => "End of document body not found",
        "未知的行显隐状态" => "Unknown row visibility state",
        "未选择" => "Not selected",
        "本地图片路径无效" => "Invalid local image path",
        "本地目标不存在" => "Local target does not exist",
        "本地路径无效" => "Invalid local path",
        "查找已取消" => "Find canceled",
        "标签已切换到其他文件版本" => "Tab now points to a different file version",
        "标题目标必须是普通文件" => "Heading target must be a regular file",
        "格式修订" => "Formatting revision",
        "横向合并单元格" => "Horizontally merged cells",
        "正文 XML 不完整" => "Incomplete body XML",
        "正文 XML 层级无效" => "Invalid body XML hierarchy",
        "正文包含无法表示的 Word 对象，导出将省略该对象" => {
            "An unsupported Word object will be omitted"
        }
        "正文含批注。可仅导出正文，或在文末附上批注、作者和引用文字。" => {
            "The document contains comments. Export the body only, or append comments with their authors and quoted text."
        }
        "正文含无法写入 Word 的控制字符" => {
            "Text contains control characters that Word cannot store"
        }
        "正文域" => "Document field",
        "正文已变化，请重新查找" => "Body text changed. Search again.",
        "正文开头" => "Start of document",
        "正文引用的批注部件缺失，可仅导出正文" => {
            "Comments part missing. Export the body only."
        }
        "正文缺少 Word 文档根元素" => "Word document root missing",
        "正文行超过可排印区域" => "Body line exceeds printable area",
        "正文部件关系无效" => "Invalid main document relationship",
        "正文部件缺少路径" => "Main document part path missing",
        "此 PDF 含暂时无法保留的书签动作" => {
            "PDF contains an unsupported bookmark action"
        }
        "此 PDF 的保护、签名或表单限制页面整理" => {
            "PDF protection, signature or forms restrict page organization"
        }
        "此 PDF 的保护或签名限制批注写入" => {
            "PDF protection or signature restricts annotation edits"
        }
        "此 PDF 限制批注写入" => "PDF restricts annotation edits",
        "此 PDF 限制页面提取" => "PDF restricts page extraction",
        "此 PDF 限制页面整理" => "PDF restricts page organization",
        "此公式含暂不支持的表达式，无法调整其引用" => {
            "Cannot adjust references in this unsupported expression"
        }
        "此列含数字、日期或公式；当前仅支持文本和空白的值筛选" => {
            "This column contains numbers, dates or formulas. Value filtering supports text and blanks."
        }
        "此列没有可重新应用的条件" => "No condition to reapply for this column",
        "此单元格为只读" => "This cell is read-only",
        "此工作簿含尚不能随工作表结构修改更新的扩展节点" => {
            "Workbook extensions prevent updating sheet structure"
        }
        "此平台尚未接入安全移动" => "Safe move is unavailable on this platform",
        "此平台尚未接入工作表排印" => {
            "Worksheet printing is unavailable on this platform"
        }
        "此平台的 PDF 阅读尚未接入" => "PDF reading is unavailable on this platform",
        "此文档启用了编辑保护" => "Editing protection is enabled for this document",
        "此文档要求记录修订，当前以只读方式打开" => {
            "This document requires change tracking and is open read-only"
        }
        "此条目不支持目录操作" => "Folder operations are unavailable for this item",
        "此段文字已更改，无法重放之前的输入" => {
            "Paragraph text changed. Cannot replay previous input."
        }
        "此段落包含当前无法可靠修改的结构" => {
            "Paragraph contains a structure that cannot be reliably edited"
        }
        "此段落含保护或修订，无法替换图片" => {
            "Paragraph contains protection or revisions. Image replacement unavailable."
        }
        "此段落无法可靠修改样式" => "This paragraph's style cannot be reliably edited",
        "此段落的对齐属性无法可靠修改" => {
            "This paragraph's alignment cannot be reliably edited"
        }
        "此版本暂不编辑含二进制字符、旧式或混合换行的文件" => {
            "Files with binary characters, legacy or mixed line endings cannot be edited"
        }
        "此筛选包含暂不支持的设置，已保留原条件。当前支持文本、空白和数值比较筛选" => {
            "Original filter kept. Supported filters are text, blanks and numeric comparisons."
        }
        "此结构化表没有明细行" => "Table contains no data rows",
        "此选区跨越 Markdown 语法边界，请选择正文文字" => {
            "Selection crosses a Markdown syntax boundary. Select body text."
        }
        "此项不支持所选排印方式" => "This item does not support the selected print mode",
        "此项已跳过" => "Item skipped",
        "段前分页设置省略" => "Page break before paragraph omitted",
        "段落不存在" => "Paragraph not found",
        "段落位置已变化" => "Paragraph position changed",
        "段落已变化，请重新查找" => "Paragraph changed. Search again.",
        "段落已更改，无法重放替换操作" => {
            "Paragraph changed. Cannot replay replacement."
        }
        "段落没有可移除的属性" => "Paragraph has no removable properties",
        "段落缩进超过可排印宽度" => "Paragraph indent exceeds printable width",
        "没有可见工作表" => "No visible worksheets",
        "浮动图片转为正文行内图片，环绕与定位省略" => {
            "Floating image exported inline. Wrapping and positioning omitted."
        }
        "渲染尺寸超出范围" => "Rendering dimensions out of range",
        "源文件位置已变化，请重新预览" => "Source file moved. Refresh the preview.",
        "目录层级无效" => "Invalid outline hierarchy",
        "目录已移出工作区" => "Folder moved outside the workspace",
        "目录已移动或不再是普通目录" => {
            "Folder moved or is no longer a regular directory"
        }
        "目标已存在，请为导出文件选择新名称" => {
            "Destination exists. Choose another export name."
        }
        "目标已被替换，请重新预览" => "Destination replaced. Refresh the preview.",
        "目标是输入文件、已打开文档、队列目标或非普通文件，无法覆盖" => {
            "Cannot replace an input, open document, queued destination or non-regular file"
        }
        "目标类型已变化，请重新预览" => {
            "Destination type changed. Refresh the preview."
        }
        "目标自预览后已变化，请重新预览" => {
            "Destination changed after preview. Refresh the preview."
        }
        "目标页码超出范围" => "Destination page out of range",
        "相邻表格行没有可选择的段落" => {
            "Adjacent table row has no selectable paragraph"
        }
        "磁盘文件已被修改，请另存副本" => "File changed on disk. Save a copy.",
        "磁盘文件正在写入，等待下一次检查" => {
            "Disk file is being written. Waiting for next check."
        }
        "移动修订" => "Moved text revision",
        "移动后公式引用将超出工作表行范围" => {
            "Moving the formula would place a reference outside the sheet"
        }
        "移动记录已过期" => "Move record expired",
        "移除链接会改变正文排版，请调整链接文字" => {
            "Removing the link changes the layout. Adjust its text."
        }
        "空页码域" => "Empty page number field",
        "符号字体字符" => "Symbol font character",
        "等" => " and others",
        "筛选与工作表结构冲突" => "Filter conflicts with worksheet structure",
        "筛选列地址无效" => "Invalid filter column address",
        "筛选列缺少筛选区域" => "Filter column has no filter range",
        "筛选列缺少索引" => "Filter column index missing",
        "筛选列越界" => "Filter column out of range",
        "筛选区域与原工作表不一致" => "Filter range differs from the original sheet",
        "筛选区域未覆盖整条表记录，无法移动明细" => {
            "Filter range omits part of a record. Cannot move data rows."
        }
        "筛选区域缺少引用" => "Filter range reference missing",
        "筛选范围缺少地址" => "Filter range address missing",
        "筛选草稿找不到工作表" => "Worksheet not found for filter draft",
        "筛选草稿的列重复或超出范围" => {
            "Duplicate or out-of-range column in filter draft"
        }
        "筛选草稿的区域不一致" => "Draft filter ranges differ",
        "筛选草稿的数值条件无效" => "Invalid numeric condition in filter draft",
        "筛选草稿超出工作表区域" => "Filter draft extends beyond the sheet",
        "粘贴区域超出工作表可见范围" => "Paste range exceeds visible worksheet area",
        "粘贴区域超过单次剪贴板容量，请分批粘贴" => {
            "Paste range exceeds clipboard limit. Paste in smaller batches."
        }
        "系统字体缺少部分文字，请安装相应语言字体后重新导出" => {
            "Some characters are missing from system fonts. Install the appropriate fonts and export again."
        }
        "系统阅读器重新打开后的页数发生变化" => {
            "System reader reported a different page count after reopening"
        }
        "索引颜色缺少 RGB 值" => "Indexed color has no RGB value",
        "纵向合并单元格" => "Vertically merged cells",
        "纸张、缩放或页边距无效" => "Invalid paper, scale or margins",
        "纸张的可排印区域无效" => "Invalid printable area",
        "组合公式暂不支持修改工作表结构" => {
            "Grouped formulas prevent structural changes"
        }
        "结构化表关联外部数据，无法移动明细" => {
            "Cannot move rows of a table linked to external data"
        }
        "结构化表定义无效" => "Invalid table definition",
        "结构化表排序记录重复" => "Duplicate table sort record",
        "结构化表汇总行数无效" => "Invalid number of table total rows",
        "结构化表筛选区域无效" => "Invalid table filter range",
        "结构化表筛选区域超出表范围" => "Filter range extends beyond the table",
        "结构化表缺少有效的单元格范围" => "Table has no valid cell range",
        "结构化表缺少有效的筛选区域" => "Table has no valid filter range",
        "编辑快照与预览的文件或格式不符" => {
            "Editing snapshot does not match the previewed file or format"
        }
        "缺少 Markdown 扩展" => "Markdown extension missing",
        "缺少书签目标" => "Bookmark destination missing",
        "缺少公式正文" => "Formula text missing",
        "缺少公式结束标签" => "Formula closing tag missing",
        "缺少列定义" => "Column definition missing",
        "缺少单元格值节点" => "Cell value node missing",
        "缺少单元格坐标" => "Cell coordinate missing",
        "缺少单元格结束标签" => "Cell closing tag missing",
        "缺少原文件句柄" => "Original file handle missing",
        "缺少合并单元格范围" => "Merged cell range missing",
        "缺少工作簿根元素" => "Workbook root element missing",
        "缺少工作表数据" => "Worksheet data missing",
        "缺少工作表数据区域" => "Sheet data region missing",
        "缺少已用范围" => "Used range missing",
        "缺少文件名" => "File name missing",
        "缺少目标目录" => "Destination folder missing",
        "缺少草稿目录" => "Draft folder missing",
        "缺少输出文件名" => "Output file name missing",
        "缺少输出目录" => "Output folder missing",
        "缺少页内链接" => "Internal link missing",
        "缺少页眉页脚段落" => "Missing header or footer paragraph",
        "脚注包含段落修订、列表或分页设置" => {
            "Footnote contains paragraph revisions, lists or pagination settings"
        }
        "脚注及其引用省略" => "Footnotes and references omitted",
        "脚注引用" => "Footnote reference",
        "脚注引用指向分隔符" => "Footnote reference points to a separator",
        "脚注引用编号重复" => "Duplicate footnote reference ID",
        "脚注引用缺少编号" => "Footnote reference missing ID",
        "脚注编号重复" => "Duplicate footnote ID",
        "脚注缺少编号" => "Footnote ID missing",
        "脚注行超过续页的可排印区域" => "Footnote line exceeds continuation page area",
        "脚注首行与其引用行超过可排印区域" => {
            "Footnote and reference line exceed printable area"
        }
        "自定义筛选" => "Custom filter",
        "自定义编号样式按十进制列表导出" => {
            "Custom numbering exported as a decimal list"
        }
        "草稿不属于当前恢复目录" => "Draft is outside the current recovery folder",
        "草稿中的 PDF 页码无效" => "Invalid PDF draft page number",
        "草稿中的新增段落位置无效" => "Invalid inserted paragraph position in draft",
        "草稿包含受保护图片" => "Draft contains a protected image",
        "草稿包含无法安全修改的段落" => {
            "Draft contains a paragraph that cannot be safely edited"
        }
        "草稿包含无法重建的表格行" => {
            "Draft contains a table row that cannot be reconstructed"
        }
        "草稿已更新，请刷新后重新选择" => {
            "Draft changed. Refresh and select it again."
        }
        "草稿无法安全移除整张表格" => "Draft cannot safely remove the entire table",
        "草稿段落位置无效" => "Invalid draft paragraph position",
        "草稿段落结构重复" => "Duplicate paragraph structure in draft",
        "草稿没有为最后一行保留输入位置" => {
            "Draft has no editing position for the last row"
        }
        "行内图片没有可排印空间" => "No room to print inline image",
        "行列均隐藏" => "Hidden rows and columns",
        "行号超出工作表范围" => "Row number outside worksheet",
        "行号超过工作表范围" => "Row number exceeds worksheet bounds",
        "行显隐草稿的行号或范围无效" => {
            "Invalid row number or range in visibility draft"
        }
        "表格位置无效" => "Invalid table position",
        "表格内容或位置已变化" => "Table contents or position changed",
        "表格列宽不足以排印正文" => "Table column too narrow for text",
        "表格列数与网格不符" => "Table columns do not match grid",
        "表格单元格修订" => "Table cell revision",
        "表格引用行与脚注首行超过单页可排印区域" => {
            "Table reference and first footnote line exceed page height"
        }
        "表格文字或间距超过单页高度" => "Table text or spacing exceeds page height",
        "表格行草稿无效" => "Invalid table row draft",
        "表格行首或行尾的省略单元格" => {
            "Omitted cells at the beginning or end of a row"
        }
        "覆盖已有文件" => "Replace existing file",
        "视图坐标无效" => "Invalid view coordinates",
        "计算配置重复" => "Duplicate calculation settings",
        "该图片旁缺少可编辑的文字段" => {
            "There is no editable text run next to the image"
        }
        "请使用 .csv 扩展名" => "Use the .csv extension",
        "请使用 .docx 扩展名" => "Use the .docx extension",
        "请使用 .pdf 扩展名" => "Use the .pdf extension",
        "请使用 .txt 扩展名" => "Use the .txt extension",
        "请使用 .xlsx 扩展名" => "Use the .xlsx extension",
        "请使用 Markdown 扩展名" => "Use a Markdown extension",
        "请使用单段普通文字作为替换内容" => {
            "Use plain text from one paragraph as replacement"
        }
        "请保留至少一列可见列" => "Keep at least one column visible",
        "请保留至少一行可见行" => "Keep at least one row visible",
        "请保留行内图片占位符" => "Keep inline image placeholders",
        "请先打开带工作表筛选区域的报价单" => {
            "Open a quote with a sheet filter range first"
        }
        "请先生成完整预览，再选择页码" => {
            "Generate the full preview before choosing pages"
        }
        "请勾选至少一个值或空白" => "Select at least one value or blank",
        "请在文字上开始和结束拖选" => "Start and end the selection on text",
        "请检查公式、工作表名称和引用；当前支持算术、百分比、SUM、COUNT、COUNTA、COUNTIF、SUMIF、COUNTIFS、SUMIFS、AVERAGEIF、AVERAGEIFS、MIN、MAX、AVERAGE、ROUND、ROUNDUP、ROUNDDOWN、VLOOKUP、XLOOKUP、IF、IFERROR、IFNA、NA 和可见行 SUBTOTAL(101/102/103/104/105/109)" => {
            "Check the formula, sheet names and references. Supported functions include SUM, COUNT, COUNTA, COUNTIF, SUMIF, COUNTIFS, SUMIFS, AVERAGEIF, AVERAGEIFS, MIN, MAX, AVERAGE, ROUND, ROUNDUP, ROUNDDOWN, VLOOKUP, XLOOKUP, IF, IFERROR, IFNA, NA and visible-row SUBTOTAL(101/102/103/104/105/109), plus arithmetic and percentages."
        }
        "请输入备注内容" => "Enter a note",
        "请输入备注内容并选择有效位置" => {
            "Enter note text and choose a valid position"
        }
        "请输入完整文本，筛选空白请勾选“空白”" => {
            "Enter an exact text value, or select Blank to filter empty cells"
        }
        "请输入搜索文字并指定结果上限" => "Enter search text and a result limit",
        "请输入搜索文字并指定结果数" => "Enter search text and a result count",
        "请输入有效数值" => "Enter a valid number",
        "请输入有效的单个文件名" => "Enter a single valid file name",
        "请输入有效的搜索文字并指定结果数" => {
            "Enter valid search text and a result count"
        }
        "请输入有效的链接地址" => "Enter a valid link address",
        "请输入有限数值，例如 >=7 或 >=7 && <10" => {
            "Enter a finite number, such as >=7 or >=7 && <10"
        }
        "请选择 Markdown 扩展名" => "Choose a Markdown extension",
        "请选择 Markdown、DOCX 或 XLSX 扩展名" => {
            "Choose a Markdown, DOCX or XLSX extension"
        }
        "请选择 PDF 文件" => "Choose a PDF file",
        "请选择 PNG 或 JPEG 图片" => "Choose a PNG or JPEG image",
        "请选择包含表头和至少一行明细的区域，例如 A1:D6" => {
            "Select a header and at least one data row, for example A1:D6"
        }
        "请选择可安全删除的普通表格行" => {
            "Select a regular table row that can be safely removed"
        }
        "请选择可编辑的文本单元格" => "Select an editable text cell",
        "请选择可编辑的文本或空白单元格" => "Select an editable text or empty cell",
        "请选择可编辑的普通正文段落。表格、受保护段落和分节符段落暂不支持插入段落" => {
            "Select an editable body paragraph. Paragraph insertion is unavailable for tables, protected paragraphs and section breaks."
        }
        "请选择可编辑的空白或数值单元格" => {
            "Select an editable empty or numeric cell"
        }
        "请选择可设置格式的 Markdown 正文" => "Select Markdown text to format",
        "请选择同一段落中的链接文字，避开代码和链接语法边界" => {
            "Select link text in one paragraph, outside code and link syntax"
        }
        "请选择工作区中的普通文件或文件夹" => {
            "Select a regular file or folder within the workspace"
        }
        "请选择当前工作区中的目标文件夹" => {
            "Choose a destination folder within this workspace"
        }
        "请选择当前工作区内的子目录" => "Choose a subfolder within this workspace",
        "请选择文件" => "Select a file",
        "请选择普通文件" => "Select a regular file",
        "请选择普通正文段落。表格、修订、书签端点、图片和分节符段落暂不支持整段删除" => {
            "Select a regular body paragraph. Whole-paragraph deletion is unavailable for tables, revisions, bookmark endpoints, images and section breaks."
        }
        "请选择普通表格行。合并单元格、修订、域和嵌套表格需保留原结构" => {
            "Select a regular table row. Merged cells, revisions, fields and nested tables require their original structure."
        }
        "请选择筛选区域内的列" => "Select a column inside the filter range",
        "请选择筛选区域内的排序列" => "Select a sort column within the filter range",
        "跨段页码域暂不支持" => "Page number fields across paragraphs unsupported",
        "跳过同名目标" => "Skip duplicate destination",
        "输入文件与转换方向不匹配" => "File type does not match the conversion",
        "输出 PDF 的页数或书签目标发生变化" => {
            "Output PDF page count or bookmark destinations changed"
        }
        "输出 PDF 的页数或目录目标发生变化" => {
            "Output PDF page count or outline destinations changed"
        }
        "输出位置必须是目录" => "Output location must be a folder",
        "输出目录位置已变化，请重新预览" => {
            "Output folder moved. Refresh the preview."
        }
        "输出路径无效" => "Invalid output path",
        "这段内容会改变表格结构，请调整单元格文字" => {
            "This text changes the table structure. Adjust the cell content."
        }
        "选区" => "Selection",
        "选区包含筛选表头，请选择表头下方的明细行" => {
            "Selection includes the filter header. Select data rows below it."
        }
        "选区没有可见单元格" => "No visible cells in selection",
        "选择的结构化表筛选区域已变化" => "Selected table filter range changed",
        "重名，另取文件名" => "Duplicate name: use another name",
        "重排后目录目标发生变化" => "Outline destination changed after reordering",
        "重新打开后批注内容发生变化" => "Annotation contents changed after reopening",
        "重新打开后批注发生变化" => "Annotations changed after reopening",
        "重新打开后页面方向、尺寸或批注数量发生变化" => {
            "Page rotation, dimensions or annotation count changed after reopening"
        }
        "重新打开后页面方向发生变化" => "Page rotation changed after reopening",
        "链接所在的正文已更改" => "Text around the link changed",
        "链接文字" => "Link text",
        "隐藏文字" => "Hidden text",
        "隐藏文字省略" => "Hidden text omitted",
        "需要可读取的 PNG 或 JPEG 图片" => "A readable PNG or JPEG is required",
        "非标题书签的链接仅保留显示文字" => {
            "Only link text is kept for bookmarks outside headings"
        }
        "页内链接类型发生变化" => "Internal link type changed",
        "页眉" => "Header",
        "页眉和页脚引用同一关系" => "Header and footer share the same relationship",
        "页眉页脚 XML 不完整" => "Incomplete header or footer XML",
        "页眉页脚包含 DTD" => "Header or footer contains a DTD",
        "页眉页脚占满整页" => "Header and footer occupy the entire page",
        "页眉页脚压缩后的空间不足以排印表格行" => {
            "Header and footer leave too little room for a table row"
        }
        "页眉页脚含暂不支持的表格、图形或格式" => {
            "Header or footer contains unsupported table, graphic or formatting"
        }
        "页眉页脚域嵌套或不完整" => "Nested or incomplete header or footer field",
        "页眉页脚段落不完整" => "Incomplete header or footer paragraph",
        "页眉页脚类型无效" => "Invalid header or footer type",
        "页眉页脚缺少关系标识" => "Header or footer relationship ID missing",
        "页眉页脚部件类型无效" => "Invalid header or footer part type",
        "页眉页脚重复引用" => "Duplicate header or footer reference",
        "页码域不完整" => "Incomplete page number field",
        "页码或渲染尺寸超出范围" => "Page number or rendering dimensions out of range",
        "页码超出范围" => "Page number out of range",
        "页脚" => "Footer",
        "页面图像不完整" => "Incomplete page image",
        "页面图像长度异常" => "Invalid page image length",
        "页面渲染尺寸超出范围" => "Page rendering dimensions out of range",
        "页面结构重复引用同一个文字标记" => {
            "Page structure references a text marker more than once"
        }
        "页面绘制已取消" => "Page rendering canceled",
        "颜色值无效" => "Invalid color",
        "颜色筛选" => "Color filter",
        "默认段落" => "Default paragraph",
        _ => source,
    }
}

/// Format either translation with the same typed arguments.
#[macro_export]
macro_rules! ui_format {
    ($zh:literal, $en:literal $(, $args:expr)* $(,)?) => {
        if $crate::i18n::english() { format!($en $(, $args)*) } else { format!($zh $(, $args)*) }
    };
}
