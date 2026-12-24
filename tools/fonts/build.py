"""Rebuild the bundled fonts, both for the desktop app and the phone page.

    pip install fonttools brotli
    base=https://raw.githubusercontent.com/google/fonts/main/ofl
    curl -Lo Next.ttf "$base/atkinsonhyperlegiblenext/AtkinsonHyperlegibleNext%5Bwght%5D.ttf"
    curl -Lo Mono.ttf "$base/atkinsonhyperlegiblemono/AtkinsonHyperlegibleMono%5Bwght%5D.ttf"
    python3 tools/fonts/build.py Next.ttf Mono.ttf

Writes both with the Latin letters and the weights that are used, and a .woff2
version of the first for the phone.
"""
import pathlib, subprocess, sys

LATIN = (
    "U+0020-024F,U+0300-0304,U+0306-030C,U+1E00-1EFF,U+2010-2027,U+2030-203A,U+20A0-20BF,"
    "U+2116,U+2122,U+2190-2193,U+2212,U+2215,U+2248,U+2260,U+2264,U+2265,U+FFFD"
)
root = pathlib.Path(__file__).resolve().parents[2]
fonts = root / "crates/assistant-app/assets/fonts"
web = root / "crates/assistant-remote/web/vendor"

small = root / "target/weights.ttf"
small.parent.mkdir(exist_ok=True)
for source, weights, outs in [
    (sys.argv[1], "400:700", [(fonts / "AtkinsonHyperlegibleNext.ttf", []), (web / "atkinson.woff2", ["--flavor=woff2"])]),
    (sys.argv[2], "400:401", [(fonts / "AtkinsonHyperlegibleMono.ttf", [])]),
]:
    subprocess.check_call(["fonttools", "varLib.instancer", source, f"wght={weights}", "-q", "-o", str(small)])
    for out, extra in outs:
        subprocess.check_call(["pyftsubset", str(small), f"--unicodes={LATIN}", f"--output-file={out}",
                               "--layout-features=kern,liga,mark,mkmk,ccmp,tnum,calt"] + extra)
