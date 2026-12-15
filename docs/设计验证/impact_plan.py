"""Plan affected tests. Use --run to execute the Cargo checks, without launching GUI tests."""
import argparse
import json
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[2]
CORE = "code/crates/core/src/"
UI = "code/crates/desktop/src/workspace/"
# Exact paths only. New files, shared code and unknown consumers trigger full checks.
OWNERS = {
    CORE + "workbook/csv/scope.rs": "csv",
    UI + "grid/csv.rs": "csv",
    CORE + "workbook/fill.rs": "fill",
    UI + "grid/fill.rs": "fill",
    CORE + "word/review.rs": "review",
    UI + "word_review.rs": "review",
    CORE + "word/compare.rs": "comparison",
    UI + "word_compare.rs": "comparison",
    UI + "ribbon/word.rs": "word_ribbon",
    UI + "ribbon/sheet.rs": "sheet_ribbon",
    UI + "grid/ribbon_actions.rs": "sheet_ribbon",
    CORE + "amount.rs": "amount",
    UI + "amounts.rs": "amount",
    UI + "pdf_view/thumbnails.rs": "thumbnails",
    UI + "pdf_view/ocr.rs": "ocr",
    UI + "pdf_view/form.rs": "form",
    CORE + "workbook/csv.rs": "csv",
    CORE + "workbook/visibility.rs": "visibility",
    CORE + "workbook/formula/lookup.rs": "calculation",
    CORE + "workbook/formula/ifna.rs": "calculation",
    CORE + "workbook/formula/conditional.rs": "calculation",
    CORE + "word/comments/threads.rs": "comments",
    CORE + "word/comments/content.rs": "comments",
    CORE + "pdf/assembly.rs": "assembly",
    CORE + "pdfium_text/assembly.rs": "assembly",
    UI + "pdf_view/pages.rs": "assembly",
    UI + "pdf_view/page_order.rs": "page_order",
}
# From changed producer to consumers, never the opposite direction.
CONSUMERS = {
    "fill": {"grid", "calculation", "recovery"},
    "review": {"word_print", "recovery"},
    "ocr": {"pdf_read", "amount"},
    "form": {"pdf_read"},
    "thumbnails": {"pdf_read"},
    "visibility": {"grid", "calculation", "sheet_print", "csv"},
    "calculation": {"grid", "sheet_print", "csv"},
    "sheet_print": {"batch"},
    "csv": {"batch"},
    "comments": {"word_print"},
    "word_print": {"batch"},
    "page_order": {"assembly", "recovery"},
    "assembly": {"pdf_read"},
}
# Each row specifies existing core integration targets, then native scenarios.
CHECKS = {
    "fill": ("workbook workbook_lookup", "formula-sort"),
    "review": ("word word_markdown", "word-views office-tools"),
    "comparison": ("word", "word-views office-tools"),
    "word_ribbon": ("word word_markdown", "word-views edit-groups office-tools"),
    "sheet_ribbon": ("workbook workbook_lookup", "workbook-views edit-groups frozen formula-sort text-filter office-tools"),
    "ocr": ("folder_search pdf_reading", "folder-search pdf-views office-tools"),
    "thumbnails": ("pdf_reading", "pdf-views"),
    "form": ("pdf pdf_reading", "pdf-views office-tools"),
    "amount": ("word workbook pdf_reading", "word-views workbook-views pdf-views office-tools"),
    "visibility": ("workbook", "row-visibility visible-grid"),
    "calculation": ("workbook workbook_lookup folder_search", "formulas formula-sort"),
    "grid": ("workbook", "grid workbook-views"),
    "sheet_print": ("workbook pdf", "print-preview"),
    "csv": ("workbook workbook_lookup", "visible-grid office-tools"),
    "batch": ("batch", "batch"),
    "comments": ("word word_markdown", "word-views"),
    "word_print": ("word word_table_footnotes", "print-preview"),
    "assembly": ("pdf pdf_reading", "pdf-save"),
    "pdf_read": ("pdf_reading folder_search", "pdf-views"),
    "page_order": ("pdf", "pdf-views"),
    "recovery": ("resource_lifecycle session", "recovery"),
}
FULL = ["cargo test --workspace --locked --offline",
        "cargo check --locked --offline -p titora --no-default-features --features runtime-shaders",
        "cargo fmt --all -- --check"]


