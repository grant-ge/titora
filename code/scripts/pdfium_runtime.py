"""Pinned native PDFium runtime used by the Windows text reader."""
import hashlib
import json
from pathlib import Path
import shutil
import tempfile
import urllib.request
import zipfile

WHEEL = "pypdfium2-5.13.0-py3-none-win_amd64.whl"
URL = "https://files.pythonhosted.org/packages/5d/99/a37b6b902457569468ed5908c94e56cb6c4032541f02cf89f723d42a9148/" + WHEEL
SHA256 = "47dcca2a8d507b5fd24f94c3c9d48fb379430f097bc20f01beff6c963ffbcedb"
CACHE = Path(__file__).resolve().parents[1] / "target/dependencies/pdfium"
NOTICES = Path("licenses/pdfium")
LICENSE_PREFIX = "pypdfium2-5.13.0.dist-info/licenses/"


def check_wheel(path):
    with path.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != SHA256:
            raise ValueError(f"PDFium 依赖的 SHA-256 与锁定版本不符 · {path}")


def prepare(offline):
    wheel = CACHE / WHEEL
    if wheel.is_file():
        try:
            check_wheel(wheel)
            return wheel
        except ValueError:
            if offline:
                raise
    if offline:
        raise FileNotFoundError(f"缺少 Windows PDFium 缓存 · {wheel}")
    CACHE.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
        download = Path(tmp) / WHEEL
        with urllib.request.urlopen(URL, timeout=60) as response, download.open("wb") as out:
            shutil.copyfileobj(response, out)
        check_wheel(download)
        download.replace(wheel)
    return wheel


def extract(wheel, destination):
    check_wheel(wheel)
    with zipfile.ZipFile(wheel) as archive:
        install_member(archive, "pypdfium2_raw/pdfium.dll", destination / "pdfium.dll")
        for member in archive.namelist():
            if member.startswith(LICENSE_PREFIX) and not member.endswith("/"):
                target = destination / NOTICES / member.removeprefix(LICENSE_PREFIX)
                install_member(archive, member, target)
    check_notices(destination)


def install_member(archive, member, target):
    data = archive.read(member)
    if target.is_file() and target.read_bytes() == data:
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as tmp:
        staged = Path(tmp) / target.name
        staged.write_bytes(data)
        staged.replace(target)


def check_notices(payload):
    root = payload / NOTICES
    if not (root / "LICENSES/BSD-3-Clause.txt").is_file() or not list(root.glob("data/*/BUILD_LICENSES/pdfium.txt")):
        raise ValueError("工程包缺少 PDFium 及其构建依赖声明")


def check_pinned_payload(payload):
    record = json.loads((Path(__file__).resolve().parents[1] /
                         "packaging/notices/pdfium-windows.json").read_bytes())
    if (record["wheel"], record["sha256"]) != (WHEEL, SHA256):
        raise ValueError("PDFium 随包清单与锁定发行包不符")
    files = {"pdfium.dll": payload / "pdfium.dll"}
    files.update({f.relative_to(payload).as_posix(): f for f in (payload / NOTICES).rglob("*") if f.is_file()})
    if files.keys() != record["files"].keys():
        raise ValueError(f"PDFium 随包文件集不符 · {sorted(files.keys() ^ record['files'].keys())}")
    for name, path in files.items():
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != record["files"][name]:
                raise ValueError(f"PDFium 随包内容与锁定发行包不符 · {name}")
