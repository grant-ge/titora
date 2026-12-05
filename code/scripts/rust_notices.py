"""Collect the target's normal Rust dependencies and their bundled notice files."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tomllib
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
NOTICES = ROOT / "packaging/notices"
ICONS = NOTICES / "gpui-component-assets-0.5.1"
TERMS = {
    "MIT": "https://github.com/spdx/license-list-data/blob/v3.26.0/text/MIT.txt",
    "Zlib": "https://github.com/spdx/license-list-data/blob/v3.26.0/text/Zlib.txt",
    "Apache-2.0": "https://www.apache.org/licenses/LICENSE-2.0.txt",
    "CC0-1.0": "https://creativecommons.org/publicdomain/zero/1.0/legalcode.txt",
}
SUPPLEMENTS = {
    "LICENSE-APACHE": "https://github.com/longbridge/gpui-kit/blob/0f0ab35233212f8f3277028995caf0c41e13ee6c/LICENSE-APACHE",
    "Lucide-ISC.txt": "https://github.com/lucide-icons/lucide/blob/0.468.0/LICENSE",
    "Feather-MIT.txt": "https://github.com/feathericons/feather/blob/v4.29.2/LICENSE",
}
NOTICE_NAME = re.compile(r"^(licen[cs]es?|copying|copyright|unlicense|notices?|ofl)(?:$|[-_. ])", re.I)


def upstream_sources(version):
    sources = {}
    target_version = tuple(map(int, version.split(".")))
    for release in sorted((NOTICES / "upstream").glob("*.json")):
        if tuple(map(int, release.stem.split("."))) > target_version:
            continue
        for record in json.loads(release.read_bytes()):
            for key, checksum in record["packages"].items():
                if key in sources:
                    raise ValueError(f"第三方版本重复登记 · {key}")
                sources[key] = (checksum, record)
    return sources


def source_files(item, sources):
    key = item["name"] + " " + item["version"]
    if key not in sources:
        return {}
    checksum, record = sources[key]
    if checksum != item["checksum"]:
        raise ValueError(f"crate 校验值与声明来源不匹配 · {key}")
    repo = record["repository"]
    revision = record["revision"]
    files = {}
    for filename, digest in record["files"].items():
        path = NOTICES / "upstream" / repo / filename
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(f"上游许可原文已变化 · {repo}/{filename}")
        origin = record.get("blob_url", f"https://github.com/{repo}/blob/{revision}/")
        files[origin + filename] = path
    return files


def versioned_records(directory, version):
    records = {}
    for release in sorted((NOTICES / directory).glob("*.json")):
        if tuple(map(int, release.stem.split("."))) <= tuple(map(int, version.split("."))):
            for key, entry in json.loads(release.read_bytes()).items():
                if key in records:
                    raise ValueError(f"{directory} 重复登记 · {key}")
                records[key] = entry
    return records


def crate_declarations(version):
    return versioned_records("crate-declarations", version)


def git_blob(data):
    # Use Git's blob framing to compare bytes to the upstream tree object ID.
    return hashlib.sha1(f"blob {len(data)}".encode() + b"\0" + data).hexdigest()


def archive_origin(item, origins, base=None):
    key = item["name"] + " " + item["version"]
    record = origins.get(key)
    if record is None:
        return None
    if record["checksum"] != item["checksum"]:
        raise ValueError(f"crate 归档与上游比对记录不匹配 · {key}")
    if base is not None:
        for filename, expected in record["git_blobs"].items():
            data = (base / filename).read_bytes()
            if git_blob(data) != expected:
                raise ValueError(f"源码与上游提交不匹配 · {key}/{filename}")
    return {field: record[field] for field in ("tree", "git_blobs", "context")}


def declared_excerpts(item, records):
    key = item["name"] + " " + item["version"]
    record = records.get(key)
    if record is None:
        return {}
    if record["checksum"] != item["checksum"]:
        raise ValueError(f"crate 原始声明与锁定归档不匹配 · {key}")
    return record["excerpts"]


def stage_excerpts(base, references, texts):
    for label, digest in references.items():
        filename, span = label.rsplit("#L", 1)
        start, end = map(int, span.split("-L"))
        lines = (base / filename).read_bytes().splitlines(keepends=True)
        data = b"".join(lines[start - 1:end])
        if not 1 <= start <= end <= len(lines) or hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"crate 原始声明与登记内容不匹配 · {base.name}/{label}")
        (texts / (digest + ".txt")).write_bytes(data)


def standard_terms(license_expression):
    identifiers = set(re.findall(r"[A-Za-z0-9.-]+", license_expression or ""))
    return {url: NOTICES / "terms" / (name + ".txt") for name, url in TERMS.items() if name in identifiers}


def store_texts(files, directory):
    references = {}
    for label, path in sorted(files.items()):
        data = path.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        output = directory / (digest + ".txt")
        if not output.exists():
            output.write_bytes(data)
        references[label] = digest
    return references


def selected_packages(target):
    def cargo(*args):
        return subprocess.check_output(["cargo", *args], cwd=ROOT, encoding="utf-8")

    tree = cargo("tree", "--locked", "--offline", "-p", "titora", "--target", target,
                 "--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}")
    keys = {tuple(row.split()[:2]) for row in tree.splitlines()}
    meta = json.loads(cargo("metadata", "--locked", "--offline", "--format-version", "1",
                            "--filter-platform", target))
    packages = [p for p in meta["packages"] if (p["name"], "v" + p["version"]) in keys]
    if len(packages) != len(keys):
        raise ValueError("Cargo 依赖树与元数据无法逐项对应")
    workspace = set(meta["workspace_members"])
    return sorted((p for p in packages if p["id"] not in workspace),
                  key=lambda p: (p["name"], p["version"]))


def notice_path(relative):
    in_notices = any(part.lower() in ("licenses", "licences", "notices") for part in relative.parts[:-1])
    return ((in_notices or NOTICE_NAME.match(relative.name))
            and relative.suffix.lower() not in (".rs", ".py", ".c", ".js", ".h"))


def notice_files(root, declared):
    found = {p for p in root.rglob("*") if notice_path(p.relative_to(root)) and p.is_file()}
    if declared:
        found.add(root / declared)
    return sorted(found)


def icon_notices(root, *, local=False):
    marked, other = [], []
    for file in sorted((root / "assets/icons").rglob("*.svg")):
        classes = ET.parse(file).getroot().get("class", "").split()
        (marked if "lucide" in classes else other).append(file.relative_to(root).as_posix())
    if not marked or (not local and not other):
        raise ValueError("图标来源清单与锁定资源包不匹配")
    return {"lucide": marked, "other": other}


def index_text(index):
    product = "Titora" if tuple(map(int, index["version"].split("."))) >= (0, 1, 137) else "DocOne"
    rows = [f"{product} {index['version']} · {index['target']} · Rust 第三方声明", "",
            "以下为该目标的普通依赖。每条记录给出版本、crate 声明的许可和收到的许可文件。",
            "原文按 SHA-256 去重，位于本目录 texts/ 下。", ""]
    for item in index["packages"]:
        rows.extend([f"{item['name']} {item['version']}  |  {item['license'] or '见原文'}",
                     item["repository"] or item["source"],
                     ("本地源码 SHA-256  " if item.get("modified") else "crate SHA-256  ") + item["checksum"]])
        rows.extend(f"  {label}  →  texts/{digest}.txt" for label, digest in item["notices"].items())
        if item.get("notice_context"):
            rows.append("  " + item["notice_context"])
        if item.get("declarations"):
            rows.append("  锁定 crate 中的原始声明（文件及行号）")
            rows.extend(f"    {label}  →  texts/{digest}.txt" for label, digest in item["declarations"].items())
        if origin := item.get("archive_origin"):
            rows.extend(["  " + origin["context"], "  已比对的上游源码  " + origin["tree"]])
        if not item["notices"]:
            rows.append("  已核对发布归档；仍缺该版本独立许可文件" if origin else "  待补核上游许可原文")
        if item.get("standard_terms"):
            rows.append("  crate 所声明许可的标准条款")
            rows.extend(f"    {url}  →  texts/{digest}.txt" for url, digest in item["standard_terms"].items())
        if "icons" in item:
            rows.append("  SVG 中包含 Lucide 标识（附 Lucide 与 Feather 声明）")
            for name in item["icons"]["lucide"]:
                digest = item.get("icon_checksums", {}).get(name)
                rows.append("    " + name + ("  SHA-256 " + digest if digest else ""))
            if item["icons"]["other"]:
                rows.append("  其余 SVG 随 GPUI Component Assets 提供，原始来源待单独核对")
                rows.extend("    " + name for name in item["icons"]["other"])
        rows.append("")
    return "\n".join(rows) + "\n"


def modification_notice(version):
    return "NOTICE-Titora.txt" if tuple(map(int, version.split("."))) >= (0, 1, 137) else "NOTICE-DocOne.txt"


def local_checksum(base, local_assets):
    inputs = [base / name for name in ("Cargo.toml", "NOTICE-Titora.txt", "LICENSE-APACHE")]
    if local_assets:
        inputs.extend(base / name for name in ("Feather-MIT.txt", "Lucide-ISC.txt"))
    for folder in ("src", "assets" if local_assets else "locales"):
        inputs.extend(f for f in (base / folder).rglob("*") if f.is_file())
    digest = hashlib.sha256()
    for f in sorted(inputs):
        digest.update(f.relative_to(base).as_posix().encode() + b"\0" + hashlib.sha256(f.read_bytes()).digest())
    return digest.hexdigest()


def stage(payload, target, version):
    destination = payload / "licenses/rust"
    texts = destination / "texts"
    texts.mkdir(parents=True)
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    checksums = {(p["name"], p["version"], p["source"]): p["checksum"]
                 for p in lock["package"] if "checksum" in p}
    sources = upstream_sources(version)
    declarations = crate_declarations(version)
    origins = versioned_records("origins", version)
    catalog = []
    for p in selected_packages(target):
        base = Path(p["manifest_path"]).parent
        files = {f.relative_to(base).as_posix(): f for f in notice_files(base, p["license_file"])}
        item = {k: p[k] for k in ("name", "version", "source", "repository", "license")}
        local_assets = p["source"] is None and base == ROOT / "vendor/gpui-component-assets-0.5.1"
        if local_assets or (p["source"] is None and base == ROOT / "vendor/gpui-component-0.5.1"):
            files[modification_notice(version)] = files.pop("NOTICE-Titora.txt")
            item["checksum"] = local_checksum(base, local_assets)
            item["modified"] = True
        else:
            item["checksum"] = checksums[p["name"], p["version"], p["source"]]
        if p["name"] == "gpui-component-assets":
            if p["version"] != "0.5.1":
                raise ValueError("请核对新版本图标的署名与许可")
            files.update({url: ICONS / name for name, url in SUPPLEMENTS.items()})
            item["icons"] = icon_notices(base, local=local_assets)
            if local_assets:
                item["icon_checksums"] = {
                    name: hashlib.sha256((base / name).read_bytes()).hexdigest()
                    for name in item["icons"]["lucide"]
                }
        if origin := archive_origin(item, origins, base):
            item["archive_origin"] = origin
        upstream = source_files(item, sources)
        if upstream and (context := sources[item["name"] + " " + item["version"]][1].get("context")):
            item["notice_context"] = context
        if excerpts := declared_excerpts(item, declarations):
            stage_excerpts(base, excerpts, texts)
            item["declarations"] = excerpts
        if sources and (upstream or not files):
            item["standard_terms"] = store_texts(standard_terms(item["license"]), texts)
        files.update(upstream)
        item["notices"] = store_texts(files, texts)
        catalog.append(item)
    index = {"target": target, "version": version, "packages": catalog}
    (destination / "index.json").write_text(json.dumps(index, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (destination / "INDEX.txt").write_bytes(index_text(index).encode())
    verify(payload, target, version)


def verify(payload, target, version):
    dest = payload / "licenses/rust"
    index = json.loads((dest / "index.json").read_bytes())
    if (index["target"], index["version"]) != (target, version):
        raise ValueError("Rust 第三方清单的目标或版本不匹配")
    packages = index["packages"]
    keys = {(p["name"], p["version"]) for p in packages}
    if len(keys) != len(packages) or not {"gpui", "gpui-component-assets"} <= {n for n, _ in keys}:
        raise ValueError("Rust 第三方清单缺少组件或包含重复项")
    sources = upstream_sources(version)
    declarations = crate_declarations(version)
    origins = versioned_records("origins", version)
    expected = set()
    for item in packages:
        upstream = source_files(item, sources)
        if item.get("archive_origin") != archive_origin(item, origins):
            raise ValueError(f"随包源码核对记录不匹配 · {item['name']}")
        key = item["name"] + " " + item["version"]
        context = sources[key][1].get("context") if upstream else None
        if item.get("notice_context") != context:
            raise ValueError(f"上游声明来源说明不匹配 · {key}")
        excerpts = declared_excerpts(item, declarations)
        if item.get("declarations", {}) != excerpts:
            raise ValueError(f"缺少或变更 crate 原始声明 · {key}")
        expected.update(excerpts.values())
        for url, path in upstream.items():
            if item["notices"].get(url) != hashlib.sha256(path.read_bytes()).hexdigest():
                raise ValueError(f"缺少已核对的上游声明 · {item['name']}")
        terms = {}
        if sources and (upstream or not item["notices"]):
            terms = {url: hashlib.sha256(path.read_bytes()).hexdigest()
                     for url, path in standard_terms(item["license"]).items()}
        if item.get("standard_terms", {}) != terms:
            raise ValueError(f"标准许可条款不匹配 · {item['name']}")
        expected.update(terms.values())
        expected.update(item["notices"].values())
    actual = {p.name for p in (dest / "texts").iterdir()}
    if any(not re.fullmatch("[0-9a-f]{64}", d) for d in expected) or {d + ".txt" for d in expected} != actual:
        raise ValueError("Rust 第三方声明文件集不匹配")
    for digest in expected:
        if hashlib.sha256((dest / "texts" / (digest + ".txt")).read_bytes()).hexdigest() != digest:
            raise ValueError("Rust 第三方声明原文校验失败")
    if (dest / "INDEX.txt").read_bytes() != index_text(index).encode():
        raise ValueError("Rust 第三方声明索引不匹配")
    if tuple(map(int, version.split("."))) >= (0, 1, 6):
        component = next((p for p in packages if p["name"] == "gpui-component"), None)
        if (not component or not component.get("modified")
            or not {"LICENSE-APACHE", modification_notice(version)} <= component["notices"].keys()
            or not re.fullmatch("[0-9a-f]{64}", component["checksum"])):
            raise ValueError("缺少本地输入组件的修改声明、许可或源码校验值")
    assets = next(p for p in packages if p["name"] == "gpui-component-assets")
    if tuple(map(int, version.split("."))) >= (0, 1, 24):
        check_local_icons(assets, version)
    if assets["version"] == "0.5.1":
        for name, url in SUPPLEMENTS.items():
            if assets["notices"].get(url) != hashlib.sha256((ICONS / name).read_bytes()).hexdigest():
                raise ValueError("缺少 GPUI 图标声明原文")


def icon_catalog():
    return json.loads((ICONS / "docone-0.1.24-icons.json").read_bytes())


def check_local_icons(assets, version):
    reviewed = icon_catalog()["included"]
    if (assets["version"] != "0.5.1" or not assets.get("modified") or assets["source"] is not None
        or not re.fullmatch("[0-9a-f]{64}", assets["checksum"])
        or modification_notice(version) not in assets["notices"]
        or assets.get("icon_checksums") != reviewed
        or assets.get("icons") != {"lucide": sorted(reviewed), "other": []}):
        raise ValueError("本地图标集与已核对的 SVG 原文不匹配")


def verify_embedded_icons(exe, version):
    if tuple(map(int, version.split("."))) < (0, 1, 24):
        return
    catalog = icon_catalog()
    binary = exe.read_bytes()
    digests = set()
    for match in re.finditer(rb"<svg(?=\s)", binary):
        start = match.start()
        end = binary.find(b"</svg>", start)
        if end == -1:
            continue
        end += len(b"</svg>")
        digests.add(hashlib.sha256(binary[start:end]).hexdigest())
        if binary[end:end+1] == b"\n":
            digests.add(hashlib.sha256(binary[start:end+1]).hexdigest())
    missing = [name for name, digest in catalog["included"].items() if digest not in digests]
    returned = [name for name, digest in catalog["excluded_svg_elements"].items() if digest in digests]
    if missing or returned:
        raise ValueError(f"可执行文件的图标不匹配 · 缺少 {missing} · 重新嵌入 {returned}")
