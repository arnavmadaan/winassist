"""Cast the concrete that every WinAssist surface is made of.

    pip install numpy scipy pillow
    python3 tools/concrete/build.py

Writes a seamless board-marked wall (light grey, tinted by whatever colour a
surface is painted) and the WinAssist mark as a recess in it: only shadow and
light on a clear ground, so it works on any colour. Light comes from the upper
left. The same seed always gives the same wall.
"""
import pathlib
import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, shift

root = pathlib.Path(__file__).resolve().parents[2]
app = root / "crates/assistant-app/assets"
web = root / "crates/assistant-remote/web"

BOARDS = [92, 120, 76, 132, 104, 116, 128]  # planks of the formwork, in pixels
SIZE = sum(BOARDS)  # drawn at half this size
MEAN = 232


def noise(rng, h, w, sy, sx):
    n = gaussian_filter(rng.standard_normal((h, w)), (sy, sx), mode="wrap")
    return n / n.std()


def wall():
    rng = np.random.default_rng(7)
    relief = np.zeros((SIZE, SIZE))
    x, seams = 0, []
    for b in BOARDS:
        grain = noise(rng, SIZE, b, 70, 0.8) * 0.34 + noise(rng, SIZE, b, 26, 2.6) * 0.26
        relief[:, x : x + b] += rng.uniform(-1.1, 1.1) + grain
        seams.append(x)
        x += b
    for s in seams:  # cement squeezed out between two planks
        fin = np.clip(1 + noise(rng, SIZE, 1, 40, 0.01)[:, 0] * 0.55, 0, 2.4)
        for d, a in ((-1, 0.45), (0, 1.0), (1, 0.45)):
            relief[:, (s + d) % SIZE] += a * fin * 1.5
    relief += noise(rng, SIZE, SIZE, 0.7, 0.7) * 0.10
    n = SIZE * SIZE // 5200  # air bubbles
    ys, xs, rs = rng.integers(0, SIZE, n), rng.integers(0, SIZE, n), rng.gamma(1.5, 0.8, n) + 0.7
    yy, xx = np.mgrid[-9:10, -9:10]
    for y, x, r in zip(ys, xs, np.minimum(rs, 5)):
        dent = np.clip(1 - (yy**2 + xx**2) / r**2, 0, 1) ** 0.5 * r * 0.8
        relief[(y + yy) % SIZE, (x + xx) % SIZE] -= dent
    stain = noise(rng, SIZE, SIZE, 90, 45) * 0.5 + noise(rng, SIZE, SIZE, 24, 24) * 0.3
    slope_x = np.roll(relief, -1, 1) - np.roll(relief, 1, 1)
    slope_y = np.roll(relief, -1, 0) - np.roll(relief, 1, 0)
    lit = (slope_x * 0.8 + slope_y * 0.6) * 0.55
    v = MEAN + lit * 13 + stain * 3
    return Image.fromarray(np.clip(v, 150, 255).astype("uint8"))


def mark(size=1200, depth=46):
    """The four-point star (same curve as the app icon), cast `depth` deep."""
    ss, r, c = 2, size / 2 - 4, size / 2
    yy, xx = np.mgrid[0 : size * ss, 0 : size * ss] / ss
    m = ((np.abs(xx - c) / r) ** 0.6 + (np.abs(yy - c) / r) ** 0.6 < 1).astype("float32")
    m = m.reshape(size, ss, size, ss).mean((1, 3))
    move = lambda y, x: shift(m, (y, x), order=1)
    shadow = np.zeros_like(m)
    for t in np.linspace(0, 1, depth * 2):  # floor that the near rim keeps the sun off
        shadow = np.maximum(shadow, 1 - move(t * depth * 0.62, t * depth))
    shadow = gaussian_filter(shadow, 1.1) * m
    dark = np.maximum(m * 0.085, shadow * 0.63)
    light = np.clip(m - move(-4, -6), 0, 1) * (1 - shadow) * 0.8  # far rim, facing the sun
    alpha = np.maximum(dark, light)
    grey = np.where(light > dark, 255, 0)
    return Image.fromarray(np.dstack([grey, grey, grey, alpha * 255]).astype("uint8"), "RGBA")


def app_icon(size):
    """Same drawing as assistant-app/src/icon.rs."""
    n = size * 4
    a = np.abs((np.arange(n) + 0.5) / n * 2 - 1) ** 0.6
    star = (a[:, None] + a[None, :] < 0.8**0.6).reshape(size, 4, size, 4).mean((1, 3))[..., None]
    v = np.array([35, 71, 255]) * (1 - star) + 255 * star
    return Image.fromarray(v.round().astype("uint8"))


w, m = wall(), mark()
w.save(app / "wall.png", optimize=True)
w.save(web / "vendor/wall.jpg", quality=72, optimize=True)
m.save(app / "mark.png", optimize=True)
m.resize((900, 900), Image.LANCZOS).save(web / "vendor/mark.png", optimize=True)
for size in (192, 512):
    app_icon(size).save(web / f"icon-{size}.png", optimize=True)
