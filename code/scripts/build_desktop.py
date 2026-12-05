"""Build and exercise Titora engineering installers on their native host."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import cmark_notices
import notice_page
import office_acceptance
import pdfium_runtime
import print_runtime
import rust_notices
import audit_rust_notices
import windows_native
import windows_vclibs
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from typing import NamedTuple
from uuid import UUID
import xml.etree.ElementTree as ET
from urllib.parse import unquote, urlsplit
from xml.sax.saxutils import escape, quoteattr
from zipfile import BadZipFile, ZipFile

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "packaging" / "assets"
MAC = "aarch64-apple-darwin"
WIN = "x86_64-pc-windows-msvc"
BUNDLE = "local.docone.desktop"
MAC_APPLICATIONS = Path("/Applications")
MSIX_NS = "{http://schemas.microsoft.com/appx/manifest/foundation/windows10}"
WindowsIdentity = office_acceptance.WindowsIdentity
ENGINEERING_IDENTITY = office_acceptance.ENGINEERING_IDENTITY
DISTRIBUTION_NAME = office_acceptance.DISTRIBUTION_NAME


class WindowsSigning(NamedTuple):
    identity: WindowsIdentity
    thumbprint: str
    timestamp_url: str


def run(*args, capture=False, cwd=ROOT, timeout=None, env=None, encoding=None):
    print("+", subprocess.list2cmdline([str(a) for a in args]), flush=True)
    return subprocess.run(args, cwd=cwd, check=True, stdout=subprocess.PIPE if capture else None,
                          text=True, encoding=encoding, timeout=timeout, env=env).stdout


def poppler_text(extractor, path, *, bbox=False):
    # Poppler's output encoding and the Python reader must agree even on legacy Windows locales.
    return run(extractor, "-enc", "UTF-8", "-bbox" if bbox else "-layout", path, "-",
               capture=True, encoding="utf-8")


def native_target():
    system, arch = platform.system(), platform.machine().lower()
    if system == "Darwin" and arch == "arm64":
        return MAC
    if system == "Windows" and arch in ("amd64", "x86_64"):
        return WIN
    raise ValueError(f"需要 Apple Silicon 或 Windows x64 原生主机，当前为 {system} {arch}")


def lock(flags):
    if not (ROOT / "Cargo.lock").exists():
        run("cargo", "generate-lockfile", *flags)


def version_parts(version):
    if not re.fullmatch(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", version, re.ASCII):
        raise ValueError(f"工程包需要三段数字版本，收到 {version}")
    if any(int(part) > 65535 for part in version.split(".")):
        raise ValueError(f"包版本超出范围 {version}")
    return version


def verify_arm(exe):
    if run("lipo", "-archs", exe, capture=True).split() != ["arm64"]:
        raise ValueError("安装包必须包含 arm64 原生程序")


LEGACY_MAC_EDITORS = {
    "Markdown": "net.daringfireball.markdown",
    "Word": "org.openxmlformats.wordprocessingml.document",
    "Excel": "org.openxmlformats.spreadsheetml.sheet",
    "PDF": "com.adobe.pdf",
}

MAC_EDITORS = {**LEGACY_MAC_EDITORS, "Plain Text": "public.plain-text"}
MAC_VIEWERS = {
    "JSON": "public.json",
    "JSON Lines": BUNDLE + ".json-lines",
    "NDJSON": "public.ndjson",
    "YAML": "public.yaml",
    "TOML": "public.toml",
    "CSV": "public.comma-separated-values-text",
    "TSV": "public.tab-separated-values-text",
    "Log": "com.apple.log",
    "XML": "public.xml",
}


WEB_MAC_VIEWERS = {"HTML": "public.html", "CSS": "public.css"}


def mac_document_types():
    return [
        dict(CFBundleTypeName=name, CFBundleTypeRole=role, LSHandlerRank="Alternate",
             LSItemContentTypes=[uti])
        for role, documents in (("Editor", MAC_EDITORS), ("Viewer", {**MAC_VIEWERS, **WEB_MAC_VIEWERS}))
        for name, uti in documents.items()
    ]


def mac_imported_types():
    declarations = []
    for name, uti, extensions in (
        ("Markdown", MAC_EDITORS["Markdown"], ["md", "markdown", "mdown"]),
        ("JSON Lines", MAC_VIEWERS["JSON Lines"], ["jsonl"]),
        ("NDJSON", MAC_VIEWERS["NDJSON"], ["ndjson"]),
        ("YAML", MAC_VIEWERS["YAML"], ["yaml", "yml"]),
        ("TOML", MAC_VIEWERS["TOML"], ["toml"]),
    ):
        tags = {"public.filename-extension": extensions}
        if name == "Markdown":
            tags["public.mime-type"] = "text/markdown"
        parent = "public.plain-text" if name == "Markdown" else "public.text"
        declarations.append(dict(UTTypeIdentifier=uti, UTTypeConformsTo=[parent],
                                 UTTypeDescription=name, UTTypeTagSpecification=tags))
    return declarations


def association_version(version):
    return tuple(map(int, version_parts(version).split(".")))


def check_mac_file_types(info, version):
    actual = sorted((uti, item.get("CFBundleTypeRole", ""), item.get("LSHandlerRank", ""))
                    for item in info.get("CFBundleDocumentTypes", []) for uti in item.get("LSItemContentTypes", []))
    legacy = [(uti, "Editor", "Alternate") for uti in LEGACY_MAC_EDITORS.values()]
    if association_version(version) < (0, 1, 135) and actual == sorted(legacy):
        return
    expected = [(uti, "Editor", "Alternate") for uti in MAC_EDITORS.values()]
    expected.extend((uti, "Viewer", "Alternate") for uti in MAC_VIEWERS.values())
    if association_version(version) >= (0, 1, 136) or actual != sorted(expected):
        expected.extend((uti, "Viewer", "Alternate") for uti in WEB_MAC_VIEWERS.values())
    if actual != sorted(expected):
        raise ValueError("Finder 文档类型、角色或优先级声明不匹配")
    imported = info.get("UTImportedTypeDeclarations", [])
    if info.get("UTExportedTypeDeclarations") or any(item not in imported for item in mac_imported_types()):
        raise ValueError("Finder 文档类型导入声明不匹配")


def has_rust_notices(version):
    return tuple(map(int, version_parts(version).split("."))) >= (0, 1, 3)


def mac_app_name(version):
    return "Titora.app" if tuple(map(int, version_parts(version).split("."))) >= (0, 1, 132) else "DocOne.app"


def mac_executable_name(app):
    return "Titora" if app.name == "Titora.app" else "docone"


def pack_mac(exe, version, work, package):
    verify_arm(exe)
    app = work / "payload" / mac_app_name(version)
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy2(exe, contents / "MacOS" / mac_executable_name(app))
    shutil.copyfile(ASSETS / "Titora.icns", contents / "Resources" / "Titora.icns")
    if has_rust_notices(version):
        rust_notices.stage(contents / "Resources", MAC, version)
        notice_page.apply(contents / "Resources", MAC, version)
    info = dict(CFBundleExecutable=mac_executable_name(app), CFBundleName="Titora", CFBundleDisplayName="Titora",
                CFBundleIdentifier=BUNDLE, CFBundlePackageType="APPL", CFBundleVersion=version,
                CFBundleShortVersionString=version, CFBundleIconFile="Titora.icns",
                NSHighResolutionCapable=True)
    info["CFBundleLocalizations"] = ["zh_CN", "en"]
    info["CFBundleDevelopmentRegion"] = "zh_CN"
    info["CFBundleDocumentTypes"] = mac_document_types()
    info["UTImportedTypeDeclarations"] = mac_imported_types()
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    run("codesign", "--force", "--sign", "-", "--timestamp=none", app)
    build_mac_installer(app, version, work, package)


def build_mac_installer(app, version, work, package, installer_identity=None):
    components = work / "components.plist"
    run("pkgbuild", "--analyze", "--root", app.parent, components)
    descriptors = plistlib.loads(components.read_bytes())
    for descriptor in descriptors:
        descriptor["BundleIsRelocatable"] = False
    components.write_bytes(plistlib.dumps(descriptors))
    signing = ["--sign", installer_identity, "--timestamp"] if installer_identity else []
    run("pkgbuild", "--root", app.parent, "--component-plist", components, "--install-location",
        "/Applications", "--identifier", BUNDLE + ".pkg", "--version", version, *signing, package)


def unpack_mac(package, work):
    expanded = work / "expanded"
    run("pkgutil", "--expand-full", package, expanded)
    pkg = ET.parse(expanded / "PackageInfo").getroot()
    if pkg.get("identifier") != BUNDLE + ".pkg" or pkg.get("install-location") != "/Applications":
        raise ValueError("安装位置或包标识不匹配")
    app = expanded / "Payload" / mac_app_name(pkg.get("version", ""))
    contents = app / "Contents"
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    version = version_parts(info["CFBundleShortVersionString"])
    if (info["CFBundleIdentifier"], info["CFBundleExecutable"], info["CFBundleVersion"],
        pkg.get("version")) != (BUNDLE, mac_executable_name(app), version, version):
        raise ValueError("应用标识、可执行文件或版本不匹配")
    if version != "0.1.0":
        check_mac_file_types(info, version)
    run("codesign", "--verify", "--strict", app)
    if has_rust_notices(version):
        rust_notices.verify(contents / "Resources", MAC, version)
        notice_page.apply(contents / "Resources", MAC, version, verify=True)
    exe = contents / "MacOS" / mac_executable_name(app)
    verify_arm(exe)
    return exe, version


def verify_pe(exe):
    with exe.open("rb") as f:
        header = f.read(64)
        if len(header) != 64 or header[:2] != b"MZ":
            raise ValueError("缺少 Windows 程序头")
        f.seek(struct.unpack_from("<I", header, 60)[0])
        pe = f.read(26)
    if len(pe) != 26 or pe[:6] != b"PE\0\0\x64\x86" or pe[24:] != b"\x0b\x02":
        raise ValueError("需要 PE32+ AMD64 可执行文件")


def sdk_tool(name):
    if found := shutil.which(name):
        return found
    base = Path(os.environ["ProgramFiles(x86)"]) / "Windows Kits" / "10" / "bin"
    versions = [p for p in base.iterdir() if re.fullmatch(r"\d+(\.\d+)+", p.name)]
    for p in sorted(versions, key=lambda p: tuple(map(int, p.name.split("."))), reverse=True):
        if (exe := p / "x64" / name).is_file():
            return str(exe)
    raise ValueError(f"Windows SDK 缺少 {name}")


def windows_version_parts(version):
    if not re.fullmatch(r"10\.0\.[1-9][0-9]{0,4}\.(0|[1-9][0-9]{0,4})", version or ""):
        raise ValueError(f"Windows 版本须采用 10.0.<build>.<revision> 格式 · {version}")
    parts = tuple(map(int, version.split(".")))
    if parts[2] < 10240 or any(part > 65535 for part in parts):
        raise ValueError(f"Windows 版本超出 MSIX 范围 · {version}")
    return parts


def check_windows_target_versions(minimum, tested):
    if windows_version_parts(minimum) > windows_version_parts(tested):
        raise ValueError(f"MSIX 最低 Windows 版本 {minimum} 高于构建并测试所用版本 {tested}")


def windows_executable(version):
    return "Titora.exe" if association_version(version) >= (0, 1, 137) else "docone.exe"


def windows_manifest_text(version, os_version, identity=ENGINEERING_IDENTITY, *, minimum_windows_version=None,
                          framework_record=None):
    minimum = os_version if minimum_windows_version is None else minimum_windows_version
    check_windows_target_versions(minimum, os_version)
    template = (ROOT / "packaging" / "AppxManifest.xml").read_text(encoding="utf-8")
    values = {
        "@VERSION@": "1." + version,
        "@EXECUTABLE@": windows_executable(version),
        "@OS_VERSION@": os_version,
        "@MIN_OS_VERSION@": minimum,
        "@PACKAGE_NAME@": identity.name,
        "@PUBLISHER@": identity.publisher,
        "@PUBLISHER_DISPLAY_NAME@": "Titora Development" if identity == ENGINEERING_IDENTITY else "Titora",
    }
    dependency = ""
    if framework_record is not None:
        dependency = (f"    <PackageDependency Name={quoteattr(windows_vclibs.NAME)} "
                      f"Publisher={quoteattr(windows_vclibs.PUBLISHER)} "
                      f"MinVersion={quoteattr(framework_record['minVersion'])}/>\n")
    template = template.replace("@VCLIBS_DEPENDENCY@\n", dependency)
    return re.sub(r"@[A-Z_]+@", lambda match: escape(values[match[0]], {'"': "&quot;"}), template)


def pack_win(exe, version, work, package, runtime, *, markdown_inputs=None, identity=ENGINEERING_IDENTITY,
             minimum_windows_version=None, native_inputs=None, framework=None):
    os_version = windows_host_version()
    verify_pe(exe)
    payload = work / "payload"
    assets = payload / "Assets"
    assets.mkdir(parents=True)
    shutil.copy2(exe, payload / windows_executable(version))
    verify_pe(runtime / "pdfium.dll")
    shutil.copy2(runtime / "pdfium.dll", payload / "pdfium.dll")
    shutil.copytree(runtime / pdfium_runtime.NOTICES, payload / pdfium_runtime.NOTICES)
    print_runtime.stage(exe, payload, print_runtime.prefix())
    vclibs = windows_vclibs.build_record(payload, framework, print_runtime.imports) if framework else None
    if vclibs is not None:
        (payload / windows_vclibs.RECORD).write_text(json.dumps(vclibs, indent=2) + "\n", encoding="utf-8")
    if tuple(map(int, version.split("."))) >= (0, 1, 88):
        if markdown_inputs is None:
            raise ValueError("Windows 工程包缺少 Markdown 静态链接记录")
        cmark_notices.stage(payload, markdown_inputs)
    if native_inputs is not None:
        windows_native.verify_record(payload, native_inputs)
        (payload / windows_native.RECORD).write_text(json.dumps(native_inputs, indent=2) + "\n", encoding="utf-8")
    if has_rust_notices(version):
        rust_notices.stage(payload, WIN, version)
        notice_page.apply(payload, WIN, version)
    for name in ("Square44.png", "Square150.png", "StoreLogo.png"):
        shutil.copyfile(ASSETS / name, assets / name)
    manifest = windows_manifest_text(version, os_version, identity, minimum_windows_version=minimum_windows_version,
                                     framework_record=vclibs)
    (payload / "AppxManifest.xml").write_text(manifest, encoding="utf-8")
    run(sdk_tool("makeappx.exe"), "pack", "/d", payload, "/p", package)
    return vclibs


def windows_host_version():
    return f"10.0.{sys.getwindowsversion().build}.0"


def check_windows_file_types(app, version):
    namespaces = {"m": MSIX_NS[1:-1], "uap": "http://schemas.microsoft.com/appx/manifest/uap/windows10",
                  "uap3": "http://schemas.microsoft.com/appx/manifest/uap/windows10/3"}
    associations = app.findall("m:Extensions/uap:Extension[@Category='windows.fileTypeAssociation']/"
                               "uap3:FileTypeAssociation", namespaces)
    if len(associations) != 1 or associations[0].get("MultiSelectModel") != "Player":
        raise ValueError("资源管理器的多文件打开声明无效")
    types = [tag.text for tag in associations[0].findall("uap:SupportedFileTypes/uap:FileType", namespaces)]
    legacy = [".md", ".markdown", ".mdown", ".docx", ".xlsx", ".pdf"]
    if association_version(version) < (0, 1, 135) and sorted(types) == sorted(legacy):
        return
    expected = legacy + [".txt", ".json", ".jsonl", ".ndjson", ".yaml", ".yml", ".toml", ".csv", ".tsv", ".log", ".xml"]
    if association_version(version) < (0, 1, 136) and sorted(types) == sorted(expected):
        return
    expected.extend([".html", ".htm", ".css"])
    if sorted(types) != sorted(expected):
        raise ValueError("资源管理器的文档类型声明不匹配")


def windows_manifest(root):
    identity = root.find(MSIX_NS + "Identity")
    app = root.find(f"{MSIX_NS}Applications/{MSIX_NS}Application")
    if (identity is None
        or identity.get("ProcessorArchitecture") != "x64" or app is None
        or app.get("Id") != "DocOne" or not identity.get("Version", "").startswith("1.")):
        raise ValueError("MSIX 标识、架构、版本或入口不匹配")
    package = WindowsIdentity(identity.get("Name"), identity.get("Publisher"))
    if package != ENGINEERING_IDENTITY and (
        package.name != DISTRIBUTION_NAME or not package.publisher or not package.publisher.strip()
        or package.publisher == ENGINEERING_IDENTITY.publisher
    ):
        raise ValueError("MSIX 包名或发布者不匹配")
    version = version_parts(identity.get("Version")[2:])
    if version not in ("0.1.0", "0.1.1"):
        check_windows_file_types(app, version)
    if app.get("Executable") != windows_executable(version):
        raise ValueError("MSIX 程序入口与版本不符")
    return version, package


def read_windows_archive_manifest(package):
    with ZipFile(package) as archive:
        try:
            return ET.fromstring(archive.read("AppxManifest.xml"))
        except KeyError as error:
            raise ValueError("MSIX 缺少 AppxManifest.xml") from error


def windows_archive_manifest(package):
    return windows_manifest(read_windows_archive_manifest(package))


def windows_target_versions(root):
    families = root.findall(f"{MSIX_NS}Dependencies/{MSIX_NS}TargetDeviceFamily")
    if len(families) != 1 or families[0].get("Name") != "Windows.Desktop":
        raise ValueError("MSIX 须声明 Windows.Desktop 目标系统")
    minimum = families[0].get("MinVersion")
    tested = families[0].get("MaxVersionTested")
    check_windows_target_versions(minimum, tested)
    return minimum, tested


def verify_windows_signature(package):
    run(sdk_tool("signtool.exe"), "verify", "/pa", "/all", "/tw", "/v", package, timeout=120)


def verify_distribution_signature(package, identity):
    if identity.name == DISTRIBUTION_NAME:
        verify_windows_signature(package)


def verified_framework(path):
    framework = windows_vclibs.inspect(path)
    run(sdk_tool("signtool.exe"), "verify", "/pa", "/all", path, timeout=120)
    if windows_vclibs.digest(path) != framework.sha256:
        raise ValueError("验证期间 VCLibs 框架包发生变化")
    return framework


def windows_framework_record(package):
    return windows_vclibs.read_record(package, read_windows_archive_manifest(package))


def verify_framework_sidecar(package, record):
    framework = windows_vclibs.sidecar(package, record)
    verified = verified_framework(framework.path)
    if verified.sha256 != framework.sha256:
        raise ValueError("验证期间 VCLibs 框架包发生变化")
    return verified


def stage_framework_smoke(package, exe):
    if (record := windows_framework_record(package)) is not None:
        windows_vclibs.stage_for_smoke(verify_framework_sidecar(package, record), exe.parent)


def windows_signing_options(target, publisher, thumbprint, timestamp_url):
    if all(value is None for value in (publisher, thumbprint, timestamp_url)):
        return None
    if target != WIN:
        raise ValueError("MSIX 签名构建需要 Windows x64")
    if not all((publisher, thumbprint, timestamp_url)):
        raise ValueError("请同时提供 MSIX 发布者、证书指纹和时间戳服务地址")
    if (publisher != publisher.strip() or any(ord(char) < 32 for char in publisher)
            or publisher.casefold() == ENGINEERING_IDENTITY.publisher.casefold()):
        raise ValueError("请使用正式发布证书的 Subject 作为 MSIX 发布者")
    thumbprint = "".join(thumbprint.split()).upper()
    if not re.fullmatch(r"[0-9A-F]{40}", thumbprint):
        raise ValueError("MSIX 签名证书指纹应为 40 位十六进制字符")
    url = urlsplit(timestamp_url)
    if url.scheme not in ("http", "https") or not url.hostname or url.username or url.password or url.fragment:
        raise ValueError("请使用 RFC 3161 时间戳服务的 HTTP 或 HTTPS 地址")
    return WindowsSigning(WindowsIdentity(DISTRIBUTION_NAME, publisher), thumbprint, timestamp_url)


def unpack_win(package, work):
    manifest = read_windows_archive_manifest(package)
    version, identity = windows_manifest(manifest)
    versions = windows_target_versions(manifest)
    framework = windows_vclibs.read_record(package, manifest)
    verify_distribution_signature(package, identity)
    expanded = work / "expanded"
    run(sdk_tool("makeappx.exe"), "unpack", "/p", package, "/d", expanded)
    root = ET.parse(expanded / "AppxManifest.xml").getroot()
    if windows_manifest(root) != (version, identity):
        raise ValueError("MSIX 展开后的版本、包名或发布者发生变化")
    if windows_target_versions(root) != versions:
        raise ValueError("MSIX 展开后的目标系统版本发生变化")
    if windows_vclibs.read_record(package, root) != framework:
        raise ValueError("MSIX 展开后的 VCLibs 声明发生变化")
    if framework is not None:
        if json.loads((expanded / windows_vclibs.RECORD).read_bytes()) != framework:
            raise ValueError("MSIX 展开后的 VCLibs 构建记录发生变化")
    verify_pe(expanded / "pdfium.dll")
    pdfium_runtime.check_notices(expanded)
    print_runtime.verify(expanded)
    if (expanded / windows_native.RECORD).exists():
        windows_native.verify_record(expanded, json.loads((expanded / windows_native.RECORD).read_bytes()))
    if has_rust_notices(version):
        rust_notices.verify(expanded, WIN, version)
        notice_page.apply(expanded, WIN, version, verify=True)
    exe = expanded / windows_executable(version)
    verify_pe(exe)
    return exe, version


def verify_windows_distribution(package, publisher, *, minimum_windows_version=None):
    sha256 = office_acceptance.digest(package)
    manifest = read_windows_archive_manifest(package)
    version, identity = windows_manifest(manifest)
    if identity != WindowsIdentity(DISTRIBUTION_NAME, publisher):
        raise ValueError("MSIX 分发包名或发布者与预期不符")
    minimum, tested = windows_target_versions(manifest)
    if minimum_windows_version is not None and minimum_windows_version != minimum:
        raise ValueError(f"MSIX 最低 Windows 版本 {minimum} 与预期 {minimum_windows_version} 不符")
    with tempfile.TemporaryDirectory() as tmp:
        exe, _ = unpack_win(package, Path(tmp))
        rust_notices.verify_embedded_icons(exe, version)
        native = exe.parent / windows_native.RECORD
        installed = json.loads(native.read_bytes()) if native.is_file() else None
    report = {"version": version, "packageName": identity.name, "publisher": identity.publisher,
              "minimumWindowsVersion": minimum, "maxWindowsVersionTested": tested, "sha256": sha256}
    if installed is not None:
        report["nativeInputs"] = installed
    framework = windows_vclibs.read_record(package, manifest)
    if framework is not None:
        verify_framework_sidecar(package, framework)
        report["vclibs"] = framework
    if office_acceptance.digest(package) != sha256:
        raise ValueError("验证期间 MSIX 发生变化")
    return report


def open_files_check(app, directory, cwd, env, *, finder, registered=None):
    inputs = directory.with_name("Finder 输入")
    inputs.mkdir()
    cold = inputs / "初稿 #100%.md"
    cold.write_bytes("# 构建验收\n\n数量 42\n".encode())
    executable = app
    launch_env = env
    if registered:
        command, launch_env = registered("--verify-open-files", directory, cold)
    elif finder:
        command = ["open", "-n", "-W", "-a", app, cold, "--args", "--verify-finder", directory]
    elif app.suffix == ".app":
        executable = app / "Contents/MacOS" / mac_executable_name(app)
        command = ["open", "-n", "-W", "-a", app, "--args", "--verify-open-files", directory, cold]
    else:
        command = [app, "--verify-open-files", directory, cold]
    with subprocess.Popen(command, cwd=cwd, env=launch_env,
                          stdout=subprocess.PIPE if registered else None) as launch:
        try:
            deadline = time.monotonic() + 75
            while not (directory / "finder-ready").exists():
                if launch.poll() is not None or time.monotonic() > deadline:
                    raise ValueError("包内应用未打开启动文件")
                time.sleep(0.1)
            paths = [cold, directory / "补充 条款.docx", directory / "核价 #1.xlsx", directory / "附件 100%.pdf"]
            if finder:
                run("open", "-a", app, *paths, timeout=15)
            else:
                # Resolve relative paths in the launching process, even when the primary uses a different cwd.
                run(executable, cold, *(p.name for p in paths[1:]), cwd=directory, timeout=20,
                    env={**env, "DOCONE_DATA_DIR": str(directory / "state")})
            stdout, _ = launch.communicate(timeout=90)
            if launch.returncode:
                raise ValueError("包内应用异常退出")
        finally:
            if launch.poll() is None:
                launch.terminate()
    verify_finder_outputs(directory)
    if registered:
        return int(stdout.strip())


def launch_mac(app, version, directory):
    if version == "0.1.0":
        run("open", "-n", "-W", "-a", app, "--args", "--verify-startup", directory, timeout=90)
    else:
        open_files_check(app, directory, directory.parent, os.environ.copy(), finder=True)


def verify_finder_outputs(directory):
    cold = directory.with_name("Finder 输入") / "初稿 #100%.md"
    tabs = json.loads((directory / "state/session.json").read_text(encoding="utf-8"))["tabs"]
    expected = [cold, *(directory / name for name in ("补充 条款.docx", "核价 #1.xlsx", "附件 100%.pdf"))]
    def same_path(a, b):
        return Path(a).samefile(b)

    for path in expected:
        if sum(same_path(tab["path"], path) for tab in tabs) != 1:
            raise ValueError(f"Finder 标签缺失或重复 · {path.name}")
    tab = next(tab for tab in tabs if same_path(tab["path"], cold))
    if not tab.get("draft") or cold.read_bytes() != "# 构建验收\n\n数量 42\n".encode():
        raise ValueError("Finder 重开后缺少草稿或原件已改变")
    draft = json.loads(Path(tab["draft"]).read_text(encoding="utf-8"))
    if not same_path(draft["document"]["path"], cold) or draft["text"] != "# 构建验收\n\n数量 43\n":
        raise ValueError("Finder 重开后的草稿正文或原件路径不匹配")


def verify_package_payload(package, target, work):
    exe, version = (unpack_mac if target == MAC else unpack_win)(package, work)
    rust_notices.verify_embedded_icons(exe, version)
    return exe, version


def verify(package, target, work, *, grid_clipboard=False, rust_inputs=False):
    exe, version = verify_package_payload(package, target, work)
    if rust_inputs:
        payload = exe.parents[1] / "Resources" if target == MAC else exe.parent
        print(json.dumps(audit_rust_notices.audit(payload, target), ensure_ascii=False))
    directory = work / "客户 文档"
    cwd = work / "cwd"
    cwd.mkdir()
    env = os.environ.copy()
    if target == WIN:
        stage_framework_smoke(package, exe)
        system = Path(env["SystemRoot"])
        env["PATH"] = os.pathsep.join(map(str, (system / "System32", system)))
        if version in ("0.1.0", "0.1.1"):
            run(exe, "--verify-startup", directory, cwd=cwd, timeout=90, env=env)
        else:
            open_files_check(exe, directory, cwd, env, finder=False)
    else:
        app = exe.parents[2]
        launch_mac(app, version, directory)
        if version not in ("0.1.0", "0.1.1"):
            second = work / "独立进程" / "客户 文档"
            second.parent.mkdir()
            open_files_check(app, second, cwd, env, finder=False)
            verify_outputs(second, version)
    verify_outputs(directory, version)
    if tuple(map(int, version.split("."))) >= (0, 1, 5):
        settings = work / "偏好设置"
        command = ["open", "-n", "-W", "-a", exe.parents[2], "--args"] if target == MAC else [exe]
        if tuple(map(int, version.split("."))) >= (0, 1, 72):
            area = work / "从选区建立筛选"
            run(*command, "--verify-create-filter", area, cwd=cwd, env=env, timeout=90)
            verify_created_filter_area(area)
        if tuple(map(int, version.split("."))) >= (0, 1, 69):
            filters = work / "多列筛选"
            run(*command, "--verify-column-filters", filters, cwd=cwd, env=env, timeout=90)
            verify_column_filters(filters, numeric=tuple(map(int, version.split("."))) >= (0, 1, 71))
        if tuple(map(int, version.split("."))) >= (0, 1, 68):
            quotes = work / "多条件报价"
            run(*command, "--verify-multi-criteria", quotes, cwd=cwd, env=env, timeout=90)
            verify_multi_criteria(quotes, averages=tuple(map(int, version.split("."))) >= (0, 1, 89))
        if tuple(map(int, version.split("."))) >= (0, 1, 90):
            returned = work / "首次打开回传报价"
            source = ROOT / "crates/core/tests/fixtures/returned-uncached.xlsx"
            original = office_acceptance.digest(source)
            run(*command, "--verify-uncached-quote", returned, source, cwd=cwd, env=env, timeout=90)
            verify_uncached_quote(returned)
            if office_acceptance.digest(source) != original:
                raise ValueError("查看或导出修改了回传报价原件")
        if tuple(map(int, version.split("."))) >= (0, 1, 67):
            reviews = work / "Word 转 Markdown"
            run(*command, "--verify-word-markdown", reviews, cwd=cwd, env=env, timeout=90)
            verify_word_markdown_reviews(reviews)
        if tuple(map(int, version.split("."))) >= (0, 1, 66):
            saves = work / "PDF 后台另存"
            source = ROOT / "crates/core/tests/fixtures/page-review.pdf"
            run(*command, "--verify-pdf-save", saves, source, cwd=cwd, env=env, timeout=90)
            report = json.loads((saves / "pdf-save.json").read_bytes())
            if (not all(report.get(key) is True for key in ("concurrent_edit", "conflict", "retry", "close"))
                or (saves / "original.pdf").read_bytes() != source.read_bytes()
                or (saves / "closed.pdf").exists()):
                raise ValueError(f"PDF 后台另存验收失败：{report}")
        if tuple(map(int, version.split("."))) >= (0, 1, 135):
            source = work / "纯文本与只读原文"
            run(*command, "--verify-composition", source, "txt", cwd=cwd, env=env, timeout=60)
            verify_text_views(source)
        for phase in ("edit", "reopen"):
            run(*command, "--verify-preferences", settings, phase, cwd=cwd, env=env, timeout=60)
            verify_preferences(settings, phase)
        if tuple(map(int, version.split("."))) >= (0, 1, 7):
            for extension in ("md", "docx", "xlsx"):
                ime = work / ("组合输入-" + extension)
                run(*command, "--verify-composition", ime, extension, cwd=cwd, env=env, timeout=60)
                verify_composition_stages(ime, extension)
                if extension == "docx" and tuple(map(int, version.split("."))) >= (0, 1, 12):
                    verify_word_find(ime)
                    if tuple(map(int, version.split("."))) >= (0, 1, 13):
                        verify_word_alignment(ime, justify=tuple(map(int, version.split("."))) >= (0, 1, 14),
                                              range_edges=tuple(map(int, version.split("."))) >= (0, 1, 15))
                    if tuple(map(int, version.split("."))) >= (0, 1, 15):
                        verify_word_styles(ime)
                    if tuple(map(int, version.split("."))) >= (0, 1, 16):
                        verify_word_pagination(ime)
                if extension == "md" and tuple(map(int, version.split("."))) >= (0, 1, 9):
                    verify_markdown_style(ime)
                    if tuple(map(int, version.split("."))) >= (0, 1, 10):
                        verify_markdown_links(ime)
                    if tuple(map(int, version.split("."))) >= (0, 1, 11):
                        verify_reference_exports(ime)
            if tuple(map(int, version.split("."))) >= (0, 1, 17):
                preview = work / "排印预览"
                run(*command, "--verify-print-preview", preview, cwd=cwd, env=env, timeout=90)
                verify_print_preview(preview)
                if tuple(map(int, version.split("."))) >= (0, 1, 93):
                    verify_word_comments(preview, tuple(map(int, version.split("."))))
                if tuple(map(int, version.split("."))) >= (0, 1, 61):
                    verify_final_word_text(preview)
                if tuple(map(int, version.split("."))) >= (0, 1, 97):
                    verify_table_footnotes(preview)
                if tuple(map(int, version.split("."))) >= (0, 1, 96):
                    verify_footnote_delivery(preview)
                elif tuple(map(int, version.split("."))) >= (0, 1, 60):
                    verify_word_print_issue(preview)
                if tuple(map(int, version.split("."))) >= (0, 1, 18):
                    verify_markdown_print_preview(preview)
                if tuple(map(int, version.split("."))) >= (0, 1, 19):
                    verify_sheet_print_options(preview)
                    if tuple(map(int, version.split("."))) >= (0, 1, 59):
                        verify_sheet_print_scope(preview)
            if tuple(map(int, version.split("."))) >= (0, 1, 20):
                formulas = work / "公式报价"
                run(*command, "--verify-formulas", formulas, cwd=cwd, env=env, timeout=60)
                if tuple(map(int, version.split("."))) >= (0, 1, 99):
                    verify_missing_quotes(formulas)
                verify_formula_outputs(formulas, aggregates=tuple(map(int, version.split("."))) >= (0, 1, 29),
                                       directed_rounding=tuple(map(int, version.split("."))) >= (0, 1, 91),
                                       counts=tuple(map(int, version.split("."))) >= (0, 1, 92),
                                       lookups=tuple(map(int, version.split("."))) >= (0, 1, 98))
            if tuple(map(int, version.split("."))) >= (0, 1, 100):
                verify_csv_cancellation(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=90))
            if tuple(map(int, version.split("."))) >= (0, 1, 101):
                verify_quote_preview(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=90))
            if tuple(map(int, version.split("."))) >= (0, 1, 103):
                verify_worksheet_layout(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=90),
                                        wrap_override=tuple(map(int, version.split("."))) >= (0, 1, 104))
            if tuple(map(int, version.split("."))) >= (0, 1, 105):
                verify_large_sheet(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=120))
            if tuple(map(int, version.split("."))) >= (0, 1, 106):
                verify_table_rows(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=60))
            if tuple(map(int, version.split("."))) >= (0, 1, 107):
                verify_table_filter(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=60))
            if tuple(map(int, version.split("."))) >= (0, 1, 111):
                verify_grid_colors(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=60), themed=True)
            if tuple(map(int, version.split("."))) >= (0, 1, 110):
                verify_grid_colors(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=60))
            if tuple(map(int, version.split("."))) >= (0, 1, 108):
                verify_table_sort(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=60),
                                  styled=tuple(map(int, version.split("."))) >= (0, 1, 109))
            if tuple(map(int, version.split("."))) >= (0, 1, 21):
                batch = work / "批量转换"
                run(*command, "--verify-batch", batch, cwd=cwd, env=env, timeout=90)
                verify_batch_outputs(batch)
                if tuple(map(int, version.split("."))) >= (0, 1, 104):
                    check_wrapped_pdf(work / "表格换行-on/重试报价.pdf", batch / "长编码.pdf")
                if tuple(map(int, version.split("."))) >= (0, 1, 61):
                    verify_final_word_text(batch, batch=True)
                if tuple(map(int, version.split("."))) >= (0, 1, 59):
                    note = (batch / "报价打印范围.txt").read_text(encoding="utf-8")
                    if "客户报价" not in note or "A1:D4" not in note or "其余 1 张工作表" not in note:
                        raise ValueError("批量报价的导出前范围提示有误")
                if tuple(map(int, version.split("."))) >= (0, 1, 58):
                    if "第 2 页没有可提取文字" not in (batch / "附件文字检查.txt").read_text(encoding="utf-8"):
                        raise ValueError("批量转换的 PDF 页码提示有误")
                    if (batch / "跳过扫描附件.tsv").read_text(encoding="utf-8") != "附件.pdf\t附件.txt\t跳过\n":
                        raise ValueError("跳过的 PDF 转换状态有误")
            if tuple(map(int, version.split("."))) >= (0, 1, 22):
                run_recovery(command, command, preview, directory, cwd, env)
            if tuple(map(int, version.split("."))) >= (0, 1, 26):
                frozen = work / "冻结窗格"
                for phase in ("edit", "reopen"):
                    run(*command, "--verify-frozen", frozen, phase, cwd=cwd, env=env, timeout=60)
                    verify_frozen(frozen, phase)
            if tuple(map(int, version.split("."))) >= (0, 1, 27):
                panes = work / "配置窗格"
                for phase in ("configure", "recover"):
                    run(*command, "--verify-frozen", panes, phase, cwd=cwd, env=env, timeout=60)
                    verify_pane_edits(panes, phase)
            if tuple(map(int, version.split("."))) >= (0, 1, 28):
                filtered = work / "筛选报价"
                run(*command, "--verify-frozen", filtered, "filtered", cwd=cwd, env=env, timeout=60)
                if (filtered / "filtered.txt").read_text(encoding="utf-8") != "OK\n":
                    raise ValueError("筛选后的鼠标选区或滚动位置不符")
            if tuple(map(int, version.split("."))) >= (0, 1, 30):
                changed = work / "切换报价地区"
                run(*command, "--verify-text-filter", changed, cwd=cwd, env=env, timeout=60)
                verify_text_filter(changed)
                if tuple(map(int, version.split("."))) >= (0, 1, 57):
                    verify_csv_visibility(changed)
                if tuple(map(int, version.split("."))) >= (0, 1, 31):
                    verify_detail_sort(changed)
                if tuple(map(int, version.split("."))) >= (0, 1, 32):
                    verify_column_visibility(changed)
                if tuple(map(int, version.split("."))) >= (0, 1, 33):
                    rows = work / "手动显隐行"
                    run(*command, "--verify-row-visibility", rows, cwd=cwd, env=env, timeout=60)
                    verify_row_visibility(rows)
                if tuple(map(int, version.split("."))) >= (0, 1, 34):
                    sorted_quote = work / "含公式报价排序"
                    run(*command, "--verify-formula-sort", sorted_quote, cwd=cwd, env=env, timeout=60)
                    verify_formula_sort(sorted_quote)
                if tuple(map(int, version.split("."))) >= (0, 1, 35):
                    inserted = work / "插入报价明细"
                    run(*command, "--verify-insert-row", inserted, cwd=cwd, env=env, timeout=60)
                    verify_insert_row(inserted)
                if tuple(map(int, version.split("."))) >= (0, 1, 36):
                    deleted = work / "删除报价明细"
                    run(*command, "--verify-delete-rows", deleted, cwd=cwd, env=env, timeout=60)
                    verify_delete_rows(deleted)
                if tuple(map(int, version.split("."))) >= (0, 1, 37):
                    column = work / "插入报价列"
                    run(*command, "--verify-insert-column", column, cwd=cwd, env=env, timeout=60)
                    verify_insert_column(column)
                if tuple(map(int, version.split("."))) >= (0, 1, 38):
                    deleted_columns = work / "删除报价列"
                    run(*command, "--verify-delete-columns", deleted_columns, cwd=cwd, env=env, timeout=60)
                    verify_delete_columns(deleted_columns)
                if tuple(map(int, version.split("."))) >= (0, 1, 39):
                    conditional = work / "条件汇总"
                    run(*command, "--verify-conditional-formulas", conditional, cwd=cwd, env=env, timeout=60)
                    if (conditional / "grid.txt").read_text(encoding="utf-8") != "OK\n":
                        raise ValueError("条件汇总公式窗口验收失败")
                    verify_conditional_files(conditional)
                if tuple(map(int, version.split("."))) >= (0, 1, 40):
                    clauses = work / "编号合同"
                    run(*command, "--verify-clause", clauses, cwd=cwd, env=env, timeout=60)
                    verify_inserted_clause(clauses)
                    if tuple(map(int, version.split("."))) >= (0, 1, 41):
                        verify_deleted_clause_files(clauses)
                if tuple(map(int, version.split("."))) >= (0, 1, 42):
                    table = work / "合同表格行"
                    run(*command, "--verify-word-row", table, cwd=cwd, env=env, timeout=60)
                    if (table / "row.txt").read_text(encoding="utf-8") != "OK\n":
                        raise ValueError("合同表格插行窗口验收失败")
                    verify_word_row_files(table)
                    if tuple(map(int, version.split("."))) >= (0, 1, 44):
                        verify_deleted_word_row_files(table)
                        fixture = ROOT / "crates/core/tests/fixtures/table-contract.docx"
                        shutil.copyfile(fixture, table / "采购合同.docx")
                        run(*command, "--verify-word-row", table, "recover", cwd=cwd, env=env, timeout=60)
                        verify_recovered_word_row(table, fixture)
                if tuple(map(int, version.split("."))) >= (0, 1, 45):
                    picture = work / "合同印章"
                    run(*command, "--verify-word-picture", picture, cwd=cwd, env=env, timeout=60)
                    if (picture / "picture.txt").read_text(encoding="utf-8") != "OK\n":
                        raise ValueError("合同印章窗口验收失败")
                    verify_word_picture_files(picture)
                    shutil.copyfile(ROOT / "crates/core/tests/fixtures/shared-pictures.docx", picture / "采购合同.docx")
                    run(*command, "--verify-word-picture", picture, "recover", cwd=cwd, env=env, timeout=60)
                    verify_recovered_picture(picture)
                if tuple(map(int, version.split("."))) >= (0, 1, 46):
                    groups = work / "双栏编辑"
                    run(*command, "--verify-edit-groups", groups, cwd=cwd, env=env, timeout=60)
                    run(*command, "--verify-edit-groups", groups, "reopen", cwd=cwd, env=env, timeout=60)
                    verify_edit_groups(groups)
                if tuple(map(int, version.split("."))) >= (0, 1, 47):
                    shared = work / "双栏同一文件"
                    run(*command, "--verify-source-views", shared, cwd=cwd, env=env, timeout=60)
                    verify_source_views(shared, False)
                    (shared / "验收记录.md").write_bytes("外部版本\n".encode())
                    run(*command, "--verify-source-views", shared, "reopen", cwd=cwd, env=env, timeout=60)
                    verify_source_views(shared, True)
                if tuple(map(int, version.split("."))) >= (0, 1, 48):
                    workbook = work / "报价双栏"
                    run(*command, "--verify-workbook-views", workbook, cwd=cwd, env=env, timeout=60)
                    verify_workbook_views(workbook, False)
                    fixture = ROOT / "crates/core/tests/fixtures/print-quote.xlsx"
                    shutil.copyfile(fixture, workbook / "采购报价.xlsx")
                    run(*command, "--verify-workbook-views", workbook, "reopen", cwd=cwd, env=env, timeout=60)
                    verify_workbook_views(workbook, True)
                if tuple(map(int, version.split("."))) >= (0, 1, 49):
                    contract = work / "合同双栏"
                    run(*command, "--verify-word-views", contract, cwd=cwd, env=env, timeout=60)
                    verify_word_views(contract, False)
                    shutil.copyfile(ROOT / "crates/core/tests/fixtures/keep-contract.docx", contract / "采购合同.docx")
                    run(*command, "--verify-word-views", contract, "reopen", cwd=cwd, env=env, timeout=60)
                    verify_word_views(contract, True)
                if tuple(map(int, version.split("."))) >= (0, 1, 50):
                    pdf = work / "PDF 双栏"
                    run(*command, "--verify-pdf-views", pdf, cwd=cwd, env=env, timeout=60)
                    verify_pdf_views(pdf, False)
                    if tuple(map(int, version.split("."))) >= (0, 1, 58):
                        verify_pdf_text_review(pdf)
                    shutil.copyfile(ROOT / "crates/core/tests/fixtures/page-review.pdf", pdf / "合同与附件.pdf")
                    run(*command, "--verify-pdf-views", pdf, "reopen", cwd=cwd, env=env, timeout=60)
                    verify_pdf_views(pdf, True)
                if tuple(map(int, version.split("."))) >= (0, 1, 120):
                    verify_workspace_restore(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=75))
                if tuple(map(int, version.split("."))) >= (0, 1, 119):
                    verify_office_open(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=75))
                if tuple(map(int, version.split("."))) >= (0, 1, 118):
                    verify_startup_choice(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=75))
                if tuple(map(int, version.split("."))) >= (0, 1, 117):
                    verify_local_data(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=75))
                if tuple(map(int, version.split("."))) >= (0, 1, 116):
                    verify_recent_files(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=60))
                if tuple(map(int, version.split("."))) >= (0, 1, 114):
                    verify_index_usage(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=90),
                                       cache=tuple(map(int, version.split("."))) >= (0, 1, 115))
                if tuple(map(int, version.split("."))) >= (0, 1, 51):
                    verify_folder_search(work, lambda *args: run(*command, *args, cwd=cwd, env=env, timeout=60),
                                         scopes=tuple(map(int, version.split("."))) >= (0, 1, 112),
                                         progress=tuple(map(int, version.split("."))) >= (0, 1, 113))
                if tuple(map(int, version.split("."))) >= (0, 1, 52):
                    tasks = work / "任务清单"
                    for phase, report in [((), "tasks.txt"), (("reopen",), "tasks-reopen.txt")]:
                        run(*command, "--verify-markdown-tasks", tasks, *phase, cwd=cwd, env=env, timeout=60)
                        result = (tasks / report).read_text(encoding="utf-8").strip()
                        if result != "OK":
                            raise ValueError(f"Markdown 任务窗口验收失败 · {result}")
                if tuple(map(int, version.split("."))) >= (0, 1, 53):
                    cells = work / "报价表格"
                    for phase, report in [((), "cells.txt"), (("reopen",), "cells-reopen.txt")]:
                        run(*command, "--verify-markdown-cells", cells, *phase, cwd=cwd, env=env, timeout=60)
                        result = (cells / report).read_text(encoding="utf-8").strip()
                        if result != "OK":
                            raise ValueError(f"Markdown 表格窗口验收失败 · {result}")
                if tuple(map(int, version.split("."))) >= (0, 1, 54):
                    location = work / "长文双向定位"
                    run(*command, "--verify-markdown-location", location, cwd=cwd, env=env, timeout=60)
                    result = (location / "location.txt").read_text(encoding="utf-8").strip()
                    if result != "OK":
                        raise ValueError(f"Markdown 长文定位验收失败 · {result}")
                if tuple(map(int, version.split("."))) >= (0, 1, 55):
                    writing = work / "即时排版"
                    for phase, report in [((), "writing.txt"), (("reopen",), "writing-reopen.txt")]:
                        run(*command, "--verify-markdown-writing", writing, *phase, cwd=cwd, env=env, timeout=60)
                        result = (writing / report).read_text(encoding="utf-8").strip()
                        if result != "OK":
                            raise ValueError(f"Markdown 即时排版验收失败 · {result}")
        elif tuple(map(int, version.split("."))) >= (0, 1, 6):
            ime = work / "组合输入"
            run(*command, "--verify-composition", ime, cwd=cwd, env=env, timeout=60)
            verify_composition(ime)

    if grid_clipboard:
        if tuple(map(int, version.split("."))) < (0, 1, 8):
            raise ValueError("网格剪贴板验收需要 0.1.8 或更高版本")
        grid = work / "区域键盘"
        run(*command, "--verify-grid", grid, cwd=cwd, env=env, timeout=60)
        verify_grid_outputs(grid)
        if tuple(map(int, version.split("."))) >= (0, 1, 25):
            images = work / "图片剪贴板"
            run(*command, "--verify-image-paste", images, cwd=cwd, env=env, timeout=60)
            verify_image_paste(images)
        if tuple(map(int, version.split("."))) >= (0, 1, 28):
            visible = work / "可见单元格"
            run(*command, "--verify-visible-grid", visible, cwd=cwd, env=env, timeout=60)
            verify_visible_grid(visible)


def verify_visible_grid(directory):
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("筛选报价的键盘或剪贴板验收失败")
    if (directory / "复制的值.tsv").read_bytes() != b"Valve\tEast\r\nBolt\tEast":
        raise ValueError("剪贴板出现隐藏行列或缺少可见单元格")
    fixture = ROOT / "crates/core/tests/fixtures/filtered-quote.xlsx"
    with ZipFile(fixture) as original:
        names = set(original.namelist())
        sheet = original.read("xl/worksheets/sheet1.xml")
        untouched = {name: original.read(name) for name in names
                     if name not in {"xl/worksheets/sheet1.xml", "xl/workbook.xml", "xl/sharedStrings.xml"}}
    for stage, pasted in (("可见粘贴", True), ("可见撤销", False), ("可见重做", True)):
        with ZipFile(directory / f"{stage}.xlsx") as z:
            if set(z.namelist()) != names or any(z.read(name) != data for name, data in untouched.items()):
                raise ValueError(f"{stage} 修改了报价以外的部件")
            raw = z.read("xl/worksheets/sheet1.xml")
            shared = ET.fromstring(z.read("xl/sharedStrings.xml"))
        for pattern in (rb"<autoFilter\b.*?</autoFilter>", rb"<cols>.*?</cols>", rb"<sheetViews>.*?</sheetViews>"):
            if re.findall(pattern, raw, re.S) != re.findall(pattern, sheet, re.S):
                raise ValueError(f"{stage} 修改了筛选、列或窗格设置")
        root = ET.fromstring(raw)
        rows = root.findall("{*}sheetData/{*}row")
        if [row.get("r") for row in rows if row.get("hidden") == "1"] != ["3", "5"]:
            raise ValueError(f"{stage} 修改了行的隐藏状态")
        cells = {c.get("r"): c for row in rows for c in row.findall("{*}c")}
        def value(address):
            c = cells.get(address)
            if c is None:
                return ""
            v = c.findtext("{*}v", "")
            if c.get("t") == "s":
                return "".join(shared[int(v)].itertext())
            return "".join(c.find("{*}is").itertext()) if c.get("t") == "inlineStr" else v
        expected = {"E3": "HiddenTarget", "G3": "HiddenRegion", "F2": "HiddenNote",
                    "F4": "HiddenNote", "H7": "191"}
        targets = {"E2": "Valve", "G2": "East", "E4": "Bolt", "G4": "East"}
        expected.update({a: v if pasted else "" for a, v in targets.items()})
        if any(value(a) != v for a, v in expected.items()) or cells["H7"].findtext("{*}f") != "SUM(D2:D6)":
            raise ValueError(f"{stage} 的可见目标、隐藏数据或合计不符")
    with (directory / "折后明细.csv").open(encoding="utf-8") as file:
        data = file.read()
        if not all(label in data for label in ("Valve", "ManualOnly", "WestOnly", "HiddenNote")):
            raise ValueError("全表 CSV 缺少隐藏数据")
    if extractor := shutil.which("pdftotext"):
        text = poppler_text(extractor, directory / "折后明细.pdf")
        if (not all(label in text for label in ("Valve", "Bolt", "Sensor", "191"))
            or any(label in text for label in ("WestOnly", "ManualOnly", "PrivateCost", "HiddenNote", "HiddenTarget"))):
            raise ValueError("打印件与报价表的可见行列不符")


def verify_frozen(directory, phase):
    report = (directory / f"{phase}.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"冻结窗格窗口验收失败 · {report.strip()}")
    fixture = ROOT / "crates/core/tests/fixtures/frozen-quote.xlsx"
    with ZipFile(fixture) as original, ZipFile(directory / "冻结报价.xlsx") as saved:
        for index in range(1, 5):
            part = f"xl/worksheets/sheet{index}.xml"
            def view(package):
                return re.search(rb"<sheetViews>.*?</sheetViews>", package.read(part), re.S)[0]
            if view(original) != view(saved):
                raise ValueError(f"{part} 的窗格或选择信息已被修改")
        sheet = ET.fromstring(saved.read("xl/worksheets/sheet1.xml"))
        cells = {c.get("r"): c for c in sheet.iterfind(".//{*}sheetData/{*}row/{*}c")}
        if (cells["E12"].findtext("{*}v") != "7" or cells["F12"].findtext("{*}f") != "E12*2"
            or float(cells["F12"].findtext("{*}v", "nan")) != 14):
            raise ValueError("冻结区域跨界编辑后的金额或公式不符")


def verify_pane_edits(directory, phase):
    report = (directory / f"{phase}.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"冻结菜单验收失败 · {report.strip()}")
    fixture = ROOT / "crates/core/tests/fixtures/frozen-quote.xlsx"
    primary = "xl/worksheets/sheet1.xml"
    expected = {"首行": (0, 1, "A2", "bottomLeft"), "首列": (1, 0, "B1", "topRight"),
                "选区": (3, 7, "D8", "bottomRight")}
    if phase == "recover":
        expected["取消"] = None
    current = "取消" if phase == "recover" else "选区"
    if (directory / "冻结报价.xlsx").read_bytes() != (directory / f"{current}.xlsx").read_bytes():
        raise ValueError("草稿与已保存窗格文件不匹配")
    with ZipFile(fixture) as source:
        before = source.read(primary)
        for stage, wanted in expected.items():
            with ZipFile(directory / f"{stage}.xlsx") as saved:
                if set(source.namelist()) != set(saved.namelist()) or any(
                    saved.read(part) != source.read(part) for part in source.namelist() if part != primary
                ):
                    raise ValueError(f"{stage} 修改了目标工作表以外的部件")
                after = saved.read(primary)
            views = rb"<sheetViews>.*?</sheetViews>"
            if re.sub(views, b"", before, flags=re.S) != re.sub(views, b"", after, flags=re.S):
                raise ValueError(f"{stage} 修改了视图以外的工作表内容")
            view = ET.fromstring(after).find("{*}sheetViews/{*}sheetView")
            pane, selection = view.find("{*}pane"), view.find("{*}selection")
            if pane is None:
                actual = None
            else:
                if pane.get("state") != "frozen":
                    raise ValueError(f"{stage} 的窗格状态错误")
                actual = (int(pane.get("xSplit", 0)), int(pane.get("ySplit", 0)),
                          pane.get("topLeftCell"), pane.get("activePane"))
            if (actual != wanted or selection is None or selection.get("activeCell") != "D8"
                or selection.get("sqref") != "D8" or selection.get("pane") != (wanted and wanted[-1])):
                raise ValueError(f"{stage} 的冻结区或活动选区错误 · {actual}")


def verify_image_paste(directory):
    report = (directory / "image-paste.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"系统图片粘贴验收失败 · {report.strip()}")
    moved = directory / "迁移 后 #2"
    png = (ROOT / "crates/core/tests/fixtures/registration.png").read_bytes()
    if ((moved / "附件/图片.png").read_bytes() != b"existing customer file"
        or (moved / "附件/图片-2.png").read_bytes() != png
        or (moved / "交付说明.md").read_text(encoding="utf-8") != "![图片](附件/图片-2.png)"):
        raise ValueError("迁移后图片、客户原件或正文引用不匹配")
    with ZipFile(moved / "交付.docx") as z:
        media = [n for n in z.namelist() if n.startswith("word/media/")]
        if len(media) != 1 or z.read(media[0]) != png:
            raise ValueError("Word 交付件没有保留剪贴板 PNG")
    pdf = moved / "交付.pdf"
    if not pdf.read_bytes().startswith(b"%PDF-"):
        raise ValueError("未生成图片交付 PDF")
    if extractor := shutil.which("pdfimages"):
        rows = run(extractor, "-list", pdf, capture=True)
        if not re.search(r"^\s*1\s+\d+\s+image\s+32\s+16\b", rows, re.M):
            raise ValueError("PDF 首页没有预期尺寸的图片")


def recovery_sources(office, files):
    paths = [Path(t["path"]) for p in (office, files) for t in
             json.loads((p / "state/session.json").read_text(encoding="utf-8"))["tabs"]]
    return {p: hashlib.sha256(p.read_bytes()).digest() for p in paths}


def verify_recovery_outputs(office, files, sources, *, source_office=None):
    from ctypes.util import find_library
    for directory, phases in [(office, ("office", "selections")), (files, ("files", "pdf"))]:
        for phase in phases:
            result = (directory / f"recovery-{phase}.txt").read_text(encoding="utf-8")
            if result != "OK\n":
                raise ValueError(f"{phase} 恢复失败 · {result.strip()}")
    for path, digest in sources.items():
        if hashlib.sha256(path.read_bytes()).digest() != digest:
            raise ValueError(f"恢复期间原件已变化 · {path}")
    if ((office / "恢复说明.md").read_bytes() != "交付😀\n数量 47 台\n".encode()
        or (files / "恢复初稿.md").read_bytes() != "# 构建验收\n\n数量 43\n".encode()):
        raise ValueError("另存的 Markdown 缺少草稿正文")
    def paragraphs(book):
        with ZipFile(book) as z:
            root = ET.fromstring(z.read("word/document.xml"))
        return ["".join(t.text or "" for t in p.iterfind(".//{*}t")) for p in root.iterfind(".//{*}p")]
    expected = paragraphs((source_office or office) / "签署合同.docx")
    if expected[1] != "合同条款":
        raise ValueError("合同原件条款有误")
    expected[1] = "结算条款"
    if paragraphs(office / "恢复合同.docx") != expected:
        raise ValueError("恢复合同的编辑内容或相邻条款有误")
    with ZipFile(office / "恢复报价.xlsx") as z:
        def cells(part):
            root = ET.fromstring(z.read(f"xl/worksheets/sheet{part}.xml"))
            return {c.get("r"): (c.findtext("{*}f"), c.findtext("{*}v")) for c in root.iterfind(".//{*}sheetData/{*}row/{*}c")}
        detail, summary = cells(1), cells(2)
        if ([float(detail[a][1]) for a in ("E4","F4","E5","F5")] != [4,1250.25,5,102.5]
            or detail["G29"] != ("SUM(G4:G28)", "10711.5") or summary["B1"] != ("'华东, Q''4'!$G$29", "10711.5")):
            raise ValueError("报价草稿数值、公式或跨表合计有误")
    if find_library("poppler-glib"):
        run(sys.executable, ROOT / "crates/core/tests/fixtures/check_pdf_annotations.py",
            "--recovery", files / "恢复附件.pdf")


def run_recovery_phase(command, directory, phase, cwd, env, *, replay_from=None):
    args = ["--replay-from", replay_from] if replay_from is not None else []
    run(*command, "--verify-recovery", directory, phase, *args, cwd=cwd, env=env, timeout=60)
    report = (directory / f"recovery-{phase}.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"{phase} 恢复失败 · {report.strip()}")


def recovery_profile_hashes(office, files):
    return {path: office_acceptance.digest(path) for directory in (office, files)
            for path in directory.rglob("*") if path.is_file()}


def verify_recovery_replay(activate, office, files, sources, destination, *, expected_profile=None):
    before = recovery_profile_hashes(office, files)
    if expected_profile is not None and before != expected_profile:
        raise ValueError("旧版会话或草稿与升级基线不一致")
    destination.mkdir()
    replay_office, replay_files = destination / office.name, destination / files.name
    activate(replay_office, "selections", office)
    activate(replay_files, "pdf", files)
    verify_recovery_outputs(replay_office, replay_files, sources, source_office=office)
    if recovery_profile_hashes(office, files) != before:
        raise ValueError("新版恢复复验改变了旧版资料")
    return len(before)


def run_recovery(writer, reader, office, files, cwd, env, *, office_writer=None, replay=None):
    sources = recovery_sources(office, files)
    run_recovery_phase(office_writer or writer, office, "office", cwd, env)
    run_recovery_phase(writer, files, "files", cwd, env)
    if replay is not None:
        verify_recovery_replay(
            lambda folder, phase, previous: run_recovery_phase(reader, folder, phase, cwd, env, replay_from=previous),
            office, files, sources, replay,
        )
    else:
        run_recovery_phase(reader, office, "selections", cwd, env)
        run_recovery_phase(reader, files, "pdf", cwd, env)
        verify_recovery_outputs(office, files, sources)


def verify_upgrade(previous, candidate, target, work):
    if target == WIN and windows_archive_manifest(previous)[1] != windows_archive_manifest(candidate)[1]:
        raise ValueError("升级验收需要相同的 MSIX 包名和发布者")
    unpack = unpack_mac if target == MAC else unpack_win
    old, new = work / "上一版", work / "候选版"
    old.mkdir()
    new.mkdir()
    before, first = unpack(previous, old)
    after, last = unpack(candidate, new)
    first_n, last_n = (tuple(map(int, v.split("."))) for v in (first, last))
    if not ((0, 1, 19) <= first_n < last_n and last_n >= (0, 1, 22)):
        raise ValueError("请选择 0.1.19 起的旧包和 0.1.22 起的较新候选包")
    def launch(exe):
        return ["open", "-n", "-W", "-a", exe.parents[2], "--args"] if target == MAC else [exe]
    env = os.environ.copy()
    if target == WIN:
        stage_framework_smoke(previous, before)
        stage_framework_smoke(candidate, after)
        system = Path(env["SystemRoot"])
        env["PATH"] = os.pathsep.join(map(str, (system / "System32", system)))
    office, files = work / "合同报价", work / "客户 文档"
    run(*launch(before), "--verify-print-preview", office, cwd=work, env=env, timeout=90)
    verify_print_preview(office)
    open_files_check(before.parents[2] if target == MAC else before, files, work, env, finder=False)
    verify_outputs(files, first)
    cold = work / "Finder 输入/初稿 #100%.md"
    if cold.read_bytes() != "# 构建验收\n\n数量 42\n".encode():
        raise ValueError("旧版本原始工作说明不匹配")
    cold.write_bytes("# 外部修订\n\n数量 99\n".encode())
    writer = before if first_n >= (0, 1, 22) else after
    # 0.1.60 ends its print check on a footnote. Its own office verifier
    # assumes Markdown is active. Verify that saved tab with the new reader.
    office_writer = launch(after) if first_n == (0, 1, 60) else launch(writer)
    replay = work / "恢复复验" if last_n >= (0, 1, 122) else None
    run_recovery(launch(writer), launch(after), office, files, work, env, office_writer=office_writer, replay=replay)
    print(f"Titora {first} → {last} 会话与草稿恢复通过")


def verify_print_preview(directory):
    report = (directory / "print-preview.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"排印窗口验收失败 · {report.strip()}")
    fixtures = ROOT / "crates/core/tests/fixtures"
    for name, fixture in (("签署合同.docx", "keep-contract.docx"), ("采购报价.xlsx", "print-quote.xlsx")):
        if (directory / name).read_bytes() != (fixtures / fixture).read_bytes():
            raise ValueError(f"排印修改了原件 {name}")
    if (directory / "已有文件.pdf").read_bytes() != b"existing":
        raise ValueError("排印覆盖了已有交付件")

    captures = {}
    for output, previews in (("合同全本", ["合同首页", "合同第二页", "合同回翻"]),
                             ("合同节选", ["合同摘页", "摘页末页"]), ("改价报价", ["报价首页", "报价末页"])):
        pdf = (directory / (output + ".pdf")).read_bytes()
        for name in previews:
            if not pdf.startswith(b"%PDF-") or (directory / (name + ".pdf")).read_bytes() != pdf:
                raise ValueError(f"{output} 与 {name} 预览的 PDF 字节不同")
            png = (directory / (name + ".png")).read_bytes()
            if (png[:16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" or
                min(struct.unpack(">II", png[16:24])) == 0 or not png.endswith(b"IEND\xaeB`\x82")):
                raise ValueError(f"缺少 {name} 的页面位图")
            captures[name] = png
    if (captures["合同首页"] != captures["合同回翻"] or captures["合同第二页"] != captures["合同摘页"]
        or len({captures[n] for n in ("合同首页", "合同摘页", "摘页末页")}) != 3
        or captures["报价首页"] == captures["报价末页"]):
        raise ValueError("页码切换或摘页后的页面位图不符")

    if extractor := shutil.which("pdftotext"):
        def pages(name):
            text = poppler_text(extractor, directory / (name + ".pdf"))
            return ["".join(page.split()) for page in text.removesuffix("\f").split("\f")]
        full, selection, quote = map(pages, ("合同全本", "合同节选", "改价报价"))
        if (len(full) != 11 or full[0] != "Cover1Cover2Cover3Cover4结算条款"
            or selection != full[1:3] or "合同条款" in "".join(full)):
            raise ValueError("预览导出的合同草稿或所选页不符")
        if len(quote) != 2 or "5,001.00" not in quote[0] or "512.50" not in quote[0] or "10,711.50" not in quote[1]:
            raise ValueError("预览导出的未保存报价、公式合计或页次不符")


def verify_word_markdown_reviews(directory):
    scope = directory / "合同"
    single = directory / "单份交付.md"
    batch = scope / "修订协议.md"
    report = (directory / "word-markdown.txt").read_text(encoding="utf-8")
    issues = (directory / "单份提示.txt").read_text(encoding="utf-8")
    if (report != "OK" or issues != (directory / "批量修订提示.txt").read_text(encoding="utf-8")
        or "正文第 2 段、表 1 第 1 行第 2 个单元格" not in issues
        or "段前分页设置省略 · 正文第 5 段" not in issues
        or "脚注及其引用省略 · 正文第 2 段" not in (directory / "批量脚注提示.txt").read_text(encoding="utf-8")
        or (scope / "带脚注协议.md").exists() or single.read_bytes() != batch.read_bytes()):
        raise ValueError(f"合同格式差异的位置、确认或交付结果不符 · {report}")
    fixtures = ROOT / "crates/core/tests/fixtures"
    for name, fixture in (("修订协议", "revised-contract"), ("带脚注协议", "footnote-contract")):
        if (scope / (name + ".docx")).read_bytes() != (fixtures / (fixture + ".docx")).read_bytes():
            raise ValueError(f"{name} 的原件发生变化")
    if reader := shutil.which("pandoc"):
        def words(node):
            if isinstance(node, list):
                return "".join(words(part) for part in node)
            if isinstance(node, dict):
                return node["c"] if node.get("t") == "Str" else words(node.get("c"))
            return ""

        for kind, path in (("docx", scope / "修订协议.docx"), ("gfm", single), ("gfm", batch)):
            parsed = json.loads(subprocess.check_output([reader, "-f", kind, "--track-changes=accept",
                                                         "-t", "json", path]))
            blocks = parsed["blocks"]
            if (words(blocks) != "服务采购补充协议交付金额为7,250.50元。交付方式现场验收签署页"
                or [words(b) for b in blocks if b["t"] == "Table"] != ["交付方式现场验收"]):
                raise ValueError(f"独立重开后金额、交付表格或签署正文不符 · {path}")


def verify_word_comments(directory, version):
    threaded = version >= (0, 1, 94)
    illustrated = version >= (0, 1, 95)
    fixture = "threaded-contract.docx" if threaded else "commented-contract.docx"
    source = ROOT / "crates/core/tests/fixtures" / ("illustrated-comments.docx" if illustrated else fixture)
    if (directory / "批注合同.docx").read_bytes() != source.read_bytes():
        raise ValueError("预览或导出修改了含批注合同")
    if (directory / "批注合同审阅.pdf").read_bytes() != (directory / "带批注交付.pdf").read_bytes():
        raise ValueError("交付件与确认的批注预览不一致")
    if illustrated and (extractor := shutil.which("pdfimages")):
        for name, expected in [("批注合同正文.pdf", [(2, 114, 30)]),
                               ("带批注交付.pdf", [(2, 114, 30), (3, 126, 32), (3, 138, 32)])]:
            rows = run(extractor, "-list", directory / name, capture=True)
            sizes = [tuple(map(int, match)) for match in re.findall(r"^\s*(\d+)\s+\d+\s+image\s+(\d+)\s+(\d+)\b", rows, re.M)]
            if sizes != expected:
                raise ValueError(f"正文或批注图片归属、顺序与源图尺寸不符 · {name} · {sizes}")
    if extractor := shutil.which("pdftotext"):
        clean = poppler_text(extractor, directory / "批注合同正文.pdf")
        review = poppler_text(extractor, directory / "带批注交付.pdf")
        if not review.startswith(clean) or clean.count("\f") != 2 or review.count("\f") != 3:
            raise ValueError("批注附录或合同正文页序不符")
        notes = review[len(clean):]
        for phrase in ("陈宁", "李安", "「十个工作日」", "「12,500.00 元」", "以签收日为准", "含税金额 & 发票抬头"):
            if phrase not in notes:
                raise ValueError(f"批注附录缺少 {phrase}")
        if threaded:
            expected = ["已解决", "供应商确认十个工作日", "回应回复 1", "已同步签收安排", "交期复核完成",
                        "批注 2", "待处理", "开票信息待回传"]
            positions = [notes.find(text) for text in expected]
            if min(positions) < 0 or positions != sorted(positions) or "游离草稿" in review:
                raise ValueError("批注回复顺序、归属或解决状态不符")
            if any(notes.count(text) != 1 or text in clean for text in expected):
                raise ValueError("批注回复重复或出现在仅正文输出中")
        if any(text in clean for text in ("陈宁", "李安", "发票抬头")):
            raise ValueError("仅正文输出带有批注内容")


def verify_final_word_text(directory, *, batch=False):
    original = ROOT / "crates/core/tests/fixtures/revised-contract.docx"
    delivered = directory / ("修订协议.pdf" if batch else "最终正文.pdf")
    if (directory / "修订协议.docx").read_bytes() != original.read_bytes():
        raise ValueError("排印修改了原合同的修订记录")
    if batch:
        if "2 处插入、2 处删除" not in (directory / "最终正文核对.txt").read_text(encoding="utf-8"):
            raise ValueError("未确认逐文件修订数量")
    elif delivered.read_bytes() != (directory / "修订合同预览.pdf").read_bytes():
        raise ValueError("最终正文与排印预览不符")
    if extractor := shutil.which("pdftotext"):
        text = poppler_text(extractor, delivered)
        pages = ["".join(page.split()) for page in text.removesuffix("\f").split("\f")]
        if pages != ["服务采购补充协议交付金额为7,250.50元。交付方式现场验收", "签署页"]:
            raise ValueError(f"最终正文的金额、交付方式或签署页不符 · {pages}")


def verify_table_footnotes(directory):
    original = ROOT / "crates/core/tests/fixtures/table-footnotes.docx"
    output = directory / "报价脚注交付.pdf"
    if original.read_bytes() != (directory / "报价脚注.docx").read_bytes():
        raise ValueError("排印修改了报价原件")
    if output.read_bytes() != (directory / "报价脚注次页.pdf").read_bytes():
        raise ValueError("报价交付件与确认预览不符")
    if extractor := shutil.which("pdftotext"):
        pages = ["".join(page.split()) for page in poppler_text(extractor, output).rstrip("\f").split("\f")]
        for anchor, note in [("12,500元¹", "凭证A"), ("10天²", "凭证B"), ("查验项目17³", "凭证C"), ("交接项目08⁴", "凭证D")]:
            containing = [page for page in pages if anchor in page]
            if len(containing) != 1 or note not in containing[0] or "".join(pages).count(note) != 1:
                raise ValueError(f"报价单元格的标号与脚注归属不符 · {anchor}")
        if len(pages) < 3 or "签署后生效" not in pages[-1]:
            raise ValueError("跨页报价缺少明细或末页签字栏")


def verify_footnote_delivery(directory):
    source = ROOT / "crates/core/tests/fixtures/footnote-contract.docx"
    preview = directory / "脚注预览.pdf"
    output = directory / "脚注交付.pdf"
    if source.read_bytes() != (directory / "脚注协议.docx").read_bytes() or output.read_bytes() != preview.read_bytes():
        raise ValueError("脚注合同原件或已确认的预览有变化")
    if extractor := shutil.which("pdftotext"):
        text = poppler_text(extractor, output)
        if text.count("\f") != 1 or text.count("¹") != 2 or "税费按签约日的约定计算。" not in text:
            raise ValueError("脚注交付件的页码、标号或税费说明不符")


def verify_word_print_issue(directory):
    report = (directory / "合同排印提示.txt").read_text(encoding="utf-8")
    original = ROOT / "crates/core/tests/fixtures/footnote-contract.docx"
    if ("正文第 2 段含脚注引用" not in report
        or (directory / "脚注协议.docx").read_bytes() != original.read_bytes()
        or (directory / "脚注协议.pdf").exists()):
        raise ValueError("脚注排印提示、协议原件或输出状态不符")


def verify_markdown_print_preview(directory):
    final = directory / "最终交付/工作说明.pdf"
    full = directory / "交付稿全本.pdf"
    subset = directory / "交付稿首页.pdf"
    if (final.read_bytes() != (directory / "交付稿新位置.pdf").read_bytes()
        or (directory / "工作说明.md").read_text(encoding="utf-8") != "# 磁盘版本"
        or list((directory / "第一次选择").iterdir())):
        raise ValueError("导出的 Markdown 预览、原件或早先的交付目录不符")
    images = [(directory / (name + ".png")).read_bytes() for name in ("交付稿全本", "交付稿首页", "交付稿新位置")]
    if not images[0].startswith(b"\x89PNG\r\n\x1a\n") or len(set(images)) != 1:
        raise ValueError("选页、移动印章或更改输出位置后首页发生变化")
    if extractor := shutil.which("pdftotext"):
        def pdf_text(file):
            return poppler_text(extractor, file).removesuffix("\f").split("\f")
        pages = pdf_text(full)
        if (len(pages) < 2 or pdf_text(final) != pages[:1] or "交付草稿" not in pages[0]
            or "末页" not in pages[0] or "结尾" not in pages[-1]):
            raise ValueError("交付 PDF 的首页或截取范围不符")
    if info := shutil.which("pdfinfo"):
        def addresses(file):
            listing = run(info, "-url", file, capture=True).splitlines()[1:]
            return {unquote(line.split(maxsplit=2)[2]) for line in listing if line.strip()}
        original = {"附件/报价 A.md#价格", "待签.pdf"}
        if addresses(full) != original or addresses(subset) != original:
            raise ValueError("原输出目录的附件链接不正确")
        with tempfile.TemporaryDirectory() as temp:
            moved = Path(temp) / "客户副本"
            relocated = moved / "最终交付" / final.name
            relocated.parent.mkdir(parents=True)
            shutil.copyfile(final, relocated)
            shutil.copytree(directory / "附件", moved / "附件")
            targets = addresses(relocated)
            if targets != {"../" + value for value in original}:
                raise ValueError(f"迁移后的交付链接不符 · {targets}")
            relative, = [t.split("#")[0] for t in targets if "#" in t]
            if (relocated.parent / relative).read_text(encoding="utf-8") != "# 价格":
                raise ValueError("迁移后的报价链接无法访问原附件")
    if html := shutil.which("pdftohtml"):
        for file in (full, final):
            xml = ET.fromstring(run(html, "-xml", "-i", "-stdout", file, capture=True))
            pages = xml.findall("page")
            local = {a.get("href", "").rsplit("#", 1)[-1] for a in xml.iter("a") if ".html#" in a.get("href", "")}
            if local != {"1", str(len(pages))}:
                raise ValueError(f"{file.name} 的页内跳转错误 · {local}")


def verify_sheet_print_options(directory):
    def data(name, extension):
        return (directory / f"{name}.{extension}").read_bytes()
    if (data("选区原大左页", "pdf") != data("选区原大右页", "pdf")
        or data("选区原大右页", "png") != data("选区金额页", "png")
        or data("选区纵向一页宽", "pdf") != data("两项服务", "pdf")
        or data("报价首页", "png") != data("重新预览报价", "png")):
        raise ValueError("报价范围、导出 PDF 或重新预览时的文件版式不符")
    extractor = shutil.which("pdftotext")
    if not extractor:
        return
    def contents(name, landscape, count):
        file = directory / (name + ".pdf")
        pages = ET.fromstring(poppler_text(extractor, file, bbox=True)).findall(".//{*}page")
        if len(pages) != count:
            raise ValueError(f"{name} 应为 {count} 页")
        width, height = (841.89, 595.28) if landscape else (595.28, 841.89)
        text = []
        for number, page in enumerate(pages, 1):
            words = page.findall(".//{*}word")
            if (abs(float(page.get("width")) - width) > 1 or abs(float(page.get("height")) - height) > 1
                    or not words):
                raise ValueError(f"{name} 的纸张方向、页宽或正文不符")
            if any(float(w.get("xMin")) < 39 or float(w.get("xMax")) > width - 39 for w in words):
                # A PDF clip can hide part of a glyph run while retaining its full text layer.
                pixels = subprocess.check_output(["pdftoppm", "-r", "72", "-gray", "-singlefile",
                                                  "-f", str(number), "-l", str(number), file])
                header = re.match(rb"P5\s+(\d+)\s+(\d+)\s+255\n", pixels)
                if not header:
                    raise ValueError(f"{name} 的页面位图格式错误")
                stride, rows = map(int, header.groups())
                image = pixels[header.end():]
                if (len(image) != stride * rows or abs(stride - width) > 1 or abs(rows - height) > 1
                        or any(min(image[y:y+39] + image[y+stride-39:y+stride]) < 250
                               for y in range(0, len(image), stride))):
                    raise ValueError(f"{name} 第 {number} 页在左右页边距内绘制了内容")
            text.append("".join("".join((w.text or "").split()) for w in words))
        return text

    left, right = contents("选区原大左页", False, 2)
    if left != "服务01现场实施与验收服务02系统配置和交付" or right != "41,250.255,001.005102.50512.50":
        raise ValueError("100% 纵向的选区跨页内容不符")
    if contents("选区金额页", False, 1) != [right]:
        raise ValueError("原大第二页的选页结果不符")
    expected = "服务01现场实施与验收41,250.255,001.00服务02系统配置和交付5102.50512.50"
    for name, landscape in (("两项服务", False), ("选区横向一页宽", True)):
        if contents(name, landscape, 1) != [expected]:
            raise ValueError(f"{name} 未将当前选区与公式结果完整排入一页")
    whole = "".join(contents("整张报价", True, 2))
    original = "".join(contents("重新预览报价", True, 2))
    if ("OUTSIDE-AREA" not in whole or "NOT-FOR-" not in whole or "OUTSIDE" in original
        or "NOT-FOR-" in original or "INTERNAL" in whole or "HIDDEN" in whole
        or not all("10,711.50" in text for text in (whole, original))):
        raise ValueError("工作表范围包含错误的行列，或重新打开时没有恢复文件设置")


def verify_sheet_print_scope(directory):
    stages = [
        ("报价首页", "文件打印区域 B2:G29", 31, 2),
        ("重新预览报价", "文件打印区域 B2:G29", 31, 2),
        ("选区纵向一页宽", "选区 B4:G5", 2, 149),
        ("整张报价", "可见数据区域 A1:H29", 31, 0),
    ]
    for stage, region, hidden, outside in stages:
        note = (directory / f"{stage}-排印范围.txt").read_text(encoding="utf-8")
        expected = ["华东, Q'4", region, f"隐藏行列中有 {hidden} 个有值单元格", "其余 1 张工作表"]
        if outside:
            expected.append(f"范围外另有 {outside} 个有值单元格")
        if not all(item in note for item in expected) or (not outside and "范围外另有" in note):
            raise ValueError(f"{stage} 的范围说明有误 · {note}")


def verify_batch_outputs(directory):
    import csv
    report = (directory / "batch.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"批量转换窗口验收失败 · {report.strip()}")
    scope = directory / "客户文件"
    out = scope / "交付"
    fixtures = ROOT / "crates/core/tests/fixtures"
    expected = {
        "合同.docx": ("合同.md", "已导出"), "工作说明.md": ("工作说明.docx", "已导出"),
        "报价.xlsx": ("报价 (2).csv", "已导出"), "附件.pdf": ("附件.txt", "已导出"),
        "补单.xlsx": ("补单.csv", "失败"), "复核.xlsx": ("复核.csv", "失败"),
    }
    def check_stage(stage, expected):
        with (directory / (stage + ".tsv")).open(encoding="utf-8", newline="") as f:
            rows = list(csv.reader(f, delimiter="\t"))
        if len(rows) != len(expected) or {source: (target, status) for source, target, status in rows} != expected:
            raise ValueError(f"{stage} 的队列结果不符 · {rows}")

    check_stage("编辑版本", expected)
    check_stage("重试失败项", {"补单.xlsx": ("补单 (2).csv", "已导出"), "复核.xlsx": ("复核.csv", "失败")})
    check_stage("重试此项", {"复核.xlsx": ("复核.csv", "已导出")})
    check_stage("磁盘版本", {src: (Path(src).stem + ".pdf", "跳过" if src in ("复核.xlsx", "补单.xlsx") else "已导出")
                          for src in expected if src != "附件.pdf"} | {"附件.pdf": ("附件.txt", "跳过")})
    if ((scope / "工作说明.md").read_text(encoding="utf-8") != "# 工作说明\n\n本次交付 42 台。\n"
        or (scope / "合同.docx").read_bytes() != (directory / "合同原件.docx").read_bytes()
        or (scope / "报价.xlsx").read_bytes() != (fixtures / "quote.xlsx").read_bytes()
        or (scope / "附件.pdf").read_bytes() != (fixtures / "text-quote.pdf").read_bytes()):
        raise ValueError("批量转换期间原件已变化")

    media = "合同 (2).media/image-1.png"
    files = {p.relative_to(out).as_posix() for p in out.rglob("*") if p.is_file()}
    if files != {"工作说明.docx", "合同.md", "报价.csv", "报价 (2).csv", "附件.txt", "补单.csv", "补单 (2).csv", "复核.csv",
                 "工作说明.pdf", "合同.pdf", "报价.pdf", "合同.media/已有附件.txt", media}:
        raise ValueError(f"批量交付文件清单不符 · {sorted(files)}")
    for path, original in [("报价.csv", "客户原始报价"), ("补单.csv", "客户补录单"), ("合同.media/已有附件.txt", "客户附件")]:
        if (out / path).read_text(encoding="utf-8") != original:
            raise ValueError(f"重名目标被覆盖 · {path}")
    with ZipFile(out / "工作说明.docx") as z:
        root = ET.fromstring(z.read("word/document.xml"))
        text = "".join(n.text or "" for n in root.iterfind(".//{*}t"))
        if "本次交付 43 台。" not in text or "44 台" in text or "42 台" in text:
            raise ValueError("导出 Word 未使用开始转换时的工作说明")
    md = (out / "合同.md").read_text(encoding="utf-8")
    if ("结算金额 840 元。" not in md or "720" in md or "![印章](" + media + ")" not in unquote(md)
        or (out / media).read_bytes() != (fixtures / "registration.png").read_bytes()):
        raise ValueError("交付 Markdown 的结算金额或印章引用有误")
    for path, quantity, total in [("报价 (2).csv", 4, 502), ("复核.csv", 2, 341), ("补单 (2).csv", 2, 341)]:
        with (out / path).open(encoding="utf-8-sig", newline="") as f:
            rows = list(csv.reader(f))
        if int(rows[1][1]) != quantity or float(rows[3][3]) != total:
            raise ValueError(f"{path} 数量或合计有误")
    text = (out / "附件.txt").read_text(encoding="utf-8")
    if "合同 42 台" not in text or "9,450.75" not in text or "\f" not in text:
        raise ValueError("附件文字或空白页分隔缺失")
    for file, required, excluded in [("工作说明.pdf", "42台", "43台"), ("合同.pdf", "720元", "840元"),
                                      ("报价.pdf", "341.00", "502.00")]:
        pdf = out / file
        if not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError(f"{file} 缺少 PDF 文件头")
        if extractor := shutil.which("pdftotext"):
            text = "".join(poppler_text(extractor, pdf).split())
            if required not in text or excluded in text:
                raise ValueError(f"{file} 未使用磁盘版本")


def verify_text_filter(directory):
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("工作表筛选操作失败")
    for stage, condition, hidden in [
        ("西区", "West", {2, 4, 5, 6}), ("撤销筛选", "East", {3, 5}),
        ("重做筛选", "West", {2, 4, 5, 6}), ("清除筛选", None, {5}),
    ]:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            root = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            auto = root.find("{*}autoFilter")
            values = [v.get("val") for v in auto.findall("{*}filterColumn/{*}filters/{*}filter")]
            rows = {int(row.get("r")) for row in root.findall("{*}sheetData/{*}row") if row.get("hidden") == "1"}
            if auto.get("ref") != "A1:D6" or values != ([condition] if condition else []) or rows != hidden:
                raise ValueError(f"{stage} 的范围、条件或手动隐藏行有误")
            subtotal = {"撤销筛选": "19", "清除筛选": "110"}.get(stage, "91")
            if (root.findtext(".//{*}c[@r='H7']/{*}v") != "191"
                    or root.findtext(".//{*}c[@r='H8']/{*}v") != subtotal):
                raise ValueError(f"{stage} 的合计有误")
    csv = (directory / "折后明细.csv").read_text(encoding="utf-8")
    if any(item not in csv for item in ("Valve", "WestOnly", "ManualOnly")):
        raise ValueError("全表 CSV 缺少隐藏明细")
    if extractor := shutil.which("pdftotext"):
        text = poppler_text(extractor, directory / "折后明细.pdf")
        if "WestOnly" not in text or any(item in text for item in ("Valve", "ManualOnly", "Sensor")):
            raise ValueError("西区 PDF 包含了其他地区或手动隐藏的明细")


def verify_csv_visibility(directory):
    import csv
    stages = [("西区", 12, 4, 8), ("撤销筛选", 8, 8, 4),
              ("重做筛选", 12, 4, 8), ("清除筛选", 3, 10, 2)]
    for stage, row_only, column_only, both in stages:
        note = (directory / f"{stage}-CSV说明.txt").read_text(encoding="utf-8")
        expected = ["Filtered quote", f"{row_only + column_only + both} 个隐藏单元格",
                    f"仅行隐藏 {row_only} 格", f"仅列隐藏 {column_only} 格", f"行列均隐藏 {both} 格"]
        if not all(part in note for part in expected) or ("筛选条件" in note) != (stage != "清除筛选"):
            raise ValueError(f"{stage} 的 CSV 面板与实际隐藏数据不符 · {note}")
    with (directory / "折后明细.csv").open(encoding="utf-8-sig", newline="") as source:
        rows = list(csv.reader(source))
    if [rows[r][c] for r, c in [(1, 0), (2, 1), (4, 5)]] != ["Valve", "PrivateCost", "HiddenNote"]:
        raise ValueError("CSV 没有在原位置保留提示中的隐藏行、列或交叉单元格")


def worksheet_text(cell, shared):
    if cell is None:
        raise ValueError("工作表缺少预期的文本单元格")
    if cell.get("t") == "s":
        node = shared[int(cell.findtext("{*}v"))]
    elif cell.get("t") == "inlineStr":
        node = cell.find("{*}is")
    else:
        raise ValueError(f"{cell.get('r')} 的单元格类型应为文本")
    return "".join(t.text or "" for t in node.iterfind(".//{*}t"))


def verify_detail_sort(directory):
    import csv
    original = ["Valve", "WestOnly", "Bolt", "ManualOnly", "Sensor"]
    ascending = ["Bolt", "Valve", "Sensor", "ManualOnly", "WestOnly"]
    descending = ["WestOnly", "Sensor", "Valve", "ManualOnly", "Bolt"]
    quantities = dict(zip(original, [7, 91, 3, 81, 9]))
    for stage, expected in [("数量升序", ascending), ("撤销排序", original),
                            ("重做排序", ascending), ("数量降序", descending)]:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            root = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            shared = ET.fromstring(package.read("xl/sharedStrings.xml")).findall("{*}si")
            for row, name in enumerate(expected, 2):
                text = worksheet_text(root.find(f".//{{*}}c[@r='A{row}']"), shared)
                quantity = root.findtext(f".//{{*}}c[@r='D{row}']/{{*}}v")
                if text != name or quantity != str(quantities[name]):
                    raise ValueError(f"{stage} 第 {row} 行的品名与数量不符")
            if (root.find(".//{*}row[@r='5']").get("hidden") != "1"
                    or root.findtext(".//{*}c[@r='H8']/{*}v") != "110"):
                raise ValueError(f"{stage} 隐藏行或可见小计有误")
    with (directory / "排序明细.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
    if [row[0] for row in rows[1:6]] != descending:
        raise ValueError("CSV 顺序与工作表不一致")
    if extractor := shutil.which("pdftotext"):
        text = poppler_text(extractor, directory / "排序明细.pdf")
        ranks = [text.find(name) for name in descending if name != "ManualOnly"]
        if "ManualOnly" in text or min(ranks) < 0 or ranks != sorted(ranks):
            raise ValueError("排序后 PDF 的可见明细有误")


def verify_column_visibility(directory):
    import csv
    from math import isclose
    expected = {"隐藏报价列": {2, 3, 4, 6}, "撤销隐藏列": {2, 6},
                "重做隐藏列": {2, 3, 4, 6}, "显示报价列": {4, 6}}
    for stage, hidden in expected.items():
        with ZipFile(directory / f"{stage}.xlsx") as package:
            sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            actual = set()
            for col in sheet.findall("./{*}cols/{*}col"):
                if not isclose(float(col.get("width")), 16.7109375):
                    raise ValueError(f"{stage} 未保留报价单列宽")
                if col.get("hidden") in ("1", "true"):
                    actual.update(range(int(col.get("min")), int(col.get("max")) + 1))
            if actual != hidden or sheet.findtext(".//{*}c[@r='H8']/{*}v") != "110":
                raise ValueError(f"{stage} 的列或可见小计有误")
    with (directory / "隐藏报价列.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
        if rows[1][2:4] != ["West", "91"]:
            raise ValueError("CSV 缺少隐藏列中的地区或数量")
    if extractor := shutil.which("pdftotext"):
        text = poppler_text(extractor, directory / "隐藏报价列.pdf")
        words = set(text.split())
        if not {"WestOnly", "HiddenRegion", "110"} <= words or words & {"Region", "Qty", "ManualOnly", "West", "91"}:
            raise ValueError("PDF 的列或可见明细有误")


def verify_table_rows(work, activate):
    import csv
    directory = work / "结构化报价行"
    activate("--verify-table-rows", directory)
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("结构化报价行显隐窗口验收失败")
    fixture = ROOT / "crates/core/tests/fixtures/table-filter-quote.xlsx"
    with ZipFile(fixture) as original:
        parts = {name: original.read(name) for name in
                 ("xl/tables/table1.xml", "xl/worksheets/_rels/sheet1.xml.rels")}
    expected = {"隐藏备注": ([3, 5, 10], 270), "隐藏明细": ([2, 3, 5, 10], 165),
                "撤销明细": ([3, 5, 10], 270), "重做明细": ([2, 3, 5, 10], 165),
                "恢复明细": ([3, 5], 270)}
    for stage, (hidden, subtotal) in expected.items():
        with ZipFile(directory / f"{stage}.xlsx") as package:
            sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            rows = [int(r.get("r")) for r in sheet.findall("./{*}sheetData/{*}row")
                    if r.get("hidden") in ("1", "true")]
            cell = sheet.find(".//{*}c[@r='H8']")
            if (rows != hidden or cell is None or cell.findtext("{*}v") != str(subtotal)
                    or cell.findtext("{*}f") != "SUBTOTAL(109,D2:D6)"
                    or sheet.find("./{*}tableParts/{*}tablePart") is None
                    or any(package.read(name) != data for name, data in parts.items())):
                raise ValueError(f"{stage} 的隐藏行、公式或原有表定义错误")
    extractor = shutil.which("pdftotext")
    for stage in ("隐藏明细", "恢复明细"):
        restored = stage == "恢复明细"
        with (directory / f"{stage}.csv").open(encoding="utf-8", newline="") as stream:
            rows = list(csv.reader(stream))
        if ([r[0] for r in rows[1:6]] != ["Valve", "Cable", "Bolt", "Pipe", "Sensor"]
                or rows[7][7] != str(expected[stage][1]) or rows[9][0] != "交付备注"):
            raise ValueError(f"{stage} 的整表 CSV 报价有误")
        pdf = directory / f"{stage}.pdf"
        if not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError(f"{stage} 的 PDF 无效")
        if extractor:
            words = set(poppler_text(extractor, pdf).split())
            if (not {"Bolt", "120", "Sensor", "45", str(expected[stage][1])} <= words
                    or words & {"Cable", "90", "Pipe", "135"}
                    or ("Valve" in words) != restored or ("105" in words) != restored
                    or ("交付备注" in words) != restored or ("负责人核对" in words) != restored):
                raise ValueError(f"{stage} 的 PDF 报价与可见行不符")
    return {"stages": expected, "pdfTextChecked": bool(extractor)}


def verify_office_open(work, activate):
    import performance_samples
    import word_performance
    samples = work / "后台打开原件"
    performance_samples.generate(samples, 8, 45000)
    word, sheet = samples / "合同.docx", samples / "sparse.xlsx"
    word_performance.generate(word, 2400, 32)
    pdf = ROOT / "crates/core/tests/fixtures/tagged-flags.pdf"
    originals = [hashlib.sha256(path.read_bytes()).digest() for path in (word, sheet, pdf)]
    directory = work / "后台打开"
    activate("--verify-office-open", directory, word, sheet, pdf)
    report = json.loads((directory / "office-open.json").read_bytes())
    if "error" in report or not all(report.get(k) for k in ("keptEditingFocus", "cancelledAndRetried")):
        raise ValueError(f"后台打开验收失败 · {report}")
    if [hashlib.sha256(path.read_bytes()).digest() for path in (word, sheet, pdf)] != originals:
        raise ValueError("后台打开或另存改变了原件")
    if (report.get("repairedPdfPages"), report.get("openedDocuments")) != (4, 4):
        raise ValueError("损坏附件重试后未恢复四页 PDF 或标签数量不正确")
    if (directory / "附件.pdf").read_bytes() != pdf.read_bytes():
        raise ValueError("重开的附件与四页 PDF 原件内容不同")
    note = directory / "交接.md"
    if note.read_text(encoding="utf-8") not in ("交接a", "a交接"):
        raise ValueError("后台读取期间的输入未保存")
    with ZipFile(directory / "改价.xlsx") as z:
        root = ET.fromstring(z.read("xl/worksheets/sheet1.xml"))
        if root.findtext(".//{*}c[@r='A1']/{*}v") != "7250":
            raise ValueError("报价副本缺少新金额")
    session = json.loads((directory / "state/session.json").read_bytes())
    if Path(session["tabs"][session["active"]]["path"]).resolve() != note.resolve():
        raise ValueError("后台打开结束后会话焦点不正确")
    return report


def verify_workspace_restore(work, activate):
    import performance_samples
    import word_performance
    samples = work / "恢复会话原件"
    performance_samples.generate(samples, 8, 45000)
    word = samples / "合同.docx"
    word_performance.generate(word, 2400, 32)
    inputs = (word, samples / "sparse.xlsx", ROOT / "crates/core/tests/fixtures/tagged-flags.pdf")
    digests = {path.name: office_acceptance.digest(path) for path in inputs}
    report = {}
    for mode in ("ordinary", "incoming"):
        directory = work / f"恢复会话-{mode}"
        activate("--verify-restore-background", directory, mode, *inputs)
        result = json.loads((directory / "restore-background.json").read_bytes())
        if ("error" in result or result.get("restoredDocuments") != 4
                or not result.get("protectedSavedSession") or result.get("queuedOpen") != (mode == "incoming")):
            raise ValueError(f"后台恢复会话验收失败 · {mode} · {result}")
        report[mode] = result
    if {path.name: office_acceptance.digest(path) for path in inputs} != digests:
        raise ValueError("恢复会话改变了合同、工作簿或 PDF 原件")
    return {**report, "originalSha256": digests}


def verify_startup_choice(work, activate):
    directory = work / "启动与恢复"
    state = directory / "state"
    project = directory / "客户资料"
    explicit = directory / "系统传入 #1.md"
    phases = ("prepare", "cancel", "choose", "explicit", "interrupt", "postpone", "recover", "after-recovery")
    for phase in phases:
        activate("--verify-startup-choice", directory, phase, *([explicit] if phase == "explicit" else []))
        message = (directory / f"startup-{phase}.txt").read_text(encoding="utf-8")
        if message != "OK\n":
            raise ValueError(f"启动与恢复验收失败 · {phase} · {message.strip()}")
        session = json.loads((state / "session.json").read_bytes())
        originals = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in [*project.iterdir(), explicit]}
        drafts = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in (state / "drafts").iterdir()}
        if phase == "prepare":
            baseline = (originals, drafts)
            if len(originals) != 4 or len(drafts) != 4:
                raise ValueError("启动样本缺少原件或恢复快照")
            original_session = (state / "session.json").read_bytes()
        elif (originals, drafts) != baseline:
            raise ValueError(f"启动或恢复改变了原件或备份 · {phase}")
        if phase == "cancel" and (state / "session.json").read_bytes() != original_session:
            raise ValueError("取消选择改变了原工作区会话")
        if phase in ("choose", "explicit", "interrupt", "postpone", "recover", "after-recovery"):
            file = project / {"choose": "说明.md", "recover": "合同.docx", "after-recovery": "合同.docx"}.get(phase, "")
            if phase in ("explicit", "interrupt", "postpone"):
                file = explicit
            tabs = session["tabs"]
            if (session["root"] is not None or len(tabs) != 1 or not Path(tabs[0]["path"]).samefile(file)
                or not session["review_unopened_drafts"]):
                raise ValueError(f"会话保存了未选择的文件或目录 · {phase}")
    return {"phases": list(phases), "originalsCompared": len(originals), "recoveryFilesCompared": len(drafts),
            "remainingDrafts": len(list((state / "drafts").glob("*draft")))}


def verify_local_data(work, activate):
    directory = work / "本机数据"
    samples = []
    for phase, name in (("prepare", "local.json"), ("reopen", "local-reopen.json")):
        activate("--verify-local-data", directory, phase)
        report = json.loads((directory / name).read_bytes())
        if "error" in report:
            raise ValueError(f"本机数据第 {report['step']} 步失败 · {report['error']}")
        samples.extend(report["samples"])
    if [r["step"] for r in samples] != [5, 8, 13, 15, 17, 24, 32]:
        raise ValueError("本机数据验收样本不完整")
    copies = directory / "初始恢复文件"
    live = directory / "state/drafts"
    for sample in samples:
        names = {d["original"] for d in sample["drafts"]}
        expected = {"附件.pdf", "说明.md", "在审报价.xlsx"}
        if sample["step"] < 24:
            expected.add("合同.docx")
        if names != expected or len(names) != len(sample["drafts"]):
            raise ValueError("草稿清单与实际原件不符")
        for item in sample["drafts"]:
            slot = Path(item["slot"])
            parts = [p for p in copies.iterdir() if p.stem == slot.stem]
            if not parts or sum(p.stat().st_size for p in parts) != item["bytes"]:
                raise ValueError("草稿占用与恢复元数据及附件长度不符")
            if sample["step"] == 32 and any(p.read_bytes() != (live / p.name).read_bytes() for p in parts):
                raise ValueError("其他草稿或恢复快照已改变")
    if len(list(live.iterdir())) != 5 or json.loads((directory / "state/recent.json").read_bytes()) != []:
        raise ValueError("存在残留的合同快照或最近记录")
    for path in (directory / "原件备查").iterdir():
        if path.read_bytes() != (directory / "客户项目" / path.name).read_bytes():
            raise ValueError(f"本机数据清理改变了原件 · {path.name}")
    return samples


def verify_recent_files(work, activate):
    directory = work / "最近打开"
    state = directory / "state"
    north, south = (directory / group / "项目/报价.md" for group in ("北区", "南区"))
    sources = [north, south, *(directory / n for n in ("附件.pdf", "合同.docx", "明细.xlsx", "损坏.docx"))]
    for phase in ("prepare", "reopen", "empty"):
        activate("--verify-recent", directory, phase)
        message = (directory / f"recent-{phase}.txt").read_text(encoding="utf-8")
        if message != "OK\n":
            raise ValueError(f"最近打开验收失败 · {phase} · {message.strip()}")
        paths = [Path(p) for p in json.loads((state / "recent.json").read_bytes())]
        drafts = list((state / "drafts").glob("*"))
        if len(drafts) != 1 or json.loads(drafts[0].read_bytes()).get("text") != "南区未保存报价 245.00":
            raise ValueError("最近记录操作影响了报价草稿")
        if phase == "prepare":
            expected = [north, south, directory / "明细.xlsx", directory / "合同.docx", directory / "附件.pdf"]
            if len(paths) != len(expected) or not all(a.samefile(b) for a, b in zip(paths, expected)):
                raise ValueError("磁盘上的最近记录遗漏了已关闭文档或顺序不符")
            originals = [hashlib.sha256(p.read_bytes()).digest() for p in sources]
            saved_draft = drafts[0].read_bytes()
        else:
            if paths or drafts[0].read_bytes() != saved_draft:
                raise ValueError("清空后历史复现或恢复草稿已改变")
            for path, digest in zip([directory / "归档报价.md", *sources[1:]], originals):
                if hashlib.sha256(path.read_bytes()).digest() != digest:
                    raise ValueError(f"最近打开操作改变原件 · {path}")
    return {"successfulDocuments": 5, "processLaunches": 3, "unchangedSources": len(sources),
            "recoveredDraft": True, "remainingRecentPaths": len(paths)}


def verify_index_usage(work, activate, *, cache=True):
    directory = work / "索引占用"
    workbook = ROOT.parent / "docs/验收数据/0.1.104-五千行报价.xlsx"
    activate("--verify-index-usage", directory, workbook)
    report = json.loads((directory / "index-usage.json").read_bytes())
    if "error" in report:
        raise ValueError(f"索引占用窗口第 {report['failedStep']} 步失败 · {report['error']}")
    samples = report["samples"]
    expected = [(4108, 3, 4108, 0), (4108, 3, 12, 0), (4110, 4, 13, 0),
                (4108, 3, 12, 0), (4108, 3, 12, workbook.stat().st_size),
                (4108, 3, 12, 0), (2, 1, 1, 0)]
    if cache:
        expected.insert(-1, (4108, 3, 12, 0))
    if [(s["files"], s["directories"], s["candidates"], s["snapshotBytes"]) for s in samples] != expected:
        raise ValueError("目录变化或搜索期间显示的统计与样本不符")
    sizes = [s["catalogBytes"] for s in samples]
    if not (0 < sizes[-1] < sizes[0] < sizes[2] and all(v == sizes[0] for v in [sizes[1], *sizes[3:-1]])):
        raise ValueError("路径和检索键估算未跟随目录增删或工作区切换")
    if cache and [s["markdownVersions"] for s in samples] != [0, 0, 0, 0, 11, 11, 0, 0]:
        raise ValueError("搜索缓存未跟随查询、清除或工作区切换")
    if workbook.read_bytes() != (directory / "项目/当前/报价.xlsx").read_bytes():
        raise ValueError("搜索期间报价工作簿发生变化")
    return samples


def verify_folder_search(work, activate, *, scopes=True, progress=False):
    directory = work / "目录正文查找"
    activate("--verify-folder-search", directory)
    if (directory / "folder-search.txt").read_text(encoding="utf-8").strip() != "OK":
        raise ValueError("目录正文查找窗口验收失败")
    if not scopes:
        return
    project = directory / "客户项目"
    settings = directory / "state/settings.json"

    def rules():
        return json.loads(settings.read_text(encoding="utf-8")).get("workspace_search_exclusions", {})

    saved = rules()
    if len(saved) != 1:
        raise ValueError("搜索排除项应只保存在当前客户的工作区")
    root, excluded = next(iter(saved.items()))
    if not Path(root).samefile(project) or excluded != ["归档"]:
        raise ValueError("工作区搜索排除路径有误")
    activate("--verify-folder-search", directory, "reopen")
    if (directory / "folder-search-reopen.txt").read_text(encoding="utf-8").strip() != "OK" or rules():
        raise ValueError("重启后未能恢复或清除工作区正文搜索范围")
    for workspace in ("客户项目", "其他客户"):
        for group in ("当前", "归档"):
            if (directory / workspace / group / "报价.md").read_text(encoding="utf-8") != "合同编号 2026-111":
                raise ValueError("正文搜索修改了客户的原稿")
    report = {"excludedDirectories": excluded, "originalFilesVerified": 4, "reopened": True}
    if progress:
        pauses = json.loads((directory / "search-progress.json").read_bytes())
        if ([p["action"] for p in pauses] != ["resume", "replace", "close", "switch"]
                or any((p["current"], p["completed"], p["total"]) != ("01-流水.md", 1, 3)
                       or p["heldMs"] < 260 for p in pauses)):
            raise ValueError("正文查找暂停期间的文件或进度不符")
        report["pauses"] = pauses
    return report


def verify_grid_colors(work, activate, *, themed=False):
    directory = work / ("报价主题色" if themed else "报价网格配色")
    activate("--verify-theme-colors" if themed else "--verify-grid-colors", directory)
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("报价网格配色窗口未完成")
    stages = {name: json.loads((directory / f"{name}.json").read_text(encoding="utf-8"))
              for name in ("浅色选中", "深色选中", "深色移开", "升序后", "撤销排序")}

    def contrast(first, second):
        def luminance(color):
            rgb = [int(color[i:i+2], 16) / 255 for i in (1, 3, 5)]
            values = [v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in rgb]
            return sum(a * b for a, b in zip(values, (0.2126, 0.7152, 0.0722)))
        a, b = sorted((luminance(first), luminance(second)))
        return (b + 0.05) / (a + 0.05)

    for name, rows in stages.items():
        marked, plain = ("5", "3") if name == "升序后" else ("3", "5")
        price_fill = "#95b3d7" if themed else "#fff2cc"
        region_fill = "#95b3d7" if themed else "#123653"
        if (rows["D"+marked]["fill"] != price_fill or rows["D"+marked]["text"] != "#762a12"
                or rows["B"+marked]["fill"] != region_fill or rows["B"+plain]["fill"] != "#fff2cc"
                or rows["C"+plain]["text"] != "#242424"):
            raise ValueError(f"{name} 的报价底色或字色有误")
        active = {"浅色选中": "D3", "深色选中": "D3", "深色移开": "D5"}.get(name)
        if active and {addr for addr, cell in rows.items() if cell["active"]} != {active, "header-D", "header-"+active[1:]}:
            raise ValueError(f"{name} 的活动单元格有误")
        for addr, cell in rows.items():
            if not cell["applied"] or contrast(cell["fill"], cell["text"]) < 4.5:
                raise ValueError(f"{name} {addr} 的前景或背景未应用，或文字对比度不足")
            if cell["active"] and not addr.startswith("header-") and contrast(cell["fill"], cell["border"]) < 3:
                raise ValueError(f"{name} {addr} 的选区边框对比度不足")
            if cell["bounds"] != stages["浅色选中"][addr]["bounds"]:
                raise ValueError(f"{name} {addr} 切换主题或选区时内容起点发生偏移")
    if stages["浅色选中"]["D5"]["fill"] == stages["深色选中"]["D5"]["fill"]:
        raise ValueError("普通单元格没有跟随主题")
    pdf = directory / "带颜色报价.pdf"
    if not pdf.read_bytes().startswith(b"%PDF-"):
        raise ValueError("缺少报价 PDF")
    extractor = shutil.which("pdftotext")
    if extractor:
        lines = [row.split() for row in poppler_text(extractor, pdf).splitlines()]
        if [row for row in lines if row and row[0] in ("Pipe", "Cable")] != [
                ["Cable", "West", "6", "90"], ["Pipe", "West", "9", "135.00"]]:
            raise ValueError("交付 PDF 的可见顺序或金额格式有误")
    return {"stages": stages, "pdfTextChecked": bool(extractor)}


def verify_table_sort(work, activate, *, styled):
    import csv
    directory = work / "结构化表排序"
    activate("--verify-table-sort", directory)
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("结构化表排序窗口验收失败")
    fixture = ROOT / "crates/core/tests/fixtures" / ("styled-west-table-quote.xlsx" if styled else "west-table-quote.xlsx")
    with ZipFile(fixture) as z:
        original_sheet = ET.fromstring(z.read("xl/worksheets/sheet1.xml"))
        original_subtotal = original_sheet.findtext(".//{*}c[@r='H8']/{*}v")
        styles = z.read("xl/styles.xml")
        original = ET.fromstring(z.read("xl/tables/table1.xml"))
        relationships = z.read("xl/worksheets/_rels/sheet1.xml.rels")
    descending = [("Valve", "7", "105"), ("Pipe", "9", "135"), ("Bolt", "8", "120"),
                  ("Cable", "6", "90"), ("Sensor", "3", "45")]
    ascending = descending.copy()
    ascending[1], ascending[3] = ascending[3], ascending[1]
    stages = {"西区数量降序": True, "撤销西区排序": None, "重做西区排序": True, "西区数量升序": False}
    for stem, direction in stages.items():
        with ZipFile(directory / f"{stem}.xlsx") as z:
            table = ET.fromstring(z.read("xl/tables/table1.xml"))
            sheet = ET.fromstring(z.read("xl/worksheets/sheet1.xml"))
            shared = ([node.findtext(".//{*}t") for node in ET.fromstring(z.read("xl/sharedStrings.xml"))]
                      if "xl/sharedStrings.xml" in z.namelist() else [])
            def cell(address):
                node = sheet.find(f".//{{*}}c[@r='{address}']")
                val = node.findtext("{*}v")
                if node.get("t") == "s":
                    return shared[int(val)]
                return node.findtext(".//{*}t") if node.get("t") == "inlineStr" else val
            records = [tuple(cell(f"{col}{n}") for col in "ACD") for n in range(2, 7)]
            if styled:
                marked = [c.get("r") for c in sheet.findall("./{*}sheetData/{*}row/{*}c") if c.get("s") == "1"]
                if marked != (["D3"] if direction else ["D5"]) or z.read("xl/styles.xml") != styles:
                    raise ValueError(f"{stem} 的标记金额样式未随记录移动")
            state = table.find("{*}sortState")
            if direction is not None:
                if state is None or state.get("ref") != "A2:D6":
                    raise ValueError(f"{stem} 缺少正确的表内排序范围")
                key = state.find("{*}sortCondition")
                if key is None or key.get("ref") != "C2:C6" or (key.get("descending") in ("1", "true")) != direction:
                    raise ValueError(f"{stem} 的排序列或方向有误")
                table.remove(state)
            if (ET.tostring(table) != ET.tostring(original)
                    or records != (descending if direction else ascending)
                    or [cell(f"B{n}") for n in range(2, 7)] != ["East", "West", "East", "West", "East"]
                    or [int(r.get("r")) for r in sheet.findall("./{*}sheetData/{*}row")
                        if r.get("hidden") in ("1", "true")] != [2, 4, 6, 10]
                    or cell("H8") != (original_subtotal if direction is None else "225") or cell("A10") != "交付备注"
                    or sheet.findtext(".//{*}c[@r='H8']/{*}f") != "SUBTOTAL(109,D2:D6)"
                    or z.read("xl/worksheets/_rels/sheet1.xml.rels") != relationships):
                raise ValueError(f"{stem} 的项目、金额、行位置、小计或表定义有误")
    extractor = shutil.which("pdftotext")
    for stem in ("西区数量降序", "西区数量升序"):
        expected = descending if stages[stem] else ascending
        with (directory / f"{stem}.csv").open(encoding="utf-8", newline="") as stream:
            rows = list(csv.reader(stream))
        if ([(row[0], row[2], row[3]) for row in rows[1:6]] != expected
                or rows[7][7] != "225" or rows[9][0] != "交付备注"):
            raise ValueError(f"{stem} 的整表 CSV 有误")
        pdf = directory / f"{stem}.pdf"
        if not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError(f"{stem} 缺少交付 PDF")
        if extractor:
            lines = [row.split() for row in poppler_text(extractor, pdf).splitlines()]
            visible = [[name, "West", qty, amount] for name, qty, amount in (expected[1], expected[3])]
            if styled:
                for row in visible:
                    if row[0] == "Pipe":
                        row[3] = "135.00"
            products = {name for name, _, _ in expected}
            if [row for row in lines if row and row[0] in products] != visible or ["225"] not in lines:
                raise ValueError(f"{stem} 的 PDF 明细次序或小计有误")
    return {"descending": [descending[i] for i in (1, 3)], "ascending": [ascending[i] for i in (1, 3)],
            "hidden": [2, 4, 6, 10], "subtotal": 225, "styledAmount": styled, "pdfTextChecked": bool(extractor)}


def verify_table_filter(work, activate):
    import csv
    directory = work / "结构化表地区筛选"
    activate("--verify-table-filter", directory)
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("结构化表地区筛选窗口验收失败")
    expected = {"结构化表西区": ("West", [2, 4, 6, 10], 225),
                "撤销地区": ("East", [3, 5, 10], 270),
                "重做地区": ("West", [2, 4, 6, 10], 225),
                "全部地区": (None, [10], 495)}
    fixture = ROOT / "crates/core/tests/fixtures/table-filter-quote.xlsx"
    with ZipFile(fixture) as z:
        rels = z.read("xl/worksheets/_rels/sheet1.xml.rels")
        columns = ET.fromstring(z.read("xl/tables/table1.xml")).find("{*}tableColumns")
    for stem, (region, hidden, subtotal) in expected.items():
        with ZipFile(directory / f"{stem}.xlsx") as z:
            sheet = ET.fromstring(z.read("xl/worksheets/sheet1.xml"))
            table = ET.fromstring(z.read("xl/tables/table1.xml"))
            area = table.find("{*}autoFilter")
            actual = [int(r.get("r")) for r in sheet.findall("./{*}sheetData/{*}row")
                      if r.get("hidden") in ("1", "true")]
            values = [v.get("val") for v in area.findall("./{*}filterColumn[@colId='1']/{*}filters/{*}filter")]
            if (actual != hidden or values != ([region] if region else [])
                    or table.get("displayName") != "ClientItems" or area.get("ref") != "A1:D6"
                    or table.get("ref") != "A1:D6" or sheet.find("{*}autoFilter") is not None
                    or ET.tostring(table.find("{*}tableColumns")) != ET.tostring(columns)
                    or sheet.findtext(".//{*}c[@r='H8']/{*}f") != "SUBTOTAL(109,D2:D6)"
                    or sheet.findtext(".//{*}c[@r='H8']/{*}v") != str(subtotal)
                    or z.read("xl/worksheets/_rels/sheet1.xml.rels") != rels):
                raise ValueError(f"{stem} 的结构化表筛选条件、行、表定义或小计错误")
    extractor = shutil.which("pdftotext")
    for stem in ("结构化表西区", "全部地区"):
        with (directory / f"{stem}.csv").open(encoding="utf-8", newline="") as stream:
            rows = list(csv.reader(stream))
        if ([row[0] for row in rows[1:6]] != ["Valve", "Cable", "Bolt", "Pipe", "Sensor"]
                or rows[7][7] != str(expected[stem][2]) or rows[9][0] != "交付备注"):
            raise ValueError(f"{stem} 的整表 CSV 有误")
        pdf = directory / f"{stem}.pdf"
        if not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError(f"{stem} 的 PDF 无效")
        if extractor:
            words = set(poppler_text(extractor, pdf).split())
            codes = {row[0] for row in rows[1:6]}
            names = {"Cable", "Pipe"} if stem == "结构化表西区" else codes
            if (words & codes != names or str(expected[stem][2]) not in words
                    or "交付备注" in words):
                raise ValueError(f"{stem} 的 PDF 未按可见报价明细排印")
    return {"stages": expected, "pdfTextChecked": bool(extractor)}


def verify_row_visibility(directory):
    import csv
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("行显隐原生窗口验收失败")
    expected = [
        ("隐藏行", {2, 3, 5}, 12), ("撤销隐藏行", {3, 5}, 19),
        ("重做隐藏行", {2, 3, 5}, 12), ("手动隐藏与西区", {2, 3, 4, 5, 6}, 0),
        ("显示西区行", {2, 4, 5, 6}, 91), ("清除后仍隐藏", {2, 5}, 103),
        ("显示东区行", {5}, 110),
    ]
    for stage, hidden, subtotal in expected:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            root = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            actual = {int(r.get("r")) for r in root.findall("./{*}sheetData/{*}row")
                      if r.get("hidden") in ("1", "true")}
            cached = root.findtext(".//{*}c[@r='H8']/{*}v")
            pane = root.find("./{*}sheetViews/{*}sheetView/{*}pane")
            if actual != hidden or cached != str(subtotal) or pane is None or pane.get("topLeftCell") != "B2":
                raise ValueError(f"{stage} 的隐藏行、小计或冻结窗格错误")
    with (directory / "隐藏行.csv").open(encoding="utf-8", newline="") as stream:
        records = list(csv.reader(stream))
        if [r[0] for r in records[1:6]] != ["Valve", "WestOnly", "Bolt", "ManualOnly", "Sensor"]:
            raise ValueError("CSV 导出遗漏了隐藏明细")
    if extractor := shutil.which("pdftotext"):
        words = set(poppler_text(extractor, directory / "隐藏行.pdf").split())
        if not {"Bolt", "Sensor", "12"} <= words or words & {"Valve", "WestOnly", "ManualOnly"}:
            raise ValueError("PDF 报价明细与可见行不符")


def verify_insert_column(directory):
    import csv
    report = (directory / "grid.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"桌面插列验收失败 · {report}")
    for stage, inserted in [("插入报价列", True), ("撤销插列", False), ("新列金额", True)]:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            workbook = ET.fromstring(package.read("xl/workbook.xml"))
            amount, total = ("E", "I") if inserted else ("D", "H")
            criteria = sheet.find("{*}autoFilter/{*}filterColumn")
            area = workbook.findtext(".//{*}definedName[@name='_xlnm.Print_Area']")
            hidden = {int(c.get("min")) for c in sheet.findall(".//{*}col[@hidden='1']")}
            summary = sheet.find(f".//{{*}}c[@r='{total}7']")
            if (criteria is None or criteria.get("colId") != ("3" if inserted else "2")
                    or criteria.find("{*}filters/{*}filter").get("val") != "East"
                    or sheet.find("{*}autoFilter").get("ref") != f"A1:{amount}6"
                    or hidden != {2, 7 if inserted else 6}
                    or not area.endswith(f"$A$1:${total}$7")
                    or summary.findtext("{*}f") != f"SUM({amount}2:{amount}6)"
                    or summary.findtext("{*}v") != "191"):
                raise ValueError(f"{stage} 的筛选条件、隐藏列、打印区域或合计有误")
            cell = sheet.find(".//{*}c[@r='C2']")
            if stage == "插入报价列" and cell is not None:
                raise ValueError("新插入的列应为空白")
            if stage == "新列金额" and (cell.findtext("{*}f"), cell.findtext("{*}v")) != ("E2*2", "14"):
                raise ValueError("新增列中的金额公式有误")
    with (directory / "新列金额.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
        if rows[1][2:5] != ["14", "East", "7"] or rows[6][8] != "191":
            raise ValueError("插列后 CSV 的字段顺序或值有误")
    if extractor := shutil.which("pdftotext"):
        words = set(poppler_text(extractor, directory / "新列金额.pdf").split())
        if not {"14", "191", "Valve"} <= words or words & {"WestOnly", "ManualOnly"}:
            raise ValueError("插列后的 PDF 金额或可见明细有误")


def verify_inserted_clause(directory):
    if (directory / "clause.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("合同插入条款窗口验收失败")
    verify_clause_files(directory)


def picture_parts(path):
    with ZipFile(path) as package:
        return {name: package.read(name) for name in package.namelist()}


def verify_source_views(directory, reopened):
    report = "source-reopen.txt" if reopened else "source.txt"
    result = (directory / report).read_text(encoding="utf-8").strip()
    if result != "OK":
        raise ValueError(f"同文件双栏验收失败 · {result}")
    expected = ("# 项目乙公司📄\n" + "".join(f"第 {n} 行 · 验收记录\n" for n in range(1, 121)) + "签署栏已核\n")
    source = directory / "验收记录.md"
    if reopened:
        if source.read_bytes() != "外部版本\n".encode():
            raise ValueError("覆盖了外部原件")
        expected = expected.replace("公司", "公司✅")
        source = directory / "恢复副本.md"
    if source.read_bytes() != expected.encode():
        raise ValueError("两栏编辑未正确写入 UTF-8 文件")
    session = json.loads((directory / "state/session.json").read_text(encoding="utf-8"))
    if len(session["tabs"]) != 1 or session["active"] != 0 or session["editing_peer"] != 0:
        raise ValueError("同一文件未复用唯一标签")
    if bool(session["tabs"][0]["draft"]) == reopened:
        raise ValueError("恢复草稿的保存或清理状态不符")


def verify_pdf_text_review(directory):
    note = (directory / "缺页提示.txt").read_text(encoding="utf-8")
    text = (directory / "报价与扫描件.txt").read_text(encoding="utf-8").split("\f")
    if ("第 3 页没有可提取文字" not in note or len(text) != 2 or "215.00" not in text[0]
        or text[1].strip() or (directory / "仅扫描页.txt").exists()):
        raise ValueError("PDF 导出提示、选页文字或扫描页位置不符")


def verify_pdf_views(directory, reopened):
    from ctypes.util import find_library
    report = "pdf-views-reopen.txt" if reopened else "pdf-views.txt"
    result = (directory / report).read_text(encoding="utf-8").strip()
    if result != "OK":
        raise ValueError(f"PDF 双栏验收失败 · {result}")
    source = directory / "合同与附件.pdf"
    fixture = ROOT / "crates/core/tests/fixtures/page-review.pdf"
    if reopened and source.read_bytes() != fixture.read_bytes():
        raise ValueError("外部 PDF 被覆盖")
    saved = directory / "恢复审阅.pdf" if reopened else source
    if shutil.which("pdftotext"):
        pages = subprocess.check_output(["pdftotext", "-enc", "UTF-8", saved, "-"]).decode().split("\f")
        if len(pages) != 4 or "215.00" not in pages[0] or "Contract One" not in pages[1] or pages[2].strip():
            raise ValueError("保存的正文、报价或扫描附件页序不符")
    if find_library("poppler-glib"):
        run(sys.executable, ROOT / "crates/core/tests/fixtures/check_pdf_annotations.py",
            "--views-reopen" if reopened else "--views", saved)
    state = json.loads((directory / "state/session.json").read_text(encoding="utf-8"))
    if len(state["tabs"]) != 1 or (state["active"], state["editing_peer"], state["active_on_right"]) != (0, 0, True):
        raise ValueError("PDF 未共用一个标签")
    if [(p["page"], p["zoom"]) for p in state["pdf_views"]] != [(3, 4), (2, 3)]:
        raise ValueError("两栏的页码或缩放没有恢复")
    if [p["offset"][0] for p in state["pdf_views"]] != [-75, -30]:
        raise ValueError("PDF 双栏横向滚动位置错误")
    if bool(state["tabs"][0]["draft"]) == reopened:
        raise ValueError("PDF 草稿状态不符")


def verify_word_views(directory, reopened):
    fixture = ROOT / "crates/core/tests/fixtures/keep-contract.docx"
    source = directory / "采购合同.docx"
    report = "word-views-reopen.txt" if reopened else "word-views.txt"
    result = (directory / report).read_text(encoding="utf-8").strip()
    if result != "OK":
        raise ValueError(f"合同双栏验收失败 · {result}")
    if reopened and source.read_bytes() != fixture.read_bytes():
        raise ValueError("外部合同被覆盖")
    saved = directory / "恢复合同.docx" if reopened else source
    with ZipFile(fixture) as old, ZipFile(saved) as new:
        main = "word/document.xml"
        if set(old.namelist()) != set(new.namelist()) or any(
                old.read(n) != new.read(n) for n in old.namelist() if n != main):
            raise ValueError("修改条款影响到其他 DOCX 部件")
        original = ET.fromstring(old.read(main))
        actual = ET.fromstring(new.read(main))
        def paragraphs(xml):
            return ["".join(t.text or "" for t in p.iterfind(".//{*}t")) for p in xml.iterfind(".//{*}p")]
        expected = paragraphs(original)
        expected[1], expected[11] = "交付数量 42 台", "确认签章✅" if reopened else "确认签章"
        if paragraphs(actual) != expected:
            raise ValueError("合同段落或签章内容不符")
    state = json.loads((directory / "state/session.json").read_text(encoding="utf-8"))
    if len(state["tabs"]) != 1 or (state["active"], state["editing_peer"], state["active_on_right"]) != (0, 0, True):
        raise ValueError("两栏未共享同一个合同标签")
    tab = state["tabs"][0]
    for mark, expected in [(tab["text_position"], (11, 6, 0)), (state["peer_selection"], (1, 0, 6))]:
        if (mark["paragraph"], mark["anchor"], mark["caret"]) != expected:
            raise ValueError("活动段落或有方向的选区不符")
    if state["source_scroll"] != [[0, -150], [0, -50]]:
        raise ValueError("两侧页面滚动位置错误")
    if bool(tab["draft"]) == reopened:
        raise ValueError("合同恢复草稿状态不符")


def verify_workbook_views(directory, reopened):
    report = "workbook-views-reopen.txt" if reopened else "workbook-views.txt"
    result = (directory / report).read_text(encoding="utf-8").strip()
    if result != "OK":
        raise ValueError(f"报价双栏验收失败 · {result}")
    source = directory / "采购报价.xlsx"
    if reopened:
        fixture = ROOT / "crates/core/tests/fixtures/print-quote.xlsx"
        if source.read_bytes() != fixture.read_bytes():
            raise ValueError("外部报价原件被改写")
        source = directory / "恢复报价.xlsx"
    quantity = 5 if reopened else 4
    line = quantity * 1250.25
    total = line + 5400
    with ZipFile(source) as archive:
        for part, expected in [
            (1, {"E4": (None, quantity), "F4": (None, 1250.25), "G4": ("E4*F4", line),
                 "G29": ("SUM(G4:G28)", total)}),
            (2, {"B1": ("'华东, Q''4'!$G$29", total)}),
        ]:
            xml = ET.fromstring(archive.read(f"xl/worksheets/sheet{part}.xml"))
            for addr, value in expected.items():
                cell = xml.find(f".//{{*}}c[@r='{addr}']")
                if cell is None or (cell.findtext("{*}f"), float(cell.findtext("{*}v"))) != value:
                    raise ValueError(f"第 {part} 张表 {addr} 的值或公式不符")
    session = json.loads((directory / "state/session.json").read_text(encoding="utf-8"))
    if len(session["tabs"]) != 1 or (session["active"], session["editing_peer"]) != (0, 0):
        raise ValueError("报价没有复用唯一标签")
    tab = session["tabs"][0]
    active, peer = tab["grid"], session["peer_grid"]
    if (not session["active_on_right"] or (active["sheet"], active["selected"]) != ("报价汇总", "B1")
            or (peer["sheet"], peer["selected"]) != ("华东, Q'4", "E4")
            or (peer["first_row"], peer["first_column"]) != (4, 5)
            or (active["first_row"], active["first_column"]) != (1, 1)):
        raise ValueError("两栏的工作表或选区没有持久化")
    if bool(tab["draft"]) == reopened:
        raise ValueError("报价恢复草稿状态不符")


def verify_edit_groups(directory):
    for report in ("groups.txt", "groups-reopen.txt"):
        result = (directory / report).read_text(encoding="utf-8").strip()
        if result != "OK":
            raise ValueError(f"双栏窗口验收失败 · {result}")
    fixtures = ROOT / "crates/core/tests/fixtures"
    def paragraphs(path):
        with ZipFile(path) as archive:
            xml = ET.fromstring(archive.read("word/document.xml"))
        return ["".join(t.text or "" for t in p.iterfind(".//{*}t"))
                for p in xml.iterfind(".//{*}p")]
    expected = paragraphs(fixtures / "keep-contract.docx")
    expected[1] = "本期结算 42 台"
    if paragraphs(directory / "合同.docx") != expected:
        raise ValueError("合同条款或相邻正文不符")
    with ZipFile(directory / "报价.xlsx") as archive:
        def cells(sheet):
            xml = ET.fromstring(archive.read(f"xl/worksheets/sheet{sheet}.xml"))
            return {c.get("r"): (c.findtext("{*}f"), float(c.findtext("{*}v")))
                    for c in xml.iterfind(".//{*}c") if c.get("t") not in ("s", "inlineStr")}
        detail, summary = cells(1), cells(2)
        if (detail["B2"], detail["D2"], detail["D4"], summary["B1"]) != (
                (None, 4), ("B2*$C$2", 322), ("SUM(D2:D3)", 502), ("'客户报价'!D4", 502)):
            raise ValueError("报价数量、行小计或跨表合计不符")


def verify_word_picture_files(directory):
    from urllib.parse import unquote
    fixtures = ROOT / "crates/core/tests/fixtures"
    baseline = picture_parts(fixtures / "shared-pictures.docx")
    edited = picture_parts(directory / "替换.docx")
    if picture_parts(directory / "撤销换图.docx") != baseline or picture_parts(directory / "重做换图.docx") != edited:
        raise ValueError("换图撤销或重做后 ZIP 部件不一致")
    main, rels, types = "word/document.xml", "word/_rels/document.xml.rels", "[Content_Types].xml"
    new, = set(edited) - set(baseline)
    expected = (fixtures / "replacement-mark.jpg").read_bytes()
    if edited[new] != expected or any(edited.get(k) != v for k, v in baseline.items() if k not in (main, rels, types)):
        raise ValueError("未保留原有媒体和其他部件")
    embeds = [next(v for k, v in tag.attrib.items() if k.endswith("}embed")) for tag in ET.fromstring(edited[main]).iterfind(".//{*}blip")]
    if len(embeds) != 3 or embeds[0] != embeds[2] or embeds[0] == embeds[1]:
        raise ValueError("换图影响了其他引用位置")
    if edited[main].replace(embeds[1].encode(), embeds[0].encode()) != baseline[main]:
        raise ValueError("图片尺寸、文字或其他 DrawingML 属性发生变化")
    target = ET.fromstring(edited[rels]).find(f"{{*}}Relationship[@Id='{embeds[1]}']")
    if (target is None or not target.get("Type", "").endswith("/image") or "word/" + target.get("Target", "") != new
            or ET.fromstring(edited[types]).find(f"{{*}}Override[@PartName='/{new}'][@ContentType='image/jpeg']") is None):
        raise ValueError("替换图片的内部关系或媒体类型不符")
    md = (directory / "印章.md").read_text(encoding="utf-8")
    urls = re.findall(r"!\[[^]]*\]\(([^ )]+)", md)
    assets = [(directory / unquote(url)).read_bytes() for url in urls]
    original = (fixtures / "registration.png").read_bytes()
    if assets != [original, expected, original]:
        raise ValueError("Markdown 引用的图片内容或顺序不符")
    if extractor := shutil.which("pdfimages"):
        lines = run(extractor, "-list", directory / "印章.pdf", capture=True).splitlines()[2:]
        images = [line.split() for line in lines if line.split()[2] == "image"]
        if [(i[0], i[3], i[4]) for i in images] != [("1","32","16"), ("1","24","40"), ("2","32","16")]:
            raise ValueError("PDF 页内实际嵌入的图片内容或位置有误")
        for img in images:
            if abs(72 * int(img[3]) / int(img[12]) - 18) > .3 or abs(72 * int(img[4]) / int(img[13]) - 9) > .3:
                raise ValueError("替换后 PDF 中图片显示尺寸变化")


def verify_recovered_picture(directory):
    fixture = ROOT / "crates/core/tests/fixtures/shared-pictures.docx"
    if ((directory / "picture-recovery.txt").read_text(encoding="utf-8") != "OK\n"
            or (directory / "采购合同.docx").read_bytes() != fixture.read_bytes()):
        raise ValueError("图片草稿恢复失败或原件已被覆盖")
    recovered = picture_parts(directory / "恢复印章.docx")
    expected = picture_parts(directory / "替换.docx")
    body = recovered.pop("word/document.xml")
    original = expected.pop("word/document.xml")
    if recovered != expected or body.replace("交付设备 42 台".encode(), "交付设备".encode()) != original:
        raise ValueError("恢复副本丢失图片资源、位置或条款正文")


def verify_word_row_files(directory):
    ns = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main"}
    val = f"{{{ns['w']}}}val"
    width = f"{{{ns['w']}}}w"
    for name in ["插行", "撤销插行", "重做插行"]:
        with ZipFile(directory / f"{name}.docx") as z:
            table = ET.fromstring(z.read("word/document.xml")).find("w:body/w:tbl", ns)
            grid = [e.get(width) for e in table.findall("w:tblGrid/w:gridCol", ns)]
            rows = table.findall("w:tr", ns)
            values = [["".join(t.text or "" for t in c.findall(".//w:t", ns))
                       for c in r.findall("w:tc", ns)] for r in rows]
            expected = [["项目", "金额"], ["设备", "1,200.00"], ["尾款", "200.00"]]
            if name != "撤销插行":
                expected.insert(2, ["配件", "80.50"])
            if values != expected or grid != ["3600", "1800"]:
                raise ValueError(f"{name} 的行内容或列宽有误")
            if name != "撤销插行":
                widths = [e.get(width) for e in rows[2].findall("w:tc/w:tcPr/w:tcW", ns)]
                amount = rows[2].findall("w:tc", ns)[1]
                if (widths != grid or amount.find("w:p/w:pPr/w:jc", ns).get(val) != "right"
                        or amount.find("w:p/w:r/w:rPr/w:b", ns) is None):
                    raise ValueError(f"{name} 的金额格式有误")
    md = (directory / "明细.md").read_text(encoding="utf-8")
    if not any("配件" in line and "80.50" in line and "|" in line for line in md.splitlines()):
        raise ValueError("Markdown 明细表中缺少已输入的行")
    if extractor := shutil.which("pdftotext"):
        pages = ["".join(p.split()) for p in poppler_text(extractor, directory / "明细.pdf").split("\f") if p.strip()]
        if len(pages) != 2 or "配件80.50" not in pages[0] or "签署人" in pages[0] or "签署人" not in pages[1]:
            raise ValueError("PDF 明细或签字页有误")


def verify_deleted_word_row_files(directory):
    def parts(name):
        with ZipFile(directory / f"{name}.docx") as z:
            return {n: z.read(n) for n in z.namelist()}

    before = parts("重做插行")
    if parts("撤销删行") != before:
        raise ValueError("撤销删行后 DOCX 部件与删除前不同")
    after = parts("删行")
    if parts("重做删行") != after:
        raise ValueError("重做删除时 DOCX 部件不同")
    body = ET.fromstring(after.pop("word/document.xml"))
    before.pop("word/document.xml")
    if after != before:
        raise ValueError("删行改变了非正文部件")
    rows = body.findall("{*}body/{*}tbl/{*}tr")
    values = [["".join(t.text or "" for t in c.findall(".//{*}t"))
               for c in r.findall("{*}tc")] for r in rows]
    if values != [["项目", "金额"], ["配件", "80.50"], ["尾款", "200.00"]]:
        raise ValueError("删除后的明细或金额有误")
    if rows[0].find("{*}trPr/{*}tblHeader") is None:
        raise ValueError("删行丢失重复表头")
    md = (directory / "删除明细.md").read_text(encoding="utf-8")
    if "1,200.00" in md or not any("配件" in line and "80.50" in line for line in md.splitlines()):
        raise ValueError("删行后 Markdown 与剩余明细不一致")
    if extractor := shutil.which("pdftotext"):
        pages = ["".join(p.split()) for p in poppler_text(extractor, directory / "删除明细.pdf").split("\f") if p.strip()]
        if (len(pages) != 2 or "配件80.50" not in pages[0] or "1,200.00" in pages[0]
                or "签署人" in pages[0] or "签署人" not in pages[1]):
            raise ValueError("PDF 删行后明细或签字页位置有误")


def verify_recovered_word_row(directory, fixture):
    if (directory / "row-recovery.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("合同表格草稿恢复失败")
    if (directory / "采购合同.docx").read_bytes() != fixture.read_bytes():
        raise ValueError("恢复明细时覆盖了外部修订")
    with ZipFile(directory / "恢复明细.docx") as z:
        rows = ET.fromstring(z.read("word/document.xml")).findall("{*}body/{*}tbl/{*}tr")
        values = [["".join(t.text or "" for t in cell.findall(".//{*}t"))
                   for cell in row.findall("{*}tc")] for row in rows]
        if values != [["项目", "金额"], ["配件", "88.50"]]:
            raise ValueError("恢复的明细项、金额或行数有误")


def verify_numbered_clauses(path, expected):
    ns = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main"}
    with ZipFile(path) as z:
        body = ET.fromstring(z.read("word/document.xml")).find("w:body", ns)
        clauses = [p for p in body.findall("w:p", ns) if p.find("w:pPr/w:numPr", ns) is not None]
        texts = ["".join(t.text or "" for t in p.findall(".//w:t", ns)) for p in clauses]
        ids = {p.find("w:pPr/w:numPr/w:numId", ns).get(f"{{{ns['w']}}}val") for p in clauses}
        if ids != {"1001"} or texts != expected:
            raise ValueError(f"{path.name} 的条款内容或编号实例有误")


def verify_deleted_clause_files(directory):
    for name in ["删除原条款", "还原原条款", "重做删除"]:
        expected = ["验收 42 台", "核对数量"]
        if name == "还原原条款":
            expected.insert(0, "交付设备")
        verify_numbered_clauses(directory / f"{name}.docx", expected)
    markdown = (directory / "删条款.md").read_text(encoding="utf-8")
    if "交付设备" in markdown or "1. 验收 42 台" not in markdown or "2. 核对数量" not in markdown:
        raise ValueError("删除后的 Markdown 编号有误")
    if extractor := shutil.which("pdftotext"):
        pages = ["".join(p.split()) for p in poppler_text(extractor, directory / "删条款.pdf").split("\f") if p.strip()]
        if (len(pages) != 2 or "1.验收42台" not in pages[0] or "2.核对数量" not in pages[0]
                or "签署人" in pages[0] or "签署人" not in pages[1] or "交付设备" in "".join(pages)):
            raise ValueError("删除后 PDF 编号或签字页位置有误")


def verify_clause_files(directory):
    for stage, inserted in [("新增", True), ("撤销", False), ("重做", True)]:
        expected = ["交付设备", "验收 42 台", "核对数量"] if inserted else ["交付设备", "核对数量"]
        verify_numbered_clauses(directory / f"{stage}.docx", expected)
    markdown = (directory / "交付.md").read_text(encoding="utf-8")
    if "2. 验收 42 台" not in markdown or "3. 核对数量" not in markdown:
        raise ValueError("Markdown 未保留新增条款编号")
    if extractor := shutil.which("pdftotext"):
        pages = poppler_text(extractor, directory / "交付.pdf").split("\f")
        first = "".join(pages[0].split())
        if any(s not in first for s in ["1.交付设备", "2.验收42台", "3.核对数量"]) or "签署人" not in "".join(pages[1].split()):
            raise ValueError("PDF 条款编号或签字页位置有误")


def verify_created_filter_area(directory):
    import csv
    report = (directory / "column-filters.txt").read_text(encoding="utf-8")
    if report != "OK":
        raise ValueError(f"从选区建立筛选验收失败 · {report}")
    fixture = ROOT / "crates/core/tests/fixtures/quote.xlsx"
    with ZipFile(fixture) as archive:
        original = {n: archive.read(n) for n in archive.namelist()}
    for stage in ["建立区域", "撤销建立", "重做建立", "金额达标"]:
        with ZipFile(directory / f"{stage}.xlsx") as book:
            parts = {n: book.read(n) for n in book.namelist()}
        if stage == "撤销建立":
            if parts != original:
                raise ValueError("撤销建立区域后，工作簿内容未恢复原样")
            continue
        sheet = ET.fromstring(parts["xl/worksheets/sheet1.xml"])
        area = sheet.find("{*}autoFilter")
        main = ET.fromstring(parts["xl/workbook.xml"])
        names = main.findall(".//{*}definedName[@name='_xlnm._FilterDatabase']")
        print_area = main.find(".//{*}definedName[@name='_xlnm.Print_Area']")
        if (area is None or area.get("ref") != "A1:D3" or len(names) != 1
                or names[0].get("localSheetId") != "0" or names[0].get("hidden") != "1"
                or names[0].text != "'客户报价'!$A$1:$D$3" or print_area is None
                or print_area.text != "客户报价!$A$1:$D$4"):
            raise ValueError(f"{stage} 的筛选区域、工作表名称或打印区域有误")
        hidden = [row.get("r") for row in sheet.findall(".//{*}row[@hidden='1']")]
        criterion = area.find("{*}filterColumn[@colId='3']/{*}customFilters/{*}customFilter")
        if stage == "金额达标":
            if (hidden != ["2"] or criterion is None or criterion.get("operator") != "greaterThanOrEqual"
                    or criterion.get("val") != "180" or sheet.findtext(".//{*}c[@r='D3']/{*}v") != "180"):
                raise ValueError("新建区域上的公式金额筛选或边界行有误")
        elif hidden or len(area) or any(parts[n] != v for n, v in original.items()
                                       if n not in ("xl/workbook.xml", "xl/worksheets/sheet1.xml")):
            raise ValueError(f"{stage} 改动了无关内容或行显隐")
    with (directory / "报价交付.csv").open(encoding="utf-8", newline="") as f:
        rows = list(csv.reader(f))
    if [r[0] for r in rows] != ["项目", "实施", "培训", "合计"] or [float(r[3]) for r in rows[1:]] != [161, 180, 341]:
        raise ValueError("整表 CSV 缺少报价行或其金额")
    if extractor := shutil.which("pdftotext"):
        pdf = "".join(poppler_text(extractor, directory / "报价交付.pdf").split())
        if "实施" in pdf or any(text not in pdf for text in ["培训", "180", "合计", "341"]):
            raise ValueError("PDF 未按新建筛选区域排印可见报价和整表合计")


def verify_column_filters(directory, *, numeric=False):
    import csv
    report = (directory / "column-filters.txt").read_text(encoding="utf-8")
    if report != "OK":
        raise ValueError(f"多列筛选面板验收失败 · {report}")
    expected = [
        ("两列筛选", {1: "Open", 2: "East"}, [2], 7),
        ("清除地区", {1: "Open"}, [2, 3], 98),
        ("撤销清除", {1: "Open", 2: "East"}, [2], 7),
        ("清除状态", {2: "East"}, [2, 4, 6], 19),
        ("清除全部", {}, [2, 3, 4, 6], 110),
    ]
    comparisons = {}
    if numeric:
        east = {2: "East"}
        expected += [
            ("大于七", east, [6], 9),
            ("七至九", east, [2, 6], 16),
            ("改价重筛", east, [2], 7),
            ("撤销重筛", east, [2, 6], 13),
        ]
        interval = ("1", [("greaterThanOrEqual", "7"), ("lessThanOrEqual", "9")])
        comparisons = {"大于七": ("0", [("greaterThan", "7")]),
                       "七至九": interval, "改价重筛": interval, "撤销重筛": interval}
    for stage, criteria, visible, subtotal in expected:
        with ZipFile(directory / f"{stage}.xlsx") as book:
            sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        area = sheet.find("{*}autoFilter")
        cols = {int(n.get("colId")): n for n in area.findall("{*}filterColumn")}
        actual = {col: [v.get("val") for v in n.findall("{*}filters/{*}filter")]
                  for col, n in cols.items() if n.find("{*}filters") is not None}
        if actual != {col: [v] for col, v in criteria.items()} or area.get("ref") != "A1:D6":
            raise ValueError(f"{stage} 的标准 XLSX 筛选条件有误")
        custom = {k: (v.get("and", "0"), [(f.get("operator", "equal"), f.get("val")) for f in v])
                  for k, n in cols.items() if (v := n.find("{*}customFilters")) is not None}
        if custom != ({3: comparisons[stage]} if stage in comparisons else {}):
            raise ValueError(f"{stage} 的金额比较或区间边界有误")
        if (cols[2].get("showButton"), cols[2].get("hiddenButton")) != ("1", "0"):
            raise ValueError(f"{stage} 丢失地区列表头的按钮设置")
        if (area[-1].find("{*}sortCondition") is None
                or area[-1].find("{*}sortCondition").get("ref") != "A2:A6"):
            raise ValueError(f"{stage} 的排序记录或元素顺序有误")
        hidden = {int(r.get("r")) for r in sheet.findall(".//{*}row[@hidden='1']")}
        shown = [r for r in range(2, 7) if r not in hidden]
        def cell(addr):
            return sheet.find(f".//{{*}}c[@r='{addr}']")
        if (shown != visible or sum(int(cell(f"D{r}").findtext("{*}v")) for r in shown) != subtotal
                or cell("D8").findtext("{*}v") != str(subtotal)
                or cell("D8").findtext("{*}f") != "SUBTOTAL(109,D2:D6)"):
            raise ValueError(f"{stage} 的可见明细或小计有误")
    deliveries = [("两列交付", [2], "7", "9")]
    if numeric:
        deliveries.append(("金额交付", [2], "7", "6"))
    for stem, visible, subtotal, last_price in deliveries:
        with (directory / f"{stem}.csv").open(encoding="utf-8", newline="") as stream:
            rows = list(csv.reader(stream))
        if ([r[0] for r in rows[1:6]] != ["P01-Valve", "P02-West", "P03-Bolt", "P04-Manual", "P05-Sensor"]
                or rows[5][3] != last_price or rows[7][3] != subtotal):
            raise ValueError(f"{stem} CSV 未保留整表明细、当前金额或筛选小计")
        if extractor := shutil.which("pdftotext"):
            layout = poppler_text(extractor, directory / f"{stem}.pdf")
            if (any((rows[i-1][0] in layout) != (i in visible) for i in range(2, 7))
                    or not any("Visible subtotal" in line and line.split()[-1] == subtotal for line in layout.splitlines())):
                raise ValueError(f"{stem} PDF 打印的明细或可见小计有误")


def verify_uncached_quote(directory):
    import csv
    if (directory / "multi-criteria.txt").read_text(encoding="utf-8") != "OK":
        raise ValueError("回传报价窗口验收未通过")
    if (directory / "选区.txt").read_text(encoding="utf-8").splitlines() != ["31", "31", "107"]:
        raise ValueError("回传报价的可见选区值不符")
    with (directory / "回传.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
    if [rows[i][7] for i in (1, 3, 5)] != ["31", "31", "107"] or rows[1][4:7:2] != ["93", "3"]:
        raise ValueError("回传报价 CSV 均价、金额或项目数不符")
    if extractor := shutil.which("pdftotext"):
        layout = poppler_text(extractor, directory / "回传.pdf")
        for item, expected in [("Valve", "31"), ("Bolt", "31"), ("Sensor", "107")]:
            if not any(item in line.split() and line.split()[-1] == expected for line in layout.splitlines()):
                raise ValueError(f"回传报价 PDF 缺少 {item} 的均价 {expected}")


def verify_multi_criteria(directory, *, averages=False):
    import csv
    from math import isclose
    report = (directory / "multi-criteria.txt").read_text(encoding="utf-8")
    if report != "OK":
        raise ValueError(f"多条件公式栏验收失败 · {report}")
    for stage, amount, count in [("初始汇总", 97, 3), ("改价", 197, 3),
                                 ("变更状态", 200, 4), ("撤销状态", 197, 3)]:
        with ZipFile(directory / f"{stage}.xlsx") as book:
            sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
            shared = ET.fromstring(book.read("xl/sharedStrings.xml")).findall("{*}si")
            cells = {c.get("r"): c for c in sheet.findall(".//{*}c")}
            prices = [int(cells[f"D{i}"].findtext("{*}v")) for i in range(2, 7)
                      if worksheet_text(cells[f"C{i}"], shared) == "East"
                      and worksheet_text(cells[f"I{i}"], shared) == "Open"]
            if (sum(prices), len(prices)) != (amount, count):
                raise ValueError(f"{stage} 的明细不匹配")
            for addr, formula, expected in [
                ("E2", 'SUMIFS(D2:D6,C2:C6,"East",I2:I6,"Open")', amount),
                ("G2", 'COUNTIFS(C2:C6,"E*",I2:I6,"Open")', count),
            ]:
                if (cells[addr].findtext("{*}f"), cells[addr].findtext("{*}v")) != (formula, str(expected)):
                    raise ValueError(f"{stage} 的 {addr} 公式或缓存不匹配")
            if averages:
                east = [int(cells[f"D{i}"].findtext("{*}v")) for i in range(2, 7)
                        if worksheet_text(cells[f"C{i}"], shared) == "East"]
                for addr, expr, expected in [
                    ("H2", 'AVERAGEIFS(D2:D6,C2:C6,"East",I2:I6,"Open")', sum(prices) / len(prices)),
                    ("H4", 'AVERAGEIF(C2:C6,"East",D2)', sum(east) / len(east)),
                ]:
                    if (cells[addr].findtext("{*}f") != expr or cells[addr].get("t", "n") != "n"
                        or not isclose(float(cells[addr].findtext("{*}v")), expected, rel_tol=1e-14)):
                        raise ValueError(f"{stage} 的 {addr} 条件均价不匹配")
                missing = cells["H6"]
                if (missing.findtext("{*}f") != 'AVERAGEIFS(D2:D6,C2:C6,"North",I2:I6,"Open")'
                    or (missing.get("t"), missing.findtext("{*}v")) != ("e", "#DIV/0!")):
                    raise ValueError(f"{stage} 的无匹配均价未保存为 Excel 错误")
    with (directory / "交付.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
    if [rows[1][i] for i in (3, 4, 6)] != ["107", "200", "4"] or rows[3][8] != "Open":
        raise ValueError("CSV 与工作表版本不匹配")
    if averages and [rows[index][7] for index in (1, 3, 5)] != ["50", "50", "#DIV/0!"]:
        raise ValueError("CSV 条件均价或无匹配错误不符")
    if extractor := shutil.which("pdftotext"):
        layout = poppler_text(extractor, directory / "交付.pdf")
        if not any("Valve" in line and {"107", "200", "4"} <= set(line.split())
                   for line in layout.splitlines()) or "ManualOnly" in layout or "WestOnly" in layout:
            raise ValueError("PDF 的明细、条件汇总或隐藏行不匹配")
        if averages:
            for item, value in [("Valve", "50"), ("Bolt", "50"), ("Sensor", "#DIV/0!")]:
                if not any(item in line.split() and value in line.split() for line in layout.splitlines()):
                    raise ValueError(f"PDF 缺少 {item} 的条件均价 {value}")



def verify_conditional_files(directory):
    import csv
    for stage, amount, subtotal, grand in [("东区统计", "7", "100", "191"),
                                          ("改量后统计", "17", "110", "201"),
                                          ("撤销改量", "7", "100", "191")]:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            root = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            values = {addr: root.find(f".//{{*}}c[@r='{addr}']") for addr in ["D2","E2","G2","H7"]}
            if ([values[a].findtext("{*}v") for a in values] != [amount, subtotal, "4", grand]
                    or values["E2"].findtext("{*}f") != 'SUMIF(C2:C6,"East",D2:D6)'
                    or values["G2"].findtext("{*}f") != 'COUNTIF(C2:C6,"e*")'):
                raise ValueError(f"{stage} 的数量、地区汇总或合计错误")
    with (directory / "改量后统计.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
        if [rows[1][i] for i in (3,4,6)] != ["17","110","4"] or rows[6][7] != "201":
            raise ValueError("CSV 缺少当前订单数量或条件汇总")
    if extractor := shutil.which("pdftotext"):
        words = set(poppler_text(extractor, directory / "改量后统计.pdf").split())
        if not {"Valve","17","110","4","201"} <= words or words & {"WestOnly","ManualOnly"}:
            raise ValueError("PDF 的可见报价与地区统计错误")


def verify_delete_columns(directory):
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("桌面删列验收失败")
    verify_deleted_column_files(directory)


def verify_deleted_column_files(directory):
    import csv
    for stage, deleted in [("删除地区列", True), ("撤销删列", False), ("重做删列", True)]:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            workbook = ET.fromstring(package.read("xl/workbook.xml"))
            shared = ET.fromstring(package.read("xl/sharedStrings.xml")).findall("{*}si")
            field = sheet.find(".//{*}c[@r='C1']")
            field_name = worksheet_text(field, shared)
            amount, total = ("C", "G") if deleted else ("D", "H")
            filters = sheet.find("{*}autoFilter")
            criteria = filters.find("{*}filterColumn")
            area = workbook.findtext(".//{*}definedName[@name='_xlnm.Print_Area']")
            hidden = {int(r.get("r")) for r in sheet.findall(".//{*}row[@hidden='1']")}
            summary = sheet.find(f".//{{*}}c[@r='{total}7']")
            if (field_name != ("Qty" if deleted else "Region")
                    or filters.get("ref") != f"A1:{amount}6"
                    or (criteria is None) != deleted
                    or criteria is not None and criteria.get("colId") != "2"
                    or not area.endswith(f"$A$1:${total}$7") or hidden != {3, 5}
                    or summary.findtext("{*}f") != f"SUM({amount}2:{amount}6)"
                    or summary.findtext("{*}v") != "191"):
                raise ValueError(f"{stage} 的字段、筛选、隐藏行、打印区域或合计有误")
    with (directory / "删列后报价.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
    if rows[0][2] != "Qty" or rows[2][0] != "WestOnly" or rows[2][2] != "91" or rows[6][6] != "191":
        raise ValueError("删列后的 CSV 遗漏报价字段或隐藏记录")
    if extractor := shutil.which("pdftotext"):
        words = set(poppler_text(extractor, directory / "删列后报价.pdf").split())
        if not {"Valve", "Qty", "7", "191"} <= words or words & {"Region", "WestOnly", "ManualOnly"}:
            raise ValueError("删列后的 PDF 出现已删除字段、隐藏行或错误金额")


def verify_delete_rows(directory):
    import csv
    report = (directory / "grid.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"桌面删行验收失败 · {report}")
    for stage, deleted in [("删除明细", True), ("撤销删除", False), ("重做删除", True)]:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            summary = ET.fromstring(package.read("xl/worksheets/sheet3.xml"))
            shared = ET.fromstring(package.read("xl/sharedStrings.xml")).findall("{*}si")
            end = 5 if deleted else 6
            total = "116.5" if deleted else "204.5"
            subtotal = "67" if deleted else "155"
            first = summary.find(".//{*}c[@r='A1']")
            def detail(col, row, tag):
                return sheet.findtext(f".//{{*}}c[@r='{col}{row}']/{{*}}{tag}")
            if (worksheet_text(sheet.find(".//{*}c[@r='A2']"), shared) != ("Seal" if deleted else "Pump")
                    or sheet.find("{*}autoFilter").get("ref") != f"A1:E{end}"
                    or detail("D", end+2, "f") != f"SUM(D2:D{end})"
                    or detail("D", end+2, "v") != total or detail("D", end+3, "v") != subtotal
                    or first.findtext("{*}f") != ("'报价'!#REF!" if deleted else "'报价'!D2")
                    or first.findtext("{*}v") != ("#REF!" if deleted else "88")
                    or (first.get("t") == "e") != deleted
                    or summary.findtext(".//{*}c[@r='A2']/{*}v") != total):
                raise ValueError(f"{stage} 的明细、筛选范围或跨表公式不符")
    with (directory / "删除后明细.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
        if [r[0] for r in rows[1:5]] != ["Seal", "Clamp", "Service", "Freight"] or rows[6][3] != "116.5":
            raise ValueError("删除后的 CSV 品名或合计有误")
    if extractor := shutil.which("pdftotext"):
        words = set(poppler_text(extractor, directory / "删除后明细.pdf").split())
        if not {"Clamp","Service","Freight","116.5","67"} <= words or words & {"Pump","Seal"}:
            raise ValueError("删除后的 PDF 可见明细或合计有误")


def verify_insert_row(directory):
    import csv
    report = (directory / "grid.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"桌面插行验收失败 · {report}")
    for stage, moved, entry, total in [("空白明细", True, None, 191),
                                       ("撤销插行", False, "3", 191),
                                       ("新增报价", True, "6", 197)]:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            workbook = ET.fromstring(package.read("xl/workbook.xml"))
            row = 7 + int(moved)
            summary = sheet.find(f".//{{*}}c[@r='H{row}']")
            hidden = {int(r.get("r")) for r in sheet.findall(".//{*}row[@hidden='1']")}
            area = workbook.findtext(".//{*}definedName[@name='_xlnm.Print_Area']")
            if (summary is None or summary.findtext("{*}v") != str(total)
                    or summary.findtext("{*}f") != f"SUM(D2:D{row - 1})"
                    or sheet.findtext(".//{*}c[@r='D4']/{*}v") != entry
                    or sheet.find("{*}autoFilter").get("ref") != f"A1:D{row - 1}"
                    or not area.endswith(f"$A$1:$H${row}")
                    or hidden != {3, 5 + int(moved)}):
                raise ValueError(f"{stage} 的金额、范围或隐藏明细有误")
    with (directory / "新增报价.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
        if rows[3][3] != "6" or rows[7][7] != "197":
            raise ValueError("插行后的 CSV 金额或总计有误")
    if extractor := shutil.which("pdftotext"):
        words = poppler_text(extractor, directory / "新增报价.pdf").split()
        if "197" not in words or "WestOnly" in words:
            raise ValueError("插行后的 PDF 金额或可见行有误")


def verify_formula_sort(directory):
    import csv
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("桌面公式排序验收失败")
    prices = {"Pump": 88, "Seal": 49.5, "Clamp": 22, "Service": 45, "Freight": None}
    asc = ["Clamp", "Seal", "Service", "Pump", "Freight"]
    desc = ["Pump", "Seal", "Service", "Clamp", "Freight"]
    original = ["Pump", "Seal", "Clamp", "Service", "Freight"]
    for stage, items in [("公式升序", asc), ("撤销公式排序", original),
                         ("重做公式排序", asc), ("公式降序", desc)]:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            summary = ET.fromstring(package.read("xl/worksheets/sheet3.xml"))
            shared = ET.fromstring(package.read("xl/sharedStrings.xml")).findall("{*}si")
            for row, name in enumerate(items, 2):
                label = sheet.find(f".//{{*}}c[@r='A{row}']")
                if worksheet_text(label, shared) != name:
                    raise ValueError(f"{stage} 中第 {row} 行的品名有误")
                cell = f".//{{*}}c[@r='D{row}']"
                expr = sheet.findtext(cell + "/{*}f")
                expected = f"ROUND($B{row}*C{row}*($H$1+'Rates Q''4'!B$2),2)"
                cached = sheet.findtext(cell + "/{*}v")
                if (expr != (expected if name in ("Pump", "Seal", "Clamp") else None)
                        or (float(cached) if cached else None) != prices[name]):
                    raise ValueError(f"{stage} 中 D{row} 的类型、表达式或缓存有误")
            if (sheet.find(".//{*}row[@r='3']").get("hidden") != "1"
                or float(sheet.findtext(".//{*}c[@r='D9']/{*}v")) != 155
                or float(summary.findtext(".//{*}c[@r='A1']/{*}v")) != prices[items[0]]
                or float(summary.findtext(".//{*}c[@r='A2']/{*}v")) != 204.5):
                raise ValueError(f"{stage} 的隐藏行、小计或跨表汇总有误")
    for stem, items in [("升序明细", asc), ("降序明细", desc)]:
        with (directory / f"{stem}.csv").open(encoding="utf-8", newline="") as stream:
            rows = list(csv.reader(stream))[1:6]
            if [(r[0], float(r[3]) if r[3] else None) for r in rows] != [(n, prices[n]) for n in items]:
                raise ValueError(f"{stem} 的 CSV 品名或金额有误")
        if extractor := shutil.which("pdftotext"):
            text = poppler_text(extractor, directory / f"{stem}.pdf")
            offsets = [text.find(n) for n in items if n != "Seal"]
            if min(offsets) < 0 or offsets != sorted(offsets) or "Seal" in text:
                raise ValueError(f"{stem} 的 PDF 行序或隐藏状态有误")


def verify_quote_preview(work, activate):
    fixture = ROOT / "crates/core/tests/fixtures/lookup-cancel.xlsx"
    original = office_acceptance.digest(fixture)
    directory = work / "报价排印重试"
    activate("--verify-quote-preview", directory, fixture)
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("未能在排印期间关闭、改价并重新导出")
    if any(office_acceptance.digest(p) != original for p in (fixture, directory / "键盘报价.xlsx")):
        raise ValueError("重开预览后报价原件发生变化")
    pdf = directory / "重试报价.pdf"
    count = int((directory / "预览页数.txt").read_text(encoding="utf-8"))
    if count < 1 or not pdf.read_bytes().startswith(b"%PDF-"):
        raise ValueError("预览或 PDF 缺少页面")
    extractor = shutil.which("pdftotext")
    if extractor:
        pages = ET.fromstring(poppler_text(extractor, pdf, bbox=True)).findall(".//{*}page")
        if len(pages) != count:
            raise ValueError("实际页数与预览不符")
        expected = ["K00003"] + [f"Missing{i}*" for i in range(3, 258)]
        codes = []
        for page in pages:
            # The source leaves column B empty between the product and price.
            left, right = [], []
            for word in page.findall(".//{*}word"):
                column = left if float(word.get("xMin")) < 120 else right
                column.append(word.text or "")
            products = "".join(left)
            items = re.findall(r"K\d{5}|Missing\d+\*", products)
            prices = ["3" if item == "K00003" else "待询价" for item in items]
            if not items or "".join(items) != products or "".join(prices) != "".join(right):
                raise ValueError("重开后的 PDF 产品明细与价格不符")
            codes.extend(items)
        if codes != expected:
            raise ValueError("重开后的 PDF 缺少改价结果或明细行")
    return {"previewPages": count, "pdfSha256": office_acceptance.digest(pdf),
            "sourceSha256": original, "pdfTextChecked": bool(extractor)}


def verify_product_rows(extractor, pdf, count, row_count, digits, *, single_line):
    pages = ET.fromstring(poppler_text(extractor, pdf, bbox=True)).findall(".//{*}page")
    expected_row = 1
    for page in pages:
        codes, prices = [], []
        for word in page.findall(".//{*}word"):
            (prices if float(word.get("xMin")) > 195 else codes).append(word.text or "")
        rows = range(expected_row, expected_row + len(prices))
        expected = [f"ASSEMBLY-0123456789-{row:0{digits}}" for row in rows]
        if (prices != [str(n) for n in rows] or "".join(codes) != "".join(expected)
                or (single_line and codes != expected)):
            raise ValueError("PDF 页内的商品编码、断行或金额有误")
        expected_row += len(prices)
    if expected_row != row_count + 1 or len(pages) != count:
        raise ValueError("交付件的行数或页数与预览不符")


def verify_large_sheet(work, activate):
    fixture = ROOT.parent / "docs/验收数据/0.1.104-五千行报价.xlsx"
    directory = work / "长表排印"
    activate("--verify-worksheet-layout", directory, fixture)
    if ((directory / "grid.txt").read_text(encoding="utf-8") != "OK\n" or
            office_acceptance.digest(directory / "键盘报价.xlsx") != office_acceptance.digest(fixture)):
        raise ValueError("长表预览或原件校验失败")
    counts = []
    extractor = shutil.which("pdftotext")
    for stem, count_file, single_line in (("重试报价", "预览页数", True), ("换行报价", "换行页数", False)):
        count = int((directory / f"{count_file}.txt").read_text(encoding="utf-8"))
        pdf = directory / f"{stem}.pdf"
        if count < 1 or not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError("缺少长表交付件")
        if extractor:
            verify_product_rows(extractor, pdf, count, 5000, 5, single_line=single_line)
        counts.append(count)
    if counts[1] <= counts[0]:
        raise ValueError("长表页数未随换行而更新")
    first = (counts[1] + 1) // 2
    last = min(first + 1, counts[1])
    selected = directory / "中段报价.pdf"
    if (int((directory / "节选页数.txt").read_text(encoding="utf-8")) != last - first + 1
            or not selected.read_bytes().startswith(b"%PDF-")):
        raise ValueError("长表中段节选的页数不符")
    if extractor:
        reference = run(extractor, "-enc", "UTF-8", "-bbox", "-f", str(first), "-l", str(last),
                        directory / "换行报价.pdf", "-", capture=True, encoding="utf-8")
        if page_words(reference) != page_words(poppler_text(extractor, selected, bbox=True)):
            raise ValueError("长表中段节选的编码、金额或位置不符")
    return {"fileLayoutPages": counts[0], "wrappedPages": counts[1],
            "selectedRange": [first, last], "pdfTextChecked": bool(extractor)}


def verify_worksheet_layout(work, activate, *, wrap_override=False):
    counts = {}
    extractor = shutil.which("pdftotext")
    for mode, name in (("off", "quote-wrap.xlsx"), ("on", "quote-wrap-on.xlsx")):
        fixture = ROOT / "crates/core/tests/fixtures" / name
        directory = work / f"表格换行-{mode}"
        digest = office_acceptance.digest(fixture)
        activate("--verify-worksheet-layout", directory, fixture)
        pdf = directory / "重试报价.pdf"
        count = int((directory / "预览页数.txt").read_text(encoding="utf-8"))
        if ((directory / "grid.txt").read_text(encoding="utf-8") != "OK\n" or count < 1
                or office_acceptance.digest(directory / "键盘报价.xlsx") != digest
                or not pdf.read_bytes().startswith(b"%PDF-")):
            raise ValueError("工作表预览交付错误")
        counts[mode] = count
        if extractor:
            verify_product_rows(extractor, pdf, count, 60, 3, single_line=mode == "off")
    if counts["off"] >= counts["on"]:
        raise ValueError("窄列换行设置未反映在预览页数中")
    report = {"pages": counts, "pdfTextChecked": bool(extractor)}
    if wrap_override:
        reference = work / "表格换行-on" / "重试报价.pdf"
        for mode in ("off", "on"):
            directory = work / f"表格换行-{mode}"
            default = (directory / "重试报价-范围.txt").read_text(encoding="utf-8")
            wrapped = (directory / "换行报价-范围.txt").read_text(encoding="utf-8")
            if (("60 个单元格的文字被裁切（A1:A60）" in default) != (mode == "off")
                    or "被裁切" in wrapped
                    or int((directory / "换行页数.txt").read_text(encoding="utf-8")) != counts["on"]):
                raise ValueError("预览的裁切位置或临时换行后的页数有误")
            check_wrapped_pdf(reference, directory / "换行报价.pdf")
        report["overridePages"] = counts["on"]
    return report


def page_words(bbox):
    pages = ET.fromstring(bbox).findall(".//{*}page")
    return [[(w.text, w.attrib) for w in page.findall(".//{*}word")] for page in pages]


def check_wrapped_pdf(reference, delivery):
    if not delivery.read_bytes().startswith(b"%PDF-"):
        raise ValueError("临时换行交付件缺少 PDF")
    extractor = shutil.which("pdftotext")
    if extractor:
        if page_words(poppler_text(extractor, reference, bbox=True)) != page_words(poppler_text(extractor, delivery, bbox=True)):
            raise ValueError("临时换行交付件的文字位置与工作簿开启换行的参照不同")


def verify_csv_cancellation(work, activate):
    import csv
    fixture = ROOT / "crates/core/tests/fixtures/lookup-cancel.xlsx"
    original = office_acceptance.digest(fixture)
    directory = work / "查价取消与重试"
    activate("--verify-csv-cancel", directory, fixture)
    if (directory / "grid.txt").read_text(encoding="utf-8") != "OK\n":
        raise ValueError("窗口未能完成取消和同路径重试")
    if (directory / "取消.txt").read_text(encoding="utf-8") != "CSV 导出已取消":
        raise ValueError("窗口未确认取消")
    output = directory / "查价.csv"
    status = (directory / "重试.txt").read_text(encoding="utf-8")
    if not status.startswith("已导出 ") or not output.samefile(status.removeprefix("已导出 ")):
        raise ValueError("重试的交付路径有误")
    if any(office_acceptance.digest(path) != original for path in (fixture, directory / "键盘报价.xlsx")):
        raise ValueError("取消或重试后报价原件发生变化")
    with output.open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
    expected = [["", "", ""], ["K00002", "", "2"]]
    expected.extend([f"Missing{i}*", "", "待询价"] for i in range(3, 258))
    if rows != expected:
        raise ValueError("重试导出的明细缺行、行序有误或未使用当前编辑值")
    return {"sourceSha256": original, "csvSha256": office_acceptance.digest(output), "rows": len(rows)}


def verify_missing_quotes(directory):
    import csv
    expected_formulas = ('_xlfn.IFNA(VLOOKUP("新增",$A$2:$C$3,3,FALSE),"待询价")',
                         '_xlfn.IFNA(VLOOKUP(A2,$A$2:$C$3,4,FALSE),"待询价")')
    for stage, price, kind in (("等待询价", "待询价", "str"), ("补入价格", "60", "n"), ("零元报价", "0", "n")):
        with ZipFile(directory / f"{stage}.xlsx") as package:
            root = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            for col, formula, value, typ in zip(("H", "I"), expected_formulas, (price, "#REF!"), (kind, "e"), strict=True):
                cell = root.find(f".//{{*}}c[@r='{col}2']")
                if cell is None or (cell.findtext("{*}f"), cell.findtext("{*}v"), cell.get("t", "n")) != (formula, value, typ):
                    raise ValueError(f"{stage} 的 {col}2 公式、类型或缓存有误")
        with (directory / f"{stage}.csv").open(encoding="utf-8", newline="") as stream:
            if list(csv.reader(stream))[1][7:9] != [price, "#REF!"]:
                raise ValueError(f"{stage} 的 CSV 缺少查价结果或引用错误")
        pdf = directory / f"{stage}.pdf"
        if not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError(f"{stage} 缺少 PDF")
        if extractor := shutil.which("pdftotext"):
            rows = poppler_text(extractor, pdf).splitlines()
            if not any(line.split()[-2:] == [price, "#REF!"] for line in rows if "实施" in line):
                raise ValueError(f"{stage} 的 PDF 实施行查价结果有误")


def verify_formula_outputs(directory, aggregates=False, directed_rounding=False, counts=False, lookups=False):
    import csv
    report = (directory / "grid.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"公式栏验收失败 · {report.strip()}")
    fixture = ROOT / "crates/core/tests/fixtures/quote.xlsx"
    with ZipFile(fixture) as source:
        charts = {p: source.read(p) for p in source.namelist() if p.startswith("xl/charts/")}
    stages = ["折后报价", "撤销折扣", "附加费用"]
    if aggregates:
        stages.append("统计复核")
    if directed_rounding:
        stages.append("整箱费用")
        with (directory / "整箱费用.csv").open(encoding="utf-8", newline="") as stream:
            if list(csv.reader(stream))[1][4] != "34.69":
                raise ValueError("整箱费用的 CSV 结果有误")
        pdf = directory / "整箱费用.pdf"
        if not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError("整箱费用未导出 PDF")
        if extractor := shutil.which("pdftotext"):
            if "34.69" not in poppler_text(extractor, pdf):
                raise ValueError("整箱费用 PDF 缺少 34.69")
    if counts:
        stages.append("报价填写统计")
        with (directory / "报价填写统计.csv").open(encoding="utf-8", newline="") as stream:
            if list(csv.reader(stream))[1][4:6] != ["4", "6"]:
                raise ValueError("报价 CSV 的数值项和已填项计数有误")
        pdf = directory / "报价填写统计.pdf"
        if not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError("填写统计未导出 PDF")
        if extractor := shutil.which("pdftotext"):
            rows = poppler_text(extractor, pdf).splitlines()
            if not any(line.split()[-2:] == ["4", "6"] for line in rows if "实施" in line):
                raise ValueError("报价 PDF 缺少实施行的两项计数")
    if lookups:
        with ZipFile(directory / "查价明细.xlsx") as package:
            root = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
            expected = {"F2": ("VLOOKUP(A2,$A$2:$C$3,3,FALSE)", "80.5"),
                        "G2": ("VLOOKUP(B2,$B$2:$C$3,2)", "80.5"),
                        "H2": ("VLOOKUP(A2,$A$2:$C$3,1,FALSE)", "实施")}
            for address, pair in expected.items():
                cell = root.find(f".//{{*}}c[@r='{address}']")
                if cell is None or (cell.findtext("{*}f"), cell.findtext("{*}v")) != pair:
                    raise ValueError(f"查价明细公式或保存结果有误 · {address}")
                if address == "H2" and cell.get("t") != "str":
                    raise ValueError("查价明细的项目名称未保存为文本")
            if any(package.read(p) != data for p, data in charts.items()):
                raise ValueError("查价明细中的原始图表发生变化")
        with (directory / "查价明细.csv").open(encoding="utf-8", newline="") as stream:
            if list(csv.reader(stream))[1][5:8] != ["80.5", "80.5", "实施"]:
                raise ValueError("报价 CSV 的查价结果有误")
        if extractor := shutil.which("pdftotext"):
            if not any(row.split()[-3:] == ["80.5", "80.5", "实施"] for row in poppler_text(extractor, directory / "查价明细.pdf").splitlines()):
                raise ValueError("报价 PDF 的查价结果有误")
    for stage in stages:
        with ZipFile(directory / f"{stage}.xlsx") as package:
            def cells(index):
                root = ET.fromstring(package.read(f"xl/worksheets/sheet{index}.xml"))
                return {c.attrib["r"]: (c.findtext("{*}f"), float(c.findtext("{*}v", "nan")) if c.find("{*}f") is not None else None)
                        for c in root.iterfind(".//{*}sheetData/{*}row/{*}c")}
            detail, summary = cells(1), cells(2)
            subtotal, total = (161, 341) if stage == "撤销折扣" else (144.9, 324.9)
            expression = "B2*$C$2" if stage == "撤销折扣" else "ROUND(B2*C2*90%,2)"
            extra = {"附加费用": ("D4+5", 329.9), "统计复核": ("AVERAGE(MIN(D2:D3),MAX(D2:D3))", 162.45),
                     "整箱费用": ("ROUNDDOWN(ROUNDUP(D4/12,0)*1.239,2)", 34.69),
                     "报价填写统计": ("COUNT(A2:C3)", 4)}
            if (detail.get("D2") != (expression, subtotal) or detail.get("D4") != ("SUM(D2:D3)", total)
                or summary.get("B1") != ("'客户报价'!D4", total)
                or (stage == "报价填写统计" and detail.get("F2") != ("COUNTA(A2:C3)", 6))
                or detail.get("E2") != extra.get(stage)
                or any(package.read(p) != data for p, data in charts.items())):
                raise ValueError(f"{stage} 的公式、缓存或图表有误")
    with (directory / "折后明细.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.reader(stream))
    if rows[1][3:5] != ["144.9", "329.9"] or rows[3][3] != "324.9":
        raise ValueError("报价 CSV 金额不匹配")
    pdf = directory / "折后明细.pdf"
    if not pdf.read_bytes().startswith(b"%PDF-"):
        raise ValueError("缺少报价 PDF")
    if extractor := shutil.which("pdftotext"):
        text = poppler_text(extractor, pdf)
        if any(value not in text for value in ("144.9", "324.9", "329.9")):
            raise ValueError("报价 PDF 金额不匹配")


def verify_grid_outputs(directory):
    report = (directory / "grid.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"原生网格验收失败 · {report.strip()}")
    if (directory / "复制的值.tsv").read_bytes() != b"7\t80.5\t563.5\r\n3\t60\t180":
        raise ValueError("剪贴板区域行列或公式的值不匹配")

    source = dict(B2=7, C2=80.5, D2=563.5, B3=3, C3=60, D3=180, D4=743.5)
    formulas = dict(D2="B2*$C$2", D3="B3*$C$3", D4="SUM(D2:D3)")
    destination = dict(E2=7, F2=80.5, G2=563.5, E3=3, F3=60, G3=180)
    for stage in ("区域粘贴", "整块撤销", "整块重做", "拒绝部分覆盖", "键盘报价"):
        with ZipFile(directory / f"{stage}.xlsx") as package:
            sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
        cells = {c.attrib["r"]: c for c in sheet.iterfind(".//{*}sheetData/{*}row/{*}c")}
        for addr, expected in (source | destination).items():
            cell = cells.get(addr)
            if addr in destination and stage == "整块撤销":
                if cell is not None and (cell.get("t", "n") != "n" or
                                         any(cell.find("{*}" + tag) is not None for tag in ("v", "f", "is"))):
                    raise ValueError(f"{stage} 后 {addr} 应为空白")
                continue
            if (cell is None or cell.get("t", "n") != "n" or cell.findtext("{*}f") != formulas.get(addr)
                or float(cell.findtext("{*}v", "nan")) != expected):
                raise ValueError(f"{stage} 后 {addr} 的数值、类型或公式不符")


def verify_text_views(directory):
    result = (directory / "composition.txt").read_text(encoding="utf-8")
    if result != "OK\n":
        raise ValueError(f"TXT 和只读原文的窗口验收失败：{result.strip()}")
    if (directory / "source.jsonl").read_bytes() != b"# **literal**":
        raise ValueError("只读原文的内容已改变")


def verify_composition(directory):
    report = (directory / "composition.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"中文输入验收失败 · {report.strip()}")
    source = directory / "中文输入.md"
    checkpoint = json.loads((directory / "组合时的草稿.json").read_bytes())
    if (source.read_bytes() != "x前📄报价｜尾".encode()
        or checkpoint["text"] != "x前📄旧值｜尾"
        or not Path(checkpoint["document"]["path"]).samefile(source)):
        raise ValueError("组合输入的原件或确认前的草稿不匹配")


def read_composition_text(path):
    if path.suffix == ".md":
        return path.read_text(encoding="utf-8")
    with ZipFile(path) as package:
        if path.suffix == ".docx":
            body = ET.fromstring(package.read("word/document.xml")).find("{*}body")
            paragraphs = ["".join(t.text or "" for t in p.iterfind(".//{*}t"))
                          for p in body.findall("{*}p")]
            if paragraphs[1:] != ["相邻条款保留。"]:
                raise ValueError(f"{path.name} 的相邻条款有变化")
            return paragraphs[0]
        sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
        cells = {c.attrib["r"]: c for c in sheet.iterfind(".//{*}sheetData/{*}row/{*}c")}
        if (cells["B2"].findtext("{*}v") != "2" or cells["C2"].findtext("{*}v") != "80.5"
            or cells["D2"].findtext("{*}f") != "B2*$C$2"
            or float(cells["D2"].findtext("{*}v")) != 161):
            raise ValueError(f"{path.name} 的数量、单价或小计公式有变化")
        cell = cells["A2"]
        if cell.get("t") == "s":
            strings = ET.fromstring(package.read("xl/sharedStrings.xml")).findall("{*}si")
            value = strings[int(cell.findtext("{*}v"))]
        elif cell.get("t") == "inlineStr":
            value = cell.find("{*}is")
        else:
            raise ValueError(f"{path.name} 的 A2 并非文本单元格")
        return "".join(t.text or "" for t in value.iterfind(".//{*}t"))


def verify_composition_stages(directory, extension):
    report = (directory / "composition.txt").read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"中文输入验收失败 · {report.strip()}")
    before, after = "x前📄旧值｜尾", "x前📄报价｜尾"
    for stage, expected in (("编辑之前", before[1:]), ("草稿恢复", before), ("组合时保存", before),
                            ("确认后保存", after), ("撤销后保存", before), ("最终保存", after),
                            ("中文输入", after)):
        path = directory / f"{stage}.{extension}"
        if read_composition_text(path) != expected:
            raise ValueError(f"{path.name} 中的已确认正文不匹配")


def verify_markdown_style(directory):
    if ((directory / "组合格式.md").read_bytes() != "x***前📄报价***｜尾".encode()
        or (directory / "取消格式.md").read_bytes() != "x前📄报价｜尾".encode()):
        raise ValueError("Markdown 嵌套格式或取消格式后的原文不符")
    with ZipFile(directory / "组合格式.docx") as package:
        body = ET.fromstring(package.read("word/document.xml")).find("{*}body")
    ns = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    runs = []
    for run in body.iterfind(".//{*}r"):
        text = "".join(t.text or "" for t in run.findall("{*}t"))
        if text:
            marks = [run.find("{*}rPr/{*}" + name) for name in ("b", "i")]
            styles = tuple(m is not None and m.get(ns + "val") not in ("0", "false", "off") for m in marks)
            runs.extend((ch, styles) for ch in text)
    expected = [(c, (False, False)) for c in "x"] + [(c, (True, True)) for c in "前📄报价"] + [
        (c, (False, False)) for c in "｜尾"]
    if runs != expected:
        raise ValueError("导出 Word 中正文的粗体、斜体或范围不符")


def verify_markdown_links(directory):
    label = "前📄报价"
    local = "附件/报价 A(2).md#核价-1"
    web = "https://example.org/quote?a=1&b=2"
    for name, raw, target in (("相对链接", local, local), ("更新链接", web.replace("&", "&amp;"), web)):
        if (directory / f"{name}.md").read_text(encoding="utf-8") != f"x[**{label}**](<{raw}>)｜尾":
            raise ValueError(f"{name}的 Markdown 源码不符")
        with ZipFile(directory / f"{name}.docx") as package:
            body = ET.fromstring(package.read("word/document.xml"))
            rels = ET.fromstring(package.read("word/_rels/document.xml.rels"))
        links = body.findall(".//{*}hyperlink")
        if len(links) != 1 or "".join(t.text or "" for t in links[0].iterfind(".//{*}t")) != label:
            raise ValueError(f"{name}的 Word 链接数量或文字不符")
        if any(run.find("{*}rPr/{*}b") is None for run in links[0].findall("{*}r")):
            raise ValueError(f"{name}的链接缺少粗体")
        rid = links[0].get("{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id")
        addresses = [r.get("Target") for r in rels if r.get("Id") == rid and
                     r.get("Type", "").endswith("/hyperlink") and r.get("TargetMode") == "External"]
        if len(addresses) != 1 or unquote(addresses[0]) != target:
            raise ValueError(f"{name}的 Word 链接目标不符：{addresses}")
        if name == "相对链接" and not (directory / unquote(urlsplit(addresses[0]).path)).is_file():
            raise ValueError("Word 相对链接无法定位同目录中的附件")
    if (directory / "移除链接.md").read_text(encoding="utf-8") != f"x**{label}**｜尾":
        raise ValueError("移除链接后原文与粗体不符")


def verify_word_find(directory):
    main = "word/document.xml"
    with ZipFile(directory / "查找原件.docx") as package:
        original = {name: package.read(name) for name in package.namelist()}
    for stage, bulk in (("单处替换", False), ("全部替换", True), ("撤销全部", False),
                        ("重做全部", True), ("查找合同", True)):
        with ZipFile(directory / (stage + ".docx")) as package:
            if (set(package.namelist()) != set(original)
                or any(package.read(name) != data for name, data in original.items() if name != main)):
                raise ValueError(f"{stage} 修改了正文以外的部件")
            actual = ET.fromstring(package.read(main))
        expected = ET.fromstring(original[main])
        paragraphs = expected.findall(".//{*}p")
        runs = paragraphs[0].findall("{*}r")
        if (len(paragraphs) != 56 or len(runs) != 3 or runs[1].find("{*}rPr/{*}b") is None
            or paragraphs[3].find("{*}hyperlink") is None):
            raise ValueError("Word 查找样本的格式或受保护链接不匹配")
        def text_of(element):
            return element.find(".//{*}t")
        text_of(runs[1]).text = "乙📄"
        text_of(runs[2]).text = "与乙📄" if bulk else "与甲方"
        text_of(paragraphs[2]).text = "乙📄" if bulk else "甲方"
        text_of(paragraphs[4]).text = "相邻条款。乙📄线索" if bulk else "相邻条款。甲方线索"
        text_of(paragraphs[-1]).text = "签署乙📄。" if bulk else "签署甲方。"
        if ET.tostring(actual) != ET.tostring(expected):
            raise ValueError(f"{stage} 的正文、表格、文字格式或受保护链接不符")


def verify_word_pagination(directory):
    ns = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    main = "word/document.xml"
    with ZipFile(directory / "分页原件.docx") as package:
        original = {name: package.read(name) for name in package.namelist()}
    expected = ET.fromstring(original[main])
    heading = list(expected.iter(ns + "p"))[1]
    props = ET.Element(ns + "pPr")
    ET.SubElement(props, ns + "pStyle", {ns + "val": "ContractHeading"})
    heading.insert(0, props)
    for name in ("分页保存", "分页恢复", "分页合同"):
        with ZipFile(directory / (name + ".docx")) as package:
            if (set(package.namelist()) != set(original) or
                any(package.read(k) != v for k, v in original.items() if k != main) or
                ET.tostring(ET.fromstring(package.read(main))) != ET.tostring(expected)):
                raise ValueError(f"{name} 的正文或附属部件不符")

    later = ["项目A项目B项目C项目D", "付款一付款二付款三签收A签收B", "签收C签收D", "附件封面",
             "Annex01Annex02Annex03Annex04Annex05", "Annex06Annex07Annex08Annex09Annex10",
             "Annex11Annex12附件结束", "正文一正文二正文三正文四页末签章", "新页条款"]
    for name in ("分页初稿", "分页定稿", "分页预览", "分页交付"):
        path = directory / (name + ".pdf")
        if not path.read_bytes().startswith(b"%PDF-"):
            raise ValueError(f"{name} 缺少 PDF")
        if extractor := shutil.which("pdftotext"):
            text = poppler_text(extractor, path)
            pages = ["".join(p.split()) for p in text.removesuffix("\f").split("\f")]
            cover, terms = "Cover1Cover2Cover3Cover4", "验收明细数量核验签署日期"
            first = [cover + "合同条款", terms] if name == "分页初稿" else [cover, "合同条款" + terms]
            if pages != first + later:
                raise ValueError(f"{name} 页序、签署条款或长段内容不符：{pages}")


def verify_word_styles(directory):
    ns = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    main = "word/document.xml"
    with ZipFile(directory / "对齐保存.docx") as package:
        original = {name: package.read(name) for name in package.namelist()}
    expected = ET.fromstring(original[main])
    paragraphs = list(expected.iter(ns + "p"))
    for index, style in ((1, "Heading1"), (5, "Normal")):
        props = paragraphs[index].find(ns + "pPr")
        props.insert(0, ET.Element(ns + "pStyle", {ns + "val": style}))
    for name in ("样式保存", "样式恢复", "样式合同"):
        with ZipFile(directory / (name + ".docx")) as package:
            if (set(package.namelist()) != set(original) or
                any(package.read(k) != v for k, v in original.items() if k != main) or
                ET.tostring(ET.fromstring(package.read(main))) != ET.tostring(expected)):
                raise ValueError(f"{name} 的段落样式、直接格式或附属部件发生意外变化")
        if reader := shutil.which("pandoc"):
            ast = json.loads(run(reader, "-f", "docx", "-t", "json", directory / (name + ".docx"), capture=True))
            headings = [(b["c"][0], b["c"][2]) for b in ast["blocks"] if b["t"] == "Header"]
            if headings != [(1, [{"t": "Strong", "c": [{"t": "Str", "c": "CenterTitle"}]}])]:
                raise ValueError(f"{name} 的一级标题或直接加粗格式与预期不符")
    for name in ("样式预览", "样式交付"):
        pdf = directory / (name + ".pdf")
        if not pdf.read_bytes().startswith(b"%PDF-"):
            raise ValueError(f"{name} 缺少 PDF")
        if extractor := shutil.which("pdftohtml"):
            tree = ET.fromstring(run(extractor, "-xml", "-i", "-stdout", "-zoom", "1", pdf, capture=True))
            fonts = {f.get("id"): float(f.get("size")) for f in tree.iter("fontspec")}
            title = next(t for t in tree.iter("text") if "".join(t.itertext()).strip() == "CenterTitle")
            if abs(fonts[title.get("font")] - 20) > 1:
                raise ValueError(f"{name} 标题没有应用一级标题的 20 磅字号")


def verify_word_alignment(directory, *, justify=False, range_edges=False):
    ns = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    main = "word/document.xml"
    with ZipFile(directory / "对齐原件.docx") as package:
        original = {name: package.read(name) for name in package.namelist()}
    expected = ET.fromstring(original[main])
    paragraphs = expected.findall(".//" + ns + "p")
    changes = [(1, "center"), (2, "right"), (5, "right")]
    if justify:
        changes.extend(((7, "both"), (10, "both")))
    for index, value in changes:
        props = paragraphs[index].find(ns + "pPr")
        ET.SubElement(props, ns + "jc", {ns + "val": value})
    paragraphs[1].find(".//" + ns + "t").text = "CenterTitle"
    for name in ("对齐保存", "对齐恢复", "对齐合同"):
        with ZipFile(directory / (name + ".docx")) as package:
            if (set(package.namelist()) != set(original) or
                any(package.read(k) != v for k, v in original.items() if k != main) or
                ET.tostring(ET.fromstring(package.read(main))) != ET.tostring(expected)):
                raise ValueError(f"{name} 的对齐属性、文字、样式或附属部件不符")
    if platform.system() == "Darwin":
        x = [float((directory / f"input-{name}.txt").read_text()) for name in ("left", "center", "right")]
        if not (x[1] - x[0] > 20 and abs((x[1] - x[0]) - (x[2] - x[1])) < 2):
            raise ValueError(f"编辑器段首输入坐标与对齐方式不符：{x}")
        if justify:
            for name, index in (("body", 7), ("cell", 10)):
                positions = json.loads((directory / f"justify-{name}.json").read_bytes())
                source = "".join(t.text or "" for t in paragraphs[index].iter(ns + "t"))
                if len(positions) != len(source.encode("utf-16-le")) // 2 + 1:
                    raise ValueError(f"{name} 的段落光标坐标不完整")
                rows = {}
                for x, y in positions:
                    rows.setdefault(y, []).append(x)
                starts = [min(row) for row in rows.values()]
                ends = [max(row) for row in rows.values()]
                if range_edges:
                    ends = json.loads((directory / f"justify-{name}-edges.json").read_bytes())
                    if len(ends) != len(starts) or any(x <= start for start, x in zip(starts, ends)):
                        raise ValueError(f"{name} 的输入法选区边界不完整")
                if (len(starts) < 3 or max(starts) - min(starts) > 1 or
                    max(ends[:-1]) - min(ends[:-1]) > 2 or ends[-1] >= min(ends[:-1]) - 12):
                    raise ValueError(f"{name} 的折行或末行坐标不符：{ends}")
    sect = expected.find(".//" + ns + "sectPr")
    width = int(sect.find(ns + "pgSz").get(ns + "w")) / 20
    margins = sect.find(ns + "pgMar")
    left = int(margins.get(ns + "left")) / 20
    right = width - int(margins.get(ns + "right")) / 20
    cell = int(expected.find(".//" + ns + "gridCol").get(ns + "w")) / 20
    for name in ("对齐预览", "对齐交付"):
        path = directory / (name + ".pdf")
        if not path.read_bytes().startswith(b"%PDF-"):
            raise ValueError(f"{name} 缺少 PDF")
        if extractor := shutil.which("pdftotext"):
            bbox = ET.fromstring(poppler_text(extractor, path, bbox=True))
            words = {w.text: (float(w.get("xMin")), float(w.get("xMax")))
                     for w in bbox.iterfind(".//{*}word")}
            if not (abs(words["LeftEdge"][0] - left) < 2
                    and abs(sum(words["CenterTitle"]) / 2 - (left + right) / 2) < 2
                    and abs(words["RightEdge"][1] - right) < 2
                    and abs(words["CellEnd"][1] - (left + cell - 4)) < 2):
                raise ValueError(f"{name} 中正文或表格文字的位置不符：{words}")
            if justify:
                grid = expected.findall(".//" + ns + "tblGrid")[1]
                cell_right = left + int(grid.find(ns + "gridCol").get(ns + "w")) / 20 - 4
                check_justified_pdf(bbox, left, right, cell_right, paragraphs, ns)


def check_justified_pdf(bbox, left, right, cell_right, paragraphs, ns):
    words = [(float(w.get("xMin")), float(w.get("xMax")), float(w.get("yMin")), w.text or "")
             for w in bbox.iterfind(".//{*}word")]
    def top(text):
        return next(y for _, _, y, value in words if value.startswith(text))
    for index, start, end, x_min, x_max in (
        (7, top("BodyStart"), top("审阅"), left, right),
        (10, top("本合同"), float("inf"), left + 4, cell_right),
    ):
        selected = sorted((w for w in words if start - 2 <= w[2] < end - 2
                           and x_min - 2 <= w[0] <= x_max), key=lambda w: w[2])
        rows = []
        for word in selected:
            if not rows or word[2] - rows[-1][0][2] > 3:
                rows.append([])
            rows[-1].append(word)
        original = "".join(t.text or "" for t in paragraphs[index].iter(ns + "t"))
        actual = "".join(w[3] for row in rows for w in sorted(row))
        if "".join(actual.split()) != "".join(original.split()) or len(rows) < 2:
            raise ValueError(f"两端对齐段落 {index} 出现缺字或折行错误：{actual}")
        for i, row in enumerate(rows):
            start_x = min(w[0] for w in row)
            end_x = max(w[1] for w in row)
            last = i == len(rows) - 1
            if (abs(start_x - x_min) > 2 or (last and end_x >= x_max - 5)
                or (not last and abs(end_x - x_max) > 2)):
                raise ValueError(f"两端对齐段落 {index} 第 {i + 1} 行的位置不符：{start_x}, {end_x}")


def verify_reference_exports(directory):
    if ((directory / "引用检查.md").read_text(encoding="utf-8") != "# 磁盘版本"
        or (directory / "中止导出.docx").read_text(encoding="utf-8") != "已有交付件"):
        raise ValueError("引用检查修改了原文或先前的交付件")
    w = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    rid = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
    for filename, address in (("保留链接.docx", "稍后提供.pdf"), ("修复引用.docx", "附件/报价 A(2).md#核价-1")):
        with ZipFile(directory / filename) as doc:
            body = ET.fromstring(doc.read("word/document.xml"))
            relations = ET.fromstring(doc.read("word/_rels/document.xml.rels"))
        links = body.findall(".//{*}hyperlink")
        if ["".join(t.text or "" for t in link.iterfind(".//{*}t")) for link in links] != ["附件", "本页"]:
            raise ValueError(f"{filename} 的链接或显示文字不符")
        targets = [r.get("Target") for r in relations if r.get("Id") == links[0].get(rid)
                   and r.get("TargetMode") == "External" and r.get("Type", "").endswith("/hyperlink")]
        bookmarks = {b.get(w + "name") for b in body.iterfind(".//{*}bookmarkStart")}
        if (len(targets) != 1 or unquote(targets[0]) != address or not links[1].get(w + "anchor")
            or links[1].get(w + "anchor") not in bookmarks):
            raise ValueError(f"{filename} 的外部地址或文内书签不符")
    pdf = directory / "保留链接.pdf"
    if not pdf.read_bytes().startswith(b"%PDF-"):
        raise ValueError("缺少已确认保留链接的 PDF")
    if pdfinfo := shutil.which("pdfinfo"):
        info = run(pdfinfo, "-url", pdf, capture=True)
        addresses = [unquote(line.split()[-1]) for line in info.splitlines()[1:] if line.strip()]
        if not addresses or any(address != "稍后提供.pdf" for address in addresses):
            raise ValueError(f"PDF 中保留的附件地址不符：{addresses}")


def verify_preferences(directory, phase):
    report = (directory / (phase + ".txt")).read_text(encoding="utf-8")
    if report != "OK\n":
        raise ValueError(f"原生设置验收失败 · {report.strip()}")
    settings = json.loads((directory / "state/settings.json").read_bytes())
    if (settings["interface"] != {"theme": "Dark", "font": "Serif", "size": 15}
        or settings["layout"]["sidebar_right"] is not True or settings["layout"]["width"] != 288):
        raise ValueError("磁盘上的主题、字体、字号或目录布局不匹配")
    document = directory / "设置验收.md"
    session = json.loads((directory / "state/session.json").read_bytes())
    if (document.read_bytes() != b"doc" or not Path(session["root"]).samefile(directory)
        or len(session["tabs"]) != 1 or session["active"] != 0
        or session["tabs"][0].get("draft") or not Path(session["tabs"][0]["path"]).samefile(document)):
        raise ValueError("关闭设置后的正文或恢复会话不匹配")


def verify_outputs(directory, version):
    report = (directory / "result.txt").read_text(encoding="utf-8")
    brand = "Titora" if association_version(version) >= (0, 1, 137) else "DocOne"
    if report != f"{brand} {version} OK\n":
        raise ValueError(f"原生启动验收失败 {report!r}")
    if (directory / "客户 合同.md").read_bytes() != "# 构建验收\n\n数量 43\n".encode():
        raise ValueError("磁盘上的编辑结果与预期不符")
    session = json.loads((directory / "state/session.json").read_text(encoding="utf-8"))
    tabs = session.get("tabs", [])
    active = session.get("active")
    if not isinstance(active, int) or not 0 <= active < len(tabs):
        raise ValueError("验收会话缺少活动标签")
    path = tabs[active]["path"]
    if not (Path(path).samefile(directory / "客户 附件.pdf") and session["pdf_pages"].get(path) == 2):
        raise ValueError("PDF 活动文档或阅读页码未保存")
    pages = (directory / "附件文字.txt").read_text(encoding="utf-8").split("\f")
    if len(pages) != 3 or "100.00" not in pages[0] or "215.00" not in pages[1] or pages[2].strip():
        raise ValueError("PDF 导出金额或附件页分隔不匹配")
    reordered = (directory / "整理后文字.txt").read_text(encoding="utf-8").split("\f")
    if len(reordered) != 3 or "215.00" not in reordered[0] or "100.00" not in reordered[1] or reordered[2].strip():
        raise ValueError("PDF 重排后重新打开的报价顺序不匹配")
    delivery = (directory / "合订本文字.txt").read_text(encoding="utf-8").split("\f")
    if len(delivery) != 4 or any(amount not in page for amount, page in zip(("215.00", "100.00", "215.00"), delivery)) or delivery[3].strip():
        raise ValueError("合订本的页序或金额不匹配")

    for name, count, expected in (("Markdown", 1, [(0, "构建验收"), (0, "43")]),
                                  ("Word", 1, [(0, "构建验收"), (0, "43")]),
                                  ("Excel", 2, [(0, "5,001.00"), (0, "512.50"), (1, "10,711.50")])):
        text = (directory / f"排印 {name}.txt").read_text(encoding="utf-8").split("\f")
        if len(text) != count or any(value not in text[page] for page, value in expected):
            raise ValueError(f"{name} PDF 的中文、数量或报价总额不匹配")

    quote = directory / "报价.xlsx"
    if not any(Path(tab["path"]).samefile(quote) and (tab.get("grid") or {}).get("selected") == "E4:F5"
               for tab in tabs):
        raise ValueError("工作区没有恢复报价选区 E4:F5")


def mac_payload_hashes(app):
    if not app.is_dir() or app.is_symlink():
        raise ValueError(f"应用目录缺失或指向其他位置 · {app}")
    files = {}
    for path in app.rglob("*"):
        if path.is_symlink() or not (path.is_file() or path.is_dir()):
            raise ValueError(f"应用内含非预期文件类型 · {path}")
        if path.is_file():
            files[path.relative_to(app).as_posix()] = office_acceptance.digest(path)
    return files


def mac_installer_signer(archive):
    error = "PKG 需要受信任的 Developer ID Installer 签名和安全时间戳"
    try:
        details = run("/usr/sbin/pkgutil", "--check-signature", archive, capture=True,
                      env={**os.environ, "LC_ALL": "C"})
    except subprocess.CalledProcessError as cause:
        raise ValueError(error) from cause
    signer = re.search(r"^\s*1\. (Developer ID Installer: .+)$", details, flags=re.MULTILINE)
    if not signer or "Signed with a trusted timestamp" not in details:
        raise ValueError(error)
    return signer.group(1)


def mac_application_signer(app):
    details = subprocess.run(
        ["/usr/bin/codesign", "--display", "--verbose=4", app], check=True, text=True,
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env={**os.environ, "LC_ALL": "C"},
    ).stdout
    authorities = re.findall(r"^Authority=(.+)$", details, flags=re.MULTILINE)
    if (not authorities or not authorities[0].startswith("Developer ID Application: ")
            or not re.search(r"^CodeDirectory .*flags=[^\n]*\(runtime(?:,[^\n]*)?\)", details, flags=re.MULTILINE)
            or not re.search(r"^Timestamp=.+$", details, flags=re.MULTILINE)):
        raise ValueError("应用需要 Developer ID Application 签名、Hardened Runtime 和安全时间戳")
    return authorities[0]


def sign_mac_candidate(candidate, output, app_identity, installer_identity):
    if (not app_identity.startswith("Developer ID Application: ")
            or not installer_identity.startswith("Developer ID Installer: ")):
        raise ValueError("请提供 Developer ID Application 和 Developer ID Installer 证书全名")
    if output.suffix != ".pkg":
        raise ValueError("输出文件需要 .pkg 扩展名")
    if output.exists():
        raise FileExistsError(f"输出已经存在 · {output}")
    output.parent.mkdir(parents=True, exist_ok=True)
    original_hash = office_acceptance.digest(candidate)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        work = Path(tmp)
        exe, version = unpack_mac(candidate, work)
        candidate_app = exe.parents[2]
        mac_payload_hashes(candidate_app)
        app = work / "payload" / mac_app_name(version)
        app.parent.mkdir()
        candidate_app.rename(app)
        run("/usr/bin/codesign", "--force", "--sign", app_identity, "--options", "runtime",
            "--timestamp", app, timeout=120)
        if mac_application_signer(app) != app_identity:
            raise ValueError("应用签名的证书与请求不符")
        signed_files = mac_payload_hashes(app)
        signed = work / output.name
        build_mac_installer(app, version, work, signed, installer_identity)
        if mac_installer_signer(signed) != installer_identity:
            raise ValueError("PKG 签名的证书与请求不符")
        check = work / "check"
        check.mkdir()
        checked, actual_version = unpack_mac(signed, check)
        if actual_version != version or mac_payload_hashes(checked.parents[2]) != signed_files:
            raise ValueError("签名 PKG 展开后的版本或文件内容发生变化")
        if office_acceptance.digest(candidate) != original_hash:
            raise ValueError("签名过程中输入工程包发生变化")
        sha256 = office_acceptance.digest(signed)
        os.link(signed, output)
    return {"version": version, "inputSha256": original_hash, "signedPackageSha256": sha256}


def verify_mac_distribution(installer):
    sha256 = office_acceptance.digest(installer)
    signer = mac_installer_signer(installer)
    with tempfile.TemporaryDirectory() as tmp:
        exe, version = unpack_mac(installer, Path(tmp))
        app_signer = mac_application_signer(exe.parents[2])
        rust_notices.verify_embedded_icons(exe, version)
    run("xcrun", "stapler", "validate", installer, timeout=90)
    run("/usr/sbin/spctl", "--assess", "--type", "install", "--verbose=2", installer, timeout=90)
    if office_acceptance.digest(installer) != sha256:
        raise ValueError("验证过程中 PKG 发生变化")
    return {"version": version, "sha256": sha256, "installerSigner": signer, "applicationSigner": app_signer}


def verify_mac_receipt(receipt, version):
    if (receipt.get("pkgid") != BUNDLE + ".pkg" or receipt.get("volume") != "/"
        or Path("/") / receipt.get("install-location", "") != Path("/Applications")
        or receipt.get("pkg-version") != version):
        raise ValueError("系统收据的包标识、卷、安装位置或版本与候选包不一致")


def verify_mac_payload_listing(expected, listing, app_name):
    registered = [Path(line).as_posix() for line in listing.splitlines()]
    if len(registered) != len(expected) or set(registered) != {app_name + "/" + name for name in expected}:
        raise ValueError("PKG 或系统收据的文件清单与候选包不一致")


def compare_mac_install(expected_app, installed, receipt_files):
    expected = mac_payload_hashes(expected_app)
    verify_mac_payload_listing(expected, receipt_files, installed.name)
    actual = mac_payload_hashes(installed)
    for name in sorted(expected.keys() | actual.keys()):
        if expected.get(name) != actual.get(name):
            raise ValueError(f"安装文件缺失、多出或内容不同 · {name}")
    return expected


def mac_applications_volume_sha256():
    script = """ObjC.import('Foundation');