def changed_paths(base):
    """Include committed, staged, unstaged and untracked files. A rename has two paths."""
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=ROOT)
    revision = git("rev-parse", "--verify", "--end-of-options", base + "^{commit}").strip().decode("ascii")
    def split(data):
        return {os.fsdecode(item) for item in data.split(b"\0") if item}
    names = set()
    for args in [(revision, "HEAD"), ("--cached",), ()]:
        names.update(split(git("diff", "--no-renames", "--name-only", "-z", *args, "--")))
    names.update(split(git("ls-files", "-z", "--others", "--exclude-standard")))
    return sorted(names)


def plan(paths, reason=None):
    mapped = {p: OWNERS.get(p) for p in sorted(set(paths))}
    reasons = [reason] if reason else []
    if not mapped:
        reasons.append("没有可分析的路径")
    if None in mapped.values():
        reasons.append("含未登记或共享文件")
    affected = set(mapped.values()) - {None}
    pending = list(affected)
    while pending:
        item = pending.pop()
        if item not in CHECKS:
            reasons.append("缺少测试登记 " + item)
        for consumer in CONSUMERS.get(item, set()) - affected:
            affected.add(consumer)
            pending.append(consumer)
    suites, native = set(), set()
    for item in sorted(affected):
        tests, scenarios = CHECKS.get(item, ("", ""))
        suites.update(tests.split())
        native.update(scenarios.split())
    for suite in sorted(suites):
        if not (ROOT / "code/crates/core/tests" / (suite + ".rs")).is_file():
            reasons.append("测试目标缺失 " + suite)
    local = ["cargo test --locked --offline -p titora-core --lib " +
             " ".join("--test " + t for t in sorted(suites)),
             "cargo test --locked --offline -p titora",
             "cargo fmt --all -- --check"]
    extra = []
    if "csv" in affected:
        extra.append("cargo test --locked --offline -p titora-core --test workbook -- --ignored csv_")
    if {"review","comments"} & affected:
        extra.append("cargo test --locked --offline -p titora-core --test word -- --ignored threaded_comments_keep")
    if "assembly" in affected:
        extra.append("cargo check --locked --offline -p titora-core --tests --features pdfium-validation")
    return {
        "mode": "full" if reasons else "focused",
        "paths": mapped, "reasons": reasons, "affected": sorted(affected),
        "from_code": (FULL if reasons else local) + extra,
        "native": (["完整原生验收", "--verify-office-tools"] if reasons
                   else ["--verify-" + n for n in sorted(native)]),
        "note": "原生场景单独执行。忽略用例需另备 Python、openpyxl 或 Poppler 等环境。核对原生样本和平台条件，发布验收不变。",
    }


def run_checks(result):
    # Commands come exclusively from the static test registry. Paths are never shell input.
    for command in result["from_code"]:
        print("+", command, flush=True)
        subprocess.run(command.split(), cwd=ROOT / "code", check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs="*", help="仓库相对路径，仅模拟给定范围")
    parser.add_argument("--base", help="与指定提交比较，并纳入本地变更")
    parser.add_argument("--full", action="store_true", help="契约、持久化、跨平台或候选发布")
    parser.add_argument("--run", action="store_true", help="依次运行列出的 Cargo 检查，失败即停止，原生窗口验收单独执行")
    args = parser.parse_args()
    if args.base and args.paths:
        parser.error("--base 和手动路径互斥")
    try:
        paths = args.paths or changed_paths(args.base or "HEAD")
    except (OSError, subprocess.CalledProcessError, UnicodeError):
        result = plan([], "读取 Git 变更失败")
    else:
        result = plan(paths, "指定扩大范围" if args.full else None)
    print(json.dumps(result, ensure_ascii=False, indent=2), flush=True)
    if args.run:
        try:
            run_checks(result)
        except subprocess.CalledProcessError as error:
            raise SystemExit(error.returncode) from error
