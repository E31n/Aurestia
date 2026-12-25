"""Makes every form of the logo from assets/brand/aurestia.svg. Needs Pillow.

    python tools/brand.py

The drawing is a set of closed, filled shapes with absolute M, L, Q, C and Z, where overlaps are holes.
"""

import re
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "assets" / "brand"
ANDROID = ROOT / "android" / "app" / "src" / "main" / "res"
SIDE = 1254
ARGUMENTS = {"M": 2, "L": 2, "Q": 4, "C": 6, "Z": 0}


def commands(data):
    """`(letter, numbers)` for every step, with the letters that SVG lets you leave out."""
    letter, numbers = None, []
    for token in re.findall(r"[MLQCZ]|-?[\d.]+", data):
        if token in ARGUMENTS:
            letter, numbers = token, []
            if token == "Z":
                yield "Z", []
            continue
        numbers.append(float(token))
        if len(numbers) == ARGUMENTS[letter]:
            yield letter, numbers
            letter, numbers = "L" if letter == "M" else letter, []


def shapes():
    text = (BRAND / "aurestia.svg").read_text(encoding="utf-8")
    return [list(commands(data)) for data in re.findall(r'<path[^>]*? d="([^"]+)"', text)]


def moved(shape, scale, x=0.0, y=0.0, digits=2):
    """The same path at another size and place, as short as it gets."""
    out = []
    for letter, numbers in shape:
        put = [f"{n * scale + (y if i % 2 else x):.{digits}f}".rstrip("0").rstrip(".") for i, n in enumerate(numbers)]
        out.append(letter + " ".join(put))
    return "".join(out)


def outlines(shape):
    """Closed polygons, with the curves cut into short straight pieces."""
    line = []
    for letter, n in shape:
        points = [(n[i], n[i + 1]) for i in range(0, len(n), 2)]
        if letter == "Z":
            yield line
            line = []
        elif letter in "ML":
            line.append(points[0])
        else:
            ends = [line[-1], *points]
            for step in range(1, 25):
                t, row = step / 24, ends
                while len(row) > 1:
                    row = [(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t) for a, b in zip(row, row[1:])]
                line.append(row[0])


def mask(side, margin=0.0):
    """The logo in white on black. `margin` is a part of the side."""
    fine = side * 8 if side < 256 else side * 4
    room = fine * margin
    scale = (fine - 2 * room) / SIDE
    whole = Image.new("1", (fine, fine))
    for shape in shapes():
        part = Image.new("1", (fine, fine))
        for line in outlines(shape):
            hole = Image.new("1", (fine, fine))
            ImageDraw.Draw(hole).polygon([(x * scale + room, y * scale + room) for x, y in line], fill=1)
            part = ImageChops.logical_xor(part, hole)
        whole = ImageChops.logical_or(whole, part)
    return whole.convert("L").resize((side, side), Image.LANCZOS)


def star(side):
    """The logo in white on nothing. Thin lines get a little body where there are few pixels."""
    cover = mask(side, 0.02)
    if side <= 48:
        cover = cover.point(lambda v: min(255, round(v * 1.45)))
    out = Image.new("RGBA", (side, side), "white")
    out.putalpha(cover)
    return out


def write(path, text):
    path.write_text(text, encoding="utf-8", newline="\n")


def vector(name, scale, place):
    paths = "\n".join(
        f'    <path\n        android:fillColor="#FFFFFF"\n        android:fillType="evenOdd"\n'
        f'        android:pathData="{moved(shape, scale, place, place)}" />'
        for shape in shapes()
    )
    write(
        ANDROID / "drawable" / name,
        '<?xml version="1.0" encoding="utf-8"?>\n<!-- Made by tools/brand.py. -->\n'
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n    android:width="108dp"\n'
        '    android:height="108dp"\n    android:viewportWidth="108"\n    android:viewportHeight="108">\n'
        f"{paths}\n</vector>\n",
    )


def main():
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    pictures = {side: star(side) for side in sizes}
    pictures[256].save(
        BRAND / "aurestia.ico", sizes=[(s, s) for s in sizes], append_images=[pictures[s] for s in sizes[:-1]]
    )
    # One byte per pixel: how much of it the star covers.
    (BRAND / "star-32.mask").write_bytes(star(32).getchannel("A").tobytes())

    small = "".join(f'<path fill-rule="evenodd" d="{moved(shape, 24 / SIDE)}"/>' for shape in shapes())
    icons = ROOT / "ui" / "au-ui-kit" / "icons" / "own.txt"
    lines = [line for line in icons.read_text(encoding="utf-8").splitlines() if not line.startswith("aurestia-star ")]
    write(icons, "\n".join([*lines, f"aurestia-star {small}"]) + "\n")

    # 108 dp with a safe circle of 66 dp in the middle.
    scale = 58 / SIDE
    vector("ic_launcher_foreground.xml", scale, 25.0)


if __name__ == "__main__":
    main()
