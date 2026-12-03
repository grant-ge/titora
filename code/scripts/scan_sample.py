"""Create and independently check an image-only PDF workload (Pillow 12 and Poppler)."""
import argparse
import hashlib
import random
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from time import gmtime

from PIL import Image, ImageDraw, ImageFont

PAGES = 32
SIZE = (1500, 2000)


def scan(number):
    rng = random.Random(number)
    paper = Image.frombytes("L", SIZE, rng.randbytes(SIZE[0] * SIZE[1]))
    paper = paper.point([236 + n // 14 for n in range(256)])
    draw = ImageDraw.Draw(paper)
    title = ImageFont.load_default(size=56)
    body = ImageFont.load_default(size=30)
    draw.text((100, 115), "Delivery inspection record", font=title, fill=25)
    draw.text((100, 220), f"Archive copy   /   Sheet {number:02d} of {PAGES}", font=body, fill=45)
    # Six binary marks let an independent reader identify the actual raster.
    for bit in range(6):
        x = 120 + bit * 88
        draw.rectangle((x, 320, x + 64, 384), fill=28 if number & (1 << bit) else 250, outline=70, width=2)
    for row in range(18):
        y = 475 + row * 74
        draw.line((100, y, 1400, y), fill=140, width=2)
        draw.text((110, y + 12), f"Site {number:02d}   /   Item {row+1:02d}", font=body, fill=32)
        draw.text((850, y + 12), f"Quantity    {rng.randrange(20, 300)}", font=body, fill=48)
    draw.text((100, 1880), f"Reviewed on site     /     Record {number:04d}", font=body, fill=55)
    return paper


def generate(path):
    with path.open("xb") as out:
        scan(1).save(out, format="PDF", resolution=180, quality=85, save_all=True,
                     append_images=(scan(n) for n in range(2, PAGES + 1)), title="Delivery inspection archive",
                     creationDate=gmtime(0), modDate=gmtime(0))


def page_id(image):
    grey = image.convert("L")
    return sum(1 << bit for bit in range(6)
               if grey.getpixel((round((152 + 88 * bit) * grey.width / SIZE[0]),
                                 round(352 * grey.height / SIZE[1]))) < 100)


def verify(source, run):
    target = run / "reviewed.pdf"
    for filename, expected in (("first.png", 1), ("jump.png", PAGES), ("restored.png", PAGES)):
        with Image.open(run / filename) as bitmap:
            if page_id(bitmap) != expected:
                raise ValueError(f"{filename}: wrong page")
    verify_pages(source, [target])
    checker = Path(__file__).resolve().parents[1] / "crates/core/tests/fixtures/check_pdf_annotations.py"
    subprocess.run([sys.executable, checker, "--scan", source, target, str(PAGES)], check=True)


def verify_pages(source, targets):
    original_rasters = {}
    for path in (source, *targets):
        listing = subprocess.check_output(["pdfimages", "-list", path], text=True)
        pages = [int(parts[0]) for line in listing.splitlines()
                 if (parts := line.split()) and parts[0].isdigit() and parts[2] == "image"]
        if pages != list(range(1, PAGES + 1)):
            raise ValueError(f"{path}: missing or reordered page images")
        if subprocess.check_output(["pdftotext", path, "-"]).strip():
            raise ValueError(f"{path}: unexpected text layer")
        # Check all page identities after export using a second PDF engine.
        with TemporaryDirectory() as tmp:
            prefix = Path(tmp) / "page"
            subprocess.run(["pdftoppm", "-hide-annotations", "-scale-to", "640", "-gray", path, prefix], check=True)
            rasters = sorted(Path(tmp).glob("page-*.pgm"), key=lambda p: int(p.stem.split("-")[-1]))
            if len(rasters) != PAGES:
                raise ValueError(f"{path}: expected {PAGES} rasters")
            for page, raster in enumerate(rasters, 1):
                with Image.open(raster) as bitmap:
                    if page_id(bitmap) != page:
                        raise ValueError(f"{path}: raster mismatch on page {page}")
                    signature = (bitmap.size, hashlib.sha256(bitmap.tobytes()).digest())
                    if path == source:
                        original_rasters[page] = signature
                    elif signature != original_rasters[page]:
                        raise ValueError(f"{path}: scanned content changed on page {page}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="action", required=True)
    subs.add_parser("generate").add_argument("source", type=Path)
    for action in ("verify", "verify-save"):
        check = subs.add_parser(action)
        check.add_argument("source", type=Path)
        check.add_argument("run", type=Path)
    args = parser.parse_args()
    if args.action == "generate":
        generate(args.source)
    elif args.action == "verify-save":
        verify_pages(args.source, [args.run / "first.pdf", args.run / "retry.pdf"])
        checker = Path(__file__).resolve().parents[1] / "crates/core/tests/fixtures/check_pdf_annotations.py"
        subprocess.run([sys.executable, checker, "--save", args.run, str(PAGES)], check=True)
    else:
        verify(args.source, args.run)
