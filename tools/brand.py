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
SITE = ROOT / "site" / "public"
# A dark purple squircle keeps the white logo visible on any background.
GROUND = "#14112c"
SQUIRCLE = "M0 627C0 88 88 0 627 0C1166 0 1254 88 1254 627C1254 1166 1166 1254 627 1254C88 1254 0 1166 0 627Z"
# How much of the squircle's side the logo takes, and the same for icons of 48 pixels or less.
INSET = 0.72
SMALL_INSET = 0.84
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


def tile(side, squircle=True):
    """The logo on dark purple: a squircle, or a full square for systems that cut their own shape."""
    fine = side * 8
    ground = Image.new("L", (fine, fine), 0 if squircle else 255)
    if squircle:
        for line in outlines(list(commands(SQUIRCLE))):
            ImageDraw.Draw(ground).polygon([(x * fine / SIDE, y * fine / SIDE) for x, y in line], fill=255)
    out = Image.new("RGBA", (side, side), GROUND)
    out.putalpha(ground.resize((side, side), Image.LANCZOS))
    cover = mask(side, (1 - (SMALL_INSET if side <= 48 else INSET)) / 2)
    if side <= 48:
        cover = cover.point(lambda v: min(255, round(v * 1.45)))
    out.paste("white", (0, 0), cover)
    return out


def tile_svg():
    place = SIDE * (1 - INSET) / 2
    paths = "".join(f'    <path d="{moved(shape, INSET, place, place)}"/>\n' for shape in shapes())
    return (
        "<!-- Made by tools/brand.py. -->\n"
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}" viewBox="0 0 {SIDE} {SIDE}"'
        ' role="img" aria-labelledby="title">\n  <title id="title">Aurestia</title>\n'
        f'  <path fill="{GROUND}" d="{SQUIRCLE}"/>\n  <g fill="#fff" fill-rule="evenodd">\n{paths}  </g>\n</svg>\n'
    )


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


def installer(folder):
    """The pictures of the Windows installer. It writes black words on the white parts."""
    dialog = Image.new("RGB", (493, 312), "white")
    dark = tile(312, squircle=False).convert("RGB").getpixel((156, 4))
    dialog.paste(Image.new("RGB", (164, 312), dark), (0, 0))
    star = tile(132)
    dialog.paste(star, (16, 90), star)
    dialog.save(folder / "dialog.jpg", quality=92)
    banner = Image.new("RGB", (493, 58), "white")
    star = tile(44)
    banner.paste(star, (440, 7), star)
    banner.save(folder / "banner.jpg", quality=92)


def main():
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    pictures = {side: tile(side) for side in sizes}
    for path in (BRAND / "aurestia.ico", SITE / "favicon.ico"):
        pictures[256].save(path, sizes=[(s, s) for s in sizes], append_images=[pictures[s] for s in sizes[:-1]])
    for path in (BRAND / "aurestia-icon.svg", ROOT / "docs" / "icon.svg", SITE / "favicon.svg"):
        write(path, tile_svg())
    # iOS rounds the corners itself and shows transparent pixels as black.
    tile(180, squircle=False).convert("RGB").save(SITE / "apple-touch-icon.png", optimize=True)
    # Four bytes per pixel, as the system tray takes them.
    (BRAND / "tray-32.rgba").write_bytes(pictures[32].tobytes())

    small = "".join(f'<path fill-rule="evenodd" d="{moved(shape, 24 / SIDE)}"/>' for shape in shapes())
    installer(ROOT / "packaging" / "windows")
    icons = ROOT / "ui" / "au-ui-kit" / "icons" / "own.txt"
    lines = [line for line in icons.read_text(encoding="utf-8").splitlines() if not line.startswith("aurestia-star ")]
    write(icons, "\n".join([*lines, f"aurestia-star {small}"]) + "\n")

    # 108 dp with a safe circle of 66 dp in the middle.
    scale = 58 / SIDE
    vector("ic_launcher_foreground.xml", scale, 25.0)


if __name__ == "__main__":
    main()
