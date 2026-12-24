"""Draw the phone page's app icons: same star as assistant-app/src/icon.rs, but
a full square, because phones cut their own corners.

    pip install numpy pillow
    python3 tools/icon/build.py
"""
import pathlib
import numpy as np
from PIL import Image

web = pathlib.Path(__file__).resolve().parents[2] / "crates/assistant-remote/web"
for size in (192, 512):
    n = size * 4
    a = np.abs((np.arange(n) + 0.5) / n * 2 - 1) ** 0.6
    star = (a[:, None] + a[None, :] < 0.8**0.6).reshape(size, 4, size, 4).mean((1, 3))[..., None]
    v = np.array([35, 71, 255]) * (1 - star) + 255 * star
    Image.fromarray(v.round().astype("uint8")).save(web / f"icon-{size}.png", optimize=True)
