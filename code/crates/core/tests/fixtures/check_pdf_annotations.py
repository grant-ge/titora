"""Cross-read a DocOne annotation fixture with Poppler and compare rendered positions."""
from ctypes import CDLL, POINTER, Structure, c_char_p, c_double, c_int, c_void_p
from ctypes.util import find_library
from pathlib import Path
import sys

lib = CDLL(find_library("poppler-glib") or "libpoppler-glib.dylib")


class Mapping(Structure):
    _fields_ = [("rect", c_double * 4), ("annot", c_void_p)]


class List(Structure):
    pass


List._fields_ = [("data", POINTER(Mapping)), ("next", POINTER(List)), ("prev", POINTER(List))]


def binding(name, result, *args):
    fn = getattr(lib, name)
    fn.argtypes = args
    fn.restype = result
    return fn


open_pdf = binding("poppler_document_new_from_file", c_void_p, c_char_p, c_char_p, c_void_p)
get_page = binding("poppler_document_get_page", c_void_p, c_void_p, c_int)
get_list = binding("poppler_page_get_annot_mapping", POINTER(List), c_void_p)
contents = binding("poppler_annot_get_contents", c_char_p, c_void_p)
def check_notes(file, expected):
    doc = open_pdf(file.resolve().as_uri().encode(), None, None)
    assert doc
    for index, value in expected:
        node = get_list(get_page(doc, index))
        notes = []
        while node:
            notes.append(contents(node.contents.data.contents.annot))
            node = node.contents.next
        assert value.encode() in notes, (index, notes)


if sys.argv[1] == "--save":
    # A PDFKit text note can have a separate popup carrying the same contents.
    kind = binding("poppler_annot_get_annot_type", c_int, c_void_p)
    text_note, popup = 1, 16
    anchors = {}
    root = Path(sys.argv[2])
    for filename, expected in (("original.pdf", []), ("first.pdf", [(1, b"first"), (1, b"second")]),
                               ("retry.pdf", [(1, b"first"), (1, b"second"), (1, b"third")])):
        doc = open_pdf((root / filename).resolve().as_uri().encode(), None, None)
        assert doc
        observed = []
        for page in range(int(sys.argv[3])):
            node = get_list(get_page(doc, page))
            while node:
                item = node.contents.data.contents
                if kind(item.annot) != popup:
                    assert kind(item.annot) == text_note
                    x1, y1, x2, y2 = item.rect
                    assert x1 <= 240 <= x2 and y1 <= 320 <= y2, (filename, list(item.rect))
                    note = contents(item.annot)
                    assert anchors.setdefault(note, (x1, y2)) == (x1, y2), (filename, note)
                    observed.append((page + 1, note))
                node = node.contents.next
        assert sorted(observed) == expected, (filename, observed)
    sys.exit(0)

if sys.argv[1] == "--scan":
    # Poppler can produce a popup alongside the text note on some platforms.
    for path, expected in ((sys.argv[2], []), (sys.argv[3], [int(sys.argv[4])])):
        doc = open_pdf(Path(path).resolve().as_uri().encode(), None, None)
        assert doc
        pages = []
        for index in range(int(sys.argv[4])):
            node = get_list(get_page(doc, index))
            while node:
                if contents(node.contents.data.contents.annot) == "扫描末页已核对".encode():
                    pages.append(index + 1)
                node = node.contents.next
        assert pages == expected, (path, pages)
    sys.exit(0)

if sys.argv[1] in ("--views", "--views-reopen"):
    doc = open_pdf(Path(sys.argv[2]).resolve().as_uri().encode(), None, None)
    assert doc
    observed = []
    for index in range(3):
        node = get_list(get_page(doc, index))
        while node:
            note = contents(node.contents.data.contents.annot)
            if note in ("报价已复核".encode(), "附件签章待补".encode()):
                observed.append((index, note.decode()))
            node = node.contents.next
    expected = [(0, "报价已复核")]
    if sys.argv[1] == "--views-reopen":
        expected.append((2, "附件签章待补"))
    assert observed == expected, (observed, expected)
    sys.exit(0)

if sys.argv[1] == "--recovery":
    check_notes(Path(sys.argv[2]), [(0, "报价已核对"), (1, "交付复核")])
    sys.exit(0)

from PIL import Image, ImageChops

root = Path(sys.argv[1])
check_notes(root / "annotated.pdf", [(1, "金额待核对"), (2, "扫描附件备注")])


def image(name):
    return Image.open(root / name).convert("RGB")


def difference(first, second):
    return ImageChops.difference(first, second).convert("L").point(lambda v: 255 if v > 12 else 0).getbbox()


base = image("base.png")
target = difference(base, image("selection.png"))
assert target
for box in [difference(base, image("edit.png")),
            difference(image("source-2.png").resize(base.size), image("output-2.png").resize(base.size))]:
    assert box and max(abs(a-b) for a,b in zip(target,box)) < 14, (target,box)

scan = image("source-3.png")
box = difference(scan, image("output-3.png"))
assert box and box[0] <= scan.width * .25 <= box[2] and box[1] <= scan.height * .6 <= box[3], box
