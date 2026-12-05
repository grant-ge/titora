"""Match the Windows Markdown parser notice to Cargo's release link inputs."""
import hashlib
import json
from pathlib import Path
import re

TRIPLET = "x64-windows-static-md"
LIBRARIES = ("cmark-gfm_static", "cmark-gfm-extensions_static")
DIRECTORY = Path("licenses/markdown")


def link_inputs(messages, core_id, *, expected_prefix=None):
    events = [json.loads(line) for line in messages.splitlines()]
    matches = [e for e in events if e["reason"] == "build-script-executed" and e["package_id"] == core_id]
    if len(matches) != 1:
        raise ValueError("找不到唯一的 Titora 核心链接记录")
    event = matches[0]
    names = {name.split("=")[-1] for name in event["linked_libs"]}
    if not set(LIBRARIES) <= names:
        raise ValueError("核心链接记录缺少 Markdown 静态库")
    paths = [Path(p.removeprefix("native=")) for p in event["linked_paths"]]
    libraries = {}
    for name in LIBRARIES:
        filename = name + ".lib"
        path = next((directory / filename for directory in paths if (directory / filename).is_file()), None)
        if path is None:
            raise ValueError(f"找不到链接的 Markdown 静态库 · {filename}")
        libraries[filename] = path.resolve()
    parents = {lib.parent for lib in libraries.values()}
    if len(parents) != 1:
        raise ValueError("Markdown 静态库来自不同目录")
    libdir = parents.pop()
    prefix = libdir.parent
    if libdir.name != "lib" or prefix.name != TRIPLET:
        raise ValueError(f"Markdown 静态库架构不符 · {prefix.name}")
    if expected_prefix is not None and prefix != expected_prefix.resolve():
        raise ValueError(f"Markdown 链接库未使用锁定的 vcpkg 安装 · {prefix}")
    info = prefix.parent / "vcpkg/info"
    lists = list(info.glob(f"cmark-gfm_*_{TRIPLET}.list"))
    if len(lists) != 1:
        raise ValueError("找不到唯一的 cmark-gfm 安装记录")
    listing = lists[0]
    version = listing.name.removeprefix("cmark-gfm_").removesuffix(f"_{TRIPLET}.list")
    copyright_file = prefix / "share/cmark-gfm/copyright"
    owned = set(listing.read_text(encoding="utf-8").splitlines())
    if not all(p.relative_to(prefix.parent).as_posix() in owned for p in [copyright_file, *libraries.values()]):
        raise ValueError("cmark-gfm 安装记录缺少链接库或版权文件")
    data = copyright_file.read_bytes()
    if not data.strip():
        raise ValueError("cmark-gfm 版权文件为空")
    record = dict(port="cmark-gfm", version=version, triplet=TRIPLET,
                  libraries={name: hashlib.sha256(lib.read_bytes()).hexdigest() for name, lib in libraries.items()},
                  notice_sha256=hashlib.sha256(data).hexdigest())
    return record, data


def stage(payload, inputs):
    record, data = inputs
    folder = payload / DIRECTORY
    folder.mkdir(parents=True)
    (folder / "copyright.txt").write_bytes(data)
    (folder / "component.json").write_bytes((json.dumps(record, indent=2) + "\n").encode())


def verify(payload):
    folder = payload / DIRECTORY
    record = json.loads((folder / "component.json").read_bytes())
    if (record["port"] != "cmark-gfm" or record["triplet"] != TRIPLET or not record["version"]
            or set(record["libraries"]) != {name + ".lib" for name in LIBRARIES}
            or not all(re.fullmatch("[0-9a-f]{64}", d) for d in record["libraries"].values())
            or hashlib.sha256((folder / "copyright.txt").read_bytes()).hexdigest() != record["notice_sha256"]):
        raise ValueError("Markdown 静态组件记录或版权文件不符")
    return record
