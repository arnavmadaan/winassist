"""Take the finished logo files into the app and the phone page.

    pip install pillow
    python3 tools/icon/build.py <folder with winassist-*.png and phone-maskable-*.png>

The small sizes are drawn by hand, so nothing is scaled here: files are only
checked, stripped of extra data and put in place. The logo has its own light
(from the upper left) and its own frame. Don't tint or crop it.
"""
import pathlib
import sys
from PIL import Image

src = pathlib.Path(sys.argv[1])
root = pathlib.Path(__file__).resolve().parents[2]
app = root / "crates/assistant-app/assets/logo"
web = root / "crates/assistant-remote/web"


def take(name, size, out):
    im = Image.open(src / name).convert("RGB")
    assert im.size == (size, size), name
    Image.frombytes("RGB", im.size, im.tobytes()).save(out, optimize=True)


# 43 and 86 stand at the top of the window, 32 in the tray, 256 is the window's.
for n in (32, 43, 86, 256):
    take(f"winassist-{n}.png", n, app / f"{n}.png")
(app / "winassist.ico").write_bytes((src / "winassist.ico").read_bytes())
for n in (192, 512):
    take(f"winassist-{n}.png", n, web / f"icon-{n}.png")
    # Phones cut their own corners out of these.
    take(f"phone-maskable-{n}.png", n, web / f"icon-maskable-{n}.png")
