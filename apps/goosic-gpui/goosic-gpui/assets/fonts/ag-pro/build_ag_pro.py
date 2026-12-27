"""Builds AG Pro, Goosic's UI font for Windows and Linux, from Inter 4.001 (SIL OFL 1.1).

No other font is read. The Inter files are Inter[opsz,wght].ttf and Inter-Italic[opsz,wght].ttf
from https://github.com/google/fonts/tree/main/ofl/inter, and are not kept here. usage: build_ag_pro.py <folder with the Inter files> <output folder>
needs: pip install fonttools
"""
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

VERSION = "0.100"
# Inter's optical size runs from 14 (text) to 32 (display). These two are AG Pro's own cuts.
TEXT, DISPLAY = 18, 30
FACES = [  # family, style, weight, optical size, italic
    ("AG Pro", "Regular", 400, TEXT, False),
    ("AG Pro", "Italic", 400, TEXT, True),
    ("AG Pro", "Medium", 500, TEXT, False),
    ("AG Pro", "SemiBold", 600, TEXT, False),
    ("AG Pro", "Bold", 700, TEXT, False),
    ("AG Pro Display", "SemiBold", 600, DISPLAY, False),
    ("AG Pro Display", "Bold", 700, DISPLAY, False),
]
# Inter's alternates that AG Pro uses by default: cv10 is the G with a spur.
DEFAULT_ALTERNATES = ["cv10"]


def use_alternates(font, tags):
    gsub, swap = font["GSUB"].table, {}
    for record in gsub.FeatureList.FeatureRecord:
        if record.FeatureTag in tags:
            for index in record.Feature.LookupListIndex:
                for sub in gsub.LookupList.Lookup[index].SubTable:
                    swap.update(getattr(sub, "ExtSubTable", sub).mapping)
    assert swap
    for table in font["cmap"].tables:
        for code, glyph in table.cmap.items():
            table.cmap[code] = swap.get(glyph, glyph)


def rename(font, family, style, weight, italic):
    name = font["name"]
    notice, licence, licence_url = (name.getDebugName(i) for i in (0, 13, 14))
    name.names = []
    basic = style in ("Regular", "Italic", "Bold")
    values = {
        0: f"{notice}. AG Pro is a modified version of Inter.",
        1: family if basic else f"{family} {style}",
        2: style if basic else "Regular",
        3: f"{VERSION};{family.replace(' ', '')}-{style}",
        4: f"{family} {style}",
        5: f"Version {VERSION}",
        6: f"{family.replace(' ', '')}-{style}",
        10: "Goosic's interface font. Derived from Inter 4.001 by The Inter Project Authors.",
        13: licence,
        14: licence_url,
    }
    if not basic:
        values.update({16: family, 17: style})
    for name_id, value in values.items():
        name.setName(value, name_id, 3, 1, 0x409)
    os2, head = font["OS/2"], font["head"]
    os2.usWeightClass, os2.achVendID = weight, "NONE"
    os2.fsSelection &= ~0b1100001
    os2.fsSelection |= 0x01 if italic else 0x20 if style == "Bold" else 0x40
    head.macStyle = 2 if italic else 1 if style == "Bold" else 0
    head.fontRevision = float(VERSION)


def main(source, out):
    out.mkdir(parents=True, exist_ok=True)
    for family, style, weight, opsz, italic in FACES:
        font = TTFont(source / f"Inter{'-Italic' if italic else ''}[opsz,wght].ttf")
        font = instantiateVariableFont(font, {"opsz": opsz, "wght": weight})
        use_alternates(font, DEFAULT_ALTERNATES)
        if "STAT" in font:
            del font["STAT"]  # it describes Inter's axes
        rename(font, family, style, weight, italic)
        path = out / f"{family.replace(' ', '')}-{style}.ttf"
        font.save(path)
        print(path.name, path.stat().st_size)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
