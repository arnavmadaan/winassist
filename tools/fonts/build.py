"""Rebuild the bundled fonts, both for the desktop app and the phone page.

    pip install fonttools brotli
    npm pack @phosphor-icons/web@2.1.2 && tar xzf phosphor-icons-web-2.1.2.tgz
    curl -Lo Archivo.ttf "https://raw.githubusercontent.com/google/fonts/main/ofl/archivo/Archivo%5Bwdth%2Cwght%5D.ttf"
    python3 tools/fonts/build.py package/src/bold Archivo.ttf

Writes Icons.ttf (a subset of Phosphor Bold plus the WinAssist star and a solid
square), Archivo.ttf (Latin subset), their .woff2 versions, and
crates/assistant-app/src/icons.rs. To add an icon, add its name below, and give
the phone page a matching `.i-<name>` rule in web/style.css if it needs it.
"""
import json, pathlib, subprocess, sys
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

NAMES = """
gear-six bell alarm note-pencil arrow-up stop microphone check x caret-right
caret-down caret-left arrow-left warning shield-warning folder magnifying-glass
device-mobile cpu sparkle monitor sliders-horizontal key trash copy arrow-u-up-left
arrows-clockwise minus-circle check-circle x-circle moon sun timer power text-aa eye
lightning translate minus plus keyboard wifi-high bluetooth speaker-high palette globe
briefcase smiley arrows-in-simple lightbulb pencil-line hand-tap app-window
cursor-click chat-circle download-simple list image chart-bar arrow-square-out
question arrow-elbow-down-left corners-in lock-simple backspace arrow-down arrow-right
windows-logo cards clipboard clipboard-text floppy-disk selection-all hand-palm
sun-dim
""".split()
LATIN = (
    "U+0020-024F,U+0300-0304,U+0306-030C,U+1E00-1EFF,U+2010-2027,U+2030-203A,U+20A0-20BF,"
    "U+2116,U+2122,U+2190-2193,U+2212,U+2215,U+2248,U+2260,U+2264,U+2265,U+FFFD"
)
STAR, SQUARE = 0xF8FF, 0xF8FE

root = pathlib.Path(__file__).resolve().parents[2]
app = root / "crates/assistant-app"
web = root / "crates/assistant-remote/web/vendor"
phosphor, archivo = map(pathlib.Path, sys.argv[1:3])


def add(font, name, code, draw):
    pen = TTGlyphPen(None)
    draw(pen)
    font.setGlyphOrder(font.getGlyphOrder() + [name])
    font["glyf"].glyphs[name] = pen.glyph()
    font["hmtx"][name] = font["hmtx"][font.getBestCmap()[codes["plus"]]]
    font["maxp"].numGlyphs = len(font.getGlyphOrder())
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap[code] = name


def star(pen):
    """Four points with concave sides."""
    r, q = em * 0.47, em * 0.47 * 0.13
    tips = [(0, r), (r, 0), (0, -r), (-r, 0)]
    waist = [(q, q), (q, -q), (-q, -q), (-q, q)]
    at = lambda p: (round(cx + p[0]), round(cy + p[1]))
    pen.moveTo(at(tips[0]))
    for i in range(4):
        pen.qCurveTo(at(waist[i]), at(tips[(i + 1) % 4]))
    pen.closePath()


def square(pen):
    a, b, lo, hi = (round(v) for v in (cx - em * 0.27, cx + em * 0.27, cy - em * 0.27, cy + em * 0.27))
    r = round(em * 0.07)
    pen.moveTo((a + r, lo))
    for corner, end, line in [
        ((a, lo), (a, lo + r), (a, hi - r)),
        ((a, hi), (a + r, hi), (b - r, hi)),
        ((b, hi), (b, hi - r), (b, lo + r)),
        ((b, lo), (b - r, lo), None),
    ]:
        pen.qCurveTo(corner, end)
        if line:
            pen.lineTo(line)
    pen.closePath()


codes = {}
for icon in json.loads((phosphor / "selection.json").read_text())["icons"]:
    p = icon["properties"]
    for n in p["name"].split(","):
        codes[n.strip().removesuffix("-bold")] = p.get("code") or p["codes"][0]
codes = {n: codes[n] for n in NAMES}

subset = ["pyftsubset", str(phosphor / "Phosphor-Bold.ttf"), "--no-hinting", "--layout-features="]
subset.append("--unicodes=" + ",".join("U+%X" % c for c in codes.values()))
for out, extra in [(app / "assets/fonts/Icons.ttf", []), (web / "icons.woff2", ["--flavor=woff2"])]:
    subprocess.check_call(subset + extra + [f"--output-file={out}"])
    font = TTFont(out)
    em = font["head"].unitsPerEm
    plus = font["glyf"][font.getBestCmap()[codes["plus"]]]
    cx, cy = (plus.xMin + plus.xMax) / 2, (plus.yMin + plus.yMax) / 2
    add(font, "star", STAR, star)
    add(font, "square", SQUARE, square)
    font.save(out)

small = root / "target/archivo-axes.ttf"
small.parent.mkdir(exist_ok=True)
subprocess.check_call(["fonttools", "varLib.instancer", str(archivo), "wdth=100:125", "wght=400:800", "-q", "-o", str(small)])
for out, extra in [(app / "assets/fonts/Archivo.ttf", []), (web / "archivo.woff2", ["--flavor=woff2"])]:
    subprocess.check_call(["pyftsubset", str(small), f"--unicodes={LATIN}", f"--output-file={out}",
                           "--layout-features=kern,liga,mark,mkmk,ccmp,tnum,calt"] + extra)

rs = "//! Icon font code points (a subset of Phosphor Bold, MIT). Made by tools/fonts/build.py.\n#![allow(dead_code)]\n\n"
for n, c in sorted(codes.items()):
    rs += 'pub const %s: &str = "\\u{%x}";\n' % (n.upper().replace("-", "_"), c)
rs += '/// The WinAssist mark.\npub const STAR: &str = "\\u{%x}";\npub const SQUARE: &str = "\\u{%x}";\n' % (STAR, SQUARE)
(app / "src/icons.rs").write_text(rs)
