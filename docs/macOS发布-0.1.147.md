# Titora 0.1.147 · macOS Apple Silicon

2026-12-13 · [下载签名 DMG](https://github.com/grant-ge/titora/releases/download/v0.1.147/Titora-0.1.147-macOS-arm64-signed.dmg) · [安装方法](../README.zh-CN.md#在-apple-芯片-mac-上安装) · [版本源码](https://github.com/grant-ge/titora/tree/v0.1.147)

## 本版变化

- **恢复工作区**　优先恢复当前文档、固定页和对照页。已关联的后台大文本草稿在切换到相应标签时再读取。
- **保护编辑内容**　保存期间可以继续输入。原位保存中断后，恢复时会检查草稿版本和磁盘内容。关闭整个目录遇到保存冲突会保留标签，已经保存的文件保持写入结果。
- **管理大目录**　后台读取目录，折叠时释放下级目录句柄，重新展开时检查原来的路径。关闭目录会取消索引任务。
- **阅读电子书和 PDF**　长章节分批排版。切换文档时释放不可见页面的可重建图像，保留阅读进度。

## 安装包与校验

| 项目 | 核验结果 |
| --- | --- |
| 文件 | `Titora-0.1.147-macOS-arm64-signed.dmg` |
| 大小 | 267,987,203 字节，约 255.6 MiB |
| SHA-256 | `4f55eae85378abda7a9ec1d18983f94c4a4afc3df42d20125b601d0989edc00b` |
| 签名 | Developer ID Application，应用启用 Hardened Runtime，应用和映像均含安全时间戳 |
| Apple 公证 | Accepted，已装订并验证票据 |
| 公证提交编号 | `fda2b500-c82b-4210-be97-1861c8dac5cb` |
| Gatekeeper | DMG 和只读挂载的 Titora.app 均通过 |

本版沿用原应用标识，重新编译主程序并生成第三方声明。离线阅读组件复用 0.1.146 的已签名副本，逐项比对 calibre、DjVuLibre 的文件摘要和符号链接。建议使用 macOS 14 或更高版本以运行随包的 calibre。

将 DMG 与 [SHA256SUMS.txt](https://github.com/grant-ge/titora/releases/download/v0.1.147/SHA256SUMS.txt) 放在同一目录，执行以下检查。

```sh
dmg=Titora-0.1.147-macOS-arm64-signed.dmg
shasum -a 256 -c SHA256SUMS.txt
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
```

## 验收范围与已知问题

- Rust 工作区通过 334 项，忽略 67 项。Python 构建工具测试通过 56 项，跳过 1 项。两组均无失败，Rust 格式检查通过。
- [签名应用验收](验收数据/0.1.147/signed-checks.json)覆盖启动与保存回读、双栏编辑和外部冲突、Markdown 任务和草稿重开、原生对话框以及两种后台恢复。使用临时工作区，恢复过程中收到新文件请求时仍保留原会话和 PDF 页码。
- [旧版写入与新版恢复](验收数据/0.1.147/upgrade.json)验证了双栏外部冲突后另存及 Markdown 任务草稿。0.1.146 在两组样本首次写入时均未通过自身的保存断言，重新创建样本后两组升级流程通过。0.1.147 在独立目录另做[三轮写入和恢复](验收数据/0.1.147/repeat.json)，12 次运行均通过。
- 只读挂载公证后的映像，检查应用版本、签名和打开样本后的阅读位置。覆盖 EPUB、KEPUB、FB2、FB2.ZIP、FBZ、MOBI、AZW、AZW3、AZW4、PRC、CBZ、CBR、CB7 和 DjVu。另用随包 calibre 转换 MOBI，核对中文正文。未逐页比对排版。
- 开发阶段的内核探针在连续写出大文件、枚举目录和建立索引后静置 3 秒，常驻内存仍高于基线。详见[复测数据与限制](稳定性与资源治理实施记录.md#复测结果与仍需验证的范围)。未测试 Windows、干净系统安装或长时间 GPU 内存压力。
