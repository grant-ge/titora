# Titora

简体中文 · [English](README.md) · [产品主页](https://grant-ge.github.io/titora/zh/)

Titora 是一款本地文档工作台，可以编辑 Word 和 Markdown、核对 Excel 表格、阅读电子书和 PDF。直接打开已有文件夹，按关键词搜索，就能跳到对应的段落、单元格或页面。

![Titora 桌面预览，段落工具位于合同正文上方](site/assets/word-zh.webp)

## 在 Ubuntu 上安装（amd64）

已在 Ubuntu 24.04 和 26.04.1 上验证安装。下载 [Titora 0.1.151-3 DEB](https://github.com/grant-ge/titora/releases/download/v0.1.151-linux.3/titora_0.1.151-3_amd64.deb) 和 [SHA-256 校验文件](https://github.com/grant-ge/titora/releases/download/v0.1.151-linux.3/titora_0.1.151-3_amd64.deb.sha256)，退出旧版，在下载目录执行以下命令。

```sh
sha256sum -c titora_0.1.151-3_amd64.deb.sha256 &&
  sudo apt install --fix-broken --no-remove ./titora_0.1.151-3_amd64.deb
```

此命令也可修复旧版缺少 cmark-gfm 依赖导致的安装中断。DEB 未签名，运行需要支持 Vulkan 的桌面环境。横向扫描页的 OCR 高亮可能偏离文字。[Linux 功能、限制与 Ubuntu 验收记录](docs/Linux发布-0.1.151-3.md)

## 在 Apple 芯片 Mac 上安装

打开 [`Titora-0.1.151-macOS-arm64-signed.dmg`](https://github.com/grant-ge/titora/releases/download/v0.1.151/Titora-0.1.151-macOS-arm64-signed.dmg)，将 **Titora** 拖入「应用程序」，推出磁盘映像，再从「应用程序」打开。升级旧版时请选择「替换」。安装包已通过 Apple 公证，下载约 11.2 MiB，应用占用约 38 MiB，保留 DjVuLibre。[0.1.151 更新内容、签名与校验值](docs/macOS发布-0.1.151.md) · [发布页](https://github.com/grant-ge/titora/releases/tag/v0.1.151) · [SHA256SUMS.txt](https://github.com/grant-ge/titora/releases/download/v0.1.151/SHA256SUMS.txt)

- **后续升级**　从 0.1.151 起，选择「Titora → 检查更新…」。先保存文档，再确认更新。Titora 校验安装包和签名后，原位替换 `/Applications/Titora.app`。
- **Finder 打开文件夹**　首次选择「Titora → 启用 Finder 文件夹快速操作…」。之后右键点按文件夹，在「快速操作」或「服务」下选择「用 Titora 打开」。
- **Kindle 阅读**　首次打开无 DRM 的 MOBI、AZW、AZW3 或 PRC 时，按提示将 [calibre](https://calibre-ebook.com/download_osx) 安装到「应用程序」，再重新打开原书。EPUB、AZW4 和 DjVu 可直接阅读。

打开 Word 或 Excel 时，**新版功能区**默认展开「开始」。双栏编辑时，点击合同或报价表即可切换工具。按 `Ctrl+F1` 收起或展开，Excel 公式栏始终保留。[查看实机截图](docs/Word与Excel功能区设计.md)

## Markdown 阅读模式

在单栏编辑或分栏预览中，点右上角「阅读」收起编辑区，排版后的正文会在文档区居中。点原位的「编辑」回到原来的布局和光标位置。也可以按 `⌘⇧R`（Windows 用 `Ctrl+Shift+R`）切换。

阅读时可以复制文字、打开链接和使用大纲。按住 Shift 点击正文，就能回到该段源码。任务和表格在阅读时只读。[分栏与阅读实机截图](docs/功能区布局.md#markdown-阅读模式)

## 使用多个文件夹

在同一窗口打开多个文件夹，左侧按目录纵向排列。切换标签时，侧栏会定位到当前文件。选择「关闭目录」会同时关闭属于该目录的标签。若有未保存的修改，Titora 会列出文件，让你一次选择全部保存、放弃修改或取消。其他目录可以继续使用。

按 ⌘P 搜索文件，用上下键选择，按回车打开。宽窗中将指针移到标签上，点 × 可单独关闭这份文档。保存后继续输入，状态栏会立即显示「未保存」。

## 支持的文件格式

| 文件 | 可以做什么 |
| --- | --- |
| Word（.docx） | 编辑正文和段落样式，调整选中文字的格式，审阅修订并对照两份文档的正文。 |
| Excel（.xlsx） | 筛选和排序报价明细，向下填充公式，冻结窗格，将可见行列导出为 CSV 或将工作表导出为 PDF。 |
| Markdown（.md） | 撰写笔记，实时预览排版。超过 32 MiB 的 Markdown 可分页只读。 |
| 纯文本（.txt） | 切换阅读模式翻页，或编辑 UTF-8 文本，保存时保留原有换行方式。超过 8 MiB 的 TXT 可分页只读。 |
| 陌生后缀及无后缀文件 | 可按纯文本只读预览，支持 8 MiB 以内的 UTF-8 和带 BOM 的 UTF-16 文件。 |
| CSV、TSV | 在只读表格和源码之间切换，编号 00127 等字段保留前导零。 |
| PowerPoint（.pptx） | 按演示顺序逐页阅读文字；在 macOS 上可另开窗口查看幻灯片版式。 |
| HTML、CSS | 查看源码，macOS 上可预览静态网页和样式示例。 |
| PDF（.pdf） | 搜索文字、按指定顺序导出页面。在 macOS 和 Linux 上可离线识别扫描页，填写基础表单并另存副本。 |
| EPUB、Kobo EPUB、FictionBook（.fb2、.fbz、.fb2.zip） | 宽屏双页、窄屏单页，点页边或按方向键翻页。查找原句、摘进 Markdown 笔记，重开接着读。 |
| Kindle（.mobi、.azw、.azw3、.prc） | 通过 calibre 阅读无 DRM 的电子书。Print Replica（.azw4）可直接按原页阅读。 |
| 漫画（.cbz、.cbr、.cb7）与 DjVu | 保留原页，一次翻一张。DjVu 扫描书使用 DjVuLibre。 |

在 macOS 上安装 [SubRip 格式插件](code/plugins/README.md)，可以按时间码阅读 SRT 字幕，并在项目文件夹中搜索字幕内容。

桌面预览版提供简体中文和 English，可在「设置 → 外观 → 界面语言」切换。

## 阅读电子书和大文件

**电子书**　将指针移到页边，点圆形箭头或该侧空白处翻页。移回正文，箭头自动隐藏。首页和末页只显示可用方向。按 F6 显示阅读工具，按 Esc 收起。

**分页只读文本**　左右键换页，Page Up 和 Page Down 在页内滚动，到边界后换页。点击页码或按 ⌘G 跳页，按 ⌘F 查找，回车定位下一处。

## 从源码构建

Titora 使用 Rust 和 GPUI。Linux amd64 请使用 [Ubuntu 打包工作流](.github/workflows/linux-amd64.yml)，对应的源码标签为 `v0.1.151-linux.3`。

以下命令适用于 Apple Silicon Mac 和 Windows x64。准备 Rust、Python 3.11 或更高版本及相应平台 SDK。在 Windows 上打开 Visual Studio x64 开发者终端，并把下文的 `python3` 替换为 `py -3`。

```sh
git clone https://github.com/grant-ge/titora.git
cd titora/code
python3 scripts/build_desktop.py prepare
python3 scripts/build_desktop.py package --offline
```

首次准备会下载并校验锁定的依赖。打包脚本运行工作区测试、生成原生安装包，并使用图形会话验收文档操作。输出目录为 `code/target/packages/`。发行包信息见 [GitHub Releases](https://github.com/grant-ge/titora/releases)。

## 工程资料

- [产品需求](docs/产品需求.md) · [交互原型](code/demo/index.html) · [桌面视觉规范](docs/桌面视觉规范.md)
- [0.1.151 签名包与验收记录](docs/macOS发布-0.1.151.md) · [Markdown 阅读模式与实机截图](docs/功能区布局.md#markdown-阅读模式)
- [0.1.149 签名包记录](docs/macOS发布-0.1.149.md) · [Word 与 Excel 功能区操作和实机截图](docs/Word与Excel功能区设计.md)
- [0.1.148 签名包记录](docs/macOS发布-0.1.148.md) · [Word、Excel 与 PDF 新功能和使用限制](docs/Office与PDF实施与验收.md)
- [构建、安装和验收](docs/原生工程包复核.md) · [GitHub 构建与发行](docs/GitHub发布.md) · [迭代计划](docs/迭代计划.md)
- [架构与资源生命周期审查](docs/技术架构与资源生命周期审查-0.1.146.md) · [稳定性改造、性能复测与待查问题](docs/稳定性与资源治理实施记录.md)
- [启动、大目录性能实测与已知限制](docs/性能与稳定性改造-0.1.144.md)

修改 Rust 代码后，在 `code/` 下运行 `cargo fmt --all -- --check`。提交变更时请注明验证过的格式、平台和操作。
