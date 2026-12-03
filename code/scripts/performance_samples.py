"""Generate repeatable inputs for the native document-open measurements."""
import argparse
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


def generate(directory, chapters, rows):
    directory.mkdir()
    with (directory / "long.md").open("w", encoding="utf-8", newline="\n") as stream:
        for number in range(chapters):
            stream.write(f"## 第 {number + 1} 节 · 交付记录\n\n")
            stream.write("报价清单包含 **实施服务**、现场培训与验收。请核对发票金额和付款日期。\n\n" * 4)
    template = Path(__file__).resolve().parents[1] / "crates/core/tests/fixtures/quote.xlsx"
    with ZipFile(template) as source, ZipFile(directory / "sparse.xlsx", "x", ZIP_DEFLATED) as out:
        for name in source.namelist():
            entry = ZipInfo(name)
            entry.compress_type = ZIP_DEFLATED
            if name != "xl/worksheets/sheet1.xml":
                out.writestr(entry, source.read(name))
                continue
            with out.open(entry, "w") as sheet:
                sheet.write(b'<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:XFD1048576"/><sheetData>')
                for i in range(rows):
                    row = 1 + i * (1048575 // rows)
                    sheet.write(f'<row r="{row}"><c r="A{row}"><v>{i}</v></c><c r="P{row}"><v>{i*3}</v></c></row>'.encode())
                sheet.write(b'<row r="1048576"><c r="XFD1048576"><v>42</v></c></row></sheetData></worksheet>')


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--chapters", type=int, default=10000)
    parser.add_argument("--rows", type=int, default=100000)
    args = parser.parse_args()
    if args.chapters < 1 or not 1 <= args.rows <= 1048575:
        parser.error("chapters must be positive and rows must be in 1..1048575")
    generate(args.directory, args.chapters, args.rows)
