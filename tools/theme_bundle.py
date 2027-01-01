"""Build reproducible optional desktop skin archives, or install one from a trusted local catalog.

    python tools/theme_bundle.py build ./out
    python tools/theme_bundle.py install ./out/catalog.json snowline --data-dir ./profile/data
    python tools/theme_bundle.py install ./out/catalog.json snowline --data-dir ./profile/data --cdn https://host/themes/

Use the catalog shipped with your build. The app verifies installed assets independently.
"""
import argparse
import hashlib
import io
import json
import re
import tempfile
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

SKINS = Path(__file__).resolve().parents[1] / "assets" / "skins"
LIMIT = 8 * 1024 * 1024


def check_theme_name(name):
    if not re.fullmatch("[a-z0-9][a-z0-9-]*", name):
        raise ValueError("Invalid theme name")


def theme_parts(name):
    parts = name.split("/")
    if not all(re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9_.-]*", part) for part in parts):
        raise ValueError("Invalid theme path")
    return parts


def reject_link(path):
    if path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction()):
        raise ValueError(f"Linked theme input: {path.name}")


def skin_files(root, directory):
    for path in sorted(directory.iterdir()):
        reject_link(path)
        if path.is_dir():
            yield from skin_files(root, path)
        elif path.is_file():
            name = path.relative_to(root).as_posix()
            theme_parts(name)
            yield name, path
        else:
            raise ValueError(f"Invalid theme input: {path.name}")


def theme_sources():
    sources = {}
    reject_link(SKINS)
    for folder in SKINS.iterdir():
        if folder.name == "signal" or not folder.is_dir():
            continue
        reject_link(folder)
        check_theme_name(folder.name)
        files = list(skin_files(folder, folder))
        if not any(name == "skin.json" for name, _ in files):
            raise ValueError(f"Missing skin.json in {folder.name}")
        sources[folder.name] = files
    presets = SKINS.parent / "presets"
    reject_link(presets)
    for layout in ("shelf", "night"):
        if layout in sources:
            raise ValueError(f"Duplicate theme name: {layout}")
        preset = presets / f"{layout}.json"
        reject_link(preset)
        if not preset.is_file():
            raise ValueError(f"Missing layout file: {preset.name}")
        sources[layout] = [("preset.json", preset)]
    return sources


def stage_archives(stage, sources):
    catalog = {}
    for theme, files in sorted(sources.items()):
        output = io.BytesIO()
        with zipfile.ZipFile(output, "w") as archive:
            remaining = LIMIT
            for name, file in files:
                with file.open("rb") as source:
                    data = source.read(remaining + 1)
                if len(data) > remaining:
                    raise ValueError("Theme too large")
                remaining -= len(data)
                info = zipfile.ZipInfo(name)
                info.create_system = 3
                archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED)
        raw = output.getvalue()
        if len(raw) > LIMIT:
            raise ValueError("Theme archive too large")
        digest = hashlib.sha256(raw).hexdigest()
        filename = f"{theme}-{digest[:16]}.zip"
        (stage / filename).write_bytes(raw)
        catalog[theme] = dict(file=filename, size=len(raw), sha256=digest)
    (stage / "catalog.json").write_text(json.dumps(catalog, indent=2), encoding="utf8")
    return catalog


def build(out):
    sources = theme_sources()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        stage = Path(tmp)
        catalog = stage_archives(stage, sources)
        # Replace the catalog only after all the archives it names are in place.
        for entry in catalog.values():
            filename = entry["file"]
            (stage / filename).replace(out / filename)
        (stage / "catalog.json").replace(out / "catalog.json")
    print(f"{len(catalog)} archives, {sum(e['size'] for e in catalog.values())} bytes")


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def catalog_entry(catalog, name):
    entries = json.loads(catalog.read_text(encoding="utf8"))
    if not isinstance(entries, dict) or not isinstance(entries.get(name), dict):
        raise ValueError("Invalid theme catalog")
    entry = entries[name]
    digest, size = entry.get("sha256"), entry.get("size")
    if not isinstance(digest, str) or not re.fullmatch("[a-f0-9]{64}", digest):
        raise ValueError("Invalid theme catalog digest")
    if type(size) is not int or not 0 < size <= LIMIT:
        raise ValueError("Invalid theme catalog size")
    return digest, size


def install(catalog, name, data_dir, cdn):
    check_theme_name(name)
    digest, size = catalog_entry(catalog, name)
    filename = f"{name}-{digest[:16]}.zip"
    root = data_dir / "themes"
    dest = root / name
    if dest.exists():
        raise FileExistsError(f"Theme already present at {dest}")
    if cdn:
        url = urllib.parse.urlsplit(cdn)
        if url.scheme != "https" or not url.hostname or url.username is not None or url.query or url.fragment:
            raise ValueError("Expected an HTTPS directory URL")
        with urllib.request.build_opener(NoRedirect).open(cdn.rstrip("/") + "/" + filename, timeout=20) as remote:
            raw = remote.read(size + 1)
    else:
        with (catalog.parent / filename).open("rb") as local:
            raw = local.read(size + 1)
    if len(raw) != size or hashlib.sha256(raw).hexdigest() != digest:
        raise ValueError("Theme does not match the catalog")
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root) as tmp, zipfile.ZipFile(io.BytesIO(raw)) as archive:
        stage = Path(tmp) / name
        remaining = LIMIT
        for info in archive.infolist():
            parts = theme_parts(info.filename)
            remaining -= info.file_size
            if remaining < 0:
                raise ValueError("Theme too large")
            target = stage.joinpath(*parts)
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as file:
                file.write(archive.read(info))
        if not any((stage / filename).is_file() for filename in ("skin.json", "preset.json")):
            raise ValueError("Missing skin or layout")
        stage.rename(dest)
    print(f"Installed {name}. Restart Aurestia to load it.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("build").add_argument("out", type=Path)
    add = commands.add_parser("install")
    add.add_argument("catalog", type=Path)
    add.add_argument("name")
    add.add_argument("--data-dir", required=True, type=Path, help="App data directory containing aurestia.db")
    add.add_argument("--cdn", help="Optional HTTPS base URL. Without it, read the local archive.")
    args = parser.parse_args()
    if args.action == "build":
        build(args.out)
    else:
        install(args.catalog, args.name, args.data_dir, args.cdn)
