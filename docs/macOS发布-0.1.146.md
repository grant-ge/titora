# Titora 0.1.146 · macOS Apple Silicon

2026-12-12 · [源码提交 96ac3cf](https://github.com/grant-ge/titora/commit/96ac3cfad34ebe0ea3f7be029a568f2520df0c54) · [安装方法](../README.zh-CN.md#在-apple-芯片-mac-上安装)

## 本版变化

- **保存状态跟随文件。** 保存后再输入，状态栏立即显示「未保存」。切换到另一个同名文件时，只显示该文件的保存状态。
- **更容易选对文件。** ⌘P 快速打开的选中行在窄窗内保持可见。恢复工作区或缩小窗口时，目录树会定位到当前文件。宽窗多标签时，悬停可单独关闭后台标签。
- **大文本可以直接定位。** 超过 8 MiB 的 TXT 和超过 32 MiB 的 Markdown 使用分页只读视图。左右键换页，Page Up 和 Page Down 先在页内滚动，Home 和 End 到达首尾。点击页码或按 ⌘G 跳页。⌘F 查找，回车继续，Esc 返回正文。
- **翻页边界更清楚。** 指针移到可翻页的一侧才出现箭头。到达书首或书末时，底栏对应操作置灰。F6 唤出阅读工具后，当前按钮带有细描边。中文分页会尽量避免顿号、句号和右括号出现在行首和页首。

[三轮走查与原始截图](macOS产品走查-0.1.145.md) · [整改方案与复测截图](macOS走查整改方案-0.1.145.md#实施与复测结果)

## 安装包与校验

| 项目 | 核验结果 |
| --- | --- |
| 文件 | `Titora-0.1.146-macOS-arm64-signed.dmg` |
| 大小 | 268,148,904 字节，约 255.7 MiB |
| SHA-256 | `2b0314b38b4acf02c9ec93914b67c1943ddf2e837be269dceb6b29544899b4e1` |
| 签名 | Developer ID Application，应用启用 Hardened Runtime，应用和映像均含安全时间戳 |
| Apple 公证 | Accepted，已装订并验证票据 |
| 公证提交编号 | `9b4499a1-6f0a-4a71-a49b-9dbe6babe518` |
| Gatekeeper | DMG 和挂载后的 Titora.app 均通过 |

交付文件位于本机构建目录 `code/target/distribution/`。保留原有应用标识、会话和草稿格式。离线阅读工具沿用已签名的 0.1.145 组件，逐项核对了 calibre 和 DjVuLibre 的文件内容与符号链接。主程序由本版源码重新编译，第三方声明按新版本生成。

在安装包所在目录运行以下命令，核对摘要、公证票据和 Gatekeeper 结果。

```sh
dmg=Titora-0.1.146-macOS-arm64-signed.dmg
shasum -a 256 "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
```

## 验收范围

- 本版 Rust 工作区共 321 项通过、0 项失败，67 项按项目配置忽略。Python 构建与桌面工具测试 56 项通过，1 项跳过。Rust 格式检查通过。
- 签名后的应用通过[原生弹窗与关闭目录回归](验收数据/0.1.146/native-dialogs.json)。在 680 × 420 的窗口中，快速打开显示了第 12 项并打开对应文件。连续保存、编辑及切换同名文件后，状态和磁盘原件一致。
- 正式构建下复测 440 × 420 的 EPUB，第二页以「位、」开头，首页只出现前进按钮。13 MB 的 TXT 可以从第 2 页查找到第 794 页，⌘W 可关闭文件。
- 大文本查找区分大小写，支持最长 4096 字节的 UTF-8 字面查询。跨块匹配时定位到起始页并高亮该页内的部分。大文本快捷键采用系统定向键盘事件复测。
- 只读挂载最终映像，确认应用版本和签名。使用临时配置打开 14 份样本，覆盖 EPUB、KEPUB、FB2、FB2.ZIP、FBZ、MOBI、AZW、AZW3、AZW4、PRC、CBZ、CBR、CB7 和 DjVu。另用随包 calibre 转换 MOBI 并核对中文正文。该检查验证打开和阅读定位，未逐页比较排版。
- 本次针对 Apple Silicon。未覆盖干净系统安装、实体键盘人工操作、Windows、VoiceOver 以及全部双向文字和漫画排版组合。
