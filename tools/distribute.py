"""Generate package manager submissions from an existing public release, never from HEAD."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import urllib.request

if __package__:
    from . import release, windows_msi
else:
    import release, windows_msi

PACKAGE = "E31n.Aurestia"
WINGET_SCHEMA_VERSION = "1.28.0"
SCHEMAS = ("https://raw.githubusercontent.com/microsoft/winget-cli/"
           f"3cd30920bb9b603bf350f92ec8578a9be9d68543/schemas/JSON/manifests/v{WINGET_SCHEMA_VERSION}")
SUFFIX = {"aur": "linux-x86_64.tar.gz", "winget": "windows-x86_64-setup.msi"}


def version_number(tag):
    if not re.fullmatch(r"v(?:0|[1-9][0-9]{0,8})(?:\.(?:0|[1-9][0-9]{0,8})){2}", tag):
        raise ValueError("Choose a stable tag in the form v1.2.3")
    return tag[1:]


def select_assets(info, tag, target):
    version = version_number(tag)
    if info["tag_name"] != tag or info["draft"] or info["prerelease"]:
        raise ValueError("Select a published stable release")
    name = f"aurestia-{version}-{SUFFIX[target]}"
    for wanted in ("SHA256SUMS", name):
        matches = [a for a in info["assets"] if a["name"] == wanted]
        if len(matches) != 1 or matches[0]["state"] != "uploaded":
            raise ValueError(f"Expected exactly one published {wanted}")
        limit = 65536 if wanted == "SHA256SUMS" else 512 * 1024 * 1024
        if not 0 < matches[0]["size"] <= limit:
            raise ValueError(f"Unexpected size for {wanted}")
    return name


def verify(folder, name, assets):
    for file in (name, "SHA256SUMS"):
        meta = next(a for a in assets if a["name"] == file)
        path = folder / file
        if path.stat().st_size != meta["size"] or meta.get("digest") != "sha256:" + release.sha(path):
            raise ValueError(f"GitHub digest or size mismatch for {file}")
    lines = (folder / "SHA256SUMS").read_text(encoding="utf-8").splitlines()
    listed = [line for line in lines if line.endswith("  " + name)]
    if listed != [f"{release.sha(folder / name)}  {name}"]:
        raise ValueError(f"Missing, duplicate or mismatched SHA256SUMS entry for {name}")


def winget(folder, version, setup):
    windows_msi.check_setup(setup)
    digest = release.sha(setup).upper()
    folder.mkdir(parents=True)
    for template in sorted((release.ROOT / "packaging/winget").glob("*.yaml.in")):
        text = template.read_text(encoding="utf-8").replace("@VERSION@", version).replace("@SHA256@", digest)
        text = text.replace("@PRODUCTCODE@", windows_msi.product_code(version))
        (folder / template.stem).write_text(text, encoding="utf-8", newline="\n")


def validate_winget(folder):
    import jsonschema
    import yaml

    manifests = {}
    for file in folder.glob("*.yaml"):
        data = yaml.safe_load(file.read_bytes())
        manifests[data["ManifestType"]] = data
    if set(manifests) != {"version", "defaultLocale", "installer"}:
        raise ValueError("Incomplete WinGet manifest set")
    for kind, data in manifests.items():
        if data["PackageIdentifier"] != PACKAGE or data["PackageVersion"] != folder.name:
            raise ValueError("Inconsistent WinGet package identity")
        if data.get("ManifestVersion") != WINGET_SCHEMA_VERSION:
            raise ValueError(f"Unexpected WinGet schema version for {kind}")
        url = f"{SCHEMAS}/manifest.{kind}.{WINGET_SCHEMA_VERSION}.json"
        with urllib.request.urlopen(url, timeout=30) as response:
            schema = json.load(response)
        jsonschema.validate(data, schema)


def prepare(tag, target, out):
    version = version_number(tag)
    repo = release.REPO
    info = json.loads(subprocess.check_output(["gh", "api", f"repos/{repo}/releases/tags/{tag}"]))
    filename = select_assets(info, tag, target)
    out.mkdir(parents=True)
    subprocess.run(["gh", "release", "download", tag, "--repo", repo, "--dir", str(out),
                    "--pattern", filename, "--pattern", "SHA256SUMS"], check=True)
    verify(out, filename, info["assets"])
    if target == "aur":
        release.aur(out, version)
    else:
        folder = out / PACKAGE / version
        winget(folder, version, out / filename)
        validate_winget(folder)
    print(f"Verified {tag} and prepared {target} from {filename}")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("target", choices=SUFFIX)
    cli.add_argument("--out", type=Path, default=Path("distribution"))
    args = cli.parse_args()
    prepare(os.environ["RELEASE_TAG"], args.target, args.out)
