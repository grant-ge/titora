# Titora 0.1.150 · macOS Apple Silicon

2026-12-18 · [构建源码](https://github.com/grant-ge/titora/commit/935389cb13b9d9ee39f048a9a34d624d9cb7ecd2) · [操作说明](功能区布局.md#markdown-阅读模式) · [上一版](macOS发布-0.1.149.md)

[GitHub Release](https://github.com/grant-ge/titora/releases/tag/v0.1.150) · [下载签名 DMG](https://github.com/grant-ge/titora/releases/download/v0.1.150/Titora-0.1.150-macOS-arm64-signed.dmg) · [SHA256SUMS.txt](https://github.com/grant-ge/titora/releases/download/v0.1.150/SHA256SUMS.txt)

## Markdown 阅读模式

点右上角的「阅读」即可收起左侧编辑区和分隔线。正文居中显示，宽度沿用「Markdown 写作」设置。未保存的修改也会出现在阅读视图中。文件树和大纲仍可单独收起。

| [分栏预览](视觉参考/Markdown分栏预览.png) | [阅读模式](视觉参考/Markdown阅读模式.png) |
| --- | --- |
| ![分栏时左侧编辑，右侧预览](视觉参考/Markdown分栏预览.png) | ![收起编辑区后，正文居中显示](视觉参考/Markdown阅读模式.png) |

- **继续写作**　点同一位置的「编辑」，恢复原来的布局和光标。也可以用 `⌘⇧R` 或「视图」菜单切换。
- **修改正在读的段落**　按住 Shift 点击正文，直接回到该段源码。按 `Shift+F6` 可定位到预览顶部的段落。
- **避免误改**　阅读时仍能选字复制和打开链接。任务框和表格只读，返回分栏预览后可以继续操作。

阅读模式只影响当前标签，关闭文件后不保留。双栏编辑、固定另一份文档对照和磁盘快照继续使用原布局。超过 32 MiB 的 Markdown 沿用分页只读视图。

## 安装与校验

将签名 DMG 和发布页的 `SHA256SUMS.txt`放在一起，进入所在目录执行以下命令。校验通过后打开映像，将 Titora 拖入「应用程序」，推出映像再启动。

```sh
dmg=Titora-0.1.150-macOS-arm64-signed.dmg
shasum -a 256 -c SHA256SUMS.txt
codesign --verify --strict "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
```

| 项目 | 结果 |
| --- | --- |
| 文件 | `Titora-0.1.150-macOS-arm64-signed.dmg` |
| 大小 | 268,479,540 字节，约 256.0 MiB |
| SHA-256 | `b200941d5ecb6fa048de0e63f3f6c9d54ec533a887563188607897ac37d18969` |
| 签名 | Developer ID Application，主程序启用 Hardened Runtime，应用和映像均带安全时间戳 |
| Apple 公证 | Accepted，票据已装订并验证，提交编号 `6d99cfeb-a9f4-4f78-b295-ad7b87a3c601` |
| Gatekeeper | 最终映像和只读挂载的 Titora.app 均通过 |

## 验收范围

- Rust 工作区默认测试 358 项通过，67 项默认忽略的测试中补跑 65 项，共 423 项通过。未运行外部电子书样本测试和 5 万文件目录压力测试。构建脚本测试 56 项通过、1 项跳过。Rust 格式检查和关闭原生验收入口的编译检查通过。
- [签名应用测试](验收数据/0.1.150/signed-checks.json)覆盖宽窗与窄窗切换、预览滚动位置、返回源码、输入法组词、未保存草稿和撤销。任务、表格、即时排版及重开、Word 和 Excel 功能区、系统对话框和双栏外部修改冲突检查通过。
- [升级测试](验收数据/0.1.150/upgrade.json)使用 0.1.149 创建临时草稿，在 0.1.150 重开 Markdown 任务并处理双栏文档的外部修改。
- 主程序按本版源码编译，更新随包第三方声明。复用 0.1.149 的离线阅读组件，逐项核对 Helpers 下 2,360 项和 DjVuLibre 下 22 项的文件摘要或符号链接。
- 只读挂载装订后的映像，核对应用版本、签名、可执行文件内容和「应用程序」快捷方式。从映像直接启动，Markdown 长文阅读和 Office 功能区测试通过。

## 复测记录

签名应用的长文测试有一次在模拟点击时失去活动窗口，换用独立目录后全程通过。从最终映像直接启动的长文测试也通过。

首次从映像运行 Word 只读对照测试时，应用把其中至少一份文档标成了未保存。逐字节核对后确认两份磁盘文件均与原样本一致。在三个新目录连续复测，对照和功能区操作均通过，两份文件的摘要保持不变。首次标记的原因尚未确定。[挂载测试与文件摘要](验收数据/0.1.150/mounted.json)

本次在 Apple 芯片 Mac 上验证，未在全新系统或 Windows 上实测。
