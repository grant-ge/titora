# Titora

[简体中文](README.zh-CN.md) · English · [Product website](https://grant-ge.github.io/titora/)

Titora is a local document workspace for editing Word and Markdown files, checking Excel sheets and reading books and PDFs. Open your existing folders and search for a phrase to jump to the paragraph, cell or page.

![Titora desktop preview with paragraph tools above a sample contract](site/assets/word-en.webp)

## Install on Apple Silicon

Open `Titora-0.1.144-macOS-arm64-signed.dmg`, drag **Titora** to **Applications**, eject the disk image and open Titora from Applications. The notarized installer is 255.7 MiB and includes calibre and DjVuLibre for offline reading. [Installer checksum and verification results (Chinese)](docs/性能与稳定性改造-0.1.144.md#发行体积)

## Work with multiple folders

Open several folders in one window. The sidebar lists each folder and follows the active tab. Choose **Close Folder** to close the tabs that belong to that folder. If any have unsaved changes, Titora lists them together so you can save all, discard the changes or cancel. Other folders stay open.

## Supported formats

| File | What you can do |
| --- | --- |
| Word (.docx) | Edit text, change paragraph styles and alignment, and insert or delete table rows. |
| Excel (.xlsx) | Inspect cells and formulas, filter quote line items and export a sheet to CSV or PDF. |
| Markdown (.md) | Write notes with a live preview. Markdown files over 32 MiB open as read-only pages. |
| Plain text (.txt) | Read in book mode or edit UTF-8 text and preserve its original line endings when saving. Files over 8 MiB open as read-only pages. |
| Other extensions and extensionless files | Open as a read-only text preview if the file is UTF-8 or BOM-marked UTF-16 and within 8 MiB. |
| CSV and TSV | Switch between a read-only table and its source. Codes such as 00127 keep their leading zeros. |
| PowerPoint (.pptx) | Read slide text in presentation order. On macOS, open a separate window to inspect the slide layout. |
| HTML and CSS | Inspect source and preview a static page or stylesheet example on macOS. |
| PDF (.pdf) | Read attachments, search selectable text and jump to the matching page. |
| EPUB, Kobo EPUB, FictionBook (.fb2, .fbz, .fb2.zip) | Read facing pages in a wide pane or one page in a narrow pane. Click the margins or use the arrow keys to turn pages. Search, quote passages in Markdown and resume where you left off. |
| Kindle (.mobi, .azw, .azw3, .prc) | Read DRM-free books with calibre. Print Replica (.azw4) opens directly with its original pages. |
| Comics (.cbz, .cbr, .cb7) and DjVu | Turn one original page at a time. DjVu scans use DjVuLibre. |

On macOS, install the [SubRip format plugin](code/plugins/README.md) to read and search SRT subtitle timelines.

The desktop preview includes English and Simplified Chinese under **Settings → Appearance → Interface language**.

In builds from the current source, hover over either outer margin in paginated book view to reveal a round arrow. Click anywhere in that margin to turn the page. Move the pointer back to the text to hide the arrow.

## Build from source

Titora uses Rust and GPUI and targets Apple Silicon Macs and Windows x64. Install Rust, Python 3.11 or later, and the platform SDK. On Windows, use the Visual Studio x64 developer terminal and replace `python3` below with `py -3`.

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
- [Build and installation checks](docs/原生工程包复核.md) · [GitHub release process](docs/GitHub发布.md) · [Iteration plan](docs/迭代计划.md)
- [Startup, large-folder benchmarks and known limits](docs/性能与稳定性改造-0.1.144.md)

After editing Rust code, run `cargo fmt --all -- --check` from `code/`. When submitting changes, include the file formats, platforms and workflows you tested.
