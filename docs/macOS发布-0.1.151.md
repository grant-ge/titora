# Titora 0.1.151 · macOS Apple Silicon

2026-12-20 · [构建源码](https://github.com/grant-ge/titora/commit/093fab6f71d33aa8cbe82e1a4ca994365e51ed0e) · [GitHub Release](https://github.com/grant-ge/titora/releases/tag/v0.1.151) · [上一版](macOS发布-0.1.150.md)

[下载签名 DMG](https://github.com/grant-ge/titora/releases/download/v0.1.151/Titora-0.1.151-macOS-arm64-signed.dmg) · [SHA256SUMS.txt](https://github.com/grant-ge/titora/releases/download/v0.1.151/SHA256SUMS.txt)

## 安装与升级

退出旧版，将映像中的 Titora 拖到「应用程序」，已有同名应用时选择「替换」。推出安装映像，再从「应用程序」打开。0.1.150 及更早版本需要手动升级这一次。

从本版开始，点「Titora → 检查更新…」才会查询 GitHub 的 Latest 正式版。确认更新后，Titora 下载 Apple 芯片版 DMG，核对大小和 SHA-256，验证 Developer ID 签名及 Gatekeeper 评估结果。应用还会检查开发者团队、应用标识和版本号。更新器只替换 `/Applications/Titora.app`，替换前会再次检查文档状态。有未保存的编辑时，请保存并重新检查更新。如果该目录不可写，可以通过发布页手动更新。

应用内更新使用临时挂载点，复制完成后推出映像。保留在其他目录的应用副本或仍挂载的旧安装映像可能继续出现在「打开方式」中。Titora 不会主动删除这些副本。

## 轻量安装与电子书

| 本机实测 | 0.1.150 | 0.1.151 |
| --- | ---: | ---: |
| 签名 DMG 下载大小 | 256.0 MiB | 11.2 MiB |
| 签名应用磁盘占用（du -sk） | 969.9 MiB | 37.8 MiB |

应用占用减少约 96.1%，不计用户文档、缓存及另行安装的 calibre。EPUB、AZW4、DjVu 可直接打开，DjVuLibre 仍随包提供。

打开无 DRM 的 MOBI、AZW、AZW3 或 PRC 时，若缺少转换器，Titora 会提示前往 [calibre 官网](https://calibre-ebook.com/download_osx)。将 calibre 拖入「应用程序」，再重新打开原书。转换在本机进行，也可通过「Titora → Kindle 阅读支持…」检查组件。已安装 calibre 的用户可沿用现有安装。

## 在 Finder 中打开文件夹

从「应用程序」启动后，选择一次「Titora → 启用 Finder 文件夹快速操作…」。右键点按文件夹，在「快速操作」或「服务」中选择「用 Titora 打开」。若菜单中没有出现，请在系统设置的「键盘 → 键盘快捷键 → 服务」中启用。

工作流位于 `~/Library/Services/用 Titora 打开.workflow`，使用 macOS 的「打开 Finder 项目」操作，目标固定为 `/Applications/Titora.app`。重复启用会复用内容相同的工作流，遇到同名自定义操作会提示改名并保留原件。要停用可在服务设置中取消勾选。

## 签名与校验

- 最终 DMG 共 11,750,485 字节，SHA-256 为 `3c9cd46ef0894eed87e230b422cbea237003035511e48081492d9154fe487f1e`。
- Developer ID Application 团队为 `3X5DVPNRS7`，应用已启用 Hardened Runtime。Apple 公证 `57c9b3a2-2268-4864-be45-365abf846bcf` 已接受，票据已装订到 DMG。
- DMG 与挂载后的应用均通过 Gatekeeper，来源为 Notarized Developer ID。

将安装包和校验清单放在同一目录，执行以下命令。

```sh
dmg=Titora-0.1.151-macOS-arm64-signed.dmg
shasum -a 256 -c SHA256SUMS.txt
codesign --verify --strict "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
```

## 验收记录

- [构建与安装包](验收数据/0.1.151/release.json)　Rust 默认测试 361 项通过，另跑 68 项，共 429 项通过。Python 56 项通过，1 项跳过。5 万文件重命名测试在沙箱内超过 8 秒，在原生环境复测约 87 毫秒可见。
- [工作区升级](验收数据/0.1.151/upgrade.json)　用 0.1.150 创建的 Markdown 任务和分栏工作区在新版重新打开。更新器在隔离目录中拒绝错误摘要，再用装订后的正式 DMG 验签并原位替换旧版副本，清理后仅保留一个应用。未在日常使用的安装目录执行升级和重启。
- [签名应用](验收数据/0.1.151/signed-checks.json)　覆盖启动、Office 功能区、Markdown 阅读和编辑、关闭确认及保存失败保护。前两次原生对话框检查未检测到关闭确认，单独复测通过。首次挂载检查缺少 Markdown 结果，重新挂载后 Office、功能区及 Markdown 全部通过，主程序与签名构建一致。
- 电子书测试覆盖缺少转换器的四类 Kindle 文件、损坏的 EPUB 和独立转换器下的 MOBI、AZW3、EPUB 样本。Finder 工作流通过属性列表检查，内容与本机已验证的工作流相同。临时目录测试覆盖首次启用、重复启用和同名操作保护。
