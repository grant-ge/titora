# GitHub 构建与发布

源码仓库为 [grant-ge/titora](https://github.com/grant-ge/titora)。GitHub Actions 构建各平台的候选包，GitHub Releases 分发正式安装包。各平台的签名状态和验收范围见对应发布记录。

## Linux amd64 发布

推送到 `release/linux-amd64-0.1.151` 会触发 [Linux amd64 package](../.github/workflows/linux-amd64.yml)。工作流在 Ubuntu 24.04 上构建并测试 DEB，产物名为 `titora-linux-amd64`。发布前核对构建提交、安装包和校验文件，另在目标 Ubuntu 版本上验证安装和旧版升级。[0.1.151-3 发布与验收](Linux发布-0.1.151-3.md)

Linux 使用独立标签，例如 `v0.1.151-linux.3`。发布时设置 `--latest=false`，避免影响 macOS 应用内更新。该版本的 DEB 未签名。

## macOS 和 Windows 候选包

从仓库默认分支的 Actions 页面运行 **Desktop release candidates**，选择要构建的分支或标签。Windows x64 和 Apple Silicon 使用独立 runner，按同一提交运行 Rust 测试、构建安装包、展开检查包标识、依赖和随包声明。候选包及各自的 `SHA256SUMS.txt` 保存在该次运行的 Artifacts。Windows 有 VCLibs 依赖时会一并保存对应的微软 APPX。

```sh
gh workflow run desktop-candidates.yml --repo grant-ge/titora --ref main
gh run list --repo grant-ge/titora --workflow desktop-candidates.yml
```

记录构建提交、运行 ID 和两个候选包的 SHA-256。工程候选面向验收。双端窗口、首次安装、离线升级及 Office 往返在相应的桌面测试机验证。 [实机复核](原生工程包复核.md)

## 签名与实机复核

- **macOS Apple Silicon**。用 Developer ID 签署应用及最终 DMG，提交 Apple 公证，附加公证票据，检查 Gatekeeper。用签名后的包做干净系统安装与升级，记录最终 SHA-256。
- **Windows x64**。从同一提交按已选定的支持下限构建正式 MSIX。使用已授权的代码签名证书和时间戳，核验包发布者与旁加载所需的 VCLibs。干净机器使用同一套包验收安装、升级和 Microsoft Word、Excel 往返。

按[原生工程包复核](原生工程包复核.md)执行签名和检查。签名凭据由发布维护者保管。将来把签名迁到 GitHub Actions 时，使用受控的发布环境和 GitHub Secrets，限制为已审核的发行标签。

[v0.1.151](https://github.com/grant-ge/titora/releases/tag/v0.1.151) 提供 Apple 芯片版签名 DMG 和 `SHA256SUMS.txt`。清单与本地同名 `.dmg.sha256` 校验文件内容一致。公证、装订和 Gatekeeper 检查针对最终映像执行。建立草稿时，按实际交付平台列出资产，校验清单使用装订后的摘要。[DMG 制作与复核](原生工程包复核.md#apple-芯片版-dmg) · [0.1.151 验收记录](macOS发布-0.1.151.md)

应用内「检查更新」读取本仓库的 Latest 正式版。标签需为 `v主版本.次版本.修订号`，资产名需为 `Titora-版本号-macOS-arm64-signed.dmg`，大小不超过 350 MiB。先核对 GitHub 资产的 `digest` 与装订后的 SHA-256，再将该版设为 Latest。应用更新器还会核对 Developer ID 团队、应用标识、版本和 Gatekeeper 评估结果。

## 建立 Release 草稿

从 GitHub 上已经推送的版本标签创建草稿。标签对应 `code/crates/desktop/Cargo.toml` 中的版本。将本次已签名且验收通过的安装包、适用的 VCLibs APPX、最终 `SHA256SUMS.txt` 和发行说明放在同一交付目录。下例对应 PKG 与 MSIX 同时交付。交付 DMG 时，将命令中的安装包参数换成本次已验收的文件名。示例使用 POSIX shell，先按实测版本填写 `release_tag`，并在交付目录运行。

```sh
gh release create "$release_tag" --repo grant-ge/titora --verify-tag --draft \
  --title "titora $release_tag" --notes-file release-notes.md \
  ./*.pkg ./*.msix ./SHA256SUMS.txt
```

如交付目录有 VCLibs APPX，将该文件也传给命令。发行说明记录平台、最低系统版本、已知兼容性与安装方法。审核草稿的标签、资产和第三方声明后，从 GitHub Releases 发布。最后从发布页重新下载，核对校验值并实际安装。GitHub 同时提供按标签归档的源码 ZIP 和 tar.gz。 [GitHub Releases 文档](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository)
