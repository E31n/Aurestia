"""Build optional desktop content from local files. Never fetch or publish assets."""

import argparse
import hashlib
import json
import re
import tempfile
import zipfile
from pathlib import Path
from urllib.parse import urlsplit

# The desktop installer caps both the ZIP and its expanded contents.
LIMIT = 96 * 1024**2
MODELS = (
    "char_1037_amiya3@sale#13",
    "char_4087_ines@boc#8",
    "char_003_kalts@boc#6",
    "char_1038_whitw2@sale#15",
    "char_391_rosmon@sale#16",
    "char_2025_shu@nlc#1",
    "char_1045_svash2@sale#20^sp_dyn",
    "char_245_cello@sale#12",
)
DICTIONARY = (
    "char_def.bin", "dict.trie", "dict.vals", "dict.valsidx", "dict.words",
    "dict.wordsidx", "matrix.mtx", "metadata.json", "NOTICE.txt", "unk.bin",
)


def read_source(file, remaining):
    size = file.stat().st_size
    if size > remaining:
        raise ValueError("pack contents too large")
    with file.open("rb") as source:
        data = source.read(size + 1)
    if len(data) != size:
        raise ValueError("pack input changed size while reading")
    return data


def model_files(root, model):
    meta = (root / model).resolve(strict=True)
    if not meta.is_relative_to(root.resolve()) or meta.name != "model.json":
        raise ValueError("invalid model path")
    data = json.loads(read_source(meta, LIMIT))
    if data["skeleton"]["file"] != "skeleton.skel" or data["atlas"]["file"] != "skeleton.atlas":
        raise ValueError("invalid skeleton or atlas")
    files = [meta, meta.parent / "skeleton.skel", meta.parent / "skeleton.atlas"]
    for item in data["textures"]:
        name = item["file"]
        if not re.fullmatch(r"page[0-9]+\.webp", name):
            raise ValueError("invalid model file")
        files.append(meta.parent / name)
    if meta.parent / "page0.webp" not in files:
        raise ValueError("missing first texture")
    files.extend(p for p in meta.parent.glob("layer*.webp") if re.fullmatch(r"layer[0-9]+\.webp", p.name))
    for name in ("layers.json", "layerParticles.json"):
        if (meta.parent / name).is_file():
            files.append(meta.parent / name)
    return files


def pack(out, files):
    with tempfile.TemporaryDirectory(dir=out) as temp:
        path = Path(temp) / "content.zip"
        with zipfile.ZipFile(path, "w") as archive:
            seen = set()
            remaining = LIMIT
            for file in sorted(files):
                if file.is_symlink() or file.name.lower() in seen:
                    raise ValueError("linked or duplicate file")
                seen.add(file.name.lower())
                if len(seen) > 256:
                    raise ValueError("too large")
                data = read_source(file, remaining)
                remaining -= len(data)
                archive.writestr(zipfile.ZipInfo(file.name), data, zipfile.ZIP_DEFLATED)
        size = path.stat().st_size
        if size > LIMIT:
            raise ValueError("archive too large")
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        path.replace(out / f"{digest}.zip")
    return {"sha256": digest, "bytes": size}


def build(out, models=None, dictionary=None, cdn=None):
    if cdn:
        url = urlsplit(cdn)
        if (url.scheme != "https" or not url.hostname or url.username is not None
                or url.query or url.fragment or not cdn.endswith("/")):
            raise ValueError("expected an HTTPS directory ending in /")
    out.mkdir(exist_ok=True, parents=True)
    entries = {}
    if models:
        paths = json.loads((models / "manifest.json").read_bytes())["models"]
        for key in MODELS:
            if key in paths:
                entries[key] = pack(out, model_files(models, paths[key]))
    if dictionary:
        entries["ja"] = pack(out, [dictionary / name for name in DICTIONARY])
    if not entries:
        raise ValueError("no matching content")
    catalog = {"base": cdn, "packs": entries}
    with tempfile.TemporaryDirectory(dir=out) as temp:
        manifest = Path(temp) / "catalog.json"
        manifest.write_text(json.dumps(catalog, indent=2) + "\n", encoding="utf-8")
        manifest.replace(out / manifest.name)
    return entries


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--models", type=Path)
    parser.add_argument("--dictionary", type=Path)
    parser.add_argument("--cdn")
    for name, entry in build(**vars(parser.parse_args())).items():
        print(f"{name:35} {entry['bytes'] / 1e6:6.2f} MB")
