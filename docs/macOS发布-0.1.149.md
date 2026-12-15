# Titora 0.1.149 · macOS Apple Silicon

2026-12-14 · [构建源码](https://github.com/grant-ge/titora/commit/17fec6ef2561c1dec0850a001a5ac4383f4adb20) · [操作说明与实机截图](Word与Excel功能区设计.md) · [上一版](macOS发布-0.1.148.md)

[GitHub Release](https://github.com/grant-ge/titora/releases/tag/v0.1.149) · [下载签名 DMG](https://github.com/grant-ge/titora/releases/download/v0.1.149/Titora-0.1.149-macOS-arm64-signed.dmg) · [SHA256SUMS.txt](https://github.com/grant-ge/titora/releases/download/v0.1.149/SHA256SUMS.txt)

本次发布适用于 Apple 芯片 Mac。相比上一个公开版本 0.1.147，还包含 [0.1.148 的合同修订、报价导出、离线 OCR 和表单填写](Office与PDF实施与验收.md)。

## 更新摘要

打开合同或报价后，常用命令默认在「开始」页分组展开。窗口变窄时，放不下的组进入「更多」。右上角的方格按钮可切换简洁模式，按 `Ctrl+F1` 或点击箭头可收起和展开。

- **Word** 提供「开始」「插入」「审阅」「视图」。可以直接选样式、设对齐、修改选中文字、插入段落和进入修订对照。文字格式提供现有预设，样式来自文件本身。
- **Excel** 提供「开始」「公式」「数据」「视图」。筛选、排序、向下填充和冻结首行或首列可直接操作。收起后地址框、公式输入和工作表标签仍可用。点击函数示例仅在状态栏显示用法。
- **双栏** 仅显示活动文档的功能区，保留各文档上一次打开的分类页。切换文档或选区后，已过期的命令会被拦截。

本次沿用文档处理、保存和撤销逻辑。两个格式的命令分别维护，单格式调整可按[测试范围脚本](设计验证/impact_plan.py)选择回归，共用布局和命令分派改动仍需完整检查。回退旧工具栏的开发开关见[桌面实现与验证](Word与Excel功能区设计.md#桌面实现与验证)。

## 安装与校验

将映像和发布页的 `SHA256SUMS.txt` 放在同一目录。校验通过后打开映像，将 Titora 拖入「应用程序」，推出映像并从「应用程序」启动。

| 项目 | 结果 |
| --- | --- |
| 文件 | `Titora-0.1.149-macOS-arm64-signed.dmg` |
| 大小 | 268,398,851 字节，约 256.0 MiB |
| SHA-256 | `257d3b4bf79c3b96b2cc233e143f03537f494be9ac3645c5d0c03e6b73e8be02` |
| 签名 | Developer ID Application。主程序启用 Hardened Runtime，应用和 DMG 均带安全时间戳 |
| Apple 公证 | Accepted，票据已装订并验证。提交编号为 `df9fde3a-8a96-435f-81f7-b4652108effd` |
| Gatekeeper | 最终映像与只读挂载的 Titora.app 均通过 |

```sh
dmg=Titora-0.1.149-macOS-arm64-signed.dmg
shasum -a 256 -c SHA256SUMS.txt
codesign --verify --strict "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
```

本版重新编译主程序，更新版本信息与依赖声明。复用 0.1.148 的签名离线阅读组件，逐项核对 Helpers 下 2,360 项及 DjVuLibre 下 22 项的文件摘要或符号链接。建议使用 macOS 14 或更高版本运行随包的 calibre。

## 验收范围

- Rust 工作区默认测试 358 项通过，67 项默认忽略中补跑 65 项，合计 423 项通过、0 项失败。另两项为外部电子书样本测试和 5 万文件目录压力测试。构建脚本测试 56 项通过、1 项跳过，回归选择器 10 项通过。格式检查和关闭原生验收入口的编译检查通过。
- [签名应用](验收数据/0.1.149/signed-checks.json)通过启动、办公窗口、原生对话框、Markdown 任务、双栏外部冲突及两种后台恢复检查。两种恢复均保留 4 份文档和第 3 页 PDF 阅读位置。
- 功能区实测包含点击 Word 斜体、切换 Excel 数据页、冻结首列、旧命令拦截、窄窗口收起与展开。另跑通双栏编辑、合同与报价双视图恢复、窗格配置及恢复、公式排序、文本筛选、行列显隐和两套旧工具栏回退。
- [升级复测](验收数据/0.1.149/upgrade.json)使用 0.1.148 创建临时草稿，0.1.149 重开 Markdown 任务并处理双栏外部修改冲突。
- 只读挂载装订后的 DMG，核对版本、应用签名、主程序字节和安装快捷方式。直接从映像启动，办公窗口与功能区验收均通过。另验证 14 种电子书、漫画和 DjVu 样本能打开并留下阅读记录，以随包 calibre 转换 MOBI 并核对中文正文。未逐页检查排版。
- 暂未在 Windows 或全新 macOS 环境实测，未专项测量功能区的增量内存和耗时，也未覆盖所有英文、大字号和输入法组合。
