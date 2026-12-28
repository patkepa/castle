"""Cuts the app's fonts from Hubot Sans and Martian Mono.

GPUI can't use variable fonts or adjust letter spacing, so every weight and
width is its own file with the spacing built in. The cuts have their own names
because the license of Hubot Sans reserves "Hubot".

Needs fonttools and skia-pathops, and the variable fonts from Google Fonts:

    python3 cut.py HubotSans.ttf HubotSans-Italic.ttf MartianMono.ttf
"""

import os
import sys

import pathops
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

OUT = os.path.dirname(os.path.abspath(__file__))
KEPT_NAMES = {0, 13, 14}  # copyright and license


def cut(source, file, family, weight, axes, track=0.0, word=0.0, italic=False, plain=True):
    font = instantiateVariableFont(TTFont(source), axes)
    if plain:
        open_zero(font)
    em = font["head"].unitsPerEm
    space = font.getBestCmap()[ord(" ")]
    for glyph, (advance, bearing) in list(font["hmtx"].metrics.items()):
        if advance:
            extra = round(track * em) + (round(word * em) if glyph == space else 0)
            font["hmtx"].metrics[glyph] = (advance + extra, bearing)
    for table in ("STAT", "DSIG", "avar", "MVAR", "HVAR"):
        if table in font:
            del font[table]
    rename(font, family, weight, italic)
    path = os.path.join(OUT, file + ".ttf")
    font.save(path)
    print(f"{file}: {os.path.getsize(path) // 1024} KB")


def rename(font, family, weight, italic):
    names = font["name"]
    names.names = [n for n in names.names if n.nameID in KEPT_NAMES]
    style = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold"}[weight]
    if italic:
        style = "Italic" if weight == 400 else style + " Italic"
    basic = {"Regular", "Italic", "Bold"}
    strings = {
        1: family if style in basic else f"{family} {style.replace(' Italic', '')}",
        2: style if style in basic else ("Italic" if italic else "Regular"),
        3: f"Castle;{family} {style}",
        4: f"{family} {style}",
        5: "Version 1.0",
        6: f"{family} {style}".replace(" ", "")[: len(family.replace(" ", ""))]
        + "-"
        + style.replace(" ", ""),
        16: family,
        17: style,
    }
    for name, text in strings.items():
        names.setName(text, name, 3, 1, 0x409)
        names.setName(text, name, 1, 0, 0)
    os2 = font["OS/2"]
    os2.usWeightClass, os2.usWidthClass, os2.achVendID = weight, 5, "CSTL"
    os2.fsSelection &= ~0b1100001
    os2.fsSelection |= (1 if italic else 0) | (0x40 if style == "Regular" else 0)
    font["head"].macStyle = 2 if italic else 0


def open_zero(font):
    """Takes out the bar through the zero, which reads as an 8 at small sizes."""
    glyphs, outlines = font["glyf"], font.getGlyphSet()
    for name in ("zero", "zero.tf", "zero.tnum"):
        if name not in glyphs.keys():
            continue
        path = pathops.Path()
        outlines[name].draw(path.getPen(glyphSet=outlines))
        contours = sorted(path.contours, key=lambda c: -abs(c.area))
        if len(contours) < 3:
            continue
        low, high = sorted(contours[1:3], key=lambda c: c.bounds[1])
        bottom, top = low.bounds[3], high.bounds[1]

        def edge(contour, y):
            xs = [p[0] for _, points in contour.segments for p in points if abs(p[1] - y) < 14]
            return min(xs), max(xs)

        def alone(contour):
            single = pathops.Path()
            for verb, points in contour.segments:
                getattr(single.getPen(), verb)(*points)
            return single

        (a, b), (c, d) = edge(low, bottom), edge(high, top)
        bridge = pathops.Path()
        pen = bridge.getPen()
        pen.moveTo((a, bottom - 2))
        for point in ((b, bottom - 2), (d, top + 2), (c, top + 2)):
            pen.lineTo(point)
        pen.closePath()
        union, difference = pathops.PathOp.UNION, pathops.PathOp.DIFFERENCE
        hole = pathops.op(pathops.op(alone(low), alone(high), union), bridge, union)
        zero = pathops.op(alone(contours[0]), hole, difference)
        pen = TTGlyphPen(None)
        zero.draw(pen)
        glyphs[name] = pen.glyph()
        advance = font["hmtx"][name][0]
        font["hmtx"][name] = (advance, getattr(glyphs[name], "xMin", 0))


if __name__ == "__main__":
    sans, slanted, mono = sys.argv[1:4]
    for weight in (400, 500, 600):
        axes = {"wdth": 100, "wght": weight}
        cut(sans, f"castle-sans-{weight}", "Castle Sans", weight, axes, 0.01, 0.04)
        cut(slanted, f"castle-sans-{weight}-italic", "Castle Sans", weight, axes, 0.01, 0.04, True)
    cut(sans, "castle-head-600", "Castle Head", 600, {"wdth": 106, "wght": 600}, 0, 0.03)
    cut(sans, "castle-title-700", "Castle Title", 700, {"wdth": 112, "wght": 680}, -0.004, 0.02)
    cut(mono, "castle-mono-400", "Castle Mono", 400, {"wdth": 78, "wght": 380}, plain=False)
    cut(mono, "castle-mono-600", "Castle Mono", 600, {"wdth": 78, "wght": 600}, plain=False)
