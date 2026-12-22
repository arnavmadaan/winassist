"""Rebuild the bundled fonts, both for the desktop app and the phone page.

    pip install fonttools brotli
    curl -Lo Archivo.ttf "https://raw.githubusercontent.com/google/fonts/main/ofl/archivo/Archivo%5Bwdth%2Cwght%5D.ttf"
    python3 tools/fonts/build.py Archivo.ttf

Writes Archivo.ttf (Latin letters; every width and the weights that are used),
its .woff2 version, and Mark.ttf, a font with one glyph: the WinAssist star.
"""
import pathlib, subprocess, sys
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

LATIN = (
    "U+0020-024F,U+0300-0304,U+0306-030C,U+1E00-1EFF,U+2010-2027,U+2030-203A,U+20A0-20BF,"
    "U+2116,U+2122,U+2190-2193,U+2212,U+2215,U+2248,U+2260,U+2264,U+2265,U+FFFD"
)
root = pathlib.Path(__file__).resolve().parents[2]
fonts = root / "crates/assistant-app/assets/fonts"
web = root / "crates/assistant-remote/web/vendor"

small = root / "target/archivo-axes.ttf"
small.parent.mkdir(exist_ok=True)
subprocess.check_call(["fonttools", "varLib.instancer", sys.argv[1], "wdth=62:125", "wght=400:900", "-q", "-o", str(small)])
for out, extra in [(fonts / "Archivo.ttf", []), (web / "archivo.woff2", ["--flavor=woff2"])]:
    subprocess.check_call(["pyftsubset", str(small), f"--unicodes={LATIN}", f"--output-file={out}",
                           "--layout-features=kern,liga,mark,mkmk,ccmp,tnum,calt"] + extra)


def star():
    """Four points with concave sides, filling the em."""
    r, q, c = 480, 62, 500
    tips = [(0, r), (r, 0), (0, -r), (-r, 0)]
    waist = [(q, q), (q, -q), (-q, -q), (-q, q)]
    at = lambda p: (c + p[0], c + p[1])
    pen = TTGlyphPen(None)
    pen.moveTo(at(tips[0]))
    for i in range(4):
        pen.qCurveTo(at(waist[i]), at(tips[(i + 1) % 4]))
    pen.closePath()
    return pen.glyph()


fb = FontBuilder(1000, isTTF=True)
fb.setupGlyphOrder([".notdef", "star"])
fb.setupCharacterMap({0xF8FF: "star"})
fb.setupGlyf({".notdef": TTGlyphPen(None).glyph(), "star": star()})
fb.setupHorizontalMetrics({".notdef": (1000, 0), "star": (1000, 20)})
fb.setupHorizontalHeader(ascent=1000, descent=0)
fb.setupNameTable({"familyName": "WinAssist Mark", "styleName": "Regular"})
fb.setupOS2(sTypoAscender=1000, usWinAscent=1000)
fb.setupPost()
fb.save(fonts / "Mark.ttf")
