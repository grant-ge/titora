"""Bind Windows MSIX installers to an original Microsoft Desktop VC++ framework."""

from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import tempfile
import urllib.request
import xml.etree.ElementTree as ET
from zipfile import ZipFile


NS = "{http://schemas.microsoft.com/appx/manifest/foundation/windows10}"
NAME = "Microsoft.VCLibs.140.00.UWPDesktop"
PUBLISHER = "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US"
DEFAULT_VERSION = "14.0.33321.0"
DEFAULT_SHA = "b56a9101f706f9d95f815f5b7fa6efbac972e86573d378b96a07cff5540c5961"
URL = ("https://download.microsoft.com/download/4/7/c/47c6134b-d61f-4024-83bd-b9c9ea951c25/"
       "Microsoft.VCLibs.x64.14.00.Desktop.appx")
CACHE = Path(__file__).resolve().parents[1] / "target/dependencies/vclibs"
RECORD = Path("licenses/windows-vclibs.json")
CRT_NAME = re.compile(r"(?:concrt|mfc|mfcm|msvcp|vcamp|vccorlib|vcomp|vcruntime)140[\w_]*\.dll")


def filename(version):
    if not isinstance(version, str) or not re.fullmatch(r"14\.0\.(?:0|[1-9][0-9]{0,4})\.(?:0|[1-9][0-9]{0,4})", version):
        raise ValueError(f"VCLibs 框架版本无效 · {version}")
    if any(int(part) > 65535 for part in version.split(".")):
        raise ValueError(f"VCLibs 框架版本无效 · {version}")
    return f"Microsoft.VCLibs.140.00.UWPDesktop_{version}_x64.appx"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


@dataclass(frozen=True)
class Framework:
    path: Path
    version: str
    sha256: str
    dlls: dict[str, str]


def inspect(path):
    with ZipFile(path) as archive:
        try:
            manifest = ET.fromstring(archive.read("AppxManifest.xml"))
        except KeyError as error:
            raise ValueError("VCLibs APPX 缺少 AppxManifest.xml") from error
        identity = manifest.find(NS + "Identity")
        if (identity is None or (identity.get("Name"), identity.get("Publisher"),
                                 identity.get("ProcessorArchitecture")) != (NAME, PUBLISHER, "x64")
                or manifest.findtext(f"{NS}Properties/{NS}Framework") != "true"
                or "AppxSignature.p7x" not in archive.namelist()):
            raise ValueError("需要 Microsoft 的 x64 VCLibs Desktop 正式框架 APPX")
        version = identity.get("Version")
        filename(version)
        dlls = {name.lower(): name for name in archive.namelist() if CRT_NAME.fullmatch(name.lower())}
        if "vcruntime140.dll" not in dlls or "msvcp140.dll" not in dlls:
            raise ValueError("VCLibs Desktop APPX 缺少 VC++ 运行库")
    return Framework(path, version, digest(path), dlls)


def prepare(offline):
    path = CACHE / filename(DEFAULT_VERSION)
    if path.is_file() and digest(path) == DEFAULT_SHA:
        return path
    if offline:
        raise ValueError(f"缺少匹配的 VCLibs 缓存 · {path}")
    CACHE.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
        pending = Path(tmp) / path.name
        with urllib.request.urlopen(URL, timeout=60) as response, pending.open("wb") as stream:
            shutil.copyfileobj(response, stream)
        if digest(pending) != DEFAULT_SHA or inspect(pending).version != DEFAULT_VERSION:
            raise ValueError("Microsoft VCLibs 下载内容与锁定的版本或 SHA-256 不符")
        pending.replace(path)
    return path


def pick(offline, supplied=None):
    if supplied is not None:
        return supplied.resolve(strict=True)
    if program_files := os.environ.get("ProgramFiles(x86)"):
        retail = (Path(program_files) / "Microsoft SDKs/Windows Kits/10/ExtensionSDKs/"
                  "Microsoft.VCLibs.Desktop/14.0/Appx/Retail/x64")
        packages = list(retail.glob("*.appx"))
        if packages:
            latest = max((inspect(path) for path in packages),
                         key=lambda item: tuple(map(int, item.version.split("."))))
            return latest.path
    return prepare(offline)


def build_record(payload, framework, imports):
    exe = payload / "Titora.exe"
    if not exe.exists():
        exe = payload / "docone.exe"
    required = sorted({name for binary in (exe, *sorted(payload.glob("*.dll")))
                       for name in imports(binary) if CRT_NAME.fullmatch(name)})
    if not required:
        return None
    missing = set(required) - framework.dlls.keys()
    if missing:
        raise ValueError(f"VCLibs 框架缺少包内程序所需的 DLL · {', '.join(sorted(missing))}")
    return {"name": NAME, "publisher": PUBLISHER, "minVersion": framework.version,
            "sha256": framework.sha256, "requiredDlls": required}


def read_record(package, manifest):
    declarations = [item for item in manifest.findall(f"{NS}Dependencies/{NS}PackageDependency")
                    if item.get("Name") == NAME]
    with ZipFile(package) as archive:
        if RECORD.as_posix() not in archive.namelist() and not declarations:
            return None
        if len(declarations) != 1 or RECORD.as_posix() not in archive.namelist():
            raise ValueError("MSIX 的 VCLibs 声明和构建记录须同时存在")
        record = json.loads(archive.read(RECORD.as_posix()))
    declaration = declarations[0]
    if (not isinstance(record, dict) or record.get("name") != NAME or record.get("publisher") != PUBLISHER
            or declaration.get("Publisher") != PUBLISHER or declaration.get("MinVersion") != record.get("minVersion")):
        raise ValueError("MSIX 的 VCLibs 身份或版本声明不匹配")
    filename(record.get("minVersion"))
    sha, dlls = record.get("sha256"), record.get("requiredDlls")
    if (not isinstance(sha, str) or not re.fullmatch(r"[a-f0-9]{64}", sha) or not isinstance(dlls, list)
            or not dlls or any(not isinstance(name, str) or not CRT_NAME.fullmatch(name) for name in dlls)
            or dlls != sorted(set(dlls))):
        raise ValueError("MSIX 的 VCLibs 校验值或 DLL 记录无效")
    return record


def sidecar(package, record):
    name = filename(record["minVersion"])
    path = package.with_name(name)
    if not path.is_file():
        path = CACHE / name
    if not path.is_file():
        raise FileNotFoundError(f"缺少 Microsoft VCLibs 框架包 · {name}")
    found = inspect(path)
    if (found.version != record["minVersion"] or found.sha256 != record["sha256"]
            or set(record["requiredDlls"]) - found.dlls.keys()):
        raise ValueError(f"VCLibs 框架包与 MSIX 构建记录不符 · {path}")
    return found


def stage_for_smoke(framework, directory):
    # Place these DLLs beside the unpacked executable to exercise the supplied
    # runtime ahead of a global VC++ redistributable. The MSIX is already sealed.
    with ZipFile(framework.path) as archive:
        for name, member in framework.dlls.items():
            with archive.open(member) as source, (directory / name).open("xb") as output:
                shutil.copyfileobj(source, output)


def publish(framework, directory):
    path = directory / filename(framework.version)
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        staged = Path(tmp) / path.name
        shutil.copyfile(framework.path, staged)
        if digest(staged) != framework.sha256:
            raise ValueError("复制期间 VCLibs 框架包发生变化")
        try:
            os.link(staged, path)
        except FileExistsError:
            if digest(path) != framework.sha256:
                raise ValueError(f"输出中已有同版本但内容不同的 VCLibs · {path}")
    return path