const url = $.NSURL.fileURLWithPath('/Applications');
const value = Ref();
if (!url.getResourceValueForKeyError(value, $.NSURLVolumeUUIDStringKey, null))
    throw Error('cannot read application volume UUID');
ObjC.unwrap(value[0]);"""
    value = run("/usr/bin/osascript", "-l", "JavaScript", "-e", script, capture=True, timeout=15).strip()
    return hashlib.sha256(UUID(value).bytes).hexdigest()


def read_mac_receipt():
    raw = run("/usr/sbin/pkgutil", "--volume", "/", "--pkg-info-plist", BUNDLE + ".pkg", capture=True)
    return plistlib.loads(raw.encode())


def prepare_mac_first_install(archive, output):
    if native_target() != MAC:
        raise ValueError("此检查需要 Apple Silicon Mac")
    if output.exists():
        raise FileExistsError(f"已有安装前记录 · {output}")
    sha256 = office_acceptance.digest(archive)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        exe, version = unpack_mac(archive, work)
        files = mac_payload_hashes(exe.parents[2])
        listing = run("/usr/bin/lsbom", "-f", "-s", work / "expanded/Bom", capture=True)
        verify_mac_payload_listing(files, listing, exe.parents[2].name)
    recorded_at = int(time.time())
    receipts = run("/usr/sbin/pkgutil", "--volume", "/", "--pkgs", capture=True)
    if BUNDLE + ".pkg" in receipts.splitlines():
        raise ValueError("系统已有 Titora 安装收据，无法记录首次安装基线")
    installed = MAC_APPLICATIONS / mac_app_name(version)
    try:
        installed.lstat()
    except FileNotFoundError:
        pass
    else:
        raise ValueError(f"安装位置已有 {installed.name}，无法记录首次安装基线")
    report = {
        "kind": "docone-mac-before-install", "package": str(archive), "sha256": sha256,
        "version": version, "macOS": platform.mac_ver()[0], "architecture": platform.machine(),
        "packageId": BUNDLE + ".pkg", "installedApp": str(MAC_APPLICATIONS / mac_app_name(version)),
        "receiptAbsent": True, "appAbsent": True, "payloadFiles": len(files),
        "applicationsVolumeSha256": mac_applications_volume_sha256(), "recordedAtUnix": recorded_at,
    }
    if office_acceptance.digest(archive) != sha256:
        raise ValueError("检查期间候选 PKG 发生变化")
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("x", encoding="utf-8") as file:
        json.dump(report, file, ensure_ascii=False, indent=2)
        file.write("\n")


def verify_mac_first_install(baseline, version, sha256, receipt):
    raw = baseline.read_bytes()
    prior = json.loads(raw)
    if (not isinstance(prior, dict) or prior.get("kind") != "docone-mac-before-install"
            or prior.get("receiptAbsent") is not True
            or prior.get("appAbsent") is not True or prior.get("packageId") != BUNDLE + ".pkg"
            or prior.get("installedApp") != str(MAC_APPLICATIONS / mac_app_name(version))):
        raise ValueError("需要首次安装前生成的基线记录")
    if (prior.get("version"), prior.get("sha256")) != (version, sha256):
        raise ValueError("安装前的版本或候选包 SHA-256 与当前 PKG 不一致")
    if prior.get("applicationsVolumeSha256") != mac_applications_volume_sha256():
        raise ValueError("安装前记录与当前应用所在卷不一致")
    recorded_at = prior.get("recordedAtUnix")
    installed_at = receipt.get("install-time")
    if (type(recorded_at) is not int or type(installed_at) is not int
            or not 0 < recorded_at <= installed_at):
        raise ValueError("系统收据缺少时间或早于安装前记录")
    return {"baseline": str(baseline), "baselineSha256": hashlib.sha256(raw).hexdigest(),
            "recordedAtUnix": recorded_at, "installedAtUnix": installed_at,
            "applicationsVolumeSha256": prior["applicationsVolumeSha256"]}


def prepare_installed_mac_upgrade(command, directory):
    office, files = directory / "合同报价", directory / "客户 文档"
    run(*command, "--verify-print-preview", office, cwd=directory, timeout=90)
    verify_print_preview(office)
    cold = directory / "Finder 输入/初稿 #100%.md"
    if cold.read_bytes() != "# 构建验收\n\n数量 42\n".encode():
        raise ValueError("升级前原始工作说明不匹配")
    cold.write_bytes("# 外部修订\n\n数量 99\n".encode())
    originals = recovery_sources(office, files)
    for folder, phase in ((office, "office"), (files, "files")):
        run_recovery_phase(command, folder, phase, directory, os.environ.copy())
    return {str(path.relative_to(directory)): value.hex() for path, value in originals.items()}


def resume_installed_mac_upgrade(command, previous, version, *, replay=None):
    previous = previous.resolve(strict=True)
    prior = json.loads((previous / "installed-mac.json").read_text(encoding="utf-8"))
    if prior.get("status") != "passed" or not prior.get("upgradeOriginals"):
        raise ValueError("需要旧版已安装应用生成的升级准备记录")
    first = version_parts(prior["version"])
    if tuple(map(int, first.split("."))) >= tuple(map(int, version.split("."))):
        raise ValueError("系统安装的版本应高于升级前版本")
    originals = {}
    for name, value in prior["upgradeOriginals"].items():
        path = (previous / name).resolve(strict=True)
        if not path.is_relative_to(previous) or office_acceptance.digest(path) != value:
            raise ValueError(f"升级前原件路径或内容发生变化 · {name}")
        originals[path] = bytes.fromhex(value)
    office, files = previous / "合同报价", previous / "客户 文档"
    report = {"fromVersion": first, "fromPackageSha256": prior["sha256"], "previousResults": str(previous)}
    if replay is not None and tuple(map(int, version.split("."))) >= (0, 1, 122):
        env = os.environ.copy()
        report["preservedProfileFiles"] = verify_recovery_replay(
            lambda folder, phase, source: run_recovery_phase(command, folder, phase, replay, env, replay_from=source),
            office, files, originals, replay,
        )
        report["recoveryResults"] = str(replay)
        return report
    for folder, phase in ((office, "selections"), (files, "pdf")):
        if (folder / f"recovery-{phase}.txt").exists():
            raise ValueError("升级资料已用于读取验收，请重新准备独立的旧版测试资料")
    for folder, phase in ((office, "selections"), (files, "pdf")):
        run_recovery_phase(command, folder, phase, previous, os.environ.copy())
    verify_recovery_outputs(office, files, originals)
    return report


def verify_installed_mac(archive, directory, prepare_upgrade, upgrade_from, *, fresh_from=None):
    if native_target() != MAC:
        raise ValueError("此验收需要 Apple Silicon Mac 图形会话")
    if upgrade_from is not None and directory.resolve().is_relative_to(upgrade_from.resolve()):
        raise ValueError("复验结果目录须位于旧版验收资料之外")
    package_id = BUNDLE + ".pkg"
    directory.mkdir(parents=True, exist_ok=False)
    report = {"status": "failed", "package": str(archive), "sha256": office_acceptance.digest(archive),
              "macOS": platform.mac_ver()[0], "architecture": platform.machine()}
    try:
        with tempfile.TemporaryDirectory() as tmp:
            report["stage"] = "candidate"
            exe, version = unpack_mac(archive, Path(tmp))
            installed = MAC_APPLICATIONS / mac_app_name(version)
            report.update(version=version, installedApp=str(installed))
            report["stage"] = "system receipt"
            receipt = read_mac_receipt()
            report["receipt"] = receipt
            verify_mac_receipt(receipt, version)
            if fresh_from is not None:
                report["stage"] = "first install baseline"
                report["firstInstall"] = verify_mac_first_install(fresh_from, version, report["sha256"], receipt)
            files = run("/usr/sbin/pkgutil", "--volume", "/", "--only-files", "--files", package_id, capture=True)
            report["stage"] = "installed files and signature"
            report["files"] = compare_mac_install(exe.parents[2], installed, files)
            run("/usr/bin/codesign", "--verify", "--strict", installed)
            installed_exe = installed / "Contents/MacOS" / mac_executable_name(installed)
            verify_arm(installed_exe)
        report["stage"] = "Finder and document delivery"
        documents = directory / "客户 文档"
        launch_mac(installed, version, documents)
        verify_outputs(documents, version)
        command = ["/usr/bin/open", "-n", "-W", "-a", installed, "--args"]
        if tuple(map(int, version.split("."))) >= (0, 1, 90):
            report["stage"] = "installed application quote export"
            fixture = ROOT / "crates/core/tests/fixtures/returned-uncached.xlsx"
            incoming = directory / "回传原件.xlsx"
            shutil.copyfile(fixture, incoming)
            original = office_acceptance.digest(incoming)
            returned = directory / "首次打开回传报价"
            run(*command, "--verify-uncached-quote", returned, incoming, cwd=directory, timeout=90)
            verify_uncached_quote(returned)
            if office_acceptance.digest(incoming) != original or not (returned / "回传.pdf").is_file():
                raise ValueError("回传报价原件变化或未生成 PDF")
            report["quote"] = {"originalSha256": original, "csv": office_acceptance.digest(returned / "回传.csv"),
                               "pdf": office_acceptance.digest(returned / "回传.pdf"),
                               "pdfTextChecked": bool(shutil.which("pdftotext"))}
        if tuple(map(int, version.split("."))) >= (0, 1, 100):
            report["stage"] = "installed CSV cancellation and retry"
            report["csvCancellation"] = verify_csv_cancellation(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=90))
        if tuple(map(int, version.split("."))) >= (0, 1, 101):
            report["stage"] = "installed quote preview restart"
            report["quotePreview"] = verify_quote_preview(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=90))
        if tuple(map(int, version.split("."))) >= (0, 1, 103):
            report["stage"] = "installed worksheet wrap layout"
            report["worksheetLayout"] = verify_worksheet_layout(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=90),
                wrap_override=tuple(map(int, version.split("."))) >= (0, 1, 104))
        if tuple(map(int, version.split("."))) >= (0, 1, 105):
            report["stage"] = "installed long worksheet preview"
            report["largeSheet"] = verify_large_sheet(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=120))
        if tuple(map(int, version.split("."))) >= (0, 1, 106):
            report["stage"] = "installed structured table row visibility"
            report["tableRows"] = verify_table_rows(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=60))
        if tuple(map(int, version.split("."))) >= (0, 1, 107):
            report["stage"] = "installed table filter changes"
            report["tableFilter"] = verify_table_filter(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=60))
        if tuple(map(int, version.split("."))) >= (0, 1, 120):
            report["workspaceRestore"] = verify_workspace_restore(directory, lambda *args: run(*command, *args, cwd=directory, timeout=75))
        if tuple(map(int, version.split("."))) >= (0, 1, 119):
            report["officeOpen"] = verify_office_open(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=75))
        if tuple(map(int, version.split("."))) >= (0, 1, 118):
            report["startupChoice"] = verify_startup_choice(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=75))
        if tuple(map(int, version.split("."))) >= (0, 1, 117):
            report["localData"] = verify_local_data(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=75))
        if tuple(map(int, version.split("."))) >= (0, 1, 116):
            report["recentFiles"] = verify_recent_files(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=60))
        if tuple(map(int, version.split("."))) >= (0, 1, 114):
            report["indexUsage"] = verify_index_usage(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=90),
                cache=tuple(map(int, version.split("."))) >= (0, 1, 115))
        if tuple(map(int, version.split("."))) >= (0, 1, 112):
            report["folderSearch"] = verify_folder_search(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=60),
                progress=tuple(map(int, version.split("."))) >= (0, 1, 113))
        if tuple(map(int, version.split("."))) >= (0, 1, 111):
            report["themeColors"] = verify_grid_colors(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=60), themed=True)
        if tuple(map(int, version.split("."))) >= (0, 1, 110):
            report["stage"] = "installed worksheet grid colors"
            report["gridColors"] = verify_grid_colors(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=60))
        if tuple(map(int, version.split("."))) >= (0, 1, 108):
            report["stage"] = "installed table sort"
            report["tableSort"] = verify_table_sort(
                directory, lambda *args: run(*command, *args, cwd=directory, timeout=60),
                styled=tuple(map(int, version.split("."))) >= (0, 1, 109))
        if prepare_upgrade:
            report["stage"] = "prepare installed upgrade"
            report["upgradeOriginals"] = prepare_installed_mac_upgrade(command, directory)
        if upgrade_from:
            report["stage"] = "recover previous installed version"
            report["upgraded"] = resume_installed_mac_upgrade(command, upgrade_from, version,
                                                               replay=directory / "升级复验")
        if office_acceptance.digest(archive) != report["sha256"]:
            raise ValueError("验收期间候选 PKG 发生变化")
        if fresh_from is not None and read_mac_receipt() != receipt:
            raise ValueError("验收期间 Titora 系统收据发生变化")
        report.update(status="passed", stage="complete")
    except Exception as error:
        report["error"] = str(error)
        raise
    finally:
        (directory / "installed-mac.json").write_text(
            json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def registered_launch(shell, env, registration, mode, *arguments):
    launch_env = dict(env, DOCONE_TEST_APP_ID=registration["family"] + "!DocOne",
                      DOCONE_TEST_EXE=str(Path(registration["location"]) / windows_executable(registration["version"].removeprefix("1."))),
                      DOCONE_TEST_ARGUMENTS=subprocess.list2cmdline([mode, *map(str, arguments)]))
    return [*shell, "-File", ROOT / "scripts/start_installed_titora.ps1"], launch_env


def registered_vclibs(shell, env, record):
    query = r"""
