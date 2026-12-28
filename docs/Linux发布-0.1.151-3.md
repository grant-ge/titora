# Titora 0.1.151-3 · Linux amd64

[GitHub Release](https://github.com/grant-ge/titora/releases/tag/v0.1.151-linux.3) · [构建源码](https://github.com/grant-ge/titora/commit/85ceb6389cb41049a82aea3510bda38d557f26bc) · [各版本功能核对记录](https://github.com/grant-ge/titora/releases/download/v0.1.151-linux.3/Titora-0.1.151-3-verification.md)

同一个 DEB 已在 Ubuntu 24.04 和 26.04.1 amd64 上完成安装检查。在 26.04.1 的 X11 和 Wayland 会话中，点击标题栏右上角的关闭按钮均能正常退出。已知横向扫描页上的 OCR 高亮可能偏离文字，见[复现步骤](#已知问题)。

## 安装或升级

使用带 Vulkan 驱动的 amd64 图形桌面，需 glibc 2.39 或更高版本。建议安装中文字体。退出旧版，将 [DEB 安装包](https://github.com/grant-ge/titora/releases/download/v0.1.151-linux.3/titora_0.1.151-3_amd64.deb)和[同名校验文件](https://github.com/grant-ge/titora/releases/download/v0.1.151-linux.3/titora_0.1.151-3_amd64.deb.sha256)放在同一目录，在该目录执行以下命令。

```sh
sha256sum -c titora_0.1.151-3_amd64.deb.sha256 &&
  sudo apt install --fix-broken --no-remove ./titora_0.1.151-3_amd64.deb
```

如果安装 `-1` 时因缺少 `libcmark-gfm-extensions0.29.0.gfm.6` 或 `libcmark-gfm0.29.0.gfm.6` 中断，可直接执行上面的命令。安装后运行 `dpkg-query -W titora` 应显示 `0.1.151-3`，从应用菜单或终端运行 `titora`。

此包未签名。已发布的 DEB 大小为 24,211,812 字节，SHA-256 如下。

```text
12ced4391666e785f0f9a9736b54bf803e60fd5231b7d7f4bd327ee23e01498b
```

## 版本变化

| Linux 修订版 | 安装与功能 |
| --- | --- |
| [0.1.151-1](https://github.com/grant-ge/titora/releases/tag/v0.1.151-linux.1) | 需要系统安装特定版本的 cmark-gfm 和扩展库，部分环境无法完成配置。 |
| [0.1.151-2](https://github.com/grant-ge/titora/releases/tag/v0.1.151-linux.2) | 静态链接两项 Markdown 依赖。仍缺少应用绘制的窗口控件、内置 PDF、OCR、填表和移入回收站。 |
| [0.1.151-3](https://github.com/grant-ge/titora/releases/tag/v0.1.151-linux.3) | 保留静态链接，增加窗口控件、关闭前的未保存检查、回收站、PDF 阅读和导出、批注、页面管理、OCR 与表单另存。 |

打开 PDF 后，点「查找…」→「识别本页」或「识别无文字页」。Linux 包内置 Tesseract 简体中文和英文模型，结果仅在本次会话使用。识别金额和编号后请回看原图。

点「填表…」可填写单行文本、复选框和单选按钮，再点「另存表单副本…」。程序重开并校验副本，保留原件。支持最多 500 页、64 个控件，暂不支持加密、签名、XFA 或带脚本的表单。

Linux 版没有 Finder 快速操作、macOS 更新器、WebKit 网页预览、系统幻灯片预览和 macOS 格式插件沙箱。DjVu、部分漫画和 Kindle 文件可能分别需要 `djvulibre-bin`、`libarchive-tools` 和 `calibre`。

## 验收结果

### Ubuntu 24.04

[GitHub Actions 运行记录](https://github.com/grant-ge/titora/actions/runs/52217041384)覆盖 amd64 构建、仅启用 `main` 和 `restricted` 的容器安装、文档与窗口检查、工作区测试及卸载。工作区测试 357 项通过、0 项失败、54 项默认忽略。[窗口截图](https://github.com/grant-ge/titora/releases/download/v0.1.151-linux.3/ubuntu-window.png)

### Ubuntu 26.04.1 LTS

使用 Apple Silicon 上的 Docker 模拟 amd64，安装已发布的 DEB，核对摘要后以普通用户启动应用。测试使用 Mesa 软件渲染，X11 使用 Xvfb，Wayland 使用 Sway 1.11 无头模式并禁用 XWayland。图形测试工具另行安装。未在实体 GNOME 桌面或独立显卡上复测，也未在 26.04.1 重跑 24.04 的整套工作区测试。

| 检查项 | 观察结果 |
| --- | --- |
| 安装与升级 | 只启用 `main`、`restricted` 即可安装。主程序和 OCR 动态库均可解析。从 `-2` 直接升级、从 `-1` 缺少 cmark 的未配置状态修复升级都成功，`dpkg --audit` 无输出。 |
| 窗口与会话 | X11 点击右上角关闭按钮后正常退出，会话记录包含 7 个标签。[Wayland 窗口](验收数据/0.1.151-linux.3/wl.png)使用虚拟指针点击关闭后正常退出，会话文件保留当前 PDF。 |
| 文档 | Markdown 预览与查找通过，DOCX、XLSX、普通 PDF 和带表单 PDF 的预览命令执行成功。 |
| PDF 表单 | X11 打开[审批单样本](../code/crates/core/tests/fixtures/review-form.pdf)，[读取原金额](验收数据/0.1.151-linux.3/fields.png) `42,150.75`，[将金额改为 128000.00](验收数据/0.1.151-linux.3/filled.png)，通过系统对话框另存，[重开副本](验收数据/0.1.151-linux.3/reopened.png)显示新金额。原件摘要不变。另用与包内代码一致的表单处理程序验证复选框、单选项保存、重读和页面图像变化。 |
| 离线 OCR | 双语样本和 4 张英文扫描图的识别文字与 24.04 一致。界面测试能在无文字层 PDF 上识别并切换两行结果。 |

[安装包摘要和测试输出](验收数据/0.1.151-linux.3/ubuntu-26.04.1.txt)中的两条 cmark 报错来自复现 `-1` 的安装问题，后续升级到 `-3` 成功。

英文对照使用[项目扫描样本](../code/scripts/scan_sample.py)第 1、8、16、32 页，按[标识、编号和行位置](../code/scripts/measure_office_ocr.py)评分。Ubuntu 24.04 命中 72/80，macOS 0.1.151 命中 78/80。该结果仅描述这 4 页样本。

## 已知问题

**横向扫描页的 OCR 高亮框有垂直偏移。** 在 Ubuntu 26.04.1 的 X11 会话中可按以下步骤复现。

1. 将一张 1250 × 260 像素、上行写有「合同金额」、下行写有「Invoice 128000」的图片保存为无文字层 PDF。
2. 打开 PDF，保持 100% 缩放，点「查找…」→「识别本页」。
3. 两行文字均识别正确。查看[第一处结果](验收数据/0.1.151-linux.3/ocr.png)，黄色高亮偏上。点「下一处」，[第二处结果](验收数据/0.1.151-linux.3/ocr-second.png)的高亮偏下。

预期高亮应贴合当前文字。这一显示问题在 `0.1.151-3` 中仍存在。
