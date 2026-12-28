# Titora

[简体中文](README.zh-CN.md) · English · [Product website](https://grant-ge.github.io/titora/)

Titora is a local document workspace for editing Word and Markdown files, checking Excel sheets and reading books and PDFs. Open your existing folders and search for a phrase to jump to the paragraph, cell or page.

![Titora desktop preview with paragraph tools above a sample contract](site/assets/word-en.webp)

## Install on Ubuntu (amd64)

Installation was tested on Ubuntu 24.04 and 26.04.1. Download the [Titora 0.1.151-3 DEB](https://github.com/grant-ge/titora/releases/download/v0.1.151-linux.3/titora_0.1.151-3_amd64.deb) and its [SHA-256 checksum](https://github.com/grant-ge/titora/releases/download/v0.1.151-linux.3/titora_0.1.151-3_amd64.deb.sha256). Quit Titora and run these commands in the download directory.

```sh
sha256sum -c titora_0.1.151-3_amd64.deb.sha256 &&
  sudo apt install --fix-broken --no-remove ./titora_0.1.151-3_amd64.deb
```

The same command can recover an interrupted installation caused by missing cmark-gfm libraries. The DEB is unsigned and requires a Vulkan-capable desktop. OCR highlights can be misaligned on wide scans. [Linux features, limitations and Ubuntu test results (Chinese)](docs/Linux发布-0.1.151-3.md)

## Install on Apple Silicon

Open [`Titora-0.1.151-macOS-arm64-signed.dmg`](https://github.com/grant-ge/titora/releases/download/v0.1.151/Titora-0.1.151-macOS-arm64-signed.dmg), drag **Titora** to **Applications**, eject the disk image and open Titora from Applications. Choose **Replace** when updating an earlier installation. The notarized download is 11.2 MiB and the app occupies about 38 MiB. DjVuLibre is included. [0.1.151 release notes, signature and checksum (Chinese)](docs/macOS发布-0.1.151.md) · [GitHub Release](https://github.com/grant-ge/titora/releases/tag/v0.1.151) · [SHA256SUMS.txt](https://github.com/grant-ge/titora/releases/download/v0.1.151/SHA256SUMS.txt)

- **Updates** · Starting with 0.1.151, choose **Titora → Check for Updates…**. Save your work before confirming. Titora verifies the signed download and replaces `/Applications/Titora.app` in place.
- **Finder** · Choose **Titora → Enable Finder Folder Quick Action…** once. Right-click a folder and choose **用 Titora 打开** under Quick Actions or Services.
- **Kindle** · For DRM-free MOBI, AZW, AZW3 and PRC, install [calibre](https://calibre-ebook.com/download_osx) in Applications when prompted and reopen your book. EPUB, AZW4 and DjVu work without it.

**The new ribbon** opens on Home in Word and Excel. In split view, click either document to switch tools. Press `Ctrl+F1` to collapse or expand the ribbon. The Excel formula bar stays visible. [See native screenshots](docs/Word与Excel功能区设计.md)

## Markdown reading mode

Choose **Read** in the top right to hide the editor and center the rendered document. Choose **Edit** in the same spot to restore the previous layout and cursor position. Use `⌘⇧R` on macOS or `Ctrl+Shift+R` on Windows to switch modes.

You can copy text, follow links and navigate the outline while reading. Shift-click a paragraph to edit its source. Tasks and tables are read-only in this mode. [Compare the two views](docs/功能区布局.md#markdown-阅读模式)

## Work with multiple folders

Open several folders in one window. The sidebar lists each folder and follows the active tab. Choose **Close Folder** to close the tabs that belong to that folder. If any have unsaved changes, Titora lists them together so you can save all, discard the changes or cancel. Other folders stay open.

Press ⌘P to find a file, use the arrow keys to select it and press Return to open it. In a wide window, hover over a tab and click × to close just that document. The status bar shows **Unsaved** as soon as you edit a saved file.

## Supported formats

| File | What you can do |
| --- | --- |
| Word (.docx) | Edit text and paragraph styles, format selections, review tracked changes and compare the body text of two documents. |
| Excel (.xlsx) | Filter and sort rows, fill formulas down, freeze panes, export visible cells to CSV or save a sheet as PDF. |
| Markdown (.md) | Write notes with a live preview. Markdown files over 32 MiB open as read-only pages. |
| Plain text (.txt) | Read in book mode or edit UTF-8 text and preserve its original line endings when saving. Files over 8 MiB open as read-only pages. |
| Other extensions and extensionless files | Open as a read-only text preview if the file is UTF-8 or BOM-marked UTF-16 and within 8 MiB. |
| CSV and TSV | Switch between a read-only table and its source. Codes such as 00127 keep their leading zeros. |
| PowerPoint (.pptx) | Read slide text in presentation order. On macOS, open a separate window to inspect the slide layout. |
| HTML and CSS | Inspect source and preview a static page or stylesheet example on macOS. |
| PDF (.pdf) | Find text and export pages in a chosen order. On macOS and Linux, recognize scanned text offline and save a copy of a filled basic form. |
| EPUB, Kobo EPUB, FictionBook (.fb2, .fbz, .fb2.zip) | Read facing pages in a wide pane or one page in a narrow pane. Click the margins or use the arrow keys to turn pages. Search, quote passages in Markdown and resume where you left off. |
| Kindle (.mobi, .azw, .azw3, .prc) | Read DRM-free books with calibre. Print Replica (.azw4) opens directly with its original pages. |
| Comics (.cbz, .cbr, .cb7) and DjVu | Turn one original page at a time. DjVu scans use DjVuLibre. |

On macOS, install the [SubRip format plugin](code/plugins/README.md) to read and search SRT subtitle timelines.

The desktop preview includes English and Simplified Chinese under **Settings → Appearance → Interface language**.

## Read books and large files

**Books** — Hover over a margin to reveal a round arrow. Click anywhere in that margin to turn the page. Move back to the text to hide the arrow. Only available directions appear on the first and last pages. Press F6 to show the controls and Esc to hide them.

**Large read-only text files** — Use Left and Right to change pages. Page Up and Page Down scroll within the page before crossing to the next one. Click the page number or press ⌘G to jump. Press ⌘F to search and Return to find the next match.

## Build from source

Titora uses Rust and GPUI. For Linux amd64, use the [Ubuntu packaging workflow](.github/workflows/linux-amd64.yml) at tag `v0.1.151-linux.3`.

The commands below apply to Apple Silicon Macs and Windows x64. Install Rust, Python 3.11 or later, and the platform SDK. On Windows, use the Visual Studio x64 developer terminal and replace `python3` below with `py -3`.

```sh
git clone https://github.com/grant-ge/titora.git
cd titora/code
python3 scripts/build_desktop.py prepare
python3 scripts/build_desktop.py package --offline
```

The preparation step downloads and verifies the locked dependencies. Packaging runs the workspace tests, creates a native installer and checks document workflows in a graphical session. Packages are written to `code/target/packages/`. See [GitHub Releases](https://github.com/grant-ge/titora/releases) for published builds.

## Engineering notes

The following project documents are in Chinese.

- [Product requirements](docs/产品需求.md) · [Interaction prototype](code/demo/index.html) · [Desktop visual guidelines](docs/桌面视觉规范.md)
- [0.1.151 macOS build and verification notes (Chinese)](docs/macOS发布-0.1.151.md) · [Markdown reading mode](#markdown-reading-mode)
- [0.1.149 signed build](docs/macOS发布-0.1.149.md) · [Word and Excel ribbon with native screenshots](docs/Word与Excel功能区设计.md)
- [0.1.148 signed build](docs/macOS发布-0.1.148.md) · [Word, Excel and PDF features and limitations](docs/Office与PDF实施与验收.md)
- [Build and installation checks](docs/原生工程包复核.md) · [GitHub release process](docs/GitHub发布.md) · [Iteration plan](docs/迭代计划.md)
- [Architecture and resource lifetime review](docs/技术架构与资源生命周期审查-0.1.146.md) · [Stability improvements, benchmarks and open issues](docs/稳定性与资源治理实施记录.md)
- [Startup, large-folder benchmarks and known limits](docs/性能与稳定性改造-0.1.144.md)

After editing Rust code, run `cargo fmt --all -- --check` from `code/`. When submitting changes, include the file formats, platforms and workflows you tested.
