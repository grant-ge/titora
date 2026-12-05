"""Regenerate the original Titora text-layer font template (requires fontTools)."""
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables._c_m_a_p import CmapSubtable


def main():
    font = FontBuilder(1000, isTTF=True)
    glyphs = [".notdef"] + [f"g{i}" for i in range(256)]
    font.setupGlyphOrder(glyphs)
    pen = TTGlyphPen(None)
    pen.moveTo((0, 0))
    pen.lineTo((1000, 0))
    pen.lineTo((1000, 800))
    pen.lineTo((0, 800))
    pen.closePath()
    rectangle = pen.glyph()
    font.setupGlyf({name: rectangle for name in glyphs})
    font.setupHorizontalMetrics({name: (1000, 0) for name in glyphs})
    font.setupHorizontalHeader(ascent=800, descent=-200)
    mapping = {0x10000 + i: name for i, name in enumerate(glyphs[1:])}
    font.setupCharacterMap(mapping)
    cmap = CmapSubtable.newSubtable(12)
    cmap.platformID, cmap.platEncID, cmap.language = 3, 10, 0
    cmap.cmap = mapping
    font.font["cmap"].tables = [cmap]
    font.setupNameTable({"familyName": "TitoraText0000", "styleName": "Regular",
                         "psName": "TitoraText0000"}, mac=False)
    font.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    font.setupPost(keepGlyphNames=False)
    font.font.recalcTimestamp = False
    font.font["head"].created = font.font["head"].modified = 3_800_000_000
    font.save(Path(__file__).resolve().parents[1] / "crates/core/src/native/text-layer.ttf")


if __name__ == "__main__":
    main()
