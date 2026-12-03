import hashlib
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import windows_native


class WindowsNativeTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.cache = Path(temp.name)
        self.lock = json.loads(windows_native.LOCK.read_bytes())
        self.tool = b"vcpkg test input"
        self.lock["tool"]["sha256"] = hashlib.sha256(self.tool).hexdigest()
        lock_path = self.cache / "lock.json"
        lock_path.write_text(json.dumps(self.lock))
        self.enterContext(patch.object(windows_native, "LOCK", lock_path))
        self.enterContext(patch.object(windows_native, "CACHE", self.cache))
        self.root = self.cache / self.lock["commit"][:12]
        self.root.mkdir()
        (self.root / ".vcpkg-root").touch()
        (self.root / "vcpkg.exe").write_bytes(self.tool)
        (self.root / "versions").mkdir()
        specs = ("pango", "libjpeg-turbo", "cairo", "cmark-gfm")
        baseline = {port: {"baseline": "1.2.3", "port-version": int(port == "pango")} for port in specs}
        (self.root / "versions/baseline.json").write_text(json.dumps({"default": baseline}))
        self.status = self.root / "installed/vcpkg/status"
        self.status.parent.mkdir(parents=True)
        status = []
        for port in specs:
            triplet = "x64-windows-static-md" if port == "cmark-gfm" else "x64-windows"
            status.append(f"Package: {port}\nVersion: 1.2.3\n"
                          f"Port-Version: {int(port == 'pango')}\nArchitecture: {triplet}\nStatus: install ok installed")
        status.append("Package: pango\nFeature: introspection\nArchitecture: x64-windows\nStatus: install ok installed")
        self.status.write_text("\n\n".join(status))
        for filename in ("x64-windows/include/pango-1.0/pango/pangocairo.h", "x64-windows/include/turbojpeg.h",
                         "x64-windows/lib/turbojpeg.lib", "x64-windows-static-md/lib/cmark-gfm_static.lib",
                         "x64-windows-static-md/lib/cmark-gfm-extensions_static.lib"):
            asset = self.root / "installed" / filename
            asset.parent.mkdir(exist_ok=True, parents=True)
            asset.touch()
        self.run = Mock(side_effect=lambda *args, **kwargs: self.lock["commit"] + "\n"
                        if args[:2] == ("git", "rev-parse") else "")

    def test_offline_prepare_validates_direct_and_transitive_ports_without_installing(self):
        with patch.object(windows_native.urllib.request, "urlopen") as get:
            root, record = windows_native.prepare(True, self.run)
            get.assert_not_called()
        self.assertEqual(root, self.root)
        self.assertEqual(record["ports"]["x64-windows"]["pango"], {"version": "1.2.3", "portVersion": 1})
        self.assertIn("cairo", record["ports"]["x64-windows"])
        self.assertEqual([call.args[:2] for call in self.run.call_args_list], [("git", "rev-parse"), ("git", "status")])
        self.status.write_text(self.status.read_text().replace("Package: cairo\nVersion: 1.2.3",
                                                                "Package: cairo\nVersion: 1.2.4"))
        with self.assertRaisesRegex(ValueError, "cairo"):
            windows_native.prepare(True, self.run)

    def test_prepare_restores_a_modified_tool_and_uses_the_pinned_ports(self):
        (self.root / "vcpkg.exe").write_bytes(b"modified")
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            windows_native.prepare(True, self.run)
        with (patch.dict(os.environ, {"VCPKG_ROOT": "legacy", "VCPKG_OVERLAY_PORTS": "external"}),
              patch.object(windows_native.urllib.request, "urlopen", return_value=io.BytesIO(self.tool)) as get):
            windows_native.prepare(False, self.run)
        get.assert_called_once_with(self.lock["tool"]["url"], timeout=60)
        self.assertEqual((self.root / "vcpkg.exe").read_bytes(), self.tool)
        install, = [call for call in self.run.call_args_list if call.args[1] == "install"]
        self.assertEqual(install.args, (self.root / "vcpkg.exe", "install", "--classic", "--disable-metrics",
                                       "--host-triplet", "x64-windows", "pango:x64-windows",
                                       "libjpeg-turbo:x64-windows", "cmark-gfm:x64-windows-static-md"))
        self.assertEqual(install.kwargs["env"]["VCPKG_ROOT"], str(self.root))
        self.assertNotIn("VCPKG_OVERLAY_PORTS", install.kwargs["env"])

    def test_modified_checkout_stops_before_any_install_or_download(self):
        def modified(*args, **kwargs):
            return (self.lock["commit"] + "\n" if args[:2] == ("git", "rev-parse") else
                    " M ports/cmark-gfm/portfile.cmake\n")

        with patch.object(windows_native.urllib.request, "urlopen") as get:
            with self.assertRaisesRegex(ValueError, "配方已修改"):
                windows_native.prepare(False, modified)
            get.assert_not_called()
