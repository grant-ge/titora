# Titora 与 Word、Excel、Acrobat 的能力对照

本表保留发行版基线。源码进展见[实施与验收](Office与PDF实施与验收.md)，设计目标见[功能详细设计](Office与PDF详细设计.md)与[资源、稳定性和回归设计](Office与PDF资源与回归设计.md)。

2026-12-14 · 基线为 [Titora 0.1.147](macOS发布-0.1.147.md)（`c2bcaef`）。按[产品需求](产品需求.md)中的本地采购、合同和报价场景排序。对照 Microsoft 365 桌面应用及 Adobe Acrobat，部分能力需特定版本或 Pro。优先级是产品建议，尚未用真实用户频次和开发工期校准。

**建议先让用户能放心发出一份报价、看清客户改了哪句话、搜到扫描件里的合同号。** 其中可见区域导出最适合先交付，合同审阅可以分步做，扫描件识别需要先验证准确率与资源消耗。三者都能复用现有工作区。

## 第一批建议

| 任务 | 当前中断在哪里 | 第一版的操作与边界 | 怎样判定完成 |
| --- | --- | --- | --- |
| 只发客户应看到的报价 | CSV 会提示隐藏内容，继续后仍导出整张表。复制可见值可以绕行，但容易漏看合计 | 在「工作表 CSV」增加「全表 / 仅可见行列 / 选区内可见行列」。保留全表行为，预览列名、明细行数、被排除的行列和结果样例。批量转换也能逐份选范围 | 用下方样本验证无隐藏内容、无错列、未保存输入生效。导出过程中继续修改不改变这次快照 |
| 看清客户改动 | 能按最终正文排印，仍需人工从原稿找出改动。两份独立文件还可能都没有修订记录 | 先在「审阅」中列出 DOCX 已有文字增删，显示作者、前后文和原文位置。再在双栏「对照」中比较两份普通 DOCX，按条款、段落及普通表格单元格定位 | 点击变更能回到原处。对现有修订和算法推断分别标识。未比较的图、域、页眉等列为未覆盖，不宣称全文一致 |
| 搜到扫描附件 | PDF 文字层可搜，纯图片页里的编号无法靠文字搜索定位 | 本地按需识别无可用文字的页，先做单文件，再接入文件夹搜索。显示识别来源、页码和框选位置，允许取消、删除缓存。第一版不向原件写入文字层 | 离线从混合 PDF 找到编号并回原页。原生文字不重复命中，受限页遵守权限，未识别的页明确显示。更换文件后旧命中失效 |

## Excel · 从核价到交付

已有单元格和公式编辑、区域值复制粘贴、冻结窗格、筛选、可见明细排序、受限的行列增删、打印预览和 PDF 导出。可查 [网格操作](../code/crates/desktop/src/workspace/grid.rs)、[公式计算](../code/crates/core/src/workbook/formula.rs)、[结构修改限制](../code/crates/core/src/workbook/structure.rs)。

