import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import impact_plan as impact


class ImpactTests(unittest.TestCase):
    csv = impact.CORE + "workbook/csv.rs"
    word = impact.CORE + "word/comments/threads.rs"

    def test_ribbon_leaves_and_shared_layout(self):
        for path, included, excluded in [
            ("ribbon/word.rs", "word-views", "workbook-views"),
            ("ribbon/sheet.rs", "workbook-views", "word-views"),
            ("grid/ribbon_actions.rs", "workbook-views", "word-views"),
        ]:
            result = impact.plan([impact.UI + path])
            self.assertEqual(result["mode"], "focused")
            for scene in [included, "office-tools", "edit-groups"]:
                self.assertIn("--verify-" + scene, result["native"])
            self.assertNotIn("--verify-" + excluded, result["native"])
        for path in ["ribbon.rs", "ribbon/layout.rs"]:
            self.assertEqual(impact.plan([impact.UI + path])["mode"], "full")

    def test_csv_covers_batch_but_not_word(self):
        result = impact.plan([self.csv])
        self.assertEqual(result["mode"], "focused")
        self.assertEqual(result["affected"], ["batch", "csv"])
        self.assertIn("--test workbook_lookup", result["from_code"][0])
        self.assertIn("--ignored csv_", result["from_code"][-1])
        self.assertIn("--verify-batch", result["native"])
        self.assertNotIn("--test word", result["from_code"][0])

    def test_transitive_and_deduplicated(self):
        paths = [impact.CORE + "workbook/visibility.rs", self.word, self.csv]
        result = impact.plan(paths)
        self.assertEqual(result, impact.plan(paths[::-1] + paths))
        for item in ["grid", "sheet_print", "calculation", "csv", "word_print", "batch"]:
            self.assertIn(item, result["affected"])
        self.assertEqual(result["native"].count("--verify-batch"), 1)
        self.assertIn("--ignored threaded_comments_keep", result["from_code"][-1])

    def test_new_leaf_changes_and_persisted_semantics(self):
        self.assertEqual(impact.plan([impact.UI+"word_compare.rs"])["affected"], ["comparison"])
        self.assertIn("recovery", impact.plan([impact.UI+"grid/fill.rs"])["affected"])
        self.assertIn("amount", impact.plan([impact.UI+"pdf_view/ocr.rs"])["affected"])
        for path in ("word/inline.rs", "native/pdf_assembly.m", "pdf_plan.rs", "folder_search.rs"):
            self.assertEqual(impact.plan([impact.CORE+path])["mode"], "full")

    def test_runner_is_sequential_and_stops_on_error(self):
        result = impact.plan([impact.UI+"word_compare.rs"])
        failure = subprocess.CalledProcessError(2, "cargo")
        with patch.object(subprocess, "run", side_effect=failure) as run:
            with self.assertRaises(subprocess.CalledProcessError):
                impact.run_checks(result)
            run.assert_called_once_with(result["from_code"][0].split(), cwd=impact.ROOT/"code", check=True)

    def test_full_is_conservative(self):
        for paths in [[], ["new.rs"], [self.csv, impact.CORE + "recovery.rs"],
                      [impact.UI + "resources.rs"], ["code/Cargo.lock"], ["docs/unmapped.md"]]:
            self.assertEqual(impact.plan(paths)["mode"], "full")
        self.assertEqual(impact.plan([self.csv], "release")["mode"], "full")

    def test_cycle_and_missing_consumer(self):
        with patch.dict(impact.CONSUMERS, {"batch": {"csv", "unknown"}}):
            self.assertEqual(impact.plan([self.csv])["mode"], "full")

    def test_registered_targets_and_native_names_exist(self):
        builder = (impact.ROOT / "code/scripts/build_desktop.py").read_text()
        native = (impact.ROOT / "code/crates/desktop/src/native_checks.rs").read_text()
        for path in impact.OWNERS:
            self.assertTrue((impact.ROOT / path).is_file(), path)
            result = impact.plan([path])
            self.assertEqual(result["mode"], "focused")
            for flag in result["native"]:
                registry = native if flag == "--verify-office-tools" else builder
                self.assertIn('"' + flag + '"', registry)

    def test_office_window_check_is_selected_once(self):
        for paths in [[self.csv, impact.UI + "word_compare.rs"], ["unknown.rs"]]:
            self.assertEqual(impact.plan(paths)["native"].count("--verify-office-tools"), 1)
        self.assertNotIn("--verify-office-tools", impact.plan([self.word])["native"])

    def test_git_input_includes_both_sides_of_rename_and_local_files(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(impact, "ROOT", Path(temp)):
            def git(*args):
                subprocess.run(["git", "-c", "core.hooksPath=/dev/null", *args],
                               cwd=temp, check=True, capture_output=True)
            git("init")
            for name in ["old.rs", "current.rs", "local.rs"]:
                (Path(temp) / name).write_text("old")
            git("add", ".")
            git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                "commit", "--no-gpg-sign", "-m", "fixture")
            git("mv", "old.rs", "renamed.rs")
            (Path(temp) / "current.rs").write_text("new")
            (Path(temp) / "local.rs").write_text("staged")
            git("add", "local.rs")
            (Path(temp) / "中文 name.rs").write_text("new")
            self.assertEqual(set(impact.changed_paths("HEAD")),
                             {"old.rs", "renamed.rs", "current.rs", "local.rs", "中文 name.rs"})


if __name__ == "__main__":
    unittest.main()
