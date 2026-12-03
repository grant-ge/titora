"""Generate a repeatable illustrated contract and verify a --measure-open DOCX save."""
import argparse
import hashlib
import json
from pathlib import Path
import posixpath
import random
import re
import struct
import subprocess
import xml.etree.ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo
import zlib

FIXTURE = Path(__file__).resolve().parents[1] / "crates/core/tests/fixtures/shared-pictures.docx"
BODY = "word/document.xml"
RELS = "word/_rels/document.xml.rels"
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"


def png(seed):
    def chunk(name, data):
        return (struct.pack(">I", len(data)) + name + data
                + struct.pack(">I", zlib.crc32(name + data)))

    rng = random.Random(seed)
    pixels = b"".join(b"\0" + rng.randbytes(512 * 3) for _ in range(512))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 512, 512, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(pixels, 1)) + chunk(b"IEND", b""))


def delivery_table():
    rows = []
    for row in range(6):
        cells = []
        for label in ("设备", "交付", "复核"):
            lines = [f"{label}明细 {row + 1}", "签收前核对数量及附件清单"]
            cells.append("<w:tc>" + "".join(
                f'<w:p><w:r><w:t xml:space="preserve">{line}</w:t></w:r></w:p>' for line in lines
            ) + "</w:tc>")
        rows.append("<w:tr>" + "".join(cells) + "</w:tr>")
    grid = '<w:gridCol w:w="2400"/>' * 3
    return "<w:tbl><w:tblGrid>" + grid + "</w:tblGrid>" + "".join(rows) + "</w:tbl>"


