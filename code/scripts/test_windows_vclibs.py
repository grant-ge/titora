import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import xml.etree.ElementTree as ET
from zipfile import ZipFile

import build_desktop as build
import windows_vclibs as vclibs


class WindowsVclibsTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def make_framework(self, path, version="14.0.33321.0", architecture="x64"):
        manifest = ET.Element(vclibs.NS + "Package")
        ET.SubElement(manifest, vclibs.NS + "Identity", Name=vclibs.NAME, Publisher=vclibs.PUBLISHER,
                      Version=version, ProcessorArchitecture=architecture)
        properties = ET.SubElement(manifest, vclibs.NS + "Properties")
        ET.SubElement(properties, vclibs.NS + "Framework").text = "true"
        with ZipFile(path, "w") as archive:
            archive.writestr("AppxManifest.xml", ET.tostring(manifest))
            archive.writestr("AppxSignature.p7x", b"signature fixture")
            archive.writestr("msvcp140.dll", b"msvcp fixture")
            archive.writestr("vcruntime140.dll", b"vcruntime fixture")
            archive.writestr("nested/extra.dll", b"leave in framework")
        return path

    def build_package(self, record, *, minimum=None):
        package = self.root / "DocOne.msix"
        manifest = build.windows_manifest_text("0.1.126", "10.0.26100.0", framework_record=record)
        if minimum is not None:
            manifest = manifest.replace(f'MinVersion="{record["minVersion"]}"', f'MinVersion="{minimum}"')
        with ZipFile(package, "w") as archive:
            archive.writestr("AppxManifest.xml", manifest)
            if record:
                archive.writestr(vclibs.RECORD.as_posix(), json.dumps(record))
        return package

    def build_record(self, fw):
        (self.root / "pdfium.dll").touch()
        return vclibs.build_record(self.root, fw, lambda binary: {
            "docone.exe": {"kernel32.dll", "vcruntime140.dll"}, "pdfium.dll": {"msvcp140.dll"},
        }[binary.name])

    def test_framework_dependency_and_appx_stay_bound_to_packaged_imports(self):
        fw = vclibs.inspect(self.make_framework(self.root / "retail.appx"))
        record = self.build_record(fw)
        self.assertEqual(record["requiredDlls"], ["msvcp140.dll", "vcruntime140.dll"])
        package = self.build_package(record)
        self.assertEqual(build.windows_framework_record(package), record)
        sidecar = vclibs.publish(fw, self.root)
        self.assertEqual(vclibs.sidecar(package, record).sha256, fw.sha256)
        expanded = self.root / "expanded"
        expanded.mkdir()
        vclibs.stage_for_smoke(vclibs.sidecar(package, record), expanded)
        self.assertEqual({p.name for p in expanded.iterdir()}, {"msvcp140.dll", "vcruntime140.dll"})
        with ZipFile(package) as archive:
            self.assertNotIn("vcruntime140.dll", archive.namelist())
        with self.assertRaisesRegex(ValueError, "版本声明不匹配"):
            build.windows_framework_record(self.build_package(record, minimum="14.0.30035.0"))
        sidecar.unlink()
        self.make_framework(sidecar, version="14.0.33728.0")
        with self.assertRaisesRegex(ValueError, "与 MSIX 构建记录不符"):
            vclibs.sidecar(package, record)

    def test_missing_debug_dll_and_wrong_architecture_fail_early(self):
        with self.assertRaisesRegex(ValueError, "x64"):
            vclibs.inspect(self.make_framework(self.root / "arm.appx", architecture="arm64"))
        fw = vclibs.inspect(self.make_framework(self.root / "retail.appx"))
        with self.assertRaisesRegex(ValueError, "vcruntime140d.dll"):
            vclibs.build_record(self.root, fw, lambda binary: {"vcruntime140d.dll"})

    def test_offline_prepare_rejects_altered_cached_appx(self):
        asset = self.make_framework(self.root / "source.appx")
        content = asset.read_bytes()
        cache = self.root / "cache"
        with (patch.object(vclibs, "CACHE", cache), patch.object(vclibs, "DEFAULT_SHA", vclibs.digest(asset)),
              patch.object(vclibs.urllib.request, "urlopen", return_value=io.BytesIO(content)) as download):
            target = vclibs.prepare(False)
            self.assertEqual(vclibs.prepare(True), target)
            target.write_bytes(b"tampered")
            with self.assertRaisesRegex(ValueError, "缺少匹配"):
                vclibs.prepare(True)
        download.assert_called_once()

    def test_sdk_retail_precedes_download_and_explicit_input_overrides_it(self):
        retail = (self.root / "Microsoft SDKs/Windows Kits/10/ExtensionSDKs/"
                  "Microsoft.VCLibs.Desktop/14.0/Appx/Retail/x64")
        retail.mkdir(parents=True)
        old = self.make_framework(retail / "old.appx")
        new = self.make_framework(retail / "new.appx", version="14.0.33728.0")
        with (patch.dict(os.environ, {"ProgramFiles(x86)": str(self.root)}),
              patch.object(vclibs, "prepare") as prepare):
            self.assertEqual(vclibs.pick(True), new)
            self.assertEqual(vclibs.pick(True, old), old.resolve())
        prepare.assert_not_called()

    def test_installer_supplies_dependency_for_clean_user_and_reuses_registered_framework(self):
        fw = vclibs.inspect(self.make_framework(self.root / "retail.appx"))
        package = self.build_package(self.build_record(fw))
        for registration in (None, {"fullName": "existing", "version": "14.0.33728.0"}):
            with (patch.object(build, "registered_vclibs", return_value=registration),
                  patch.object(build, "verify_framework_sidecar", return_value=fw) as verify,
                  patch.object(build, "run") as run):
                build.install_msix(["powershell"], {}, package)
                self.assertEqual("-DependencyPath" in run.call_args.args[-1], registration is None)
                if registration is None:
                    self.assertEqual(run.call_args.kwargs["env"]["DOCONE_VCLIBS_APPX"], str(fw.path))
                    verify.assert_called_once()
                else:
                    verify.assert_not_called()
