#!/usr/bin/env bash
# Package the locked release binary and target-specific third-party notices.
set -euo pipefail
cd "$(dirname "$0")/.."
test "$(dpkg --print-architecture)" = amd64
version=$(python3 -c 'import tomllib; print(tomllib.load(open("crates/desktop/Cargo.toml", "rb"))["package"]["version"])')
output="$PWD/target/packages"
name="titora_${version}-3_amd64.deb"
mkdir -p "$output"
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
root="$temp/package"
install -Dm755 target/release/titora "$root/usr/bin/titora"
readelf -h "$root/usr/bin/titora" | grep 'Advanced Micro Devices X86-64'
dynamic=$(readelf -d "$root/usr/bin/titora")
if grep -q 'NEEDED.*libcmark' <<< "$dynamic"; then
    echo "Build with TITORA_CMARK_STATIC_DIR=/usr/lib/x86_64-linux-gnu" >&2
    exit 1
fi
doc="$root/usr/share/doc/titora"
mkdir -p "$doc/licenses/markdown"
for package in libcmark-gfm-dev libcmark-gfm-extensions-dev; do
    dpkg-query -W "$package" >> "$doc/licenses/markdown/versions.txt"
    install -m644 "/usr/share/doc/$package/copyright" "$doc/licenses/markdown/$package.txt"
done
install -Dm644 packaging/assets/titora-icon.svg "$root/usr/share/icons/hicolor/scalable/apps/titora.svg"
mkdir -p "$root/usr/share/applications" "$root/DEBIAN" "$temp/debian"
cat > "$root/usr/share/applications/titora.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Titora
Comment=Edit documents and read ebooks
Comment[zh_CN]=编辑文档和阅读电子书
Icon=titora
Exec=titora %F
Terminal=false
Categories=Office;WordProcessor;Spreadsheet;
MimeType=application/pdf;text/markdown;text/plain;text/csv;application/epub+zip;application/vnd.openxmlformats-officedocument.wordprocessingml.document;application/vnd.openxmlformats-officedocument.spreadsheetml.sheet;
DESKTOP
desktop-file-validate "$root/usr/share/applications/titora.desktop"
python3 scripts/linux_pdfium.py "$root"
private="$root/usr/lib/titora"
mkdir -p "$doc/licenses/office" "$private/ocr/tessdata"
curl -fsSL --retry 3 'https://files.pythonhosted.org/packages/22/9e/d1dfa9f3fe72390050fff365c34137aab93f9d46771046fdd33ba0281ada/pypdf-7.4.2-py3-none-any.whl' -o "$private/pypdf.whl"
echo "50c057d2928b337757944aff50d9da4f72666381f9f94f3684f490f1380bd3f7  $private/pypdf.whl" | sha256sum -c -
unzip -p "$private/pypdf.whl" '*/licenses/LICENSE' > "$doc/licenses/office/pypdf-7.4.2.txt"
install -m755 /usr/bin/tesseract "$private/ocr/"
install -m644 /usr/lib/x86_64-linux-gnu/{libtesseract,liblept}.so.5 "$private/ocr/"
install -m644 /usr/share/tesseract-ocr/5/tessdata/{chi_sim,eng}.traineddata "$private/ocr/tessdata/"
for package in tesseract-ocr libtesseract5 liblept5 tesseract-ocr-eng tesseract-ocr-chi-sim; do
    dpkg-query -W "$package" >> "$doc/licenses/office/versions.txt"
    install -m644 "/usr/share/doc/$package/copyright" "$doc/licenses/office/$package.txt"
done
printf 'libtesseract 5 titora\nliblept 5 titora\n' > "$temp/debian/shlibs.local"
PYTHONPATH=scripts python3 - "$root/usr/share/doc/titora" "$version" <<'PY'
from pathlib import Path
import sys
import notice_page
import rust_notices

args = Path(sys.argv[1]), "x86_64-unknown-linux-gnu", sys.argv[2]
rust_notices.stage(*args)
notice_page.apply(*args)
notice_page.apply(*args, verify=True)
PY

cat > "$temp/debian/control" <<'CONTROL'
Source: titora
Section: editors
Priority: optional
Maintainer: Titora <grant-ge@users.noreply.github.com>

Package: titora
Architecture: amd64
Description: Local document workspace
CONTROL
deps=$(cd "$temp" && dpkg-shlibdeps -lpackage/usr/lib/titora -lpackage/usr/lib/titora/ocr -xtitora -xlibtesseract5 -xliblept5 -O package/usr/bin/titora package/usr/lib/titora/libpdfium.so package/usr/lib/titora/ocr/{tesseract,*.so.5})
test -n "${deps#shlibs:Depends=}"
[[ "$deps" != *libcmark* ]]
cat > "$root/DEBIAN/control" <<CONTROL
Package: titora
Version: $version-3
Architecture: amd64
Section: editors
Priority: optional
Maintainer: Titora <grant-ge@users.noreply.github.com>
Homepage: https://github.com/grant-ge/titora
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: ${deps#shlibs:Depends=}, libvulkan1, libwayland-client0, libwayland-cursor0, libfontconfig1, libx11-6, xdg-utils, zenity, libglib2.0-bin, python3, python3-gi-cairo, gir1.2-poppler-0.18
Recommends: mesa-vulkan-drivers | vulkan-icd, xdg-desktop-portal, xdg-desktop-portal-gtk, fonts-noto-cjk
Suggests: djvulibre-bin, libarchive-tools, calibre
Description: Local document workspace
 Edit Word and Markdown documents, inspect spreadsheets and read ebooks.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$output/$name"
cd "$output"
dpkg-deb --info "$name"
sha256sum "$name" > "$name.sha256"
sha256sum -c "$name.sha256"