def generate(path, paragraphs, images, wide_photo=False, justified_stamps=False, page_totals=False):
    if not 0 < images <= paragraphs:
        raise ValueError("require 0 < images <= paragraphs")
    with ZipFile(FIXTURE) as template, ZipFile(path, "x") as output:
        def put(name, data):
            output.writestr(ZipInfo(name), data, compress_type=ZIP_DEFLATED)

        body = template.read(BODY).decode()
        if justified_stamps:
            start = "<w:p><w:r><w:t>交付方</w:t>"
            if body.count(start) != 1:
                raise ValueError("template is missing the stamp paragraph")
            body = body.replace(start, start.replace("<w:p>", '<w:p><w:pPr><w:jc w:val="both"/></w:pPr>'))
        inline = re.search(r"<w:drawing>.*?</w:drawing>", body).group()
        relationship = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships/image'
        additions = []
        links = []
        if page_totals:
            section = "<w:sectPr />"
            if body.count(section) != 1:
                raise ValueError("expected one default section in the template")
            body = body.replace(section, '<w:sectPr><w:footerReference w:type="default" r:id="printTotals"/></w:sectPr>')
            links.append(f'<Relationship Id="printTotals" Type="{R[1:-1]}/footer" Target="footerTotals.xml"/>')
            footer = (f'<w:ftr xmlns:w="{W[1:-1]}"><w:p><w:r><w:t>PAGE=</w:t></w:r>'
                      '<w:fldSimple w:instr="PAGE"><w:r><w:t>1</w:t></w:r></w:fldSimple>'
                      '<w:r><w:t>/TOTAL=</w:t></w:r>'
                      '<w:fldSimple w:instr="NUMPAGES"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>')
            put("word/footerTotals.xml", footer.encode())
        slots = {i * paragraphs // images: i for i in range(images)}
        for i in range(paragraphs):
            if i == paragraphs // 2:
                additions.append(delivery_table())
            row = (f'<w:p><w:r><w:t xml:space="preserve">第 {i + 1:05} 项交付条款。'
                   '验收人员核对设备数量、安装位置和附件，并登记双方签收日期。</w:t></w:r>')
            if i in slots:
                n = slots[i]
                name = f"media/equipment-{n}.png"
                link = f"photo{n}"
                links.append(f'<Relationship Id="{link}" Type="{relationship}" Target="{name}"/>')
                drawing = (inline.replace('id="24"', f'id="{100 + 2*n}"')
                           .replace('id="25"', f'id="{101 + 2*n}"')
                           .replace('rId20', link))
                if n == 0 and wide_photo:
                    drawing = drawing.replace('cx="228600" cy="114300"', 'cx="11430000" cy="5715000"')
                row += f"<w:r>{drawing}</w:r>"
                put(f"word/{name}", png(n))
            additions.append(row + "</w:p>")
        for name in template.namelist():
            data = template.read(name)
            if name == BODY:
                data = body.replace("<w:body>", "<w:body>" + "".join(additions), 1).encode()
            elif name == RELS:
                data = data.replace(b"</Relationships>", "".join(links).encode() + b"</Relationships>")
            elif page_totals and name == "[Content_Types].xml":
                data = data.replace(b"</Types>", b'<Override PartName="/word/footerTotals.xml" '
                                    b'ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/></Types>')
            put(name, data)


def part_hash(archive, name):
    with archive.open(name) as part:
        return hashlib.file_digest(part, "sha256").digest()


def verify(source, directory):
    report = json.loads((directory / "measurement.json").read_text())
    if "error" in report:
        raise ValueError(report["error"])
    with ZipFile(source) as before, ZipFile(directory / "working.docx") as after:
        names = before.namelist()
        if len(set(names)) != len(names) or sorted(names) != sorted(after.namelist()):
            raise ValueError("package member mismatch")
        for name in names:
            if name != BODY and part_hash(before, name) != part_hash(after, name):
                raise ValueError(f"changed package member: {name}")
        expected = ET.fromstring(before.read(BODY))
        paragraphs = list(expected.iter(W + "p"))
        text = paragraphs[report["paragraph_index"]].find(".//" + W + "t")
        text.text = "实测" + text.text
        actual = ET.fromstring(after.read(BODY))
        if ET.tostring(expected) != ET.tostring(actual):
            raise ValueError("saved Word XML differs beyond the measured input")
        links = {el.get("Id"): el.get("Target") for el in ET.fromstring(after.read(RELS))}
        pictures = [posixpath.normpath(posixpath.join("word", links[el.attrib[R + "embed"]]))
                    for el in actual.iter(A + "blip")]
        if not pictures or not set(pictures).issubset(names):
            raise ValueError("missing inline image target")
        print(f"{len(paragraphs)} paragraphs, {len(pictures)} inline pictures, "
              f"{len(set(pictures))} image parts; all {len(names) - 1} other members identical")


def verify_pandoc(source, saved, media, stages):
    def read(path):
        return json.loads(subprocess.check_output(["pandoc", str(path), "-t", "json"]))
    expected = read(source)
    matches = [block["c"] for block in expected["blocks"] if block["t"] == "Para"
               and [item["t"] for item in block["c"]] == ["Str", "Image", "Str", "Image"]
               and [block["c"][i]["c"] for i in (0, 2)] == ["交付方", "验收方"]]
    stamps, = matches
    stamps[3]["c"][2][0] = media.removeprefix("word/")
    if "commit" in stages:
        stamps[0]["c"] += "📦"
        stamps[2]["c"] = "已核" + stamps[2]["c"]
    if "after" in stages:
        stamps.append({"t": "Str", "c": "签收"})
    if read(saved) != expected:
        raise ValueError("Pandoc document differs beyond the expected text and second image")
    print("Pandoc independently verified all text, block order and image positions")


def verify_pictures(source, directory, pandoc=False):
    report = json.loads((directory / "pictures.json").read_text())
    if "error" in report:
        raise ValueError(report["error"])
    replacement = (FIXTURE.parent / "replacement-mark.jpg").read_bytes()
    types = "[Content_Types].xml"
    with ZipFile(source) as before, ZipFile(directory / "working.docx") as after:
        original_names = set(before.namelist())
        new_names = set(after.namelist()) - original_names
        if (len(new_names) != 1 or len(after.namelist()) != len(original_names) + 1
                or not original_names.issubset(after.namelist())):
            raise ValueError("expected one new replacement media part")
        media, = new_names
        if after.read(media) != replacement:
            raise ValueError("incorrect replacement image")
        for name in original_names - {BODY, RELS, types}:
            if part_hash(before, name) != part_hash(after, name):
                raise ValueError(f"changed package member: {name}")

        original = ET.fromstring(before.read(BODY))
        saved = ET.fromstring(after.read(BODY))
        index = report["paragraph"]
        def stamps(doc):
            return list(list(doc.iter(W + "p"))[index].iter(A + "blip"))
        originals, changed = stamps(original), stamps(saved)
        embed = R + "embed"
        old_id = originals[0].attrib[embed]
        new_id = changed[1].attrib[embed]
        if len(originals) != 2 or originals[1].attrib[embed] != old_id or new_id == old_id:
            raise ValueError("sample must split the second of two shared references")
        if any(step["stage"] == "commit" for step in report["steps"]):
            paragraph = list(original.iter(W + "p"))[index]
            left, right = paragraph.iter(W + "t")
            left.text += "📦"
            right.text = "已核" + right.text
            if any(step["stage"] == "after" for step in report["steps"]):
                drawings = [run for run in paragraph.iter(W + "r") if run.find(W + "drawing") is not None]
                text_run = ET.Element(W + "r")
                paragraph.insert(list(paragraph).index(drawings[-1]) + 1, text_run)
                tail = ET.SubElement(text_run, W + "t", {"{http://www.w3.org/XML/1998/namespace}space": "preserve"})
                tail.text = "签收"
        changed[1].set(embed, old_id)
        if ET.tostring(saved) != ET.tostring(original):
            raise ValueError("unexpected Word XML change")
        for name, attribute, expected in [(RELS, "Id", new_id), (types, "PartName", "/" + media)]:
            root = ET.fromstring(after.read(name))
            addition, = [el for el in root if el.get(attribute) == expected]
            if name == RELS and (not addition.get("Type", "").endswith("/image")
                                 or posixpath.normpath(posixpath.join("word", addition.attrib["Target"])) != media):
                raise ValueError("incorrect image relationship")
            if name == types and addition.get("ContentType") != "image/jpeg":
                raise ValueError("incorrect image MIME type")
            root.remove(addition)
            if ET.tostring(root) != ET.tostring(ET.fromstring(before.read(name))):
                raise ValueError(f"unexpected metadata change in {name}")
        if pandoc:
            verify_pandoc(source, directory / "working.docx", media, {step["stage"] for step in report["steps"]})
        print(f"{len(list(original.iter(W + 'p')))} paragraphs, {len(list(original.iter(A + 'blip')))} "
              "image references; text, drawings, relationships and media verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    cmds = parser.add_subparsers(dest="command", required=True)
    make = cmds.add_parser("generate")
    make.add_argument("source", type=Path)
    make.add_argument("--paragraphs", type=int, default=4800)
    make.add_argument("--images", type=int, default=32)
    make.add_argument("--wide-photo", action="store_true", help="make the first drawing 900 × 450 points")
    make.add_argument("--justified-stamps", action="store_true", help="wrap the edited stamp paragraph with justified alignment")
    make.add_argument("--page-totals", action="store_true", help="add current and total page fields to the footer")
    check = cmds.add_parser("verify")
    check.add_argument("source", type=Path)
    check.add_argument("directory", type=Path)
    pictures = cmds.add_parser("verify-pictures")
    pictures.add_argument("source", type=Path)
    pictures.add_argument("directory", type=Path)
    pictures.add_argument("--pandoc", action="store_true", help="also compare the independently decoded document trees")
    args = parser.parse_args()
    if args.command == "generate":
        generate(args.source, args.paragraphs, args.images, args.wide_photo, args.justified_stamps, args.page_totals)
    elif args.command == "verify-pictures":
        verify_pictures(args.source, args.directory, args.pandoc)
    else:
        verify(args.source, args.directory)
