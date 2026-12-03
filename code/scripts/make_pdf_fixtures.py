"""Regenerate the portable PDF regression inputs using only Python's standard library."""

from pathlib import Path
import struct


FIXTURES = Path(__file__).resolve().parents[1] / "crates/core/tests/fixtures"


class Pdf:
    def __init__(self):
        self.objects = []

    def add(self, data=b""):
        self.objects.append(data.encode("ascii") if isinstance(data, str) else data)
        return len(self.objects)

    def replace(self, ref, data):
        self.objects[ref - 1] = data.encode("ascii")

    def stream(self, data, entries=""):
        return self.add(f"<< /Length {len(data)} {entries} >>\nstream\n".encode() + data + b"\nendstream")

    def write(self, path, catalog):
        body = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
        xref = ["0000000000 65535 f \n"]
        for index, data in enumerate(self.objects, 1):
            xref.append(f"{len(body):010d} 00000 n \n")
            body.extend(f"{index} 0 obj\n".encode() + data + b"\nendobj\n")
        start = len(body)
        body.extend((f"xref\n0 {len(xref)}\n" + "".join(xref) + f"trailer\n<< /Size {len(xref)}"
                     f" /Root {catalog} 0 R >>\nstartxref\n{start}\n%%EOF\n").encode())
        path.write_bytes(body)


def refs(objects):
    return " ".join(f"{obj} 0 R" for obj in objects)


def utf16(text):
    return (b"\xfe\xff" + text.encode("utf-16-be")).hex().upper()


def text(font, x, y, value):
    return f"BT /{font} 14 Tf 1 0 0 1 {x} {y} Tm {value} Tj ET\n"


def cmap(items, *, linear=False):
    kind = "bfrange" if linear else "bfchar"
    pairs = []
    for code, value in items:
        source = f"<{code:02x}>"
        target = "<" + value.encode("utf-16-be").hex() + ">"
        pairs.append(source + (source if linear else "") + target)
    return ("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n"
            "/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n"
            "/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n"
            "1 begincodespacerange\n<00><FF>\nendcodespacerange\n"
            f"{len(items)} begin{kind}\n" + "\n".join(pairs) + f"\nend{kind}\n"
            "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n").encode()


def checksum(data):
    return sum(n for (n,) in struct.iter_unpack(">I", data + b"\0" * (-len(data) % 4))) & 0xffffffff


def mac_text_subset(name, count):
    # Give the project-authored glyph template the single Mac Roman format-6
    # cmap emitted by older Quartz. The regression exercises its repair.
    template = (FIXTURES.parent.parent / "src/native/text-layer.ttf").read_bytes()
    tables = {}
    for i in range(struct.unpack_from(">H", template, 4)[0]):
        key, _, start, size = struct.unpack_from(">4sIII", template, 12 + 16 * i)
        tables[key] = template[start:start + size]
    tables[b"cmap"] = struct.pack(">HHHHIHHHHH", 0, 1, 1, 0, 12, 6, 10 + 2 * count, 0, 33, count)
    tables[b"cmap"] += b"".join(struct.pack(">H", i + 1) for i in range(count))
    label = name.encode("ascii")
    tables[b"name"] = struct.pack(">HHHHHHHHH", 0, 1, 18, 1, 0, 0, 6, len(label), 0) + label
    tables[b"head"] = tables[b"head"][:8] + b"\0" * 4 + tables[b"head"][12:]
    records = bytearray(template[:12])
    payload = bytearray()
    for key, data in sorted(tables.items()):
        start = 12 + len(tables) * 16 + len(payload)
        records.extend(struct.pack(">4sIII", key, checksum(data), start, len(data)))
        if key == b"head":
            adjustment = start + 8
        payload.extend(data + b"\0" * (-len(data) % 4))
    font = records + payload
    struct.pack_into(">I", font, adjustment, (0xb1b0afba - checksum(font)) & 0xffffffff)
    return bytes(font)


def tagged_unicode_fonts(pdf, tokens):
    blocks = {}
    for char in sorted(set("".join(tokens))):
        blocks.setdefault(ord(char) >> 8, []).append(char)
    codes, resources = {}, []
    for block, chars in blocks.items():
        resource = f"U{block:X}"
        name = f"ABCDEF+DocOneText{block:04X}"
        data = mac_text_subset(name, len(chars))
        program = pdf.stream(data, f"/Length1 {len(data)}")
        descriptor = pdf.add(f"<< /Type /FontDescriptor /FontName /{name} /Flags 4 /FontBBox [0 0 1000 800]"
                             f" /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 800 /StemV 80"
                             f" /FontFile2 {program} 0 R >>")
        pairs = list(enumerate(chars, 33))
        mapping = pdf.stream(cmap(pairs))
        widths = " ".join(["1000"] * len(pairs))
        font = pdf.add(f"<< /Type /Font /Subtype /TrueType /BaseFont /{name} /FirstChar 33"
                       f" /LastChar {32 + len(pairs)} /Widths [{widths}] /FontDescriptor {descriptor} 0 R"
                       f" /ToUnicode {mapping} 0 R >>")
        resources.append(f"/{resource} {font} 0 R")
        codes.update({char: (resource, code) for code, char in pairs})
    return codes, " ".join(resources)


