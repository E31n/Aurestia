"""Writes `ui/au-ui-kit/icons/solar.txt` from the icon set Solar.

  python tools/icons.py <folder>      the unpacked npm package `@iconify-json/solar`, with `icons.json` in it

One line for each icon: its name, a space, and what is inside its `<svg viewBox="0 0 24 24" fill="currentColor">`. The filled style is taken as it
is, with two exceptions. What consists only of lines gets a heavier line, else a check mark looks weak next to a filled heart.
And what nobody would understand at 16 pixels is left out or taken from another style; `own.txt` has our replacements.
"""
import json
import re
import sys
from pathlib import Path

TO = Path(__file__).resolve().parent.parent / "ui" / "au-ui-kit" / "icons" / "solar.txt"
OWN = TO.with_name("own.txt")

# Only lines: they get this much more weight.
LINES = {0.8: """add alt-arrow arrow-* asterisk check chevron* close double-alt-arrow-* download-minimalistic equal exit eye-closed forward
    forward-2 forward-right hashtag history history-2 history-3 import-* infinite link link-* loader logout-3 login-3 maximize minimize
    minus move move-* multiple-forward-* paperclip paperclip-* pulse-2 quit-full-screen quote refresh repeat reply reply-2 restart
    revote rotate-* share-line slash-* sort sort-* transfer-* undo-left undo-right unlink upload-minimalistic""",
         0.6: """align-* full-screen headphones-round list list-* playlist playlist-* repeat-off repeat-one soundwave text text-align-*
    text-bold text-cross text-italic text-underline tuning tuning-2 tuning-3 tuning-4 slider-*"""}
# From the style with outlines: the filled one is a small sign on a square, which looks strange between plain ones.
FROM_OUTLINE = {"shuffle": 0.8}
# Brands, misspelt twins, and a magnifying glass that is only a disc.
LEFT_OUT = re.compile(r"^(apple|figma|win-?rar|i-phone|xxx|siderbar|plaaylist-.*|condicioner.*|card-recive|align-horizonta-.*|.*-minimlistic"
                      r"|.*magnifer.*|.*magnifier|.*-favourite.*)$")


def matches(name, patterns):
    return any(re.fullmatch(pattern.replace("*", ".*"), name) for pattern in patterns.split())


def heavier(body, by):
    return f'<g stroke="currentColor" stroke-width="{by}" stroke-linecap="round" stroke-linejoin="round">{body}</g>'


def shorter(body):
    """A thousandth of a step on a grid of 24 is more than any screen can show. The colour is that of the whole picture."""
    body = re.sub(r"\d+\.\d{4,}", lambda n: f"{float(n[0]):.3f}".rstrip("0").rstrip("."), body)
    return re.sub(r'\s+', " ", body.replace(' fill="currentColor"', "")).replace("> <", "><").strip()


def main(package):
    package = Path(package)
    info = json.loads((package / "package.json").read_text(encoding="utf-8"))
    icons = json.loads((package / "icons.json").read_text(encoding="utf-8"))["icons"]
    own = {line.split(" ", 1)[0] for line in OWN.read_text(encoding="utf-8").splitlines() if line and not line.startswith("#")}
    lines = []
    for name in sorted(n.removesuffix("-bold") for n in icons if n.endswith("-bold")):
        if LEFT_OUT.match(name) or name in own:
            continue
        body = icons[name + "-bold"]["body"]
        if name in FROM_OUTLINE:
            body = heavier(icons[name + "-outline"]["body"], FROM_OUTLINE[name])
        else:
            body = next((heavier(body, by) for by, names in LINES.items() if matches(name, names)), body)
        assert re.fullmatch(r"[a-z][a-z0-9-]*", name), name
        lines.append(f"{name} {shorter(body)}")
    head = [f"# Solar {info['version']} by 480 Design, CC BY 4.0, https://creativecommons.org/licenses/by/4.0/",
            "# Written by tools/icons.py. Changed: heavier lines in some, a few left out. See LICENSE.md."]
    TO.write_text("\n".join(head + lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(lines)} icons, {TO.stat().st_size // 1024} KB")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    main(sys.argv[1])
