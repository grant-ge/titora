"""Independently check the delivery-navigation fixture exported by the assembly test."""
from pathlib import Path
import subprocess
import sys
import tempfile

from PIL import Image, ImageChops
from pypdf import PdfReader
from pypdf.generic import NullObject

directory = Path(sys.argv[1])
original = directory / "导航样本.pdf"
delivery = directory / "报价与附件.pdf"
source = PdfReader(original, strict=True)
book = PdfReader(delivery, strict=True)
assert len(book.pages) == 5
uri = "https://example.invalid/quote?rev=2"

def destination(array):
    page = book.get_page_number(array[0].get_object()) + 1
    args = tuple(None if isinstance(value, NullObject) else float(value) for value in array[2:])
    return page, str(array[1]), args

def links(page):
    items = []
    for ref in page["/Annots"]:
        link = ref.get_object()
        if "/Dest" in link:
            assert "/A" not in link
            items.append(destination(link["/Dest"]))
        else:
            assert link["/A"]["/S"] == "/URI"
            items.append(str(link["/A"]["/URI"]))
    return items

fit = lambda page: (page, "/FitR", (5, 10, 100, 120))
zoom = (3, "/XYZ", (None, 145.25, 1.25))
assert links(book.pages[0]) == [uri, fit(2), fit(2)]
assert links(book.pages[3]) == [zoom, uri, fit(5), fit(5)]
for new, old in zip(book.pages[3]["/Annots"], source.pages[1]["/Annots"], strict=True):
    for key in ["/Rect", "/Border", "/Contents"]:
        assert new.get_object().get(key) == old.get_object().get(key)
outline = book.trailer["/Root"]["/Outlines"]
roots = []
item = outline["/First"]
while item:
    roots.append(item)
    item = item.get("/Next")
    if item:
        item = item.get_object()
assert [str(o["/Title"]) for o in roots] == ["报价附件", "审阅指南", "合同（修订）", "报价附件", "审阅指南"]
assert destination(roots[2]["/Dest"]) == zoom
for node, target in [(roots[0], 2), (roots[3], 5)]:
    assert node["/Count"] == -1 and list(node["/C"]) == [.25, .5, .75]
    assert node["/First"]["/Title"] == "扫描图" and destination(node["/First"]["/Dest"]) == fit(target)
assert all(node["/A"]["/URI"] == uri for node in (roots[1], roots[4]))

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    for path, prefix in ((original, "source"), (delivery, "output")):
        subprocess.run(["pdftoppm", "-cropbox", "-r", "120", "-png", path, root / prefix], check=True)
    for output_page, source_page in enumerate((2, 3, 1, 2, 3), start=1):
        with Image.open(root / f"source-{source_page}.png") as a, Image.open(root / f"output-{output_page}.png") as b:
            assert a.size == b.size
            assert ImageChops.difference(a.convert("RGB"), b.convert("RGB")).getbbox() is None
print("5 rendered pages, local and web links, bookmark views and hierarchy verified")
