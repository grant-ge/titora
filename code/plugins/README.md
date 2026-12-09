# Titora format plugin API 1

Titora 0.1.139 for Apple Silicon accepts signed, declarative plugins for read-only UTF-8 text timelines. Open **Settings → Format plugins → Install plugin** and select [SubRip v2](srt/subrip-v2.titoraplugin). You can also install [v1](srt/subrip-v1.titoraplugin), then v2, to try **Rollback**. Reopen a file after an update to use the new provider. Folder search can find both cue text and timestamps.

## Manifest

The [SubRip manifest](srt/manifest.json) is a working example. `id` is a stable lowercase publisher-qualified identifier. `api` is the protocol major version and `version` is a positive, monotonically increasing package revision. Supply English and Chinese names for the plugin and its view. Each extension belongs to one provider. Updating a provider preserves its set of extensions.

The worker splits UTF-8 text into blank-line-separated blocks and applies `block_pattern` (Rust regex syntax) to each block. The named captures `time` and `body` become the first and subsequent lines of a timeline entry. Unmatched blocks stay readable. Inputs support a UTF-8 BOM and CRLF, with a 2 MiB source limit. SubRip v1 accepts comma-separated milliseconds. SubRip v2 also accepts periods.

## Package and verify on macOS

The package is a JSON envelope containing the exact UTF-8 manifest string and the hexadecimal detached Developer ID signature. The current host trusts Titora's Developer ID Application team. Signing uses the local keychain and an Apple timestamp. From the `code` directory, an authorized publisher can run:

```sh
python3 scripts/sign_format_plugin.py plugins/srt/manifest.json SubRip.titoraplugin --identity "$TITORA_SIGNING_IDENTITY"
```

The protocol carries a single versioned JSON request and response over standard input and output. Each request launches a separate worker under the macOS pure-computation profile. The host supplies document text and the declared pattern. It checks the protocol, limits worker concurrency to three, and gives each request eight seconds including queue time. Cancellation terminates and reaps the worker. A worker failure leaves the document on disk available to retry.

The host retains the previous signed package for rollback. Uninstalling removes both packages and retains the extension mapping for read-only source recovery. An open tab keeps its original text. Saved sessions also carry the provider ID so a different profile can restore source text without that plugin. A local installation adds the extension to Titora's file picker. System-wide Finder file associations are managed separately.

The tests use a temporary application-data directory. On macOS, run:

```sh
cargo test --workspace --locked --offline
python3 scripts/check_format_plugins.py target/release/titora
```

## 中文使用说明

在 **设置 → 格式插件 → 安装插件** 选择 [SubRip v2](srt/subrip-v2.titoraplugin)，再打开 SRT。字幕按时间码排列，支持多行正文和文件夹搜索。可以先装 v1，再装 v2，验证回滚。升级和卸载保留已打开标签的内容；重新打开时使用当前版本。卸载后恢复旧会话会显示只读原文。

本版接入声明式文本时间轴。新增同类格式可以更换清单和匹配规则，使用 Titora 开发者签名独立发布。其他发布者、任意原生可执行代码、二进制格式解析和写回需要后续协议支持。
