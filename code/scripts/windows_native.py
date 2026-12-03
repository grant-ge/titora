"""Prepare and verify the Windows dependency tree used by Cargo and MSIX."""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import tempfile
import urllib.request

import cmark_notices
import print_runtime


ROOT = Path(__file__).resolve().parents[1]
LOCK = ROOT / "packaging/windows-native.json"
CACHE = ROOT / "target/dependencies/vcpkg"
RECORD = Path("licenses/windows-native.json")


def verify_checkout(root, lock, run):
    if not (root / ".vcpkg-root").is_file():
        raise FileNotFoundError(f"缺少 Windows 原生依赖，请先运行 prepare · {root}")
    head = run("git", "rev-parse", "HEAD", cwd=root, capture=True, encoding="utf-8").strip()
    if head != lock["commit"]:
        raise ValueError(f"vcpkg 检出的提交不符 · {head}")
    dirty = run("git", "status", "--porcelain", "--untracked-files=all", "--", ".vcpkg-root",
                "ports", "scripts", "triplets", "versions", cwd=root, capture=True, encoding="utf-8")
    if dirty:
        raise ValueError(f"锁定的 vcpkg 配方已修改 · {root}")


def verify_tool(path, lock):
    with path.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != lock["tool"]["sha256"]:
        raise ValueError(f"vcpkg.exe 的 SHA-256 不符 · {path}")


def install_specs(lock):
    return [f"{port}:{triplet}" for triplet, ports in lock["ports"].items() for port in ports]


def installed_ports(root, lock):
    baseline = json.loads((root / "versions/baseline.json").read_bytes())["default"]
    installed = root / "installed"
    status = (installed / "vcpkg/status").read_text(encoding="utf-8")
    versions = {triplet: {} for triplet in lock["ports"]}
    for paragraph in status.split("\n\n"):
        fields = dict(line.split(": ", 1) for line in paragraph.splitlines()
                      if line and not line[0].isspace() and ": " in line)
        triplet = fields.get("Architecture")
        if (triplet not in versions or "Feature" in fields or
                fields.get("Status") != "install ok installed"):
            continue
        port, version = fields.get("Package"), fields.get("Version")
        port_version = int(fields.get("Port-Version", "0"))
        if baseline.get(port) != {"baseline": version, "port-version": port_version}:
            raise ValueError(f"vcpkg 安装版本与锁定配方不符 · {port}:{triplet}")
        if port in versions[triplet]:
            raise ValueError(f"vcpkg 安装记录重复 · {port}:{triplet}")
        versions[triplet][port] = {"version": version, "portVersion": port_version}
    for triplet, ports in lock["ports"].items():
        missing = set(ports) - versions[triplet].keys()
        if missing:
            raise ValueError(f"缺少锁定的 vcpkg 组件 · {triplet} · {', '.join(sorted(missing))}")
    files = [f"{cmark_notices.TRIPLET}/lib/{name}.lib" for name in cmark_notices.LIBRARIES]
    files.extend((
        f"{print_runtime.TRIPLET}/include/pango-1.0/pango/pangocairo.h",
        f"{print_runtime.TRIPLET}/include/turbojpeg.h",
        f"{print_runtime.TRIPLET}/lib/turbojpeg.lib",
    ))
    for filename in files:
        if not (installed / filename).is_file():
            raise FileNotFoundError(f"锁定的 vcpkg 安装缺少构建文件 · {filename}")
    return versions


def check(run):
    lock = json.loads(LOCK.read_bytes())
    root = CACHE / lock["commit"][:12]
    verify_checkout(root, lock, run)
    verify_tool(root / "vcpkg.exe", lock)
    ports = installed_ports(root, lock)
    return root, {"registryCommit": lock["commit"], "toolSha256": lock["tool"]["sha256"], "ports": ports}


def prepare(offline, run):
    if offline:
        return check(run)
    lock = json.loads(LOCK.read_bytes())
    root = CACHE / lock["commit"][:12]
    if not root.exists():
        CACHE.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
            checkout = Path(tmp) / "checkout"
            run("git", "clone", "--depth", "1", "--branch", lock["tag"], lock["registry"], checkout)
            verify_checkout(checkout, lock, run)
            try:
                checkout.rename(root)
            except FileExistsError:
                # Another prepare may have populated the same cache.
                pass
    verify_checkout(root, lock, run)
    tool = root / "vcpkg.exe"
    try:
        verify_tool(tool, lock)
    except (FileNotFoundError, ValueError):
        with tempfile.TemporaryDirectory(dir=root) as tmp:
            download = Path(tmp) / tool.name
            with urllib.request.urlopen(lock["tool"]["url"], timeout=60) as response, download.open("wb") as stream:
                shutil.copyfileobj(response, stream)
            verify_tool(download, lock)
            download.replace(tool)
    verify_tool(tool, lock)
    env = dict(os.environ, VCPKG_ROOT=str(root))
    for key in ("VCPKG_OVERLAY_PORTS", "VCPKG_OVERLAY_TRIPLETS"):
        env.pop(key, None)
    run(tool, "install", "--classic", "--disable-metrics", "--host-triplet", "x64-windows",
        *install_specs(lock), cwd=root, env=env)
    return check(run)


def verify_record(payload, record):
    if not isinstance(record, dict):
        raise ValueError("Windows 原生构建记录无效")
    ports = record.get("ports", {})
    for name, pattern in (("registryCommit", r"[0-9a-f]{40}"), ("toolSha256", r"[0-9a-f]{64}")):
        if not isinstance(value := record.get(name), str) or not re.fullmatch(pattern, value):
            raise ValueError("Windows 原生构建的提交或工具摘要无效")
    markdown = cmark_notices.verify(payload)
    runtime = json.loads((payload / print_runtime.MANIFEST).read_bytes())
    for triplet, items in ((cmark_notices.TRIPLET, (markdown,)), (print_runtime.TRIPLET, runtime)):
        expected = ports.get(triplet) if isinstance(ports, dict) else None
        if not isinstance(expected, dict):
            raise ValueError(f"缺少 Windows 组件版本记录 · {triplet}")
        for item in items:
            info = expected.get(item["port"])
            if not isinstance(info, dict) or info.get("version") != item["version"]:
                raise ValueError(f"随包库与锁定的 vcpkg 安装记录不符 · {item['port']}")