def tagged_flags(path):
    pdf = Pdf()
    catalog, tree, parents, struct_root = (pdf.add() for _ in range(4))
    latin = pdf.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    tokens = ("🇨🇳", "🇳🇨", "🏳️‍🌈", "👍🏽", "客户验收")
    codes, logical_fonts = tagged_unicode_fonts(pdf, tokens)
    pages = []
    root_kids = []
    page_parents = []
    # Cover different flag orientations, a repeated flag and a plain-text page.
    rows = (
        [(34, "Page 1 /", False), (140, "🇨🇳", True), (205, "🇳🇨", True)],
        [(34, "Page 2 /", False), (140, "🇨🇳", True), (205, "🇳🇨", True),
         (270, "🏳️‍🌈", True), (335, "plus", False), (385, "👍🏽", True)],
        [(34, "Page 3 /", False), (140, "🏳️‍🌈", True), (220, "🏳️‍🌈", True)],
        [(34, "Plain text 4102 /", False), (180, "客户验收", True)],
    )
    for i, cells in enumerate(rows):
        page = pdf.add()
        paragraph = pdf.add()
        pages.append(page)
        root_kids.append(paragraph)
        commands, spans = [], []
        for x, value, mapped in cells:
            marked = f"/Span << /MCID {len(spans)} >> BDC\n"
            if mapped:
                draw = "".join(text(resource, x + 14 * column, 670, f"<{code:02X}>")
                               for column, (resource, code) in enumerate(codes[char] for char in value))
            else:
                draw = text("F", x, 670, f"({value})")
            commands.extend((marked, draw, "EMC\n"))
            field = f" /ActualText <{utf16(value)}>" if mapped else ""
            spans.append(pdf.add(f"<< /Type /StructElem /S /Span /P {paragraph} 0 R /Pg {page} 0 R"
                                 f" /K {len(spans)}{field} >>"))
        drawing = pdf.stream("".join(commands).encode())
        pdf.replace(paragraph, f"<< /Type /StructElem /S /P /P {struct_root} 0 R /Pg {page} 0 R"
                               f" /K [{refs(spans)}] >>")
        pdf.replace(page, f"<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792]"
                          f" /Resources << /Font << /F {latin} 0 R {logical_fonts} >> >>"
                          f" /Contents {drawing} 0 R /StructParents {i} >>")
        page_parents.append(f"{i} [{refs(spans)}]")
    pdf.replace(tree, f"<< /Type /Pages /Count {len(pages)} /Kids [{refs(pages)}] >>")
    pdf.replace(parents, f"<< /Nums [{' '.join(page_parents)}] >>")
    pdf.replace(struct_root, f"<< /Type /StructTreeRoot /K [{refs(root_kids)}] /ParentTree {parents} 0 R >>")
    pdf.replace(catalog, f"<< /Type /Catalog /Pages {tree} 0 R /StructTreeRoot {struct_root} 0 R"
                         " /MarkInfo << /Marked true >> >>")
    pdf.write(path, catalog)


def type1_cipher(data, seed):
    output = bytearray()
    for value in b"\0\0\0\0" + data:
        encoded = value ^ (seed >> 8)
        output.append(encoded)
        seed = ((encoded + seed) * 52845 + 22719) & 0xffff
    return bytes(output)


def type1_program(name, glyphs):
    # The unique widths keep the original rectangles distinguishable after
    # Quartz has assigned new codes to the copied Type 1 subset.
    def number(n):
        return bytes([n + 139]) if -107 <= n <= 107 else b"\xff" + struct.pack(">i", n)

    def charstring(glyph, width, draw):
        instruction = number(0) + number(width) + b"\x0d"
        if draw:
            # Preserve a nonzero descender when Quartz recomputes font metrics.
            instruction += number(30) + number(-150) + b"\x15"
            for dx, dy in ((width - 60, 0), (0, 700), (60 - width, 0)):
                instruction += number(dx) + number(dy) + b"\x05"
            instruction += b"\x09"
        encrypted = type1_cipher(instruction + b"\x0e", 4330)
        return f"/{glyph} {len(encrypted)} RD ".encode() + encrypted + b" ND\n"

    header = (f"%!FontType1-1.0: {name} 1.0\n"
              f"10 dict begin\n/FontType 1 def\n/FontName /{name} def\n/PaintType 0 def\n"
              "/Encoding StandardEncoding def\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n"
              "/FontBBox {0 -150 750 550} readonly def\ncurrentdict end\ncurrentfile eexec\n").encode()
    private = (b"dup /Private 10 dict dup begin\n/RD {string currentfile exch readstring pop} executeonly def\n"
               b"/ND {noaccess def} executeonly def\n/NP {noaccess put} executeonly def\n"
               b"/BlueValues [-150 -149 550 551] def\n/MinFeature {16 16} def\n/password 5839 def\n"
               b"/lenIV 4 def\n/Subrs 0 array def\n" + f"2 index /CharStrings {len(glyphs) + 1} dict dup begin\n".encode())
    programs = charstring(".notdef", 405, False)
    programs += b"".join(charstring(glyph, 405 + i * 7, True) for i, glyph in enumerate(glyphs))
    footer = b"end end readonly put\nnoaccess put\ndup /FontName get exch definefont pop\nmark currentfile closefile\n"
    trailer = b"\n" + (b"0" * 64 + b"\n") * 8 + b"cleartomark\n"
    return header, type1_cipher(private + programs + footer, 55665), trailer


