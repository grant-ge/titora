#!/usr/bin/env bash
# Package the locked release binary and target-specific third-party notices.
set -euo pipefail
cd "$(dirname "$0")/.."
test "$(dpkg --print-architecture)" = amd64
version=$(python3 -c 'import tomllib; print(tomllib.load(open("crates/desktop/Cargo.toml", "rb"))["package"]["version"])')
output="$PWD/target/packages"
name="titora_${version}-1_amd64.deb"
mkdir -p "$output"
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
root="$temp/package"
install -Dm755 target/release/titora "$root/usr/bin/titora"
readelf -h "$root/usr/bin/titora" | grep 'Advanced Micro Devices X86-64'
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
MimeType=text/markdown;text/plain;text/csv;application/epub+zip;application/vnd.openxmlformats-officedocument.wordprocessingml.document;application/vnd.openxmlformats-officedocument.spreadsheetml.sheet;
DESKTOP
desktop-file-validate "$root/usr/share/applications/titora.desktop"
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
deps=$(cd "$temp" && dpkg-shlibdeps -O package/usr/bin/titora)
test -n "${deps#shlibs:Depends=}"
cat > "$root/DEBIAN/control" <<CONTROL
Package: titora
Version: $version-1
Architecture: amd64
Section: editors
Priority: optional
Maintainer: Titora <grant-ge@users.noreply.github.com>
Homepage: https://github.com/grant-ge/titora
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: ${deps#shlibs:Depends=}, libvulkan1, libwayland-client0, libwayland-cursor0, libfontconfig1, libx11-6, xdg-utils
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
