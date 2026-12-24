"""Cast the concrete that every WinAssist surface is made of.

    pip install numpy scipy pillow
    python3 tools/concrete/build.py

Writes a seamless board-marked wall (light grey, tinted by whatever colour a
surface is painted). Light comes from the upper left, as on the blocks and the
logo. The same seed always gives the same wall.
"""
import pathlib
import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter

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


w = wall()
w.save(app / "wall.png", optimize=True)
w.save(web / "vendor/wall.jpg", quality=72, optimize=True)
