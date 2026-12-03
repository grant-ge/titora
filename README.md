# titora

titora 是用 Rust 和 GPUI 开发的本地桌面文档编辑器。打开项目文件夹后，可以在目录树中浏览文件、搜索正文，在双栏中对照合同和报价，再保存或导出交付。当前开发范围覆盖 Markdown、Word（DOCX）、Excel（XLSX）和 PDF。

- [产品需求](docs/产品需求.md) · [交互原型](code/demo/index.html) · [桌面视觉规范](docs/桌面视觉规范.md)
- [构建、安装和验收](docs/原生工程包复核.md) · [迭代计划](docs/迭代计划.md)
- [GitHub 构建与发行](docs/GitHub发布.md) · [下载发行版](https://github.com/grant-ge/titora/releases)

## 本地开发

支持 macOS Apple Silicon 和 Windows x64。准备 Rust、Python 3.11 或更新版本，以及平台 SDK。Windows 使用 Visual Studio x64 开发者终端，并将下列 `python3` 换成 `py -3`。首次构建要下载锁定的依赖。

```sh
cd code
python3 scripts/build_desktop.py prepare
python3 scripts/build_desktop.py package --offline
```

`prepare` 下载和校验依赖。`package` 运行工作区测试、生成原生工程包，并在有图形会话的机器上验证窗口和文档操作。输出位于 `code/target/packages/`。修改 Rust 代码后运行 `cargo fmt --all -- --check`。提交变更时说明影响的格式和平台，并附上用过的验收步骤。

以前的本地工程包和排印 PDF 保存在验收机器上。可复建的样本、构建脚本和历史文字记录随源码提供。
