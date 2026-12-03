"""Independently read the Markdown print acceptance document with Poppler."""
from pathlib import Path
from subprocess import check_output, run
import sys
import xml.etree.ElementTree as ET

directory = Path(sys.argv[1])
expected_pages = int(sys.argv[2])

def layout(filename):
    xml = check_output(["pdftohtml", "-xml", "-noroundcoord", "-zoom", "1",
                        "-stdout", filename], cwd=directory)
    pages = ET.fromstring(xml).findall("page")
    return [[(e.tag, dict((k,v) for k,v in e.attrib.items() if k != "src"),
              "".join(e.itertext())) for e in p if e.tag in ("text","image")] for p in pages]

output = layout("交付.pdf")
assert output == layout("预览.pdf") and len(output) == expected_pages
items = [item for page in output for item in page]
texts = [text for tag, _, text in items if tag == "text"]
assert "4,725.80" in texts and any("10,125.80" in x for x in texts)
for marker in ("3.", "4.", "☑", "☐"):
    assert any(marker in x for x in texts), (marker, texts)
# Font fallbacks can split one visual line across several PDF text runs.
plain = check_output(["pdftotext", "-layout", "交付.pdf", "-"], cwd=directory, text=True)
for n in range(1,37):
    assert plain.count(f"验收条款 {n:02}") == 1
images = [a for tag,a,_ in items if tag == "image"]
assert len(images) == 1 and float(images[0]["width"]) > 12
for _,a,text in items:
    x,y,w,h = (float(a[k]) for k in ("left","top","width","height"))
    assert x >= 69 and y >= 67 and x+w <= 543 and y+h <= 724, (a,text)

def box(needle):
    return next(a for tag,a,text in items if tag == "text" and needle in text)
assert float(box("核对打印标签")["left"]) > float(box("到场核对")["left"])+12
def right(needle):
    a = box(needle)
    return float(a["left"]) + float(a["width"])
assert abs(right("4,725.80")-right("5,400.00")) < 1
info = check_output(["pdfinfo", "交付.pdf"], cwd=directory, text=True)
assert "612 x 792 pts" in info
assert "https://example.com/docone" in check_output(["pdfinfo", "-url", "交付.pdf"],cwd=directory,text=True)
xml = ET.fromstring(check_output(["pdftohtml", "-xml", "-i", "-stdout", "交付.pdf"], cwd=directory))
links = {a.text:a.attrib["href"] for a in xml.iter("a")}
signature_page = next(i for i, pg in enumerate(xml.findall("page"),1)
                      if any("签收" == "".join(t.itertext()) for t in pg.findall("text")))
assert links["查看附件"].endswith("#"+str(signature_page)) and signature_page > 1
assert links["交付步骤"].endswith("#1")
fonts = check_output(["pdffonts","交付.pdf"],cwd=directory,text=True)
if sys.argv[3:] == ["cairo"]:
    import re
    assert all(re.search(r"\byes\s+(?:yes|no)\s+yes\s+\d+\s+\d+$", line) for line in fonts.splitlines()[2:]), fonts
    assert "Menlo" in fonts or "Consolas" in fonts, fonts
else:
    assert "Menlo" in fonts and "PingFang" in fonts
run(["pdftoppm","-png","-r","88","交付.pdf","page"],cwd=directory,check=True)
