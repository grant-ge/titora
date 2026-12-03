"""Check a desktop payload against this checkout, Cargo.lock and the original cached crates."""
import argparse
import hashlib
import json
from pathlib import Path
import tarfile
import tomllib

import rust_notices as notices


def check_crate(archive, item, checksum, declared):
    key = f"{item['name']}-{item['version']}"
    declared = Path(declared).as_posix() if declared else None
    origins = item.get("archive_origin", {}).get("git_blobs", {})
    excerpts = {}
    for label, digest in item.get("declarations", {}).items():
        filename, span = label.rsplit("#L", 1)
        start, end = map(int, span.split("-L"))
        excerpts.setdefault(filename, []).append((start, end, digest))
    checked = set()
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != checksum or item["checksum"] != checksum:
            raise ValueError(f"归档 SHA-256 与 Cargo.lock 不符 · {key}")
        stream.seek(0)
        files = {}
        manifest = None
        with tarfile.open(fileobj=stream, mode="r|gz") as entries:
            for entry in entries:
                path = Path(entry.name).relative_to(key)
                if entry.isdir():
                    continue
                name = path.as_posix()
                is_manifest = name == "Cargo.toml"
                is_notice = notices.notice_path(path) or name == declared
                if not (is_manifest or is_notice or name in origins or name in excerpts):
                    continue
                if not entry.isfile():
                    raise ValueError(f"声明需要核对链接内容 · {key}/{path}")
                content = entries.extractfile(entry).read()
                if is_manifest:
                    manifest = tomllib.loads(content.decode())["package"]
                if is_notice:
                    files[name] = hashlib.sha256(content).hexdigest()
                if name in origins and notices.git_blob(content) != origins[name]:
                    raise ValueError(f"归档文件与上游提交不符 · {key}/{name}")
                if name in excerpts:
                    lines = content.splitlines(keepends=True)
                    for start, end, digest in excerpts[name]:
                        if (not 1 <= start <= end <= len(lines)
                                or hashlib.sha256(b"".join(lines[start - 1:end])).hexdigest() != digest):
                            raise ValueError(f"归档内声明摘录不符 · {key}/{name}")
                checked.add(name)
    if not origins.keys() <= checked or not excerpts.keys() <= checked:
        raise ValueError(f"归档缺少已登记的源码或声明 · {key}")
    if manifest is None or any(manifest.get(field) != item[field] for field in ("name", "version", "license", "repository")):
        raise ValueError(f"随包元数据与原始 Cargo 清单不符 · {key}")
    received = {label: digest for label, digest in item["notices"].items() if "://" not in label}
    if files != received:
        raise ValueError(f"随包声明与原始归档的文件集或内容不符 · {key}")


def audit(payload, target):
    version = tomllib.loads((notices.ROOT / "crates/desktop/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    notices.verify(payload, target, version)
    packages = json.loads((payload / "licenses/rust/index.json").read_bytes())["packages"]
    indexed = {(p["name"], p["version"]): p for p in packages}
    resolved = {(p["name"], p["version"]): p for p in notices.selected_packages(target)}
    if indexed.keys() != resolved.keys():
        raise ValueError(f"随包依赖清单与目标的 Cargo 依赖树不符 · {indexed.keys() ^ resolved.keys()}")
    locked = {(p["name"], p["version"], p["source"]): p["checksum"]
              for p in tomllib.loads((notices.ROOT / "Cargo.lock").read_text(encoding="utf-8"))["package"] if "checksum" in p}
    sources = notices.upstream_sources(version)
    registry_count = 0
    for key, p in resolved.items():
        item = indexed[key]
        if item["source"] != p["source"]:
            raise ValueError(f"依赖来源不符 · {key}")
        base = Path(p["manifest_path"]).parent
        is_assets = p["name"] == "gpui-component-assets"
        upstream = notices.source_files(item, sources)
        if is_assets:
            upstream.update({url: notices.ICONS / name for name, url in notices.SUPPLEMENTS.items()})
        urls = {url: hashlib.sha256(path.read_bytes()).hexdigest() for url, path in upstream.items()}
        if urls != {label: digest for label, digest in item["notices"].items() if "://" in label}:
            raise ValueError(f"声明的上游来源与已核文件不符 · {key}")
        if p["source"] is None:
            if not item.get("modified") or item["checksum"] != notices.local_checksum(base, is_assets):
                raise ValueError(f"本地修改的组件与源码摘要不符 · {key}")
            bundled = {f.relative_to(base).as_posix(): hashlib.sha256(f.read_bytes()).hexdigest()
                       for f in notices.notice_files(base, p["license_file"])}
            if item["notices"] != {**bundled, **urls}:
                raise ValueError(f"本地组件的声明与随包文本不符 · {key}")
            continue
        archive = base.parents[2] / "cache" / base.parent.name / f"{base.name}.crate"
        check_crate(archive, item, locked[(*key, p["source"])], p["license_file"])
        registry_count += 1
    return {"target": target, "version": version, "packages": len(packages),
            "registry_archives": registry_count, "local_packages": len(packages) - registry_count,
            "without_standalone_notices": [p["name"] for p in packages if not p["notices"]]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("payload", type=Path, help="包内含 licenses/ 的目录")
    parser.add_argument("target", choices=["aarch64-apple-darwin", "x86_64-pc-windows-msvc"])
    args = parser.parse_args()
    print(json.dumps(audit(args.payload, args.target), ensure_ascii=False, indent=2))