def type1_font(pdf, name, glyph_order):
    glyphs = [f"fixture{i:02d}" for i in range(len(glyph_order))]
    codes = {char: 65 + i for i, char in enumerate(glyph_order)}
    header, data, trailer = type1_program(name, glyphs)
    program = pdf.stream(header + data + trailer, f"/Length1 {len(header)} /Length2 {len(data)} /Length3 {len(trailer)}")
    descriptor = pdf.add(f"<< /Type /FontDescriptor /FontName /{name} /Flags 4 /FontBBox [0 -150 750 550]"
                         f" /ItalicAngle 0 /Ascent 650 /Descent -150 /CapHeight 550 /StemV 80"
                         f" /FontFile {program} 0 R >>")
    # Quartz rewrites equivalent CMaps to this spelling. Match it so the
    # repair can prove that the copied stream contains the original map.
    to_unicode = pdf.stream(cmap([(codes[char], char) for char in glyph_order], linear=True))
    widths = " ".join(str(405 + i * 7) for i in range(len(glyphs)))
    differences = " ".join("/" + glyph for glyph in glyphs)
    return pdf.add(f"<< /Type /Font /Subtype /Type1 /BaseFont /{name} /FirstChar 65"
                   f" /LastChar {64 + len(glyphs)} /Widths [{widths}] /FontDescriptor {descriptor} 0 R"
                   f" /Encoding << /Type /Encoding /Differences [65 {differences}] >> /ToUnicode {to_unicode} 0 R >>")


def type1_subset(path):
    pdf = Pdf()
    catalog, tree = pdf.add(), pdf.add()
    lines = ("Page 1 / April", "Page 2 / Price plus Tax", "Page 3 / Retain", "Page 4 / Shipment")
    glyph_order = sorted(set("".join(lines)), reverse=True)
    codes = {char: 65 + i for i, char in enumerate(glyph_order)}
    font = type1_font(pdf, "ABCDEF+DocOneRegressionType1", glyph_order)
    pages = []
    for line in lines:
        encoded = bytes(codes[char] for char in line).hex().upper()
        drawing = pdf.stream(text("F", 34, 670, f"<{encoded}>").encode())
        pages.append(pdf.add(f"<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792]"
                             f" /Resources << /Font << /F {font} 0 R >> >> /Contents {drawing} 0 R >>"))
    pdf.replace(tree, f"<< /Type /Pages /Count {len(pages)} /Kids [{refs(pages)}] >>")
    pdf.replace(catalog, f"<< /Type /Catalog /Pages {tree} 0 R >>")
    pdf.write(path, catalog)


def rtl_ligature(path):
    pdf = Pdf()
    catalog, tree = pdf.add(), pdf.add()
    hebrew = type1_font(pdf, "ABCDEF+DocOneFixtureHebrew", ("ג", "ד", "א", "ב"))
    painted_glyph = pdf.stream(b"0.5 0 0 -1 0.5 0.25 d1\n0 -0.7 0.5 0.7 re f\n")
    logical_glyph = pdf.stream(cmap([(0, "👍🏽")]))
    emoji = pdf.add("<< /Type /Font /Subtype /Type3 /FontBBox [0 -1 0.5 0.25] /FontMatrix [1 0 0 -1 0 0]"
                    " /Encoding << /Type /Encoding /Differences [0 /ligature] >>"
                    f" /CharProcs << /ligature {painted_glyph} 0 R >> /Resources << >>"
                    f" /FirstChar 0 /LastChar 0 /Widths [0.5] /ToUnicode {logical_glyph} 0 R >>")
    drawing = pdf.stream(("1 0 0 -1 0 792 cm\n"
                         "BT /H 1 Tf 12 0 0 -12 72 84 Tm [<>-501<41>928<42>]TJ ET\n"
                         "BT /E 1 Tf 30 0 0 -12 83.138672 84 Tm <00>Tj ET\n"
                         "BT /H 1 Tf 12 0 0 -12 95.140625 84 Tm [<>-563<43>1208<44>]TJ ET\n").encode())
    page = pdf.add(f"<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792]"
                   f" /Resources << /Font << /H {hebrew} 0 R /E {emoji} 0 R >> >> /Contents {drawing} 0 R >>")
    pdf.replace(tree, f"<< /Type /Pages /Count 1 /Kids [{page} 0 R] >>")
    pdf.replace(catalog, f"<< /Type /Catalog /Pages {tree} 0 R >>")
    pdf.write(path, catalog)


def generate(directory):
    tagged_flags(directory / "tagged-flags.pdf")
    type1_subset(directory / "type1-subset.pdf")
    rtl_ligature(directory / "rtl-ligature.pdf")


if __name__ == "__main__":
    generate(FIXTURES)
