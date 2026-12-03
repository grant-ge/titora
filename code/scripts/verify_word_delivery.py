"""Check both workspace exports of the edited shared-stamp contract with Pandoc and Poppler."""
import argparse
import hashlib
from io import BytesIO
import json
from pathlib import Path
import posixpath
import subprocess
import tempfile
import unicodedata
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from PIL import Image, ImageChops, ImageStat

from word_performance import A, BODY, R, RELS, W

WP = "{http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing}"


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def compact(text):
    return "".join(unicodedata.normalize("NFKC", text).split())


def sha(data):
    return hashlib.sha256(data).hexdigest()


def file_hash(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def source_data(source):
    with ZipFile(source) as doc:
        body = ET.fromstring(doc.read(BODY))
        rels = {r.attrib["Id"]: r.attrib["Target"] for r in ET.fromstring(doc.read(RELS))}
        photos, tokens, numbered = [], [], []
        for paragraph in body.iter(W + "p"):
            for el in paragraph.iter():
                if el.tag == W + "t":
                    text = el.text or ""
                    numbered.append({"交付设备": "1.", "核对数量": "2."}.get(text, "") + text)
                    tokens.append(compact(text))
                if el.tag == W + "drawing":
                    target = rels[el.find(".//" + A + "blip").attrib[R + "embed"]]
                    member = posixpath.normpath(posixpath.join("word", target))
                    data = doc.read(member)
                    size = el.find(".//" + WP + "extent")
                    label = el.find(".//" + WP + "docPr")
                    alt = label.get("descr") or label.get("name")
                    tokens.append(f"<{alt}:{sha(data)}>")
                    photos.append((member, int(size.get("cx")) / 12700, int(size.get("cy")) / 12700))
    return "".join(tokens), compact("".join(numbered)), photos


def markdown_data(path):
    ast = json.loads(subprocess.check_output(["pandoc", "-f", "gfm", "-t", "json", path]))
    assets = {}
    tokens = []

    def visit(node):
        if isinstance(node, list):
            for child in node:
                visit(child)
        elif isinstance(node, dict):
            content = node.get("c")
            if node.get("t") == "Image":
                _, alt, (url, _) = content
                asset = (path.parent / unquote(url)).resolve(strict=True)
                check(asset.is_relative_to(path.parent.resolve()), "媒体不在交付目录内")
                if asset not in assets:
                    assets[asset] = file_hash(asset)
                label = "".join(n.get("c", "") for n in alt if n["t"] == "Str")
                tokens.append(f"<{label}:{assets[asset]}>")
            elif node.get("t") == "Str":
                tokens.append(compact(content))
            else:
                visit(content)
    visit(ast["blocks"])
    check(set(assets) == set(path.with_suffix(".media").glob("*")), "媒体目录和正文引用不一致")
    return "".join(tokens), len(assets)


def frame(node):
    return [int(node.get(k)) for k in ("left", "top", "width", "height")]


def text_box(page, value):
    return frame(next(t for t in page.findall("text") if compact("".join(t.itertext())) == value))


def rendered_stamps(pdf, page, stamps, directory):
    prefix = directory / "signature"
    subprocess.run(["pdftoppm", "-f", str(page), "-l", str(page), "-singlefile",
                    "-r", "288", "-png", pdf, prefix], check=True)
    errors = []
    with Image.open(prefix.with_suffix(".png")) as rendered:
        for box, path in stamps:
            x, y, w, h = box
            actual = rendered.crop((4*x, 4*y, 4*(x+w), 4*(y+h))).convert("RGB")
            with Image.open(path) as picture:
                expected = picture.convert("RGB").resize(actual.size, Image.Resampling.BILINEAR)
            # Ignore the fractional-point edge; compare color and orientation inside the actual frame.
            margin = 4
            center = (margin, margin, actual.width-margin, actual.height-margin)
            error = ImageStat.Stat(ImageChops.difference(actual.crop(center), expected.crop(center))).mean
            check(max(error) < 18, f"印章光栅内容与对应媒体不同 {error}")
            errors.append(round(max(error), 2))
    return errors


def verify(source, directory, page_totals=False):
    pdf, markdown = directory / "合同.pdf", directory / "合同.md"
    report = json.loads((directory / "delivery.json").read_text())
    check("error" not in report, report.get("error"))
    check(file_hash(source) == file_hash(directory / "source.docx"), "转换改动了 DOCX 工作副本")
    tokens, text, photos = source_data(source)
    actual, assets = markdown_data(markdown)
    check(tokens == actual, "Markdown 的文字、图片、顺序或媒体内容有变化")
    check(assets == len({member for member, _, _ in photos}), "Markdown 共用媒体的引用或文件数量有误")
    check("Word 图框尺寸省略" in report["markdown_review"], "Markdown 缺少图框尺寸说明")
    extracted = subprocess.check_output(["pdftotext", "-raw", pdf, "-"]).decode()
    pages_text = extracted.rstrip("\f").split("\f")
    check(len(pages_text) == report["preview_pages"], "PDF 文字页数与排印预览不符")
    if page_totals:
        check("页眉页脚省略" in report["markdown_review"], "Markdown 缺少省略页脚的说明")
        body = []
        for number, page_text in enumerate(pages_text, 1):
            page = compact(page_text)
            footer = f"PAGE={number}/TOTAL={len(pages_text)}"
            check(page.count(footer) == 1, f"第 {number} 页的页脚与实际页序不符")
            body.append(page.replace(footer, ""))
        extracted = "".join(body)
    check(compact(extracted) == text, "PDF 正文或表格的读回顺序、字形有变化")
    with tempfile.TemporaryDirectory() as tmp, ZipFile(source) as archive:
        scratch = Path(tmp)
        xml = scratch / "pages.xml"
        subprocess.run(["pdftohtml", "-q", "-xml", "-zoom", "1", "-hidden", pdf, xml], check=True)
        pages = ET.parse(xml).getroot().findall("page")
        check(len(pages) == report["preview_pages"], "PDF 页数与排印预览不符")
        if page_totals:
            for number, page in enumerate(pages, 1):
                _, top, _, height = text_box(page, f"PAGE={number}/TOTAL={len(pages)}")
                check(int(page.get("height")) - 72 <= top and top + height <= int(page.get("height")),
                      f"第 {number} 页的页脚不在下边距内")
        worst_difference = 0
        placed = []
        for page in pages:
            for el in page.findall("image"):
                path = Path(el.get("src"))
                box = frame(el)
                x, y, w, h = box
                emoji = [frame(t) for t in page.findall("text") if compact("".join(t.itertext())) == "📦"]
                if any(abs(x-e[0]) <= 2 and abs(y-e[1]) <= 2 for e in emoji):
                    continue
                check(len(placed) < len(photos), "PDF 出现额外图片")
                member = photos[len(placed)][0]
                with Image.open(path) as image, Image.open(BytesIO(archive.read(member))) as source_image:
                    check(source_image.size == image.size, f"PDF 媒体像素尺寸不符 {member}")
                    difference = ImageChops.difference(source_image.convert("RGB"), image.convert("RGB"))
                    max_error = max(high for _, high in difference.getextrema())
                    check(max_error <= 1, f"PDF 媒体像素或图片次序不同 {member}, {max_error}")
                    worst_difference = max(worst_difference, max_error)
                check(72-1 <= x and x+w <= int(page.get("width"))-71
                      and 71 <= y and y+h <= int(page.get("height"))-71, "PDF 图片越出版心")
                placed.append((page, box, path))
        check(len(placed) == len(photos), "PDF 缺少图片")
        for (_, box, _), (_, width, height) in zip(placed, photos):
            scale = min(1., 468 / width)
            check(abs(box[2] - width*scale) <= 1 and abs(box[3] - height*scale) <= 1,
                  f"PDF 图框尺寸错误 {box} 对 {width} × {height}")
        first, second, last = placed[-3:]
        page = first[0]
        check(page is second[0] and int(last[0].get("number")) > int(page.get("number")), "签字页顺序错误")
        # The generated source has two labels. The edited delivery fixture
        # inserts 已核 before the second label and 签收 after the second stamp.
        edited = "已核验收方" in text
        before = text_box(page, "交付方")
        middle = text_box(page, "已核验收方" if edited else "验收方")
        left, right = first[1], second[1]
        check(before[0]+before[2] <= left[0] and left[0]+left[2] <= middle[0]+1
              and middle[0]+middle[2] <= right[0]+1,
              "签字行的文字与两枚印章横向次序错误")
        if edited:
            after = text_box(page, "签收")
            check(right[0]+right[2] <= after[0]+1, "签收文字与右侧印章重叠")
        check(left[1] == right[1] and middle[1] <= left[1]+left[3]/2 <= middle[1]+middle[3],
              "印章脱离文字行")
        page_number = int(page.get("number"))
        error = rendered_stamps(pdf, page_number, [(p[1], p[2]) for p in (first, second)], scratch)
        return dict(pages=len(pages), signature_page=page_number, image_references=len(photos),
                    markdown_assets=assets, max_pdf_pixel_delta=worst_difference, signature_frames_pt=[left, right],
                    first_frame_pt=placed[0][1], max_channel_mean_error=error,
                    source_sha256=file_hash(source), pdf_sha256=file_hash(pdf), markdown_sha256=file_hash(markdown))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--page-totals", action="store_true",
                        help="verify each footer in the word_performance --page-totals fixture")
    args = parser.parse_args()
    print(json.dumps(verify(args.source, args.directory, args.page_totals), indent=2))
