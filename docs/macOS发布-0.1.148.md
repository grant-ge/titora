# Titora 0.1.148 · macOS Apple Silicon

2026-12-14 · [对应源码](https://github.com/grant-ge/titora/commit/1abbccb16563b2a50b94e53ca382a59244bd96fa) · [功能说明与限制](Office与PDF实施与验收.md) · [上一版](macOS发布-0.1.147.md)

本页记录本地签名交付件。GitHub Releases 的公开下载仍为 0.1.147。本次未发布 Windows 安装包。

## 更新摘要

- **交付报价**　工作表 CSV 可以只导出可见行列，也可以仅导出选区内的可见部分。批量转换可逐份选择范围。填充公式前会列出修改、覆盖和跳过的数量，确认后可一次撤销。支持 IF、IFERROR 与一维精确匹配的 XLOOKUP。
- **审阅合同**　按作者和增删类型查看已有修订，或在双栏对照两份文件的最终正文。普通段落支持局部文字格式和整组接受、拒绝修订。对照不涵盖图片、版式、页眉页脚。
- **处理 PDF**　用缩略图定位页面，按指定顺序导出多个区间。可主动在本机识别扫描页，并在打开的文档中使用识别结果。普通表单支持单行文本、勾选和单选，填写后另存副本。
- **核对金额**　从合同、表格、PDF 逐项取值，确认人民币金额和含税口径后按分比较。来源失效需要重新取值，OCR 结果需回看原图。

## 签名和校验

| 项目 | 核验结果 |
| --- | --- |
| 文件 | `Titora-0.1.148-macOS-arm64-signed.dmg` |
| 大小 | 268,286,928 字节，约 255.9 MiB |
| SHA-256 | `4b4e0fe05aef6c4b07a0745901a509f4079049835fbcf95bc65b7e910f7291c4` |
| 签名 | Developer ID Application，应用已启用 Hardened Runtime。应用和 DMG 均含安全时间戳 |
| Apple 公证 | Accepted，票据已装订并验证。提交编号为 `2c5c9fd1-8ee7-49cc-a55b-198118d9c937` |
| Gatekeeper | DMG 和只读挂载的 Titora.app 均通过 |

本版保留应用标识。重新编译主程序并生成第三方声明。复用 0.1.147 已签名的离线阅读组件，核对 Helpers 下 2,360 项及 DjVuLibre 下 22 项的文件摘要或符号链接。建议使用 macOS 14 或更高版本运行随包的 calibre。

将 DMG 和同名的 `.dmg.sha256` 放在同一目录，再执行以下命令。核对成功后打开磁盘映像，将 Titora 拖到「应用程序」，推出映像并从「应用程序」启动。

```sh
dmg=Titora-0.1.148-macOS-arm64-signed.dmg
shasum -a 256 -c "$dmg.sha256"
codesign --verify --strict "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
```

## 验收与边界

- Rust 工作区默认通过 357 项。67 项默认忽略中补跑 65 项，合计 422 项通过、0 项失败。另两项为外部电子书样本和 5 万文件目录压力测试。构建工具通过 56 项、跳过 1 项，回归选择器通过 9 项。格式检查、无原生验收入口的桌面编译检查及 PDFium 后端编译检查通过。
- [签名应用](验收数据/0.1.148/signed-checks.json)通过启动、办公窗口、双栏外部冲突、Markdown 任务、原生对话框和两种后台恢复检查。两种恢复均保留 4 份文档和第 3 页 PDF 阅读位置。
- [版本升级样本](验收数据/0.1.148/upgrade.json)由 0.1.147 写入，0.1.148 恢复 Markdown 任务草稿和双栏冲突后另存。使用临时资料目录。含本版新增修订或格式操作的草稿，降级前请先另存并重开核对。
- [签名版离线 OCR 复测](验收数据/0.1.148/ocr-signed.json)使用 32 页清晰英文合成扫描图，640 个指定位置的编号命中 635 个，漏 5 个，多报 0 个。首张 1,966 毫秒，后续单页 P95 为 727 毫秒，识别子进程最大 RSS 为 126.0 MiB。耗时不含 PDF 渲染。
- 只读挂载公证后的 DMG，核对应用版本和签名，逐字节比对主程序。包内办公窗口验证通过。另验证 EPUB、KEPUB、FB2、FB2.ZIP、FBZ、MOBI、AZW、AZW3、AZW4、PRC、CBZ、CBR、CB7、DjVu 共 14 种样本的打开与阅读位置记录，并用随包 calibre 转换 MOBI，核对中文正文。未逐页检查排版。
- 本轮未验证 Windows 实机、干净系统安装、系统剪贴板快捷键、真实 Office 与 Acrobat 全量往返、复杂中文扫描件识别率或多窗口长时间内存压力。已测的识别样本和资源数据见[实施报告](Office与PDF实施与验收.md)。
