import base64
from copy import deepcopy
import hashlib
import io
import json
import zipfile
import os
from pathlib import Path
import platform
import shutil
import struct
import tempfile
import tarfile
import tomllib
import unittest
from xml.etree import ElementTree as ET
from urllib.parse import quote
from unittest.mock import patch

import build_desktop as build
import make_pdf_fixtures


def cmark_fixture(root):
    module = build.cmark_notices
    prefix = root / "installed" / module.TRIPLET
    files = [prefix / "lib" / (name + ".lib") for name in module.LIBRARIES]
    files.append(prefix / "share/cmark-gfm/copyright")
    for f in files:
        f.parent.mkdir(exist_ok=True, parents=True)
        f.write_bytes(("test fixture " + f.name).encode())
    info = prefix.parent / "vcpkg/info"
    info.mkdir(parents=True, exist_ok=True)
    listing = info / f"cmark-gfm_fixture-version_{module.TRIPLET}.list"
    listing.write_text("\n".join(f.relative_to(prefix.parent).as_posix() for f in files))
    event = dict(reason="build-script-executed", package_id="core", linked_libs=list(module.LIBRARIES),
                 linked_paths=["native=" + str(prefix / "lib")])
    return event, listing


BOOK_UTIS = {"org.idpf.epub-container", "org.kobo.kepub", "com.amazon.mobi",
             "org.fictionbook.document", "local.titora.comic-book", "org.djvu.djvu"}
BOOK_EXTENSIONS = {".epub", ".kepub", ".mobi", ".azw", ".azw3", ".azw4", ".prc",
                   ".fb2", ".fbz", ".cbz", ".cbr", ".cb7", ".djvu", ".djv"}