$ErrorActionPreference = 'Stop'
$framework = Get-AppxPackage -Name $env:DOCONE_VCLIBS_NAME -PackageTypeFilter Framework |
    Where-Object { $_.IsFramework -and $_.Publisher -eq $env:DOCONE_VCLIBS_PUBLISHER -and
        $_.Architecture -eq 'X64' -and $_.Status -eq 'Ok' -and $_.Version -ge [version]$env:DOCONE_VCLIBS_MIN } |
    Sort-Object Version -Descending | Select-Object -First 1
if ($framework) {
    [pscustomobject]@{ fullName = $framework.PackageFullName; version = $framework.Version.ToString() } |
        ConvertTo-Json -Compress
}
"""
    values = dict(env, DOCONE_VCLIBS_NAME=record["name"], DOCONE_VCLIBS_PUBLISHER=record["publisher"],
                  DOCONE_VCLIBS_MIN=record["minVersion"])
    result = run(*shell, "-Command", query, env=values, capture=True, timeout=30).strip()
    return json.loads(result) if result else None


def installed_framework_evidence(shell, env, record):
    found = registered_vclibs(shell, env, record)
    if found is None:
        raise ValueError(f"当前 Windows 用户未注册满足版本要求的 VCLibs Desktop · {record['minVersion']}")
    return found


def install_msix(shell, env, archive):
    command = "$ErrorActionPreference='Stop'; Add-AppxPackage -Path $env:DOCONE_TEST_MSIX"
    values = dict(env, DOCONE_TEST_MSIX=str(archive))
    record = windows_framework_record(archive)
    if record is not None and registered_vclibs(shell, env, record) is None:
        framework = verify_framework_sidecar(archive, record)
        command += " -DependencyPath $env:DOCONE_VCLIBS_APPX"
        values["DOCONE_VCLIBS_APPX"] = str(framework.path)
    run(*shell, "-Command", command, env=values, timeout=180)


def windows_test_user_sha256(shell, env):
    query = r"""
