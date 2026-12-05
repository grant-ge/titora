"""Reopen deliveries from the registered Windows candidate in desktop Excel and Word."""
import base64
import hashlib
import json
from pathlib import Path
import subprocess
from typing import NamedTuple
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile


class WindowsIdentity(NamedTuple):
    name: str
    publisher: str


ENGINEERING_IDENTITY = WindowsIdentity("DocOne.Desktop.Dev", "CN=DocOne Development")
DISTRIBUTION_NAME = "DocOne.Desktop"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def installed_payload(package, registration, version, identity=ENGINEERING_IDENTITY):
    if (registration.get("version") != version
            or (registration.get("name"), registration.get("publisher")) != identity
            or registration.get("status") != "Ok" or registration.get("development") is not False):
        raise ValueError("当前用户安装的 MSIX 版本、发布者或部署状态与候选包不匹配")
    location = Path(registration["location"])
    hashes = {}
    with ZipFile(package) as archive:
        for name in archive.namelist():
            if "/" in name or "\\" in name or not name.lower().endswith((".dll", ".exe")):
                continue
            if ":" in name or name in hashes:
                raise ValueError(f"MSIX 运行文件名异常 · {name}")
            with archive.open(name) as stream:
                expected = hashlib.file_digest(stream, "sha256").hexdigest()
            if digest(location / name) != expected:
                raise ValueError(f"安装目录与候选包的运行文件不同 · {name}")
            hashes[name] = expected
    if "pdfium.dll" not in hashes or not {"docone.exe", "titora.exe"}.intersection(k.lower() for k in hashes):
        raise ValueError("候选包缺少 Titora 程序或 PDFium")
    return hashes


def verify_installed_blocks(package, location):
    """Compare MakeAppx's uncompressed 64 KiB blocks with both copies of each file."""
    root = Path(location).resolve(strict=True)
    ns = "{http://schemas.microsoft.com/appx/2010/blockmap}"
    footprints = {"appxblockmap.xml", "appxsignature.p7x", "[content_types].xml",
                  "appxmetadata/codeintegrity.cat"}
    files = blocks = total = 0
    with ZipFile(package) as archive:
        raw_map = archive.read("AppxBlockMap.xml")
        map_digest = hashlib.sha256(raw_map).hexdigest()
        if digest(root / "AppxBlockMap.xml") != map_digest:
            raise ValueError("安装的 MSIX 块映射与候选包不符")
        entries = ET.fromstring(raw_map)
        algorithms = {"http://www.w3.org/2001/04/xmlenc#sha256": "sha256",
                      "http://www.w3.org/2001/04/xmldsig-more#sha384": "sha384",
                      "http://www.w3.org/2001/04/xmlenc#sha512": "sha512"}
        algorithm = algorithms.get(entries.get("HashMethod"))
        if entries.tag != ns + "BlockMap" or not algorithm:
            raise ValueError("无效的 MSIX 块映射或摘要算法")
        members = {}
        for member in archive.infolist():
            if member.is_dir():
                continue
            name = unquote(member.filename, errors="strict").replace("\\", "/").casefold()
            if name in members:
                raise ValueError(f"MSIX 中存在重名条目 · {name}")
            members[name] = member
        for item in entries.findall(ns + "File"):
            name = item.attrib["Name"].replace("\\", "/")
            parts = name.split("/")
            if ":" in name or any(p in ("", ".", "..") for p in parts):
                raise ValueError(f"块映射中的文件名无效 · {name}")
            member = members.pop(name.casefold(), None)
            path = root.joinpath(*parts).resolve(strict=True)
            if not path.is_relative_to(root) or member is None:
                raise ValueError(f"安装目录与 MSIX 文件列表不匹配 · {name}")
            size = int(item.attrib["Size"])
            if member.file_size != size or path.stat().st_size != size:
                raise ValueError(f"安装文件大小不同 · {name}")
            with archive.open(member) as source, path.open("rb") as installed:
                for block in item.findall(ns + "Block"):
                    data = source.read(65536)
                    expected = base64.b64decode(block.attrib["Hash"], validate=True)
                    if (not data or hashlib.new(algorithm, data).digest() != expected
                            or data != installed.read(len(data))):
                        raise ValueError(f"MSIX 或安装文件的块内容不同 · {name}")
                    blocks += 1
                if source.read(1) or installed.read(1):
                    raise ValueError(f"MSIX 块映射未覆盖完整文件 · {name}")
            files += 1
            total += size
        if missing := set(members) - footprints:
            raise ValueError(f"MSIX 块映射缺少文件 · {min(missing)}")
    return dict(mapSha256=map_digest, algorithm=algorithm, fileCount=files, blockCount=blocks, bytes=total)


