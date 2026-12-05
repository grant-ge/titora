"""Stage the DLLs actually imported by DocOne from the dynamic vcpkg triplet."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

MANIFEST = Path("licenses/print/runtime.json")
TRIPLET = "x64-windows"


def prefix():
    return Path(os.environ["VCPKG_ROOT"]) / "installed" / TRIPLET


def imports(binary):
    listing = subprocess.check_output(["dumpbin", "/nologo", "/dependents", binary],
                                      text=True, errors="replace")
    return {line.strip().lower() for line in listing.splitlines()
            if re.fullmatch(r"\s*[\w.+-]+\.dll\s*", line, re.I)}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def stage(executable, payload, installed, dependencies=imports):
    available = {p.name.lower(): p for p in (installed / "bin").glob("*.dll")}
    selected = {}
    pending = [executable]
    while pending:
        for name in dependencies(pending.pop()):
            if name in available and name not in selected:
                selected[name] = available[name]
                pending.append(available[name])
    # The package smoke fixture can use a system executable. A production
    # Titora build must reference the PDF surface and shaping libraries.
    if executable.name.lower() in {"titora.exe", "docone.exe"}:
        for stem in ("cairo", "pangocairo", "turbojpeg"):
            if not any(re.fullmatch(r"(?:lib)?" + stem + r"(?:[-\d.]+)?\.dll", name)
                       for name in selected):
                raise ValueError(f"排印依赖缺失 · {stem}")
    owners = {}
    for listing in sorted((installed.parent / "vcpkg/info").glob(f"*_{TRIPLET}.list")):
        port, version, _ = listing.stem.split("_", 2)
        for entry in listing.read_text(encoding="utf-8").splitlines():
            directory, _, name = entry.lower().rpartition("/")
            if directory == f"{TRIPLET}/bin" and name in selected:
                owners[name] = (port, version)
    records = []
    for name, binary in sorted(selected.items()):
        if name not in owners:
            raise ValueError(f"无法定位 DLL 所属的 vcpkg 版本 · {name}")
        port, version = owners[name]
        notice = MANIFEST.parent / port / "copyright"
        target = payload / notice
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(installed / "share" / port / "copyright", target)
        shutil.copy2(binary, payload / name)
        records.append(dict(name=name, port=port, version=version, sha256=digest(binary),
                            notice_sha256=digest(target)))
    manifest = payload / MANIFEST
    manifest.parent.mkdir(parents=True, exist_ok=True)
    manifest.write_text(json.dumps(records, indent=2) + "\n", encoding="utf-8")


def verify(payload):
    records = json.loads((payload / MANIFEST).read_text(encoding="utf-8"))
    expected = {p.name.lower() for p in payload.glob("*.dll") if p.name.lower() != "pdfium.dll"}
    names = [record["name"] for record in records]
    if set(names) != expected or len(names) != len(expected):
        raise ValueError("包内排印 DLL 与版本清单不一致")
    for record in records:
        name, port = record["name"], record["port"]
        if not re.fullmatch(r"[\w.+-]+\.dll", name) or not re.fullmatch(r"[a-z0-9-]+", port):
            raise ValueError("排印依赖记录无效")
        if (digest(payload / name) != record["sha256"] or
                digest(payload / MANIFEST.parent / port / "copyright") != record["notice_sha256"]):
            raise ValueError(f"包内排印文件或声明与记录不符 · {name}")