$ErrorActionPreference = 'Stop'
$machine = (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Cryptography' -Name MachineGuid).MachineGuid
$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
if (!$machine -or !$user) { throw 'Test host or account identity unavailable' }
[Console]::WriteLine("$machine/$user")
"""
    result = run(*shell, "-Command", query, env=env, capture=True, timeout=30).strip()
    return hashlib.sha256(result.encode("utf-8")).hexdigest()


def windows_upgrade_baseline(path, packages, identity, test_user):
    record = path / "windows-upgrade.json"
    raw = record.read_bytes()
    prior = json.loads(raw)
    baseline = prior.get("upgradeBaseline") if isinstance(prior, dict) else None
    if not isinstance(baseline, dict) or baseline.get("testUserSha256") != test_user:
        raise ValueError("需要本机同一 Windows 测试用户生成的升级基线")
    if prior.get("identity") != identity:
        raise ValueError("升级基线的 MSIX 包名或发布者不一致")
    if not isinstance(prior.get("packages"), dict) or not isinstance(prior.get("originalsSha256"), dict):
        raise ValueError("升级基线缺少安装记录或原件摘要")
    for role, package in packages.items():
        earlier = prior.get("packages", {}).get(role, {})
        if (not isinstance(earlier, dict)
                or (earlier.get("version"), earlier.get("sha256")) != (package["version"], package["sha256"])):
            raise ValueError("旧版或新版 MSIX 与升级基线不一致")
    office, files = path / "合同报价", path / "客户 文档"
    snapshot = {file.relative_to(path).as_posix(): sha for file, sha in recovery_profile_hashes(office, files).items()}
    if not snapshot or baseline.get("profileSha256") != snapshot:
        raise ValueError("旧版会话或草稿与升级基线不一致")
    originals = {}
    for name, sha in prior["originalsSha256"].items():
        file = Path(name).resolve(strict=True)
        if not file.is_relative_to(path) or office_acceptance.digest(file) != sha:
            raise ValueError(f"升级前原件路径或内容发生变化 · {name}")
        originals[file] = bytes.fromhex(sha)
    if not originals:
        raise ValueError("升级基线缺少原件摘要")
    writer = prior["packages"]["writer"]
    if not all(isinstance(writer.get(key), dict) for key in ("registration", "runtimeHashes", "payload")):
        raise ValueError("升级基线缺少旧版安装校验")
    return writer, originals, {path / name: sha for name, sha in snapshot.items()}, hashlib.sha256(raw).hexdigest()


def verify_windows_upgrade(previous, candidate, directory, *, prepare_only=False, resume_from=None):
    if native_target() != WIN or sys.maxsize <= 2**32:
        raise ValueError("MSIX 系统升级验收需要 Windows x64 桌面会话和 64 位 Python")
    packages = {}
    releases = (("writer", previous), ("reader", candidate))
    (first_version, identity), (last_version, successor) = (
        windows_archive_manifest(archive) for _, archive in releases
    )
    if identity != successor:
        raise ValueError("升级验收需要相同的 MSIX 包名和发布者")
    for (role, archive), version in zip(releases, (first_version, last_version)):
        verify_distribution_signature(archive, identity)
        packages[role] = {"version": version, "sha256": office_acceptance.digest(archive), "file": str(archive)}
        if (framework := windows_framework_record(archive)) is not None:
            packages[role]["vclibs"] = framework
    first, last = (tuple(map(int, p["version"].split("."))) for p in packages.values())
    if not (0, 1, 22) <= first < last:
        raise ValueError("升级需要两个递增的 Titora 版本，旧版至少为 0.1.22")
    can_replay = last >= (0, 1, 122)
    if (prepare_only or resume_from is not None) and not can_replay:
        raise ValueError("分步升级验收要求新版支持至少 0.1.122 的草稿复验")
    if prepare_only and resume_from is not None:
        raise ValueError("请选择准备旧版草稿或续跑升级复验")
    source = resume_from.resolve(strict=True) if resume_from is not None else directory
    if resume_from is not None and directory.resolve().is_relative_to(source):
        raise ValueError("复验结果目录须位于旧版验收资料之外")
    directory.mkdir(parents=True, exist_ok=False)
    ps = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    shell = [str(ps), "-NoProfile", "-NonInteractive", "-STA"]
    env = os.environ.copy()
    report = {"status": "failed", "packages": packages, "windows": platform.version(), "activations": [],
              "identity": {"name": identity.name, "publisher": identity.publisher}}
    office, files = source / "合同报价", source / "客户 文档"

    def save_report():
        # Persist the writer checkpoint before deploying the candidate.
        staged = directory / "windows-upgrade.tmp"
        staged.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        staged.replace(directory / "windows-upgrade.json")

    def check_package_files():
        if any(office_acceptance.digest(Path(item["file"])) != item["sha256"] for item in packages.values()):
            raise ValueError("升级验收期间输入 MSIX 发生变化")

    def deployment(role, archive, install):
        report["stage"] = role + " deployment"
        item = packages[role]
        if install:
            install_msix(shell, env, archive)
        current = office_acceptance.registration(shell, env, identity)
        if not current:
            raise ValueError("安装后没有找到 Titora 的注册记录")
        item["registration"] = current
        item["runtimeHashes"] = office_acceptance.installed_payload(archive, current, "1." + item["version"], identity)
        item["payload"] = office_acceptance.verify_installed_blocks(archive, current["location"])
        if "vclibs" in item:
            item["registeredVclibs"] = installed_framework_evidence(shell, env, item["vclibs"])
        return current

    def check_deployment(role, archive):
        item = packages[role]
        if (office_acceptance.registration(shell, env, identity) != item["registration"] or
                office_acceptance.verify_installed_blocks(archive, item["registration"]["location"]) != item["payload"]):
            raise ValueError("验收期间包注册或安装内容发生变化")
        if "vclibs" in item:
            installed_framework_evidence(shell, env, item["vclibs"])

    def activate(current, mode, folder, *args):
        command, launch_env = registered_launch(shell, env, current, mode, folder, *args)
        pid = run(*command, cwd=directory, env=launch_env, timeout=150, capture=True)
        report["activations"].append({"package": current["fullName"], "mode": mode,
                                      "arguments": list(map(str, args)), "pid": int(pid.strip())})

    def recovery(current, folder, phase, replay_from=None):
        marker = folder / f"recovery-{phase}.txt"
        if marker.exists():
            raise ValueError(f"验收目录已有旧结果 · {marker}")
        args = ("--replay-from", replay_from) if replay_from is not None else ()
        activate(current, "--verify-recovery", folder, phase, *args)
        if marker.read_text(encoding="utf-8") != "OK\n":
            raise ValueError(f"已安装版本的 {phase} 恢复失败")

    try:
        report["stage"] = "initial registration"
        initial = office_acceptance.registration(shell, env, identity)
        report["initialRegistration"] = initial
        writer_version, reader_version = "1." + first_version, "1." + last_version
        if resume_from is None:
            if initial and tuple(map(int, initial["version"].split("."))) > (1, *first):
                raise ValueError("测试用户已有更高版本，无法在此状态验证指定旧版的升级")
            writer = deployment("writer", previous, not initial or initial["version"] != writer_version)
            report["stage"] = "old application writes drafts"
            exe = Path(writer["location"]) / windows_executable(first_version)
            pid = open_files_check(exe, files, directory, env, finder=False,
                                   registered=lambda *args: registered_launch(shell, env, writer, *args))
            report["activations"].append({"package": writer["fullName"], "mode": "--verify-open-files", "pid": pid})
            verify_outputs(files, packages["writer"]["version"])
            activate(writer, "--verify-print-preview", office)
            verify_print_preview(office)
            cold = directory / "Finder 输入/初稿 #100%.md"
            cold.write_bytes("# 外部修订\n\n数量 99\n".encode())
            originals = recovery_sources(office, files)
            report["originalsSha256"] = {str(path): sha.hex() for path, sha in originals.items()}
            recovery(writer, office, "office")
            recovery(writer, files, "files")
            check_deployment("writer", previous)
            if can_replay:
                check_package_files()
                expected_profile = recovery_profile_hashes(office, files)
                report["upgradeBaseline"] = {
                    "testUserSha256": windows_test_user_sha256(shell, env),
                    "profileSha256": {file.relative_to(source).as_posix(): sha
                                      for file, sha in expected_profile.items()},
                }
                report.update(status="prepared", stage="writer evidence saved")
                save_report()
                if prepare_only:
                    return
                report["status"] = "failed"
            install_reader = True
        else:
            report["stage"] = "previous upgrade baseline"
            old, originals, expected_profile, baseline_sha = windows_upgrade_baseline(
                source, packages, report["identity"], windows_test_user_sha256(shell, env),
            )
            report["resumedFrom"] = {"directory": str(source), "reportSha256": baseline_sha}
            for key in ("registration", "runtimeHashes", "payload"):
                packages["writer"][key] = old[key]
            if "registeredVclibs" in old:
                packages["writer"]["registeredVclibs"] = old["registeredVclibs"]
            writer = old["registration"]
            if not initial or initial["version"] not in (writer_version, reader_version) or initial["family"] != writer["family"]:
                raise ValueError("当前必须保留同一包族的旧版或候选版安装记录")
            install_reader = initial["version"] == writer_version
            if install_reader:
                check_deployment("writer", previous)
            report["originalsSha256"] = {str(path): sha.hex() for path, sha in originals.items()}

        reader = deployment("reader", candidate, install_reader)
        if reader["family"] != writer["family"]:
            raise ValueError("升级后包族发生变化")
        report["stage"] = "upgraded application restores drafts"
        if can_replay:
            replay = directory / "升级复验"
            report["preservedProfileFiles"] = verify_recovery_replay(
                lambda folder, phase, source: recovery(reader, folder, phase, source),
                office, files, originals, replay, expected_profile=expected_profile,
            )
            recovered_office, recovered_files = replay / office.name, replay / files.name
        else:
            recovery(reader, office, "selections")
            recovery(reader, files, "pdf")
            verify_recovery_outputs(office, files, originals)
            recovered_office, recovered_files = office, files
        check_deployment("reader", candidate)
        report["stage"] = "restored deliveries"
        restored = [recovered_office / name for name in ("恢复说明.md", "恢复合同.docx", "恢复报价.xlsx")]
        restored.extend(recovered_files / name for name in ("恢复初稿.md", "恢复附件.pdf"))
        report["restoredSha256"] = {p.name: office_acceptance.digest(p) for p in restored}
        check_package_files()
        report.update(status="passed", stage="complete")
    except Exception as error:
        report["error"] = str(error)
        raise
    finally:
        save_report()


def verify_installed_office(archive, directory, install):
    if native_target() != WIN or sys.maxsize <= 2**32:
        raise ValueError("此验收需要安装桌面 Excel 和 Word 的 Windows x64 交互会话与 64 位 Python")
    version, identity = windows_archive_manifest(archive)
    if tuple(map(int, version.split("."))) < (0, 1, 72):
        raise ValueError("Microsoft Office 验收需要 0.1.72 或更新的候选包")
    msix_version = "1." + version
    directory.mkdir(parents=True, exist_ok=False)
    report = {"status": "running", "msix": str(archive), "sha256": office_acceptance.digest(archive),
              "version": version, "windows": platform.version(), "installRequested": install,
              "identity": {"name": identity.name, "publisher": identity.publisher}}
    ps = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    shell = [str(ps), "-NoProfile", "-NonInteractive", "-STA"]
    env = dict(os.environ, DOCONE_TEST_MSIX=str(archive))
    try:
        report["stage"] = "package signature"
        verify_distribution_signature(archive, identity)
        report["stage"] = "package registration"
        before = office_acceptance.registration(shell, env, identity)
        report["previous"] = before
        if install and (before is None or before["version"] != msix_version):
            install_msix(shell, env, archive)
        current = office_acceptance.registration(shell, env, identity)
        if not current:
            raise ValueError("当前用户尚未安装候选包，可用 --install 安装已受信任的 MSIX")
        report["registration"] = current
        report["runtimeHashes"] = office_acceptance.installed_payload(archive, current, msix_version, identity)
        report["installedPayload"] = office_acceptance.verify_installed_blocks(archive, current["location"])
        if (framework := windows_framework_record(archive)) is not None:
            report["vclibs"] = framework
            report["registeredVclibs"] = installed_framework_evidence(shell, env, framework)
        if tuple(map(int, version.split("."))) >= (0, 1, 88):
            location = Path(current["location"])
            rust_notices.verify(location, WIN, version)
            notice_page.apply(location, WIN, version, verify=True)
            report["markdownComponent"] = cmark_notices.verify(location)
        report["stage"] = "Titora delivery"
        quote, clauses, table = directory / "报价", directory / "条款", directory / "明细"
        report["appId"] = current["family"] + "!DocOne"
        report["activations"] = {}
        def activate(mode, *arguments):
            command, launch_env = registered_launch(shell, env, current, mode, *arguments)
            pid = run(*command, cwd=directory, env=launch_env, timeout=150, capture=True)
            report["activations"][mode] = int(pid.strip())

        for mode, dest in (("--verify-create-filter", quote), ("--verify-clause", clauses), ("--verify-word-row", table)):
            activate(mode, dest)
        verify_created_filter_area(quote)
        verify_inserted_clause(clauses)
        if (table / "row.txt").read_text(encoding="utf-8") != "OK\n":
            raise ValueError("Titora 明细表写入失败")
        verify_word_row_files(table)
        sources = [quote / "金额达标.xlsx", clauses / "新增.docx", table / "插行.docx"]
        mean_args = []
        if tuple(map(int, version.split("."))) >= (0, 1, 89):
            means = directory / "条件均价"
            activate("--verify-multi-criteria", means)
            verify_multi_criteria(means, averages=True)
            sources.append(means / "变更状态.xlsx")
            mean_args = ["-AverageQuote", sources[-1]]
        if tuple(map(int, version.split("."))) >= (0, 1, 90):
            fixture = ROOT / "crates/core/tests/fixtures/returned-uncached.xlsx"
            incoming = directory / "无缓存外部报价.xlsx"
            shutil.copyfile(fixture, incoming)
            incoming_hash = office_acceptance.digest(incoming)
            opened = directory / "打开无缓存报价"
            activate("--verify-uncached-quote", opened, incoming)
            verify_uncached_quote(opened)
            if office_acceptance.digest(incoming) != incoming_hash:
                raise ValueError("已安装的程序改动了回传原件")
            report["uncachedQuote"] = {"source": incoming_hash, "csv": office_acceptance.digest(opened / "回传.csv"),
                                       "pdf": office_acceptance.digest(opened / "回传.pdf")}
        lookup_args = []
        if tuple(map(int, version.split("."))) >= (0, 1, 98):
            lookups = directory / "公式查价"
            activate("--verify-formulas", lookups)
            verify_formula_outputs(lookups, aggregates=True, directed_rounding=True, counts=True, lookups=True)
            sources.append(lookups / "查价明细.xlsx")
            lookup_args = ["-LookupQuote", sources[-1]]
        missing_args = []
        if tuple(map(int, version.split("."))) >= (0, 1, 99):
            verify_missing_quotes(lookups)
            sources.append(lookups / "等待询价.xlsx")
            missing_args = ["-MissingQuote", sources[-1]]
        if tuple(map(int, version.split("."))) >= (0, 1, 100):
            report["csvCancellation"] = verify_csv_cancellation(directory, activate)
        if tuple(map(int, version.split("."))) >= (0, 1, 101):
            report["quotePreview"] = verify_quote_preview(directory, activate)
        if tuple(map(int, version.split("."))) >= (0, 1, 103):
            report["worksheetLayout"] = verify_worksheet_layout(
                directory, activate, wrap_override=tuple(map(int, version.split("."))) >= (0, 1, 104))
        if tuple(map(int, version.split("."))) >= (0, 1, 105):
            report["largeSheet"] = verify_large_sheet(directory, activate)
        table_args = []
        if tuple(map(int, version.split("."))) >= (0, 1, 106):
            report["tableRows"] = verify_table_rows(directory, activate)
            hidden, restored = (directory / "结构化报价行" / name for name in ("隐藏明细.xlsx", "恢复明细.xlsx"))
            sources.extend([hidden, restored])
            table_args = ["-HiddenTableQuote", hidden, "-RestoredTableQuote", restored]
        if tuple(map(int, version.split("."))) >= (0, 1, 107):
            report["tableFilter"] = verify_table_filter(directory, activate)
            west, cleared = (directory / "结构化表地区筛选" / name for name in ("结构化表西区.xlsx", "全部地区.xlsx"))
            sources.extend([west, cleared])
            table_args.extend(["-WestTableQuote", west, "-ClearedTableQuote", cleared])
        if tuple(map(int, version.split("."))) >= (0, 1, 120):
            report["workspaceRestore"] = verify_workspace_restore(directory, activate)
        if tuple(map(int, version.split("."))) >= (0, 1, 119):
            report["officeOpen"] = verify_office_open(directory, activate)
        if tuple(map(int, version.split("."))) >= (0, 1, 118):
            report["startupChoice"] = verify_startup_choice(directory, activate)
        if tuple(map(int, version.split("."))) >= (0, 1, 117):
            report["localData"] = verify_local_data(directory, activate)
        if tuple(map(int, version.split("."))) >= (0, 1, 116):
            report["recentFiles"] = verify_recent_files(directory, activate)
        if tuple(map(int, version.split("."))) >= (0, 1, 114):
            report["indexUsage"] = verify_index_usage(directory, activate, cache=tuple(map(int, version.split("."))) >= (0, 1, 115))
        if tuple(map(int, version.split("."))) >= (0, 1, 112):
            report["folderSearch"] = verify_folder_search(directory, activate, progress=tuple(map(int, version.split("."))) >= (0, 1, 113))
        if tuple(map(int, version.split("."))) >= (0, 1, 111):
            report["themeColors"] = verify_grid_colors(directory, activate, themed=True)
            themed_quote = directory / "报价主题色/配色升序.xlsx"
            sources.append(themed_quote)
            table_args.extend(["-ThemedQuote", themed_quote])
        if tuple(map(int, version.split("."))) >= (0, 1, 110):
            report["gridColors"] = verify_grid_colors(directory, activate)
        if tuple(map(int, version.split("."))) >= (0, 1, 108):
            report["tableSort"] = verify_table_sort(directory, activate, styled=tuple(map(int, version.split("."))) >= (0, 1, 109))
            sorted_quote = directory / "结构化表排序/西区数量降序.xlsx"
            sources.append(sorted_quote)
            table_args.extend(["-SortedTableQuote", sorted_quote])
        report["deliveries"] = {str(p.relative_to(directory)): office_acceptance.digest(p) for p in sources}
        report["stage"] = "Microsoft Office reopen"
        observations = directory / "office-observations.json"
        repriced = directory / "Excel 改价.xlsx"
        revised = directory / "Word 改量.docx"
        run(*shell, "-File", Path(__file__).with_name("read_office_outputs.ps1"),
                  "-Quote", sources[0], "-Clauses", sources[1], "-TableContract", sources[2],
                  "-Repriced", repriced, "-Revised", revised, *mean_args, *lookup_args, *missing_args, *table_args, "-Observations", observations, cwd=directory, timeout=180)
        data = json.loads(observations.read_bytes())
        office_acceptance.validate_observations(data)
        if table_args:
            common = {"range": "$A$1:$D$6", "active": True, "values": ["East"]}
            expected_tables = [dict(common, hidden=[2, 3, 5, 10], subtotal=165),
                               dict(common, hidden=[3, 5], subtotal=270)]
            if "tableFilter" in report:
                expected_tables.extend([dict(common, values=["West"], hidden=[2, 4, 6, 10], subtotal=225),
                                        dict(common, active=False, values=[], hidden=[10], subtotal=495)])
            if data.get("structuredRows") != expected_tables:
                raise ValueError("桌面 Excel 读回的结构化表、筛选、隐藏行或重算金额有误")
            report["excelTableRows"] = data["structuredRows"]
        if "themeColors" in report:
            colors = data.get("themeColors", {})
            if (colors.get("amount") != 135 or colors.get("product") != "Pipe"
                    or colors.get("fill") != 0xD7B395 or colors.get("font") != 0x122A76
                    or colors.get("theme") != 5 or abs(colors.get("tint", 0) - 0.4) > 0.001):
                raise ValueError("桌面 Excel 读回的主题色、色调或排序位置有误")
            report["excelThemeColors"] = colors
        if "tableSort" in report:
            expected = {"items": ["Pipe", "Cable"], "amounts": [135, 90], "quantity": [9, 6],
                        "subtotal": 225, "hidden": [2, 4, 6, 10], "criteria": ["West"]}
            styled = report["tableSort"]["styledAmount"]
            expected["numberFormats"] = ["0.00" if styled else "General", "General"]
            if styled:
                expected["fillColor"] = 0xCCF2FF
            else:
                expected["fillColor"] = 0xFFFFFF
            if data.get("tableSort") != expected:
                raise ValueError("桌面 Excel 重开排序报价后的地区、顺序、行状态或金额不符")
            report["excelTableSort"] = data["tableSort"]
        if mean_args:
            if data.get("conditionalMeans") != {"before": [50, 50, 2], "after": [31, 31, 107]}:
                raise ValueError("Excel 重算条件均价或修复无匹配错误后的结果不符")
            report["excelConditionalMeans"] = data["conditionalMeans"]
        if lookup_args:
            if data.get("lookups") != {"before": [80.5, 80.5, "实施"], "after": [88, 88, "实施"]}:
                raise ValueError("桌面 Excel 查价公式的金额、名称或改价后的结果不符")
            report["excelLookups"] = data["lookups"]
        if missing_args:
            if data.get("missingPrices") != [["待询价", 4], [60, 4], [0, 4]]:
                raise ValueError("Excel 重算待询价、补价或零元时未保留原有引用错误")
            report["excelMissingPrices"] = data["missingPrices"]
        office_files = {p.name: office_acceptance.digest(p) for p in (repriced, revised)}
        report["officeCopies"] = office_files
        if tuple(map(int, version.split("."))) >= (0, 1, 87):
            report["stage"] = "Titora reopen of Office copies"
            copies = directory / "返回复核"
            activate("--verify-office-return", copies, repriced, revised)
            if (copies / "return.txt").read_text(encoding="utf-8") != "OK\n":
                raise ValueError("Titora 未完成回传报价和合同的编辑另存")
            final = [copies / "报价复核.xlsx", copies / "合同复核.docx"]
            report["returnedDeliveries"] = {p.name: office_acceptance.digest(p) for p in final}
            report["stage"] = "Microsoft Office final readback"
            readback = directory / "office-readback.json"
            run(*shell, "-File", Path(__file__).with_name("read_office_outputs.ps1"), "-ReadBack",
                "-Quote", final[0], "-Clauses", final[1], "-Observations", readback, cwd=directory, timeout=180)
            office_acceptance.validate_observations(json.loads(readback.read_bytes()), read_back=True)
            if report["returnedDeliveries"] != {p.name: office_acceptance.digest(p) for p in final}:
                raise ValueError("Office 复核期间返回交付件发生变化")
            report["finalReadbackSha256"] = office_acceptance.digest(readback)
        if office_files != {p.name: office_acceptance.digest(p) for p in (repriced, revised)}:
            raise ValueError("Office 改动副本在复核期间被改写")
        if report["deliveries"] != {str(p.relative_to(directory)): office_acceptance.digest(p) for p in sources}:
            raise ValueError("Office 重开后 Titora 原交付件发生变化")
        if office_acceptance.registration(shell, env, identity) != current:
            raise ValueError("验收期间 Windows 注册的 Titora 包发生变化")
        if office_acceptance.verify_installed_blocks(archive, current["location"]) != report["installedPayload"]:
            raise ValueError("验收期间安装目录发生变化")
        if office_acceptance.digest(archive) != report["sha256"]:
            raise ValueError("验收期间 MSIX 发生变化")
        report.update(status="passed", stage="complete", officeObservationsSha256=office_acceptance.digest(observations),
                      excelSavedSha256=office_acceptance.digest(repriced))
    except Exception as e:
        report.update(status="failed", error=str(e))
        raise
    finally:
        (directory / "office-result.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("prepare", "package"):
        action = sub.add_parser(name)
        action.add_argument("--offline", action="store_true")
        action.add_argument("--vclibs", type=Path, help="Microsoft 官方或 Windows SDK 中的 x64 VCLibs Desktop APPX")
    package = sub.choices["package"]
    package.add_argument("--output", type=Path, default=ROOT / "target/packages")
    package.add_argument("--payload-only", action="store_true",
                         help="运行工作区测试并核对工程包内容，适用于无图形会话的 CI")
    package.add_argument("--minimum-windows-version", metavar="10.0.BUILD.REVISION",
                         help="MSIX 安装下限，默认使用 Windows 构建主机的版本")
    package.add_argument("--windows-publisher", help="正式 MSIX 签名证书的 Subject")
    package.add_argument("--windows-signing-thumbprint", help="当前 Windows 用户证书库中的签名证书指纹")
    package.add_argument("--windows-timestamp-url", help="RFC 3161 时间戳服务")
    sub.add_parser("verify").add_argument("installer", type=Path)
    sub.choices["verify"].add_argument("--grid-clipboard", action="store_true",
                                       help="在独立测试桌面附加验证系统剪贴板与网格快捷键")
    sub.choices["verify"].add_argument("--rust-inputs", action="store_true",
                                       help="对当前源码版本按 Cargo.lock、目标依赖树及原始 crate 逐项核对包内声明")
    sign = sub.add_parser("sign-mac", help="用 Developer ID 将已验收的 PKG 签名到新文件")
    sign.add_argument("installer", type=Path)
    sign.add_argument("--output", required=True, type=Path)
    sign.add_argument("--application-identity", required=True)
    sign.add_argument("--installer-identity", required=True)
    sub.add_parser("verify-mac-distribution", help="核对 Developer ID、公证票据和安装安全策略").add_argument(
        "installer", type=Path)
    windows = sub.add_parser("verify-windows-distribution", help="核对 MSIX 发布者、受信任签名和时间戳")
    windows.add_argument("installer", type=Path)
    windows.add_argument("--publisher", required=True, help="预期发布证书的 Subject")
    windows.add_argument("--minimum-windows-version", metavar="10.0.BUILD.REVISION",
                         help="核对 MSIX 的预期安装下限")
    before = sub.add_parser("prepare-mac-first-install", help="记录首次安装前的系统状态和候选 PKG")
    before.add_argument("installer", type=Path)
    before.add_argument("--output", required=True, type=Path, help="保存安装前记录的新 JSON 文件")
    mac = sub.add_parser("verify-installed-mac", help="核对系统收据、已安装的应用与实际文档交付")
    mac.add_argument("installer", type=Path)
    mac.add_argument("--output", required=True, type=Path, help="保存系统验收记录的新目录")
    mac.add_argument("--fresh-from", type=Path, help="安装前生成的首次安装 JSON 记录")
    transition = mac.add_mutually_exclusive_group()
    transition.add_argument("--prepare-upgrade", action="store_true", help="由当前安装版本写入跨版本验收草稿")
    transition.add_argument("--upgrade-from", type=Path, help="用新版恢复已通过旧版验收的结果目录")
    office = sub.add_parser("verify-office", help="使用当前用户安装的 Windows 候选包及 Microsoft Excel、Word 核对交付")
    office.add_argument("installer", type=Path)
    office.add_argument("--output", required=True, type=Path, help="保存成品与实机报告的新目录")
    office.add_argument("--install", action="store_true", help="对当前用户安装或升级到提供的受信任 MSIX")
    upgrade = sub.add_parser("verify-upgrade")
    upgrade.add_argument("previous", type=Path)
    upgrade.add_argument("candidate", type=Path)
    win_upgrade = sub.add_parser("verify-windows-upgrade", help="为当前测试用户安装旧 MSIX 并升级至新版，验证四类草稿恢复")
    win_upgrade.add_argument("previous", type=Path)
    win_upgrade.add_argument("candidate", type=Path)
    win_upgrade.add_argument("--output", required=True, type=Path)
    win_transition = win_upgrade.add_mutually_exclusive_group()
    win_transition.add_argument("--prepare-only", action="store_true", help="完成旧版安装并生成草稿基线")
    win_transition.add_argument("--resume-from", type=Path, help="从已保存旧版草稿的结果目录续跑")
    args = parser.parse_args()
    flags = ["--offline"] if getattr(args, "offline", False) else []
    if getattr(args, "vclibs", None) is not None and os.name != "nt":
        parser.error("--vclibs 仅用于 Windows x64 MSIX")
    if args.command == "prepare":
        lock(flags)
        run("cargo", "fetch", "--locked", *flags, "--target", MAC, "--target", WIN)
        if os.name == "nt":
            if native_target() != WIN or sys.maxsize <= 2**32:
                raise ValueError("Windows 原生依赖准备需要 Windows x64 和 64 位 Python")
            framework = verified_framework(windows_vclibs.pick(args.offline, args.vclibs))
            wheel = pdfium_runtime.prepare(args.offline)
            runtime = pdfium_runtime.CACHE / "runtime"
            runtime.mkdir(exist_ok=True)
            pdfium_runtime.extract(wheel, runtime)
            vcpkg_root, _ = windows_native.prepare(args.offline, run)
            print(f"本地开发可将 PDFium 目录加入 PATH · {runtime}")
            print(f"本地开发的 VCPKG_ROOT · {vcpkg_root}")
            print(f"VCLibs Desktop {framework.version} · {framework.path}")
        return
    target = native_target()
    if args.command == "verify-windows-distribution":
        if target != WIN:
            raise ValueError("MSIX 分发包复核需要 Windows x64")
        result = verify_windows_distribution(args.installer.resolve(strict=True), args.publisher,
                                             minimum_windows_version=args.minimum_windows_version)
        print(json.dumps(result, ensure_ascii=False))
        return
    if args.command in ("sign-mac", "verify-mac-distribution"):
        if target != MAC:
            raise ValueError("macOS 分发包处理需要 Apple Silicon Mac")
        installer = args.installer.resolve(strict=True)
        if args.command == "sign-mac":
            result = sign_mac_candidate(installer, args.output.resolve(),
                                        args.application_identity, args.installer_identity)
        else:
            result = verify_mac_distribution(installer)
        print(json.dumps(result, ensure_ascii=False))
        return
    if args.command == "verify-windows-upgrade":
        verify_windows_upgrade(args.previous.resolve(strict=True), args.candidate.resolve(strict=True), args.output.resolve(),
                               prepare_only=args.prepare_only, resume_from=args.resume_from)
        status = "Windows 升级基线准备完成" if args.prepare_only else "Windows 系统升级与草稿恢复验收通过"
        print(f"{status} · {args.output / 'windows-upgrade.json'}")
        return
    if args.command == "prepare-mac-first-install":
        prepare_mac_first_install(args.installer.resolve(strict=True), args.output.resolve())
        print(f"macOS 首次安装前检查通过 · {args.output}")
        return
    if args.command == "verify-installed-mac":
        if args.fresh_from and args.upgrade_from:
            parser.error("--fresh-from 与 --upgrade-from 不能同时使用")
        verify_installed_mac(args.installer.resolve(strict=True), args.output.resolve(),
                             args.prepare_upgrade, args.upgrade_from, fresh_from=args.fresh_from)
        print(f"macOS 系统已安装版本验收通过 · {args.output / 'installed-mac.json'}")
        return
    if args.command == "verify-office":
        verify_installed_office(args.installer.resolve(strict=True), args.output.resolve(), args.install)
        print(f"已安装的 Titora 与 Microsoft Office 交付验收通过 · {args.output / 'office-result.json'}")
        return
    if args.command == "verify-upgrade":
        with tempfile.TemporaryDirectory() as tmp:
            verify_upgrade(args.previous.resolve(strict=True), args.candidate.resolve(strict=True), target, Path(tmp))
        return
    if args.command == "verify":
        with tempfile.TemporaryDirectory() as tmp:
            verify(args.installer.resolve(strict=True), target, Path(tmp), grid_clipboard=args.grid_clipboard, rust_inputs=args.rust_inputs)
        print("原生启动与保存验收通过")
        return
    signing = windows_signing_options(
        target, args.windows_publisher, args.windows_signing_thumbprint, args.windows_timestamp_url,
    )
    if args.minimum_windows_version is not None and target != WIN:
        parser.error("--minimum-windows-version 仅用于 Windows x64 MSIX")
    lock(flags)
    with tempfile.TemporaryDirectory() as tmp:
        runtime = Path(tmp)
        if target == WIN:
            pdfium_runtime.extract(pdfium_runtime.prepare(args.offline), runtime)
            os.environ["PATH"] = str(runtime) + os.pathsep + os.environ["PATH"]
        build_package(target, flags, args.output.resolve(), runtime, windows_signing=signing,
                      minimum_windows_version=args.minimum_windows_version, framework_path=args.vclibs,
                      payload_only=args.payload_only)


def build_package(target, flags, output, runtime, *, windows_signing=None, minimum_windows_version=None,
                  framework_path=None, payload_only=False):
    if target == WIN:
        if minimum_windows_version is not None:
            check_windows_target_versions(minimum_windows_version, windows_host_version())
        vcpkg_root, native_inputs = windows_native.check(run)
        framework = verified_framework(windows_vclibs.pick("--offline" in flags, framework_path))
        os.environ["VCPKG_ROOT"] = str(vcpkg_root)
        os.environ["PATH"] = str(print_runtime.prefix() / "bin") + os.pathsep + os.environ["PATH"]
        os.environ["VCPKGRS_TRIPLET"] = cmark_notices.TRIPLET
        if not os.environ.get("GPUI_FXC_PATH"):
            os.environ["GPUI_FXC_PATH"] = sdk_tool("fxc.exe")
    metadata = json.loads(run("cargo", "metadata", "--locked", *flags, "--no-deps",
                              "--format-version", "1", capture=True, encoding="utf-8"))
    version = version_parts(next(p["version"] for p in metadata["packages"] if p["name"] == "titora"))
    ext = "pkg" if target == MAC else "msix"
    suffix = "-release" if windows_signing else ""
    result = output / f"titora-{version}-{target}{suffix}.{ext}"
    if windows_signing and result.exists():
        raise FileExistsError(f"输出已经存在 · {result}")
    test = ["cargo", "test", "--locked", *flags, "--target", target]
    if payload_only:
        test.append("--release")
    run(*test, "--workspace")
    if target == WIN:
        run(*test, "-p", "titora-core",
            "--test", "tree_actions", "windows_recycle_and_restore", "--", "--ignored", "--exact")
        run(*test, "-p", "titora-core",
            "--test", "pdf_reading", "check_pdf_pixels", "--", "--ignored", "--exact")
        for case in ("extended_bidi_flags_keep_their_sequence_in_pdfium",
                     "page_local_flags_keep_occurrence_counts_and_positions"):
            run(*test, "-p", "titora-core",
                "--lib", f"pdfium_text::tests::{case}", "--", "--ignored", "--exact")
    build_args = ["cargo", "build", "--release", "--locked", *flags, "-p", "titora", "--target", target]
    markdown_inputs = None
    if target == WIN:
        messages = run(*build_args, "--message-format=json-render-diagnostics", capture=True, encoding="utf-8")
        core = next(p for p in metadata["packages"] if p["name"] == "titora-core")
        markdown_inputs = cmark_notices.link_inputs(
            messages, core["id"], expected_prefix=vcpkg_root / "installed" / cmark_notices.TRIPLET,
        )
    else:
        run(*build_args)
    exe = Path(metadata["target_directory"]) / target / "release" / ("titora" if target == MAC else "titora.exe")
    output.mkdir(parents=True, exist_ok=True)
    vclibs = None
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        work = Path(tmp)
        package = work / result.name
        if target == MAC:
            pack_mac(exe, version, work, package)
        else:
            identity = windows_signing.identity if windows_signing else ENGINEERING_IDENTITY
            vclibs = pack_win(exe, version, work, package, runtime, markdown_inputs=markdown_inputs, identity=identity,
                             minimum_windows_version=minimum_windows_version, native_inputs=native_inputs,
                             framework=framework)
            if vclibs is not None:
                windows_vclibs.publish(framework, work)
            if windows_signing:
                manifest = read_windows_archive_manifest(package)
                if windows_manifest(manifest) != (version, identity):
                    raise ValueError("待签名 MSIX 的版本、包名或发布者不符")
                minimum, _ = windows_target_versions(manifest)
                if minimum_windows_version is not None and minimum != minimum_windows_version:
                    raise ValueError("待签名 MSIX 的最低 Windows 版本与构建参数不符")
                run(sdk_tool("signtool.exe"), "sign", "/sha1", windows_signing.thumbprint, "/fd", "SHA256",
                    "/tr", windows_signing.timestamp_url, "/td", "SHA256", package, timeout=120)
        if payload_only:
            verify_package_payload(package, target, work)
            print("工程包内容核验通过 · 图形会话验收单独执行")
        else:
            verify(package, target, work)
        with package.open("rb") as f:
            digest = hashlib.file_digest(f, "sha256").hexdigest()
        if vclibs is not None:
            framework_output = windows_vclibs.publish(framework, output)
            print(f"{framework_output}  SHA-256 {framework.sha256}")
        if windows_signing:
            os.link(package, result)
        else:
            package.replace(result)
        print(f"{result}  SHA-256 {digest}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError, ET.ParseError, BadZipFile) as error:
        sys.exit(f"构建验收失败 · {error}")