def validate_quote(actual, expected, visibility):
    if (actual["name"] != "客户报价" or actual["address"] != "$A$1:$D$3" or actual["active"] is not True
            or actual["criteria"] != ">=180"):
        raise ValueError("Excel 的工作表、筛选范围或条件有误")
    rows = actual["rows"]
    if ([r["item"] for r in rows] != ["实施", "培训", "合计"]
            or [r["value"] for r in rows] != expected or [r["hidden"] for r in rows] != visibility
            or [r["formula"] for r in rows] != ["=B2*$C$2", "=B3*$C$3", "=SUM(D2:D3)"]):
        raise ValueError("Excel 的报价、可见明细或公式有误")


def validate_signature(doc):
    if [p["page"] for p in doc["paragraphs"] if p["text"] == "签署人：甲方"] != [2]:
        raise ValueError("Word 中的签字行未出现在第二页")
    pictures = doc["pictures"]
    if (len(pictures) != 1 or pictures[0]["type"] != 3 or pictures[0]["page"] != 2
            or abs(pictures[0]["width"] - 18) > 0.1 or abs(pictures[0]["height"] - 9) > 0.1):
        raise ValueError("Word 签字页的嵌入图片或显示尺寸有误")


def validate_clauses(doc, quantity):
    clauses = [(p["list"], p["text"], p["page"]) for p in doc["paragraphs"] if p["list"]]
    if clauses != [("1.", "交付设备", 1), ("2.", f"验收 {quantity} 台", 1), ("3.", "核对数量", 1)]:
        raise ValueError("Word 显示的条款内容、自动编号或页码有误")
    validate_signature(doc)


def validate_observations(result, *, read_back=False):
    for key in ("excelVersion", "excelBuild", "wordVersion", "wordBuild"):
        if not result.get(key):
            raise ValueError(f"缺少 Office 实际版本记录 · {key}")
    if read_back:
        validate_quote(result["initial"], [210, 180, 390], [False, False, False])
        validate_clauses(result["clauses"], 50)
        return
    validate_quote(result["initial"], [161, 180, 341], [True, False, False])
    validate_quote(result["reopened"], [200, 180, 380], [False, False, False])
    validate_clauses(result["clauses"], 42)
    validate_clauses(result["revised"], 48)
    validate_signature(result["contract"])
    contract = result["contract"]
    if contract["rows"] != [["项目", "金额"], ["设备", "1,200.00"], ["配件", "80.50"], ["尾款", "200.00"]]:
        raise ValueError("Word 明细表的行、列、顺序或金额不符")
    if [p["page"] for p in contract["paragraphs"] if p["text"] == "80.50"] != [1]:
        raise ValueError("Word 新增配件金额未出现在首页")


def registration(shell, env, identity=ENGINEERING_IDENTITY):
    registration_query = """
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$packages = @(Get-AppxPackage -Name $env:DOCONE_TEST_PACKAGE_NAME -PackageTypeFilter Main |
    Where-Object { $_.Name -ceq $env:DOCONE_TEST_PACKAGE_NAME -and
                   $_.Publisher -ceq $env:DOCONE_TEST_PACKAGE_PUBLISHER -and
                   ([string]$_.Architecture) -eq 'X64' })
if ($packages.Count -eq 0) { 'null'; return }
if ($packages.Count -ne 1) { throw 'Ambiguous installed Titora identity' }
$p = $packages[0]
@{ name=$p.Name; fullName=$p.PackageFullName; family=$p.PackageFamilyName; version=[string]$p.Version; publisher=$p.Publisher;
   status=[string]$p.Status; development=[bool]$p.IsDevelopmentMode; location=$p.InstallLocation } | ConvertTo-Json -Compress
"""

    return json.loads(subprocess.check_output(
        [*shell, "-Command", registration_query], encoding="utf-8", timeout=45,
        env=dict(env, DOCONE_TEST_PACKAGE_NAME=identity.name, DOCONE_TEST_PACKAGE_PUBLISHER=identity.publisher),
    ))