class PackageTests(unittest.TestCase):
    def test_packaged_pdf_fixtures_match_their_authored_generator(self):
        with tempfile.TemporaryDirectory() as tmp:
            generated = Path(tmp)
            make_pdf_fixtures.generate(generated)
            self.assertEqual(sorted(p.name for p in generated.iterdir()), [
                "rtl-ligature.pdf", "tagged-flags.pdf", "type1-subset.pdf",
            ])
            for path in generated.iterdir():
                self.assertEqual(path.read_bytes(), (make_pdf_fixtures.FIXTURES / path.name).read_bytes(), path.name)

    def test_mac_payload_survives_installer_round_trip(self):
        if (platform.system(), platform.machine()) != ("Darwin", "arm64"):
            self.skipTest("Apple Silicon package tools required")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            source = work / "fixture.c"
            source.write_text("int main(void) { return 0; }", encoding="utf-8")
            exe = work / "fixture"
            build.run("cc", "-arch", "arm64", source, "-o", exe)
            package = work / "fixture.pkg"
            build.pack_mac(exe, "0.1.0", work, package)
            extracted, version = build.unpack_mac(package, work)
            self.assertEqual(version, "0.1.0")
            self.assertEqual(extracted.read_bytes(), (work / "payload/DocOne.app/Contents/MacOS/docone").read_bytes())
            build.run(extracted)
            with self.assertRaisesRegex(ValueError, "Developer ID Installer"):
                build.verify_mac_distribution(package)
            with self.assertRaisesRegex(ValueError, "Hardened Runtime"):
                build.mac_application_signer(extracted.parents[2])
            (extracted.parent.parent / "Resources/Titora.icns").write_bytes(b"modified")
            with self.assertRaises(build.subprocess.CalledProcessError):
                build.run("codesign", "--verify", "--strict", extracted.parents[2])

    def test_titora_mac_bundle_and_executable_names(self):
        self.assertEqual(build.mac_app_name("0.1.131"), "DocOne.app")
        self.assertEqual(build.mac_app_name("0.1.132"), "Titora.app")
        app = Path(build.mac_app_name("0.1.132"))
        self.assertEqual(build.mac_executable_name(app), "Titora")
        build.verify_mac_payload_listing({"Contents/MacOS/Titora": "hash"},
                                         "./Titora.app/Contents/MacOS/Titora", app.name)

    def test_mac_distribution_requires_ticket_and_gatekeeper_for_same_installer(self):
        with tempfile.TemporaryDirectory() as tmp:
            pkg = Path(tmp) / "DocOne.pkg"
            pkg.write_bytes(b"fixture")
            app = Path(tmp) / "DocOne.app"
            exe = app / "Contents/MacOS/docone"
            with (patch.object(build, "mac_installer_signer", return_value="installer") as sign,
                  patch.object(build, "unpack_mac", return_value=(exe, "0.1.120")),
                  patch.object(build, "mac_application_signer", return_value="application") as code,
                  patch.object(build.rust_notices, "verify_embedded_icons"),
                  patch.object(build, "run") as command):
                result = build.verify_mac_distribution(pkg)
                self.assertEqual(result["sha256"], hashlib.sha256(b"fixture").hexdigest())
                sign.assert_called_once_with(pkg)
                code.assert_called_once_with(app)
                self.assertEqual([call.args for call in command.call_args_list],
                                 [("xcrun", "stapler", "validate", pkg),
                                  ("/usr/sbin/spctl", "--assess", "--type", "install", "--verbose=2", pkg)])
                command.side_effect = build.subprocess.CalledProcessError(1, "stapler")
                with self.assertRaises(build.subprocess.CalledProcessError):
                    build.verify_mac_distribution(pkg)
                self.assertEqual(command.call_count, 3)

    def test_mac_distribution_signers_require_trusted_timestamps(self):
        installer = "Developer ID Installer: DocOne (ABCDEF1234)"
        application = "Developer ID Application: DocOne (ABCDEF1234)"
        pkg = Path("DocOne.pkg")
        app = Path("DocOne.app")
        chain = f"Certificate Chain:\n    1. {installer}\n"
        with patch.object(build, "run", return_value=chain + "Signed with a trusted timestamp on: Date"):
            self.assertEqual(build.mac_installer_signer(pkg), installer)
        with patch.object(build, "run", return_value=chain):
            with self.assertRaisesRegex(ValueError, "安全时间戳"):
                build.mac_installer_signer(pkg)
        signature = f"CodeDirectory v=20500 size=704 flags=0x10000(runtime) hashes=17\nAuthority={application}\n"
        with patch.object(build.subprocess, "run") as codesign:
            codesign.return_value.stdout = signature + "Timestamp=Date\n"
            self.assertEqual(build.mac_application_signer(app), application)
            codesign.return_value.stdout = signature + "Signed Time=Date\n"
            with self.assertRaisesRegex(ValueError, "安全时间戳"):
                build.mac_application_signer(app)

    def test_mac_receipt_requires_candidate_version_on_system_volume(self):
        receipt = {"pkgid": build.BUNDLE + ".pkg", "volume": "/", "install-location": "Applications",
                   "pkg-version": "0.1.90"}
        build.verify_mac_receipt(receipt, "0.1.90")
        for key, value in (("pkg-version", "0.1.89"), ("pkgid", "another.pkg"),
                           ("volume", "/Volumes/Test"), ("install-location", "/Users/test/Applications")):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "系统收据"):
                build.verify_mac_receipt({**receipt, key: value}, "0.1.90")

    def test_mac_install_matches_receipted_bytes_and_rejects_substitutions(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "payload"
            source.mkdir()
            (source / "docone").write_bytes(b"candidate")
            app = Path(tmp) / "DocOne.app"
            shutil.copytree(source, app)
            listing = "./DocOne.app/docone"
            expected = {"docone": hashlib.sha256(b"candidate").hexdigest()}
            self.assertEqual(build.compare_mac_install(source, app, listing), expected)
            with self.assertRaisesRegex(ValueError, "清单"):
                build.compare_mac_install(source, app, "")
            (app / "extra").touch()
            with self.assertRaisesRegex(ValueError, "extra"):
                build.compare_mac_install(source, app, listing)
            (app / "extra").unlink()
            (app / "docone").write_bytes(b"old build")
            with self.assertRaisesRegex(ValueError, "docone"):
                build.compare_mac_install(source, app, listing)
            (app / "docone").unlink()
            with self.assertRaisesRegex(ValueError, "docone"):
                build.compare_mac_install(source, app, listing)
            if os.name != "nt":
                (app / "docone").symlink_to(source / "docone")
                with self.assertRaisesRegex(ValueError, "文件类型"):
                    build.compare_mac_install(source, app, listing)

    def test_mac_first_install_baseline_checks_receipts_bundle_and_candidate_inventory(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            archive = base / "candidate.pkg"
            archive.write_bytes(b"candidate")
            exe = base / "payload/DocOne.app/Contents/MacOS/docone"
            exe.parent.mkdir(parents=True)
            exe.write_bytes(b"exe")
            installed = base / "Applications/DocOne.app"
            output = base / "baseline.json"
            listing = "./DocOne.app/Contents/MacOS/docone\n"
            with (patch.object(build, "native_target", return_value=build.MAC),
                  patch.object(build, "MAC_APPLICATIONS", installed.parent),
                  patch.object(build, "unpack_mac", return_value=(exe, "0.1.121")),
                  patch.object(build, "mac_applications_volume_sha256", return_value="volume hash"),
                  patch.object(build, "run") as invoke):
                invoke.side_effect = [listing, "com.example.other\n" + build.BUNDLE + ".pkg\n"]
                with self.assertRaisesRegex(ValueError, "已有 Titora 安装收据"):
                    build.prepare_mac_first_install(archive, output)
                self.assertFalse(output.exists())
                installed.mkdir(parents=True)
                invoke.side_effect = [listing, "com.example.other\n"]
                with self.assertRaisesRegex(ValueError, "已有 DocOne.app"):
                    build.prepare_mac_first_install(archive, output)
                self.assertFalse(output.exists())
                installed.rmdir()
                invoke.side_effect = [listing + "./DocOne.app/extra\n"]
                with self.assertRaisesRegex(ValueError, "文件清单"):
                    build.prepare_mac_first_install(archive, output)
                self.assertFalse(output.exists())
                invoke.side_effect = [listing, "com.example.other\n"]
                build.prepare_mac_first_install(archive, output)
                data = json.loads(output.read_bytes())
                self.assertEqual(data["sha256"], hashlib.sha256(b"candidate").hexdigest())
                self.assertEqual((data["receiptAbsent"], data["appAbsent"], data["payloadFiles"]), (True, True, 1))
                self.assertEqual(data["applicationsVolumeSha256"], "volume hash")
                with self.assertRaises(FileExistsError):
                    build.prepare_mac_first_install(archive, output)

    def test_mac_installed_verifier_binds_fresh_install_to_package_volume_and_receipt(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            archive = base / "candidate.pkg"
            archive.write_bytes(b"candidate")
            candidate = base / "DocOne.app/Contents/MacOS/docone"
            baseline = base / "baseline.json"
            receipt = {"pkgid": build.BUNDLE + ".pkg", "pkg-version": "0.1.0", "volume": "/",
                       "install-location": "Applications", "install-time": 101}
            initial = {"kind": "docone-mac-before-install", "version": "0.1.0",
                       "sha256": build.office_acceptance.digest(archive), "packageId": build.BUNDLE + ".pkg",
                       "installedApp": str(build.MAC_APPLICATIONS / "DocOne.app"), "receiptAbsent": True, "appAbsent": True,
                       "applicationsVolumeSha256": "test volume", "recordedAtUnix": 100}
            for scenario, changes in (("good", {}), ("package", {"sha256": "another pkg"}),
                                      ("version", {"version": "0.1.1"}),
                                      ("volume", {"applicationsVolumeSha256": "another volume"}),
                                      ("time", {"recordedAtUnix": 102}), ("old app", {"appAbsent": False})):
                with (self.subTest(scenario=scenario),
                      patch.object(build, "native_target", return_value=build.MAC),
                      patch.object(build, "unpack_mac", return_value=(candidate, "0.1.0")),
                      patch.object(build, "read_mac_receipt", return_value=receipt) as receipts,
                      patch.object(build, "mac_applications_volume_sha256", return_value="test volume"),
                      patch.object(build, "run"), patch.object(build, "verify_arm"),
                      patch.object(build, "compare_mac_install", return_value={"Contents/MacOS/docone": "hash"}),
                      patch.object(build, "verify_outputs"),
                      patch.object(build, "launch_mac") as launch):
                    baseline.write_text(json.dumps({**initial, **changes}))
                    output = base / scenario
                    if scenario == "good":
                        build.verify_installed_mac(archive, output, False, None, fresh_from=baseline)
                        report = json.loads((output / "installed-mac.json").read_bytes())
                        self.assertEqual(report["status"], "passed")
                        self.assertEqual(report["firstInstall"]["installedAtUnix"], 101)
                        self.assertEqual(report["firstInstall"]["baselineSha256"], build.office_acceptance.digest(baseline))
                        self.assertEqual(receipts.call_count, 2)
                        launch.assert_called_once()
                    else:
                        with self.assertRaises(ValueError):
                            build.verify_installed_mac(archive, output, False, None, fresh_from=baseline)
                        report = json.loads((output / "installed-mac.json").read_bytes())
                        self.assertEqual((report["status"], report["stage"]), ("failed", "first install baseline"))
                        launch.assert_not_called()

    def test_installed_upgrade_checks_old_sources_and_requires_new_app_to_read_both_profiles(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            source = base / "原件.md"
            source.write_bytes(b"source")
            digest = build.office_acceptance.digest(source)
            prior = {"status": "passed", "version": "0.1.89", "sha256": "old package",
                     "upgradeOriginals": {source.name: digest}}
            (base / "installed-mac.json").write_text(json.dumps(prior), encoding="utf-8")
            with patch.object(build, "run_recovery_phase") as launch, patch.object(build, "verify_recovery_outputs") as check:
                with self.assertRaisesRegex(ValueError, "高于"):
                    build.resume_installed_mac_upgrade(["app"], base, "0.1.89")
                source.write_bytes(b"edited")
                with self.assertRaisesRegex(ValueError, "变化"):
                    build.resume_installed_mac_upgrade(["app"], base, "0.1.90")
                launch.assert_not_called()
                source.write_bytes(b"source")
                result = build.resume_installed_mac_upgrade(["app"], base, "0.1.90")
                self.assertEqual(result["fromVersion"], "0.1.89")
                self.assertEqual([(c.args[1], c.args[2]) for c in launch.call_args_list],
                                 [(base / "合同报价", "selections"), (base / "客户 文档", "pdf")])
                check.assert_called_once_with(base / "合同报价", base / "客户 文档", {source: bytes.fromhex(digest)})
                (base / "客户 文档").mkdir()
                (base / "客户 文档/recovery-pdf.txt").touch()
                with self.assertRaisesRegex(ValueError, "已用于"):
                    build.resume_installed_mac_upgrade(["app"], base, "0.1.90")
                self.assertEqual(launch.call_count, 2)

    def test_installed_upgrade_can_retry_from_the_same_old_profile_after_a_reader_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            previous = root / "before"
            office = previous / "合同报价"
            files = previous / "客户 文档"
            office.mkdir(parents=True)
            files.mkdir()
            original = office / "签署合同.docx"
            original.write_bytes(b"old original")
            for directory in (office, files):
                state = directory / "state"
                state.mkdir()
                (state / "session.json").write_text("{}")
            record = {"status": "passed", "version": "0.1.121", "sha256": "old pkg",
                      "upgradeOriginals": {original.relative_to(previous).as_posix():
                                           build.office_acceptance.digest(original)}}
            (previous / "installed-mac.json").write_text(json.dumps(record))
            expected = {path.relative_to(previous): path.read_bytes()
                        for path in previous.rglob("*") if path.is_file()}
            mode = "fail"
            calls = []

            def launch(command, directory, phase, cwd, env, *, replay_from):
                calls.append((directory, phase, replay_from))
                directory.mkdir()
                (directory / f"recovery-{phase}.txt").write_text("OK\n")
                if mode == "fail" and phase == "pdf":
                    raise ValueError("reader stopped")

            with (patch.object(build, "run_recovery_phase", side_effect=launch),
                  patch.object(build, "verify_recovery_outputs") as verify):
                with self.assertRaisesRegex(ValueError, "reader stopped"):
                    build.resume_installed_mac_upgrade(["app"], previous, "0.1.122", replay=root / "first")
                verify.assert_not_called()
                self.assertTrue((root / "first" / office.name / "recovery-selections.txt").is_file())
                mode = "pass"
                attempt = root / "second"
                report = build.resume_installed_mac_upgrade(["app"], previous, "0.1.122", replay=attempt)
                self.assertEqual(report["recoveryResults"], str(attempt))
                self.assertEqual(report["preservedProfileFiles"], 3)
                self.assertEqual(calls[-2:], [(attempt / office.name, "selections", office),
                                              (attempt / files.name, "pdf", files)])
                verify.assert_called_once_with(
                    attempt / office.name, attempt / files.name,
                    {original: hashlib.sha256(b"old original").digest()}, source_office=office,
                )
            self.assertEqual({path.relative_to(previous): path.read_bytes()
                              for path in previous.rglob("*") if path.is_file()}, expected)

    def test_pdfium_runtime_includes_the_binary_and_notices_and_checks_digest(self):
        runtime = build.pdfium_runtime
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            wheel = work / runtime.WHEEL
            with zipfile.ZipFile(wheel, "w") as contents:
                contents.writestr("pypdfium2_raw/pdfium.dll", b"test library")
                contents.writestr("pypdfium2_raw/__init__.py", b"unused")
                contents.writestr(runtime.LICENSE_PREFIX + "LICENSES/BSD-3-Clause.txt", b"notice A")
                contents.writestr(runtime.LICENSE_PREFIX + "data/windows_x64/BUILD_LICENSES/pdfium.txt", b"notice B")
            output = work / "runtime"
            output.mkdir()
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                runtime.extract(wheel, output)
            self.assertEqual(list(output.iterdir()), [])
            with patch.object(runtime, "SHA256", hashlib.sha256(wheel.read_bytes()).hexdigest()):
                runtime.extract(wheel, output)
                with patch.object(Path, "replace", side_effect=AssertionError("unchanged DLL was replaced")):
                    runtime.extract(wheel, output)
            self.assertEqual((output / "pdfium.dll").read_bytes(), b"test library")
            self.assertEqual((output / runtime.NOTICES / "data/windows_x64/BUILD_LICENSES/pdfium.txt").read_bytes(), b"notice B")
            self.assertFalse(list(output.rglob("*.py")))

    def test_pinned_pdfium_payload_requires_all_notice_bytes_and_dll(self):
        runtime = build.pdfium_runtime
        wheel = runtime.CACHE / runtime.WHEEL
        if not wheel.is_file():
            self.skipTest("需要锁定的 Windows PDFium 缓存")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            runtime.extract(wheel, root)
            runtime.check_pinned_payload(root)
            icu = next(root.rglob("icu.txt"))
            original = icu.read_bytes()
            icu.unlink()
            with self.assertRaisesRegex(ValueError, "icu.txt"):
                runtime.check_pinned_payload(root)
            icu.write_bytes(original[:-1])
            with self.assertRaisesRegex(ValueError, "icu.txt"):
                runtime.check_pinned_payload(root)
            icu.write_bytes(original)
            (root / "pdfium.dll").write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "pdfium.dll"):
                runtime.check_pinned_payload(root)

    def test_notice_page_preserves_unresolved_attribution_and_escapes_excerpts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = root / "licenses/rust/texts"
            files.mkdir(parents=True)
            excerpt = b'authors = ["A <author@example.com> & B"]'
            digest = hashlib.sha256(excerpt).hexdigest()
            (files / (digest + ".txt")).write_bytes(excerpt)
            catalog = dict(target=build.MAC, version="0.1.88", packages=[
                dict(name="sample", version="1.0", license="MIT", notices={},
                     declarations={"Cargo.toml#L1-L1": digest}, standard_terms={"MIT": digest})])
            (files.parent / "index.json").write_text(json.dumps(catalog))
            page = root / "licenses/index.html"
            build.notice_page.apply(root, build.MAC, "0.1.87", verify=True)
            self.assertFalse(page.exists())
            build.notice_page.apply(root, build.MAC, "0.1.88")
            html = page.read_text(encoding="utf-8")
            self.assertIn("尚缺独立许可文件", html)
            self.assertIn("&lt;author@example.com&gt; &amp; B", html)
            self.assertIn(f'href="rust/texts/{digest}.txt"', html)
            build.notice_page.apply(root, build.MAC, "0.1.88", verify=True)
            page.write_text(html.replace("尚缺", "已有"), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "声明页面"):
                build.notice_page.apply(root, build.MAC, "0.1.88", verify=True)

    def test_pdfium_prepare_repairs_corrupt_cache_only_after_verification(self):
        runtime = build.pdfium_runtime
        valid = b"pinned dependency"
        with tempfile.TemporaryDirectory() as tmp, patch.object(runtime, "CACHE", Path(tmp)), \
             patch.object(runtime, "SHA256", hashlib.sha256(valid).hexdigest()):
            wheel = Path(tmp) / runtime.WHEEL
            wheel.write_bytes(b"incomplete cache")
            with patch.object(runtime.urllib.request, "urlopen", side_effect=AssertionError), \
                 self.assertRaisesRegex(ValueError, "SHA-256"):
                runtime.prepare(True)
            with patch.object(runtime.urllib.request, "urlopen", return_value=io.BytesIO(b"wrong download")), \
                 self.assertRaisesRegex(ValueError, "SHA-256"):
                runtime.prepare(False)
            self.assertEqual(wheel.read_bytes(), b"incomplete cache")
            with patch.object(runtime.urllib.request, "urlopen", return_value=io.BytesIO(valid)):
                self.assertEqual(runtime.prepare(False), wheel)
            self.assertEqual(runtime.prepare(True).read_bytes(), valid)

    def test_print_runtime_packages_transitive_dlls_and_checks_their_notices(self):
        runtime = build.print_runtime
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            prefix = work / "installed/x64-windows"
            info = prefix.parent / "vcpkg/info"
            info.mkdir(parents=True)
            (prefix / "bin").mkdir(parents=True)
            graph = {"docone.exe": ["cairo-2.dll", "pangocairo-1.0-0.dll", "turbojpeg.dll"],
                     "pangocairo-1.0-0.dll": ["glib.dll", "cairo-2.dll", "kernel32.dll"]}
            for name, owner in [("cairo-2","cairo"), ("pangocairo-1.0-0","pango"),
                                ("turbojpeg","libjpeg-turbo"), ("glib","glib"), ("unused","unused")]:
                (prefix / f"bin/{name}.dll").write_bytes(name.encode())
                share = prefix / "share" / owner
                share.mkdir(parents=True)
                (share / "copyright").write_text("notice")
                (info / f"{owner}_1.2_x64-windows.list").write_text(f"x64-windows/bin/{name}.dll\n")
            payload = work / "payload"
            payload.mkdir()
            runtime.stage(work / "docone.exe", payload, prefix, lambda p: graph.get(p.name, []))
            self.assertEqual({p.name for p in payload.glob("*.dll")}, set(graph["docone.exe"]) | {"glib.dll"})
            runtime.verify(payload)
            event, _ = cmark_fixture(work)
            markdown = build.cmark_notices.link_inputs(json.dumps(event), "core")
            build.cmark_notices.stage(payload, markdown)
            native = {
                "registryCommit": "a" * 40, "toolSha256": "1" * 64,
                "ports": {runtime.TRIPLET: {port: {"version": "1.2"} for port in
                                           ("cairo", "pango", "libjpeg-turbo", "glib")},
                          build.cmark_notices.TRIPLET: {"cmark-gfm": {"version": "fixture-version"}}},
            }
            build.windows_native.verify_record(payload, native)
            native["ports"][runtime.TRIPLET]["glib"]["version"] = "other"
            with self.assertRaisesRegex(ValueError, "glib"):
                build.windows_native.verify_record(payload, native)
            (payload / "licenses/print/glib/copyright").write_text("changed")
            with self.assertRaisesRegex(ValueError, "glib.dll"):
                runtime.verify(payload)

    def test_rust_notices_include_nested_rights_and_detect_changed_text(self):
        notices = build.rust_notices
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            packages = []
            lock = []
            for name, version in (("gpui", "0.2.2"), ("gpui-component-assets", "0.5.1"), ("example", "1.0.0")):
                base = root / name
                base.mkdir()
                packages.append(dict(name=name, version=version, source="registry+test", license="MIT",
                                     repository=None, manifest_path=str(base / "Cargo.toml"), license_file=None))
                lock.append(f'[[package]]\nname="{name}"\nversion="{version}"\nsource="registry+test"\n'
                            f'checksum="{hashlib.sha256(name.encode()).hexdigest()}"\n')
            (root / "Cargo.lock").write_text("".join(lock))
            icons = root / "gpui-component-assets/assets/icons"
            icons.mkdir(parents=True)
            (icons / "arrow.svg").write_text('<svg class="lucide lucide-arrow"/>')
            (icons / "window.svg").write_text("<svg/>")
            nested = root / "gpui/vendor/some-lib/NOTICE"
            nested.parent.mkdir(parents=True)
            nested.write_bytes(b"attribution")
            (root / "gpui/LICENSE").write_bytes(b"attribution")
            (root / "gpui/copying.rs").write_text("example")
            with patch.object(notices, "ROOT", root), patch.object(notices, "selected_packages", return_value=packages):
                notices.stage(root, build.MAC, "0.1.4")
            out = root / "licenses/rust"
            index = json.loads((out / "index.json").read_bytes())
            items = {p["name"]: p for p in index["packages"]}
            files = items["gpui"]["notices"]
            self.assertEqual(set(files), {"LICENSE", "vendor/some-lib/NOTICE"})
            self.assertEqual(files["LICENSE"], files["vendor/some-lib/NOTICE"])
            self.assertFalse(items["example"]["notices"])
            self.assertEqual(set(items["example"]["standard_terms"]), {notices.TERMS["MIT"]})
            self.assertIn("待补核", (out / "INDEX.txt").read_text(encoding="utf-8"))
            self.assertEqual(items["gpui-component-assets"]["icons"]["lucide"], ["assets/icons/arrow.svg"])
            with self.assertRaisesRegex(ValueError, "目标"):
                notices.verify(root, build.WIN, "0.1.4")
            (out / "texts" / (files["LICENSE"] + ".txt")).write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "原文校验"):
                notices.verify(root, build.MAC, "0.1.4")

    def test_upstream_notice_requires_the_locked_archive_and_matching_source_bytes(self):
        notices = build.rust_notices
        sources = notices.upstream_sources("0.1.4")
        name, version = "lyon", "1.0.19"
        checksum, record = sources[name + " " + version]
        item = dict(name=name, version=version, checksum=checksum)
        files = notices.source_files(item, sources)
        self.assertEqual({p.name for p in files.values()}, {"LICENSE-APACHE", "LICENSE-MIT"})
        self.assertTrue(all(record["revision"] in url for url in files))
        self.assertFalse(notices.source_files(item, notices.upstream_sources("0.1.3")))
        with self.assertRaisesRegex(ValueError, "crate 校验值"):
            notices.source_files({**item, "checksum": "0" * 64}, sources)
        wrong = {**record, "files": {"LICENSE-MIT": "0" * 64}}
        with self.assertRaisesRegex(ValueError, "原文已变化"):
            notices.source_files(item, {name + " " + version: (checksum, wrong)})

    def test_archive_declarations_bind_source_bytes_without_hiding_missing_notices(self):
        notices = build.rust_notices
        before = notices.crate_declarations("0.1.22")
        after = notices.crate_declarations("0.1.23")
        entry = after["mac 0.1.1"]
        item = dict(name="mac", version="0.1.1", checksum=entry["checksum"],
                    license="MIT/Apache-2.0", repository="upstream", notices={})
        self.assertEqual(notices.declared_excerpts(item, before), {})
        refs = notices.declared_excerpts(item, after)
        self.assertIn("README.md#L24-L26", refs)
        with self.assertRaisesRegex(ValueError, "锁定归档"):
            notices.declared_excerpts({**item, "checksum": "0" * 64}, after)
        display = notices.index_text(dict(target=build.MAC, version="0.1.23",
                                          packages=[{**item, "declarations": refs}]))
        self.assertIn("待补核", display)
        self.assertIn("README.md#L24-L26", display)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            readme = root / "README.md"
            data = b"## License\n\nMIT/Apache-2.0, like rust itself\n"
            readme.write_bytes(b"\n" * 23 + data)
            label = "README.md#L24-L26"
            notices.stage_excerpts(root, {label: refs[label]}, root)
            self.assertEqual((root / (refs[label] + ".txt")).read_bytes(), data)
            readme.write_bytes(readme.read_bytes().replace(b"MIT/", b""))
            with self.assertRaisesRegex(ValueError, "登记内容不匹配"):
                notices.stage_excerpts(root, {label: refs[label]}, root)

    def test_archive_audit_checks_checksums_original_notices_and_git_blobs(self):
        audit = build.audit_rust_notices
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "sample-1.0.0.crate"
            data = {"Cargo.toml": b'[package]\nname="sample"\nversion="1.0.0"\nlicense="MIT"\n',
                    "LICENSE": b"sample rights text\n", "src/lib.rs": b"// sample\n"}
            with tarfile.open(archive, "w:gz") as tar:
                for filename, raw in data.items():
                    entry = tarfile.TarInfo("sample-1.0.0/" + filename)
                    entry.size = len(raw)
                    tar.addfile(entry, io.BytesIO(raw))
            checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
            item = dict(name="sample", version="1.0.0", checksum=checksum, license="MIT", repository=None,
                        notices={"LICENSE": hashlib.sha256(data["LICENSE"]).hexdigest()},
                        archive_origin={"git_blobs": {"src/lib.rs": build.rust_notices.git_blob(data["src/lib.rs"])}},
                        declarations={"Cargo.toml#L4-L4": hashlib.sha256(b'license="MIT"\n').hexdigest()})
            audit.check_crate(archive, item, checksum, None)
            for changed, error in [
                    ({"checksum": "0" * 64}, "SHA-256"),
                    ({"license": "Apache-2.0"}, "元数据"),
                    ({"notices": {}}, "文件集"),
                    ({"declarations": {"Cargo.toml#L3-L4": "0" * 64}}, "摘录"),
                    ({"archive_origin": {"git_blobs": {"src/lib.rs": "0" * 40}}}, "上游提交"),
                    ({"archive_origin": {"git_blobs": {"missing.rs": "0" * 40}}}, "归档缺少")]:
                with self.subTest(changed=changed), self.assertRaisesRegex(ValueError, error):
                    audit.check_crate(archive, {**item, **changed}, checksum, None)

    def test_embedded_icons_check_the_executable_and_handle_an_xml_header(self):
        notices = build.rust_notices
        keep = b'<svg viewBox="0 0 24 24"><path d="M2 2h10"/></svg>\n'
        omit = b'<svg viewBox="0 0 8 8"><circle r="2"/></svg>'
        catalog = {"included": {"keep.svg": hashlib.sha256(keep).hexdigest()},
                   "excluded_svg_elements": {"omit.svg": hashlib.sha256(omit).hexdigest()}}
        with tempfile.TemporaryDirectory() as tmp, patch.object(notices, "icon_catalog", return_value=catalog):
            exe = Path(tmp) / "binary"
            exe.write_bytes(b"unrelated\0" + keep)
            notices.verify_embedded_icons(exe, "0.1.24")
            exe.write_bytes(keep + b'<?xml version="1.0"?>\n' + omit)
            with self.assertRaisesRegex(ValueError, "omit.svg"):
                notices.verify_embedded_icons(exe, "0.1.24")
            exe.write_bytes(keep.replace(b"h10", b"h12"))
            with self.assertRaisesRegex(ValueError, "keep.svg"):
                notices.verify_embedded_icons(exe, "0.1.24")
            notices.verify_embedded_icons(exe, "0.1.23")

    def test_office_acceptance_compares_installed_runtime_bytes_and_registration(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            registration = {"location": str(root), "version": "1.0.1.72", "status": "Ok",
                            "development": False, "publisher": "CN=DocOne Development",
                            "name": "DocOne.Desktop.Dev"}
            archive = root / "candidate.msix"
            with zipfile.ZipFile(archive, "w") as package:
                for name in ["docone.exe", "pdfium.dll", "libpango.dll"]:
                    (root / name).write_bytes(name.encode())
                    package.writestr(name, name.encode())
            hashes = build.office_acceptance.installed_payload(archive, registration, "1.0.1.72")
            self.assertEqual(hashes["libpango.dll"], hashlib.sha256(b"libpango.dll").hexdigest())
            for key, value in [("development", True), ("status", "Modified"), ("version", "1.0.1.71"),
                               ("name", "DocOne.Desktop"), ("publisher", "CN=Other")]:
                with self.subTest(key=key), self.assertRaises(ValueError):
                    build.office_acceptance.installed_payload(archive, {**registration, key: value}, "1.0.1.72")
            (root / "libpango.dll").write_bytes(b"wrong runtime")
            with self.assertRaisesRegex(ValueError, "libpango"):
                build.office_acceptance.installed_payload(archive, registration, "1.0.1.72")

    def test_windows_release_manifest_and_registration_preserve_the_exact_publisher(self):
        subject = 'CN="DocOne & Team", O=Studio @VERSION@'
        signing = build.windows_signing_options(build.WIN, subject, "ab " * 20, "https://timestamp.example.test")
        xml = build.windows_manifest_text("0.1.120", "10.0.19041.0", signing.identity)
        self.assertEqual(build.windows_manifest(ET.fromstring(xml)), ("0.1.120", build.WindowsIdentity(
            "DocOne.Desktop", subject,
        )))
        self.assertEqual(signing.thumbprint, "AB" * 20)
        dev_xml = build.windows_manifest_text("0.1.120", "10.0.19041.0")
        self.assertEqual(build.windows_manifest(ET.fromstring(dev_xml)), ("0.1.120", build.ENGINEERING_IDENTITY))
        with patch.object(build.office_acceptance.subprocess, "check_output", return_value="null") as query:
            build.office_acceptance.registration(["powershell"], {}, signing.identity)
            self.assertNotIn(subject, query.call_args.args[0][-1])
            self.assertEqual(query.call_args.kwargs["env"], {
                "DOCONE_TEST_PACKAGE_NAME": "DocOne.Desktop",
                "DOCONE_TEST_PACKAGE_PUBLISHER": subject,
            })
        for thumbprint, address in (("", "https://timestamp.example.test"),
                                    ("ab" * 20, "file:///timestamp"), ("ab" * 19, "https://timestamp.example.test")):
            with self.assertRaises(ValueError):
                build.windows_signing_options(build.WIN, subject, thumbprint, address)

    def test_windows_manifest_separates_its_install_minimum_from_the_build_host(self):
        host = "10.0.26100.0"
        minimum = "10.0.22631.0"
        manifest = ET.fromstring(build.windows_manifest_text("0.1.122", host, minimum_windows_version=minimum))
        self.assertEqual(build.windows_target_versions(manifest), (minimum, host))
        default_manifest = ET.fromstring(build.windows_manifest_text("0.1.122", host))
        self.assertEqual(build.windows_target_versions(default_manifest), (host, host))

        for invalid in ("", "22631", "10.0.22631", "10.0.022631.0", "10.0.9999.0", "10.0.22631.65536",
                        "10.0.26100.1", "10.0.26101.0"):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                build.windows_manifest_text("0.1.122", host, minimum_windows_version=invalid)

        target = manifest.find(f"{build.MSIX_NS}Dependencies/{build.MSIX_NS}TargetDeviceFamily")
        target.set("MinVersion", "10.0.26101.0")
        with self.assertRaisesRegex(ValueError, "高于"):
            build.windows_target_versions(manifest)
        target.set("Name", "Windows.Universal")
        with self.assertRaisesRegex(ValueError, "Windows.Desktop"):
            build.windows_target_versions(manifest)

    def test_windows_release_build_signs_before_native_verification_and_keeps_existing_release(self):
        signing = build.windows_signing_options(build.WIN, "CN=DocOne Release", "ab" * 20, "https://timestamp.example.test")
        host, minimum = "10.0.26100.0", "10.0.22631.0"
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            output = root / "packages"
            stages = []
            fail_signing = False
            native = {"registryCommit": "a" * 40}
            vclibs = root / "framework.appx"
            vclibs.write_bytes(b"framework fixture")
            framework = build.windows_vclibs.Framework(vclibs, "14.0.33321.0", build.windows_vclibs.digest(vclibs), {})
            vclibs_record = {"minVersion": framework.version}

            def invoke(*args, **kwargs):
                if args[:2] == ("cargo", "metadata"):
                    return json.dumps({"packages": [{"name": "titora", "version": "0.1.120"},
                                                    {"name": "titora-core", "id": "core"}],
                                       "target_directory": str(root)})
                if args[:2] == ("signtool.exe", "sign"):
                    self.assertEqual(args[2:-1], ("/sha1", "AB" * 20, "/fd", "SHA256",
                                                  "/tr", signing.timestamp_url, "/td", "SHA256"))
                    stages.append("sign")
                    if fail_signing:
                        raise build.subprocess.CalledProcessError(1, "signtool")

            def pack(exe, version, folder, package, runtime, *, markdown_inputs, identity, minimum_windows_version,
                     native_inputs, framework):
                stages.append("pack")
                self.assertEqual(identity, signing.identity)
                self.assertEqual(minimum_windows_version, minimum)
                self.assertEqual(native_inputs, native)
                self.assertEqual(framework.path, vclibs)
                self.assertEqual(os.environ["VCPKG_ROOT"], str(root))
                with zipfile.ZipFile(package, "w") as archive:
                    archive.writestr("AppxManifest.xml", build.windows_manifest_text(
                        version, host, identity, minimum_windows_version=minimum_windows_version,
                        framework_record=vclibs_record,
                    ))
                return vclibs_record

            def verify(package, target, folder):
                stages.append("verify")
                self.assertEqual(build.windows_archive_manifest(package), ("0.1.120", signing.identity))
                self.assertFalse(list(output.glob("*.msix")))
                sidecar = package.with_name(build.windows_vclibs.filename(framework.version))
                self.assertEqual(sidecar.read_bytes(), vclibs.read_bytes())

            with (patch.dict(os.environ), patch.object(build, "run", side_effect=invoke),
                  patch.object(build.windows_native, "check", return_value=(root, native)),
                  patch.object(build.windows_vclibs, "pick", return_value=vclibs),
                  patch.object(build, "verified_framework", return_value=framework),
                  patch.object(build.print_runtime, "prefix", return_value=root),
                  patch.object(build.cmark_notices, "link_inputs") as markdown,
                  patch.object(build, "sdk_tool", side_effect=lambda name: name),
                  patch.object(build, "windows_host_version", return_value=host),
                  patch.object(build, "pack_win", side_effect=pack),
                  patch.object(build, "verify", side_effect=verify)):
                fail_signing = True
                with self.assertRaises(build.subprocess.CalledProcessError):
                    build.build_package(build.WIN, [], output, root, windows_signing=signing,
                                        minimum_windows_version=minimum)
                self.assertEqual(stages, ["pack", "sign"])
                self.assertFalse(list(output.iterdir()))
                stages.clear()
                fail_signing = False
                build.build_package(build.WIN, [], output, root, windows_signing=signing,
                                    minimum_windows_version=minimum)
                (package,) = output.glob("*.msix")
                self.assertTrue(package.name.endswith("-release.msix"))
                self.assertEqual(package.with_name(build.windows_vclibs.filename(framework.version)).read_bytes(),
                                 vclibs.read_bytes())
                self.assertEqual(stages, ["pack", "sign", "verify"])
                markdown.assert_called_with(None, "core", expected_prefix=root / "installed/x64-windows-static-md")
                original = package.read_bytes()
                with self.assertRaises(FileExistsError):
                    build.build_package(build.WIN, [], output, root, windows_signing=signing,
                                        minimum_windows_version=minimum)
                self.assertEqual(stages, ["pack", "sign", "verify"])
                self.assertEqual(package.read_bytes(), original)

    def test_signed_windows_package_verification_rejects_the_wrong_publisher_and_missing_timestamp(self):
        identity = build.WindowsIdentity("DocOne.Desktop", "CN=Release")
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            archive = root / "candidate.msix"
            with zipfile.ZipFile(archive, "w") as package:
                package.writestr("AppxManifest.xml", build.windows_manifest_text("0.1.120", "10.0.19041.0", identity))
            with (patch.object(build, "sdk_tool", side_effect=lambda name: name),
                  patch.object(build, "run", side_effect=build.subprocess.CalledProcessError(2, "signtool")) as command):
                with self.assertRaisesRegex(ValueError, "发布者"):
                    build.verify_windows_distribution(archive, "CN=Other")
                with self.assertRaisesRegex(ValueError, "最低 Windows 版本.*不符"):
                    build.verify_windows_distribution(archive, identity.publisher, minimum_windows_version="10.0.22631.0")
                command.assert_not_called()
                with self.assertRaises(build.subprocess.CalledProcessError):
                    build.verify_windows_distribution(archive, identity.publisher)
                command.assert_called_once_with(
                    "signtool.exe", "verify", "/pa", "/all", "/tw", "/v", archive, timeout=120,
                )
            with (patch.object(build, "unpack_win", return_value=(root / "docone.exe", "0.1.120")),
                  patch.object(build.rust_notices, "verify_embedded_icons")):
                result = build.verify_windows_distribution(archive, identity.publisher, minimum_windows_version="10.0.19041.0")
                self.assertEqual((result["minimumWindowsVersion"], result["maxWindowsVersionTested"]),
                                 ("10.0.19041.0", "10.0.19041.0"))

    def test_windows_upgrade_rejects_changed_publisher_before_signature_check_or_install(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            previous, candidate = root / "old.msix", root / "new.msix"
            for path, version, publisher in ((previous, "0.1.119", "CN=Old"), (candidate, "0.1.120", "CN=New")):
                with zipfile.ZipFile(path, "w") as package:
                    identity = build.WindowsIdentity("DocOne.Desktop", publisher)
                    package.writestr("AppxManifest.xml", build.windows_manifest_text(version, "10.0.19041.0", identity))
            with (patch.object(build, "native_target", return_value=build.WIN),
                  patch.object(build, "run") as command):
                with self.assertRaisesRegex(ValueError, "相同的 MSIX 包名和发布者"):
                    build.verify_windows_upgrade(previous, candidate, root / "evidence")
                command.assert_not_called()
            self.assertFalse((root / "evidence").exists())

    def test_msix_block_map_compares_nested_files_in_archive_and_installation(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            installed = root / "installed"
            archive = root / "candidate.msix"
            files = {"docone.exe": b"code", "licenses/打印 100%/terms": b"a" * 65536 + b"tail",
                     "Assets/empty": b""}
            tree = ET.Element("BlockMap", xmlns="http://schemas.microsoft.com/appx/2010/blockmap",
                              HashMethod="http://www.w3.org/2001/04/xmlenc#sha256")
            for name, data in files.items():
                path = installed / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
                item = ET.SubElement(tree, "File", Name=name.replace("/", "\\"), Size=str(len(data)))
                for offset in range(0, len(data), 65536):
                    block = data[offset:offset + 65536]
                    ET.SubElement(item, "Block", Hash=base64.b64encode(hashlib.sha256(block).digest()).decode())
            block_map = ET.tostring(tree)
            (installed / "AppxBlockMap.xml").write_bytes(block_map)

            def pack(entries):
                with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as package:
                    package.writestr("AppxBlockMap.xml", block_map)
                    package.writestr("[Content_Types].xml", b"<Types/>")
                    for name, data in entries.items():
                        package.writestr(quote(name), data)

            pack(files)
            report = build.office_acceptance.verify_installed_blocks(archive, installed)
            self.assertEqual((report["fileCount"], report["blockCount"], report["bytes"]), (3, 3, 65544))
            name = "licenses/打印 100%/terms"
            changed = files[name][:-1] + b"X"
            (installed / name).write_bytes(changed)
            with self.assertRaisesRegex(ValueError, "块内容"):
                build.office_acceptance.verify_installed_blocks(archive, installed)
            pack({**files, name: changed})
            with self.assertRaisesRegex(ValueError, "块内容"):
                build.office_acceptance.verify_installed_blocks(archive, installed)
            (installed / name).write_bytes(files[name])
            pack({**files, "Assets/unlisted.png": b"x"})
            with self.assertRaisesRegex(ValueError, "缺少文件"):
                build.office_acceptance.verify_installed_blocks(archive, installed)

    def test_office_report_checks_reopened_prices_numbering_table_and_pages(self):
        def quote(amounts, hidden):
            formulas = ["=B2*$C$2", "=B3*$C$3", "=SUM(D2:D3)"]
            return {"name": "客户报价", "address": "$A$1:$D$3", "active": True, "criteria": ">=180",
                    "rows": [dict(item=name, value=amount, hidden=invisible, formula=formula)
                             for name, amount, invisible, formula in zip(["实施", "培训", "合计"], amounts, hidden, formulas)]}

        signature = {"list": "", "text": "签署人：甲方", "page": 2}
        result = {"excelVersion": "test", "excelBuild": "test", "wordVersion": "test", "wordBuild": "test",
                  "initial": quote([161, 180, 341], [True, False, False]),
                  "reopened": quote([200, 180, 380], [False, False, False]),
                  "clauses": {"paragraphs": [{"list": f"{n}.", "text": text, "page": 1}
                             for n, text in enumerate(["交付设备", "验收 42 台", "核对数量"], 1)] + [signature]},
                  "contract": {"paragraphs": [signature, {"text": "80.50", "page": 1}],
                               "rows": [["项目", "金额"], ["设备", "1,200.00"], ["配件", "80.50"], ["尾款", "200.00"]]}}
        for doc in (result["clauses"], result["contract"]):
            doc["pictures"] = [dict(type=3, page=2, width=18, height=9)]
        result["revised"] = deepcopy(result["clauses"])
        result["revised"]["paragraphs"][1]["text"] = "验收 48 台"
        build.office_acceptance.validate_observations(result)
        final = deepcopy(result)
        final["clauses"]["paragraphs"][1]["text"] = "验收 50 台"
        final["initial"] = quote([210, 180, 390], [False, False, False])
        build.office_acceptance.validate_observations(final, read_back=True)
        with self.assertRaises(ValueError):
            build.office_acceptance.validate_observations(result, read_back=True)
        final["clauses"]["paragraphs"][1]["text"] = "验收 48 台"
        with self.assertRaises(ValueError):
            build.office_acceptance.validate_observations(final, read_back=True)
        for path, wrong in [
            (("initial", "criteria"), ">180"),
            (("initial", "rows", 0, "hidden"), False),
            (("reopened", "rows", 0, "value"), 161),
            (("reopened", "rows", 2, "formula"), "=D3+D2"),
            (("clauses", "paragraphs", 1, "list"), "1."),
            (("contract", "rows", 2, 1), "0.50"),
            (("contract", "paragraphs", 0, "page"), 1),
            (("revised", "pictures", 0, "width"), 36),
            (("contract", "pictures"), []),
        ]:
            broken = deepcopy(result)
            node = broken
            for key in path[:-1]:
                node = node[key]
            node[path[-1]] = wrong
            with self.subTest(path=path), self.assertRaises(ValueError):
                build.office_acceptance.validate_observations(broken)

    def test_windows_upgrade_observes_both_registered_versions_and_recovers_the_old_profiles(self):
        from contextlib import ExitStack
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            archives = [base / name for name in ("旧版.msix", "新版.msix")]
            registrations = []
            for archive, version in zip(archives, ("1.0.1.100", "1.0.1.101")):
                with zipfile.ZipFile(archive, "w") as package:
                    package.writestr("AppxManifest.xml", build.windows_manifest_text(version[2:], "10.0.19041.0"))
                registrations.append({"version": version, "family": "DocOne_test", "fullName": "DocOne_" + version,
                                      "location": str(base / version)})
            old, new = registrations
            for case in ("fresh", "existing", "newer", "wrong family", "stale marker", "damaged source"):
                with self.subTest(case=case), ExitStack() as mocks:
                    output = base / case
                    current = {"registered": {"existing": old, "newer": new}.get(case)}
                    installed, phases = [], []
                    def mock(obj, name, **kwargs):
                        return mocks.enter_context(patch.object(obj, name, **kwargs))
                    def install(shell, env, archive):
                        installed.append(archive)
                        next_package = registrations[archives.index(archive)]
                        if archive == archives[1] and case == "wrong family":
                            next_package = dict(next_package, family="Other")
                        current["registered"] = next_package
                    def start(exe, folder, cwd, env, *, finder, registered):
                        folder.mkdir()
                        cold = output / "Finder 输入/初稿 #100%.md"
                        cold.parent.mkdir()
                        cold.write_bytes("# 构建验收\n\n数量 42\n".encode())
                        _, launch = registered("--verify-open-files", folder, cold)
                        self.assertEqual(launch["DOCONE_TEST_EXE"], str(exe))
                        self.assertIn("--verify-open-files", launch["DOCONE_TEST_ARGUMENTS"])
                        return 31
                    def invoke(*command, env, cwd, **kwargs):
                        package = current["registered"]
                        self.assertEqual(env["DOCONE_TEST_APP_ID"], package["family"] + "!DocOne")
                        self.assertEqual(env["DOCONE_TEST_EXE"], str(Path(package["location"]) / "docone.exe"))
                        args = env["DOCONE_TEST_ARGUMENTS"]
                        office, files = output / "合同报价", output / "客户 文档"
                        if args.startswith("--verify-print-preview"):
                            office.mkdir()
                        else:
                            phase = args.rsplit(" ", 1)[-1]
                            folder = office if phase in ("office", "selections") else files
                            phases.append((package["version"], phase))
                            (folder / f"recovery-{phase}.txt").write_text("OK\n", encoding="utf-8")
                            if phase == "files" and case == "stale marker":
                                (files / "recovery-pdf.txt").touch()
                            if phase == "pdf":
                                for dest, names in ((office, ["恢复说明.md", "恢复合同.docx", "恢复报价.xlsx"]),
                                                    (files, ["恢复初稿.md", "恢复附件.pdf"])):
                                    for name in names:
                                        (dest / name).write_bytes(b"restored")
                                if case == "damaged source":
                                    (output / "Finder 输入/初稿 #100%.md").write_bytes(b"changed")
                        return "32"
                    cold = output / "Finder 输入/初稿 #100%.md"
                    def verify_outputs(office, files, originals):
                        if build.office_acceptance.digest(cold) != originals[cold].hex():
                            raise ValueError("原件变化")
                    mock(build, "native_target", return_value=build.WIN)
                    mocks.enter_context(patch.dict(os.environ, SystemRoot=str(base)))
                    mock(build, "install_msix", side_effect=install)
                    mock(build.office_acceptance, "registration", side_effect=lambda *_: current["registered"])
                    mock(build.office_acceptance, "installed_payload", return_value={"docone.exe": "hash"})
                    mock(build.office_acceptance, "verify_installed_blocks", return_value={"fileCount": 1})
                    mock(build, "open_files_check", side_effect=start)
                    mock(build, "verify_outputs")
                    mock(build, "verify_print_preview")
                    mock(build, "run", side_effect=invoke)
                    mock(build, "recovery_sources", side_effect=lambda *_: {cold: hashlib.sha256(cold.read_bytes()).digest()})
                    mock(build, "verify_recovery_outputs", side_effect=verify_outputs)
                    if case in ("existing", "fresh"):
                        build.verify_windows_upgrade(*archives, output)
                        self.assertEqual(installed, archives if case == "fresh" else archives[1:])
                        self.assertEqual(phases, [(old["version"], "office"), (old["version"], "files"),
                                                  (new["version"], "selections"), (new["version"], "pdf")])
                        report = json.loads((output / "windows-upgrade.json").read_bytes())
                        self.assertEqual((report["status"], len(report["restoredSha256"])), ("passed", 5))
                    else:
                        with self.assertRaises(ValueError):
                            build.verify_windows_upgrade(*archives, output)
                        report = json.loads((output / "windows-upgrade.json").read_bytes())
                        self.assertEqual(report["status"], "failed")
                        if case == "newer":
                            self.assertEqual(installed, [])
                        if case == "wrong family":
                            self.assertEqual([phase for _, phase in phases], ["office", "files"])
                        if case == "stale marker":
                            self.assertNotIn((new["version"], "pdf"), phases)

    def test_windows_upgrade_retries_from_checkpoint_without_reinstalling_an_installed_candidate(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            before, after = root / "旧版.msix", root / "新版.msix"
            registrations = {}
            for archive, number in ((before, "0.1.121"), (after, "0.1.122")):
                with zipfile.ZipFile(archive, "w") as package:
                    package.writestr("AppxManifest.xml", build.windows_manifest_text(number, "10.0.19041.0"))
                registrations[archive] = {"version": "1." + number, "family": "DocOne_test",
                                          "fullName": f"DocOne_{number}_test", "location": str(root / number)}

            initial_results = root / "首次验收"
            baseline_file = initial_results / "windows-upgrade.json"
            cold = initial_results / "Finder 输入/初稿 #100%.md"
            installed, activations = [], []
            current = None
            fail_pdf = True
            test_user = "test-machine-and-user"

            def install(shell, env, archive):
                nonlocal current
                if archive == after:
                    checkpoint = json.loads(baseline_file.read_bytes())
                    self.assertEqual(checkpoint["status"], "prepared")
                    self.assertTrue(checkpoint["upgradeBaseline"]["profileSha256"])
                installed.append(archive)
                current = registrations[archive]

            def open_writer(exe, folder, cwd, env, *, finder, registered):
                folder.mkdir()
                cold.parent.mkdir()
                cold.write_text("# 构建验收\n\n数量 42\n", encoding="utf-8")
                return 31

            def registered(shell, env, registration, mode, *args):
                activations.append((registration["version"], mode, args))
                return ["activate"], dict(env, mode=mode, arguments=args)

            def activate(*command, env, **kwargs):
                mode, arguments = env["mode"], env["arguments"]
                folder, *args = arguments
                folder.mkdir(exist_ok=True)
                if mode == "--verify-recovery":
                    phase, *replay = args
                    if replay:
                        self.assertEqual(replay, ["--replay-from", initial_results / folder.name])
                    (folder / f"recovery-{phase}.txt").write_text("OK\n")
                    if phase == "pdf" and fail_pdf:
                        raise ValueError("reader interrupted")
                    names = ("恢复说明.md", "恢复合同.docx", "恢复报价.xlsx") if phase == "selections" else (
                        "恢复初稿.md", "恢复附件.pdf",
                    )
                    for name in names:
                        (folder / name).write_bytes(b"restored")
                return "32"

            with (patch.object(build, "native_target", return_value=build.WIN),
                  patch.dict(os.environ, SystemRoot=str(root)),
                  patch.object(build, "install_msix", side_effect=install),
                  patch.object(build.office_acceptance, "registration", side_effect=lambda *_: current),
                  patch.object(build.office_acceptance, "installed_payload", return_value={"docone.exe": "hash"}),
                  patch.object(build.office_acceptance, "verify_installed_blocks", return_value={"fileCount": 1}),
                  patch.object(build, "open_files_check", side_effect=open_writer),
                  patch.object(build, "registered_launch", side_effect=registered),
                  patch.object(build, "windows_test_user_sha256", side_effect=lambda *_: test_user),
                  patch.object(build, "verify_outputs"), patch.object(build, "verify_print_preview"),
                  patch.object(build, "run", side_effect=activate),
                  patch.object(build, "recovery_sources", side_effect=lambda *_: {
                      cold: hashlib.sha256(cold.read_bytes()).digest(),
                  }),
                  patch.object(build, "verify_recovery_outputs") as validate):
                with self.assertRaisesRegex(ValueError, "reader interrupted"):
                    build.verify_windows_upgrade(before, after, initial_results)
                old_report = baseline_file.read_bytes()
                self.assertEqual(json.loads(old_report)["status"], "failed")
                self.assertEqual(installed, [before, after])
                validate.assert_not_called()
                activations.clear()

                test_user = "different-account"
                with self.assertRaisesRegex(ValueError, "同一 Windows 测试用户"):
                    build.verify_windows_upgrade(before, after, root / "另一账户", resume_from=initial_results)
                self.assertFalse(activations)

                test_user = "test-machine-and-user"
                fail_pdf = False
                retry = root / "续跑"
                build.verify_windows_upgrade(before, after, retry, resume_from=initial_results)
                self.assertEqual(installed, [before, after])
                self.assertEqual([item[2][1] for item in activations], ["selections", "pdf"])
                self.assertEqual(baseline_file.read_bytes(), old_report)
                evidence = json.loads((retry / "windows-upgrade.json").read_bytes())
                self.assertEqual(evidence["status"], "passed")
                self.assertEqual(evidence["resumedFrom"]["reportSha256"], hashlib.sha256(old_report).hexdigest())
                self.assertEqual(len(evidence["restoredSha256"]), 5)
                self.assertTrue((retry / "升级复验/客户 文档/恢复附件.pdf").is_file())
                validate.assert_called_once()

                activations.clear()
                current = None
                with self.assertRaisesRegex(ValueError, "保留同一包族"):
                    build.verify_windows_upgrade(before, after, root / "已卸载", resume_from=initial_results)
                self.assertFalse(activations)
                self.assertEqual(installed, [before, after])

                current = registrations[before]
                initial_results = root / "仅准备"
                baseline_file = initial_results / "windows-upgrade.json"
                cold = initial_results / "Finder 输入/初稿 #100%.md"
                build.verify_windows_upgrade(before, after, initial_results, prepare_only=True)
                plan = json.loads(baseline_file.read_bytes())
                self.assertEqual(plan["status"], "prepared")
                self.assertEqual(len(plan["originalsSha256"]), 1)
                self.assertEqual(installed, [before, after])
                self.assertFalse((initial_results / "升级复验").exists())

    def test_office_missing_installation_records_failure_and_preserves_previous_output(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            archive = root / "candidate.msix"
            with zipfile.ZipFile(archive, "w") as package:
                package.writestr("AppxManifest.xml", build.windows_manifest_text("0.1.72", "10.0.19041.0"))
            directory = root / "evidence"
            with (patch.object(build, "native_target", return_value=build.WIN),
                  patch.dict(os.environ, SystemRoot=str(root)),
                  patch.object(build.office_acceptance, "registration", return_value=None),
                  patch.object(build, "run") as invoke):
                with self.assertRaisesRegex(ValueError, "尚未安装"):
                    build.verify_installed_office(archive, directory, False)
                invoke.assert_not_called()
                report = (directory / "office-result.json").read_bytes()
                self.assertEqual(json.loads(report)["status"], "failed")
                with self.assertRaises(FileExistsError):
                    build.verify_installed_office(archive, directory, True)
                self.assertEqual((directory / "office-result.json").read_bytes(), report)
                invoke.assert_not_called()

    def test_installer_failure_never_launches_unverified_desktop_or_office(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            archive = root / "trusted candidate.msix"
            with zipfile.ZipFile(archive, "w") as package:
                package.writestr("AppxManifest.xml", build.windows_manifest_text("0.1.72", "10.0.19041.0"))
                package.writestr("docone.exe", b"candidate")
                package.writestr("pdfium.dll", b"expected")
            (root / "docone.exe").write_bytes(b"candidate")
            (root / "pdfium.dll").write_bytes(b"different installed DLL")
            current = {"version": "1.0.1.72", "location": str(root), "publisher": "CN=DocOne Development",
                       "status": "Ok", "development": False, "family": "test", "name": "DocOne.Desktop.Dev"}
            for label, before in (("clean", None), ("upgrade", {"version": "1.0.1.71"}), ("existing", current)):
                directory = root / label
                with (self.subTest(label=label), patch.object(build, "native_target", return_value=build.WIN),
                      patch.dict(os.environ, SystemRoot=str(root)), patch.object(build, "run") as invoke,
                      patch.object(build.office_acceptance, "registration", side_effect=[before, current])):
                    with self.assertRaisesRegex(ValueError, "pdfium.dll"):
                        build.verify_installed_office(archive, directory, True)
                    if label == "existing":
                        invoke.assert_not_called()
                    else:
                        invoke.assert_called_once()
                        self.assertIn("Add-AppxPackage", invoke.call_args.args[-1])
                        self.assertEqual(invoke.call_args.kwargs["env"]["DOCONE_TEST_MSIX"], str(archive))
                    report = json.loads((directory / "office-result.json").read_bytes())
                    self.assertEqual((report["status"], report["previous"]), ("failed", before))
                    self.assertNotIn("activations", report)

    def test_cmark_notice_matches_both_linked_libraries_and_owner(self):
        module = build.cmark_notices
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            event, listing = cmark_fixture(root)
            inputs = module.link_inputs(json.dumps(event), "core")
            module.stage(root, inputs)
            self.assertEqual(module.verify(root)["version"], "fixture-version")
            notice = root / module.DIRECTORY / "copyright.txt"
            self.assertEqual(notice.read_bytes(), b"test fixture copyright")
            notice.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "版权文件"):
                module.verify(root)
            listing.write_text("wrong triplet")
            with self.assertRaisesRegex(ValueError, "安装记录"):
                module.link_inputs(json.dumps(event), "core")
            event["linked_libs"].pop()
            with self.assertRaisesRegex(ValueError, "缺少 Markdown 静态库"):
                module.link_inputs(json.dumps(event), "core")

    def test_windows_payload_round_trip(self):
        if os.name != "nt" or build.native_target() != build.WIN:
            self.skipTest("Windows x64 SDK required")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            exe = Path(os.environ["SystemRoot"]) / "System32" / "where.exe"
            package = work / "fixture.msix"
            runtime = work / "runtime"
            runtime.mkdir()
            build.pdfium_runtime.extract(build.pdfium_runtime.prepare(True), runtime)
            current = tomllib.loads((build.ROOT / "crates/desktop/Cargo.toml").read_text())["package"]["version"]
            event, _ = cmark_fixture(work)
            inputs = build.cmark_notices.link_inputs(json.dumps(event), "core")
            host = build.windows_host_version()
            minimum = min(host, "10.0.19041.0", key=build.windows_version_parts)
            vcpkg_root, _ = build.windows_native.check(build.run)
            with patch.dict(os.environ, VCPKG_ROOT=str(vcpkg_root)):
                build.pack_win(exe, current, work, package, runtime, markdown_inputs=inputs,
                               minimum_windows_version=minimum)
            self.assertEqual(build.windows_target_versions(build.read_windows_archive_manifest(package)),
                             (minimum, host))
            with zipfile.ZipFile(package) as zipped:
                (work / "payload/AppxBlockMap.xml").write_bytes(zipped.read("AppxBlockMap.xml"))
            build.office_acceptance.verify_installed_blocks(package, work / "payload")
            extracted, version = build.unpack_win(package, work)
            self.assertEqual(version, current)
            self.assertEqual(extracted.read_bytes(), exe.read_bytes())

    def test_reject_other_windows_architectures_and_truncated_pe(self):
        with tempfile.TemporaryDirectory() as tmp:
            exe = Path(tmp) / "header"
            header = bytearray(90)
            header[:2] = b"MZ"
            struct.pack_into("<I", header, 60, 64)
            header[64:70] = b"PE\0\0\x64\x86"
            header[88:90] = b"\x0b\x02"
            exe.write_bytes(header)
            build.verify_pe(exe)
            for data in (header[:69], header[:68] + b"\x64\xaa" + header[70:], header[:-1]):
                exe.write_bytes(data)
                with self.assertRaises(ValueError):
                    build.verify_pe(exe)

    def test_finder_registers_editors_and_viewers_as_alternates(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            exe = work / "fixture"
            exe.touch()
            with (patch.object(build, "verify_arm"), patch.object(build, "run"),
                  patch.object(build, "build_mac_installer")):
                build.pack_mac(exe, "0.1.0", work, work / "fixture.pkg")
            info = build.plistlib.loads((work / "payload/DocOne.app/Contents/Info.plist").read_bytes())

        documents = info["CFBundleDocumentTypes"]
        build.check_mac_file_types(info, "0.1.136")
        editors = {"net.daringfireball.markdown", "org.openxmlformats.wordprocessingml.document",
                   "org.openxmlformats.spreadsheetml.sheet", "com.adobe.pdf", "public.plain-text"}
        imports = {ext: item["UTTypeIdentifier"] for item in info["UTImportedTypeDeclarations"]
                   for ext in item["UTTypeTagSpecification"]["public.filename-extension"]}
        self.assertEqual(imports["yaml"], imports["yml"])
        self.assertEqual(imports["yaml"], "public.yaml")
        self.assertEqual(imports["toml"], "public.toml")
        self.assertEqual(imports["ndjson"], "public.ndjson")
        viewers = {"public.json", imports["jsonl"], "public.ndjson", "public.yaml", "public.toml",
                   "public.comma-separated-values-text", "public.tab-separated-values-text",
                   "com.apple.log", "public.xml", "public.html", "public.css", "org.openxmlformats.presentationml.presentation"} | BOOK_UTIS
        self.assertFalse(info.get("UTExportedTypeDeclarations"))
        for role, expected in (("Editor", editors), ("Viewer", viewers)):
            self.assertCountEqual([uti for doc in documents if doc["CFBundleTypeRole"] == role
                                   for uti in doc["LSItemContentTypes"]], expected)
        self.assertTrue(all(doc["LSHandlerRank"] == "Alternate" for doc in documents))

        with self.assertRaisesRegex(ValueError, "导入"):
            build.check_mac_file_types(dict(info, UTImportedTypeDeclarations=[]), "0.1.135")
        historical = dict(info, CFBundleDocumentTypes=[
            doc for doc in documents if doc["LSItemContentTypes"][0] not in {"public.css", "public.html", "org.openxmlformats.presentationml.presentation"} | BOOK_UTIS
        ])
        build.check_mac_file_types(historical, "0.1.135")
        with self.assertRaisesRegex(ValueError, "Finder"):
            build.check_mac_file_types(historical, "0.1.136")
        viewer = next(doc for doc in documents if doc["CFBundleTypeRole"] == "Viewer")
        viewer["CFBundleTypeRole"] = "Editor"
        with self.assertRaisesRegex(ValueError, "Finder"):
            build.check_mac_file_types(info, "0.1.135")
        info["CFBundleDocumentTypes"] = [doc for doc in documents
                                         if doc["LSItemContentTypes"][0] in editors - {"public.plain-text"}]
        build.check_mac_file_types(info, "0.1.134")
        with self.assertRaisesRegex(ValueError, "Finder"):
            build.check_mac_file_types(info, "0.1.135")

    def test_current_package_requires_presentation_viewer(self):
        documents = build.mac_document_types()
        uti = "org.openxmlformats.presentationml.presentation"
        historical = [item for item in documents if item["LSItemContentTypes"][0] not in {uti} | BOOK_UTIS]
        info = dict(CFBundleDocumentTypes=historical, UTImportedTypeDeclarations=build.mac_imported_types())
        build.check_mac_file_types(info, "0.1.137")
        with self.assertRaisesRegex(ValueError, "Finder"):
            build.check_mac_file_types(info, "0.1.138")
        app = ET.fromstring(build.windows_manifest_text("0.1.138", "10.0.19041.0")).find(".//{*}Application")
        types = app.find(".//{*}SupportedFileTypes")
        for node in list(types):
            if node.text in {".pptx"} | BOOK_EXTENSIONS:
                types.remove(node)
        build.check_windows_file_types(app, "0.1.137")
        with self.assertRaisesRegex(ValueError, "文档类型"):
            build.check_windows_file_types(app, "0.1.138")

    def test_epub_association_required_from_142(self):
        info = dict(CFBundleDocumentTypes=[item for item in build.mac_document_types()
                                          if item["LSItemContentTypes"][0] not in BOOK_UTIS],
                    UTImportedTypeDeclarations=build.mac_imported_types())
        build.check_mac_file_types(info, "0.1.141")
        with self.assertRaisesRegex(ValueError, "Finder"):
            build.check_mac_file_types(info, "0.1.142")
        app = ET.fromstring(build.windows_manifest_text("0.1.142", "10.0.19041.0")).find(".//{*}Application")
        types = app.find(".//{*}SupportedFileTypes")
        for node in list(types):
            if node.text in BOOK_EXTENSIONS:
                types.remove(node)
        build.check_windows_file_types(app, "0.1.141")
        with self.assertRaisesRegex(ValueError, "文档类型"):
            build.check_windows_file_types(app, "0.1.142")

    def test_msix_registers_document_types_and_batch_open(self):
        manifest = ET.fromstring(build.windows_manifest_text("0.1.138", "10.0.19041.0"))
        app = manifest.find(f"{build.MSIX_NS}Applications/{build.MSIX_NS}Application")
        build.check_windows_file_types(app, "0.1.136")
        declaration = next(node for node in app.iter() if node.get("MultiSelectModel"))
        declaration.set("MultiSelectModel", "Single")
        with self.assertRaisesRegex(ValueError, "多文件"):
            build.check_windows_file_types(app, "0.1.136")
        declaration.set("MultiSelectModel", "Player")
        next(node for node in declaration.iter() if node.text == ".xlsx").text = ".xls"
        with self.assertRaisesRegex(ValueError, "文档类型"):
            build.check_windows_file_types(app, "0.1.136")

    def test_msix_accepts_original_associations_only_for_older_packages(self):
        root = ET.fromstring(build.windows_manifest_text("0.1.134", "10.0.19041.0"))
        types = root.find(".//{*}SupportedFileTypes")
        legacy = {".md", ".markdown", ".mdown", ".docx", ".xlsx", ".pdf"}
        added = {".txt", ".json", ".jsonl", ".ndjson", ".yaml", ".yml", ".toml", ".csv", ".tsv", ".log", ".xml"}
        web = {".html", ".htm", ".css"}
        self.assertCountEqual([node.text for node in types], legacy | added | web | {".pptx"} | BOOK_EXTENSIONS)
        identity = root.find(build.MSIX_NS + "Identity")
        for node in list(types):
            if node.text in web | {".pptx"} | BOOK_EXTENSIONS:
                types.remove(node)
        identity.set("Version", "1.0.1.135")
        build.windows_manifest(root)
        identity.set("Version", "1.0.1.136")
        with self.assertRaisesRegex(ValueError, "文档类型"):
            build.windows_manifest(root)
        identity.set("Version", "1.0.1.134")
        for node in list(types):
            if node.text in added:
                types.remove(node)
        build.windows_manifest(root)
        root.find(build.MSIX_NS + "Identity").set("Version", "1.0.1.135")
        with self.assertRaisesRegex(ValueError, "文档类型"):
            build.windows_manifest(root)

    def test_windows_executable_rename_preserves_package_and_application_identity(self):
        for version, executable in [("0.1.136", "docone.exe"), ("0.1.137", "Titora.exe")]:
            with self.subTest(version=version):
                root = ET.fromstring(build.windows_manifest_text(version, "10.0.22621.0"))
                app = root.find(f"{build.MSIX_NS}Applications/{build.MSIX_NS}Application")
                self.assertEqual(app.get("Executable"), executable)
                self.assertEqual(app.get("Id"), "DocOne")
                self.assertEqual(build.windows_manifest(root), (version, build.ENGINEERING_IDENTITY))
                app.set("Executable", "other.exe")
                with self.assertRaisesRegex(ValueError, "入口"):
                    build.windows_manifest(root)

    def test_finder_reopen_checks_each_tab_and_preserves_the_unsaved_draft(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            directory = root / "客户 文档"
            state = directory / "state"
            state.mkdir(parents=True)
            cold = root / "Finder 输入/初稿 #100%.md"
            cold.parent.mkdir()
            original = "# 构建验收\n\n数量 42\n".encode()
            cold.write_bytes(original)
            draft = state / "cold.draft"
            draft.write_text(json.dumps({"document": {"path": str(cold)},
                                         "text": "# 构建验收\n\n数量 43\n"}), encoding="utf-8")
            tabs = [{"path": str(cold), "draft": str(draft)}]
            tabs.extend({"path": str(directory / name)} for name in ("补充 条款.docx", "核价 #1.xlsx", "附件 100%.pdf"))
            for tab in tabs[1:]:
                Path(tab["path"]).touch()
            session = state / "session.json"
            session.write_text(json.dumps({"tabs": tabs}), encoding="utf-8")
            build.verify_finder_outputs(directory)
            cold.write_bytes(original.replace(b"\n", b"\r\n"))
            with self.assertRaisesRegex(ValueError, "原件已改变"):
                build.verify_finder_outputs(directory)
            cold.write_bytes(original)
            session.write_text(json.dumps({"tabs": [*tabs, tabs[0]]}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "重复"):
                build.verify_finder_outputs(directory)
            session.write_text(json.dumps({"tabs": tabs}), encoding="utf-8")
            draft.write_text(json.dumps({"document": {"path": str(cold)}, "text": "旧版本"}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "草稿正文"):
                build.verify_finder_outputs(directory)

    def test_composition_verifier_requires_committed_text_in_both_disk_snapshots(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            document = root / "中文输入.md"
            document.write_text("x前📄报价｜尾", encoding="utf-8")
            (root / "composition.txt").write_bytes(b"OK\n")
            draft = {"document": {"path": str(document)}, "text": "x前📄旧值｜尾"}
            copy = root / "组合时的草稿.json"
            copy.write_text(json.dumps(draft))
            build.verify_composition(root)
            draft["text"] = "x前📄bao｜尾"
            copy.write_text(json.dumps(draft))
            with self.assertRaisesRegex(ValueError, "草稿"):
                build.verify_composition(root)

    def test_composition_reader_rejects_lost_excel_formula_even_if_cached_total_survives(self):
        fixture = build.ROOT / "crates/core/tests/fixtures/quote.xlsx"
        self.assertEqual(build.read_composition_text(fixture), "实施")
        with tempfile.TemporaryDirectory() as tmp:
            edited = Path(tmp) / "报价.xlsx"
            with zipfile.ZipFile(fixture) as source, zipfile.ZipFile(edited, "w") as output:
                for name in source.namelist():
                    data = source.read(name)
                    if name == "xl/worksheets/sheet1.xml":
                        data = data.replace(b"<f>B2*$C$2</f>", b"")
                    output.writestr(name, data)
            with self.assertRaisesRegex(ValueError, "小计公式"):
                build.read_composition_text(edited)

    def test_preferences_verifier_reopens_the_saved_document_and_checks_the_profile(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            state = root / "state"
            state.mkdir()
            document = root / "设置验收.md"
            document.write_bytes(b"doc")
            (root / "reopen.txt").write_bytes(b"OK\n")
            session = {"root": str(root), "active": 0, "tabs": [{"path": str(document)}]}
            (state / "session.json").write_text(json.dumps(session))
            prefs = {"interface": {"theme": "Dark", "font": "Serif", "size": 15},
                     "layout": {"sidebar_right": True, "width": 288}}
            (state / "settings.json").write_text(json.dumps(prefs))
            build.verify_preferences(root, "reopen")
            document.write_bytes(b"old")
            with self.assertRaisesRegex(ValueError, "正文"):
                build.verify_preferences(root, "reopen")
            prefs["interface"]["size"] = 13
            (state / "settings.json").write_text(json.dumps(prefs))
            with self.assertRaisesRegex(ValueError, "字号"):
                build.verify_preferences(root, "reopen")

    def test_smoke_rejects_success_marker_without_saved_edit(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            def wrong_save(*args, **kwargs):
                directory = args[-1]
                directory.mkdir()
                (directory / "result.txt").write_text("DocOne 0.1.0 OK\n", encoding="utf-8")
                (directory / "客户 合同.md").write_bytes(b"unchanged")
            with patch.object(build, "unpack_mac", return_value=(work / "fixture", "0.1.0")), \
                 patch.object(build, "launch_mac", side_effect=wrong_save), self.assertRaisesRegex(ValueError, "磁盘"):
                build.verify(work / "fixture.pkg", build.MAC, work)

    def test_smoke_requires_the_active_pdf_on_its_second_page(self):
        for page, moved, assembled in [(1, False, False), (2, False, False), (2, True, False), (2, True, True)]:
            with self.subTest(page=page, moved=moved, assembled=assembled), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                def saved_session(*args, **kwargs):
                    directory = args[-1]
                    (directory / "state").mkdir(parents=True)
                    (directory / "result.txt").write_text("DocOne 0.1.0 OK\n", encoding="utf-8")
                    (directory / "客户 合同.md").write_bytes("# 构建验收\n\n数量 43\n".encode())
                    pdf = directory / "客户 附件.pdf"
                    pdf.touch()
                    (directory / "附件文字.txt").write_text("100.00\f215.00\f", encoding="utf-8")
                    (directory / "整理后文字.txt").write_text("215.00\f100.00\f" if moved else "100.00\f215.00\f", encoding="utf-8")
                    (directory / "合订本文字.txt").write_text("215.00\f100.00\f215.00\f" if assembled else "100.00\f215.00\f", encoding="utf-8")
                    for name in ("Markdown", "Word"):
                        (directory / f"排印 {name}.txt").write_text("构建验收 数量 43", encoding="utf-8")
                    (directory / "排印 Excel.txt").write_text("5,001.00 512.50\f10,711.50", encoding="utf-8")
                    quote = directory / "报价.xlsx"
                    quote.touch()
                    tabs = [{"path": str(pdf)}, {"path": str(quote), "grid": {"selected": "E4:F5"}}]
                    session = {"active": 0, "tabs": tabs, "pdf_pages": {str(pdf): page}}
                    (directory / "state/session.json").write_text(json.dumps(session), encoding="utf-8")
                with patch.object(build, "unpack_mac", return_value=(work / "fixture", "0.1.0")), \
                     patch.object(build, "launch_mac", side_effect=saved_session):
                    if page == 1:
                        with self.assertRaisesRegex(ValueError, "页码"):
                            build.verify(work / "fixture.pkg", build.MAC, work)
                    elif not moved:
                        with self.assertRaisesRegex(ValueError, "报价顺序"):
                            build.verify(work / "fixture.pkg", build.MAC, work)
                    elif not assembled:
                        with self.assertRaisesRegex(ValueError, "合订本"):
                            build.verify(work / "fixture.pkg", build.MAC, work)
                    else:
                        build.verify(work / "fixture.pkg", build.MAC, work)
                        with patch.object(build, "launch_mac"), patch.object(Path, "mkdir"):
                            (work / "客户 文档/排印 Excel.txt").write_text("10,711.50\f5,001.00 512.50", encoding="utf-8")
                            with self.assertRaisesRegex(ValueError, "Excel PDF"):
                                build.verify(work / "fixture.pkg", build.MAC, work)


if __name__ == "__main__":
    unittest.main()