| 对标能力 | Titora 还可以补什么 | 建议顺序 |
| --- | --- | --- |
| [仅复制可见单元格](https://support.microsoft.com/en-us/excel/move-or-copy-cells-rows-and-columns) | 将已有[可见值复制](../code/crates/core/src/workbook/range.rs)的范围规则延伸到 [CSV 导出](../code/crates/core/src/workbook/csv.rs)。这是针对 Titora 的建议，Excel 参考的是复制行为 | 首批 |
| [向下填充公式](https://support.microsoft.com/en-gb/excel/fill-a-formula-down-into-adjacent-cells)及选择性粘贴 | 从「向下填充」起步，再加仅公式、仅格式、转置。沿用[排序时的引用移动](../code/crates/core/src/workbook/sort.rs)经验，验证绝对、混合和跨表引用。筛选时明确作用于哪些行，支持整步撤销 | 紧接首批 |
| 常用函数及错误定位 | 当前支持 VLOOKUP、IFNA、SUMIFS、COUNTIFS 和部分 SUBTOTAL 等。优先补 IF、[IFERROR](https://support.microsoft.com/en-us/excel/functions/iferror-function)、[XLOOKUP](https://support.microsoft.com/en-gb/excel/functions/xlookup-function) 精确查找。按工作簿列出待重算位置、原因和受影响的合计 | 紧接首批 |
| [输入验证](https://support.microsoft.com/en-us/excel/get-started/apply-data-validation-to-cells)及格式 | 优先让已有模板的下拉、数值范围和错误提示生效。再补金额、小数位、百分比、日期、边框与条件格式编辑。现有样式显示和保留不能代替编辑 | 第二批 |
| 表结构与分析 | 先补工作表新增、复制、重命名及引用联动，结构化表追加明细自动扩展。再评估图表和[透视表](https://support.microsoft.com/en-us/excel/get-started/create-a-pivottable-to-analyze-worksheet-data)的显示、刷新、创建，分开验收 | 第二批及以后 |

**可直接复验的报价样本**　[filtered-quote.xlsx](../code/crates/core/tests/fixtures/filtered-quote.xlsx) 有 20 个非空隐藏单元格。选择 A1:D6 并仅导出可见行列，应留下 Item、Region、Qty 三列和 Valve、Bolt、Sensor 三行明细。数量依次为 7、3、9，合计 19。CSV 中不应出现 PrivateCost、HiddenNote、WestOnly 或 ManualOnly。

该表 H7 的 `SUM(D2:D6)` 为 **191**，包含隐藏行。若导出整张表的可见区域，H7 本身仍可见。应保留公式结果并提示其引用了隐藏明细，允许改选范围。不能悄悄把它改成 19，也不能承诺只导出可见区域就已脱敏。对照[西区报价](../code/crates/core/tests/fixtures/west-table-quote.xlsx)的 `SUBTOTAL(109,D2:D6)`，可见金额 90 和 135 的小计应为 225。

## Word · 从改正文到返还审阅稿

已有[段落样式与对齐](../code/crates/core/src/word/properties.rs)、[查找替换](../code/crates/core/src/word/find.rs)、条款增删、[普通表格行操作](../code/crates/core/src/word/clauses/table.rs)、行内换图，以及[最终正文预览和批注附录](../code/crates/desktop/src/workspace/print_preview.rs)。[要求记录修订的文档](../code/crates/core/src/word.rs)当前有只读保护。

| 对标能力 | Titora 还可以补什么 | 建议顺序 |
| --- | --- | --- |
| [修订导航](https://support.microsoft.com/en-us/word/training/track-changes-in-word)与[版本比较](https://support.microsoft.com/en-gb/word/compare-document-differences-using-the-legal-blackline-option) | 先读已有修订，再比较独立版本。版本比较先只生成本地差异清单，保留两份原件 | 首批 |
| [批注对话](https://support.microsoft.com/en-gb/word/modern-comments-in-word)和审阅写回 | 原文侧边显示对话，支持新增、回复、解决。随后支持逐条接受或拒绝普通文字增删、记录自己的修改。移动、格式、嵌套修订先保留并提示 | 第二批 |
| [选中文字排版](https://support.microsoft.com/en-us/word/format-your-word-document) | 补局部加粗、下划线、字号、字体和颜色，支持跨文字片段选择。增加行距、缩进和列表层级设置，保留相邻链接和批注锚点 | 紧接首批 |
| 合同制表与长文排版 | 新建表格、插删列、调列宽、合并拆分、插入图片及缩放，再做页眉页脚、页码、分节和目录更新。优先核对跨页表头和签字页 | 第二批及以后 |

**合同验收**　[修订合同](../code/crates/core/tests/fixtures/revised-contract.docx)含两组替换，金额从 6,800.00 元改成 7,250.50 元，交付方式从“邮寄”改成“现场验收”。首版应能找到四条增删，可合并显示成两组。独立版本比较另用两份已清除修订标记的副本验证，在首段插入一句话后，后文不应全部被标为变化。写回阶段再验证只接受金额、拒绝交付方式，重开后显示 7,250.50 元和“邮寄”。

## PDF · 从阅读整理到处理回传件

已有文字搜索、目录、[高亮和备注](../code/crates/desktop/src/workspace/pdf_view/editing.rs)、[旋转调序](../code/crates/desktop/src/workspace/pdf_view/page_order.rs)、[连续页范围导出及附件合订](../code/crates/desktop/src/workspace/pdf_view/pages.rs)、文字导出。保留已填表单的显示与主动填写字段是两项独立能力。

| 对标能力 | Titora 还可以补什么 | 建议顺序 |
| --- | --- | --- |
| [扫描件识别](https://helpx.adobe.com/acrobat/desktop/create-documents/scan-documents-to-pdfs/scanned-pdf-settings.html) | 先做离线检索及定位。用中英文、倾斜、印章遮挡、混合文字层样本分别记录编号查全率、误命中、耗时和峰值内存。再评估可搜索 PDF 副本 | 首批验证 |
| [页面提取](https://helpx.adobe.com/acrobat/desktop/edit-documents/organize-pages/extract-pages.html)与整理 | 缩略图多选、拖动排序、删除、插入、替换、按不连续页码导出。检查批注、书签和内部链接是否跟随页面 | 紧接首批 |
| [填写表单](https://helpx.adobe.com/acrobat/desktop/work-with-pdf-forms/fill-sign-forms/fill-sign.html) | 先支持已有文本框、复选框和单选框，再做平面表单叠字、勾选及手写签名外观。数字证书签名和验签另行评估 | 第二批 |
| [文件比较](https://helpx.adobe.com/acrobat/desktop/share-and-review-documents/review-documents/compare-documents.html)、表格提取 | 先比较有文字层的两个版本。框选表格到工作表，保留页码与原图对照，跨页续表先让人确认 | 第二批 |
| [永久删除敏感内容](https://helpx.adobe.com/acrobat/desktop/protect-documents/redact-pdfs/redact-text.html) | 单独做副本和独立复核。覆盖文字层、原始图像、批注、元数据及历史对象。黑色标注仍可能留下原文，无法验证时不提供永久删除承诺 | 专项验证后再交付 |

**表单验收**　先用[审批单](../code/crates/core/tests/fixtures/review-form.pdf)验证原金额可读、修改后在独立阅读器仍可见、可继续填写。对[现有合订逻辑](../code/crates/core/src/pdf/assembly.rs)无法保留字段关系的页面，继续阻止生成不完整副本。扫描版审批单用另一组样本验证。

## 最值得利用的产品优势

**让用户在项目文件夹中核对同一笔金额。** Word 有版本比较，部分 Office 版本提供 [Spreadsheet Compare](https://support.microsoft.com/en-us/excel/overview-of-spreadsheet-compare)，Acrobat Pro 能比较 PDF。Titora 可把现有双栏、搜索定位和导出检查连接起来，先做一个小范围验证。

1. 用户在报价表选中含税总额，再选合同金额和交付 PDF 上的金额。记录工作表与地址、条款上下文、PDF 页码和各文件版本。
2. 核对面板并排显示原值与来源。数字分隔符可归一，币种、税口径、单位或重算状态不明时标成“待确认”。点击任一值回到原处。文件变化后重新核对。
3. 导出前汇总可定位的问题，如隐藏成本列、文字裁切、未处理修订、是否附带内部批注及未识别的扫描页。参考 [Office 文档检查器](https://support.microsoft.com/en-us/office/collab-files/remove-hidden-data-and-personal-information-by-inspecting-documents-presentations-or-workbooks)。第一版由用户指定对应关系，避免把金额相同的不同款项自动配对。

**验证优先级**　用同一组脱敏资料分别完成筛选交付、回传合同审阅和扫描件查找。记录是否切换应用、耗时、漏报的改动、错误导出的字段和找不到的编号。若主要任务是从零制作文档，应提前做文字排版和表格创建。VBA、完整数据建模、实时多人协作和任意 PDF 正文重排暂缓，等真实任务证明需求后单独评估。

## 核验范围

本次对照了桌面入口、核心实现、[已有验收记录](桌面构建与验收.md)及官方资料，直接读取了上述 XLSX、DOCX 样本。用本机已有的 macOS 测试二进制复跑 8 项，均通过，涉及 [CSV 与排序](../code/crates/core/tests/workbook.rs)、[修订和批注附录](../code/crates/core/tests/word.rs)、[扫描页和表单显示](../code/crates/core/tests/pdf_reading.rs)、[表单限制及页面合订](../code/crates/core/tests/pdf.rs)。Cargo 缓存锁占用期间未完成重新编译。未逐项实操商业软件或 Windows 安装包，建议项也尚未实现。涉及写回的功能，仍要用桌面 Word、Excel 或独立 PDF 阅读器重开验收。
