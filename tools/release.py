"""Pack compiled products, generate Arch packaging and publish a checked release."""
import argparse
import hashlib
from pathlib import Path
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile

if __package__:
    from . import update_manifest
else:
    import update_manifest

ROOT = Path(__file__).resolve().parents[1]
VERSION = re.search(r'^version = "([\d.]+)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
TAG = "v" + VERSION
NAME = "aurestia-" + VERSION
WINDOWS = ("windows-x86_64-setup", "windows-x86_64-portable", "windows-x86_64-relay")
PLATFORMS = (*WINDOWS, "linux-x86_64", "macos-arm64", "macos-x86_64", "web", "android")
REPO = "E31n/Aurestia"


def filename(target):
    ext = {"android": "apk", "windows-x86_64-setup": "exe"}.get(target, "zip")
    if target.startswith(("linux", "macos")):
        ext = "tar.gz"
    return f"{NAME}-{target}.{ext}"


def sha(path):
    with path.open("rb") as stream:
        digest = hashlib.sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
        return digest.hexdigest()


def notices(dest):
    directory = dest / "notices"

    def copy_notice(path):
        copy = directory / path.relative_to(ROOT)
        copy.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, copy)

    for name in ("LICENSE", "NOTICE.md"):
        shutil.copy2(ROOT / name, dest)
    for tree in ("apps", "crates", "ui"):
        for path in (ROOT / tree).glob("*/src/**/NOTICE.md"):
            copy_notice(path)
    for folder in ("assets", "ui/au-ui-kit", "android/design/src/main/assets"):
        for path in (ROOT / folder).rglob("*"):
            if path.is_file() and (path.name in ("SOURCES.md", "OFL.txt") or "LICENSE" in path.name):
                copy_notice(path)
    shutil.copy2(ROOT / "packaging/QuickJS-LICENSE.txt", directory)
    shutil.copy2(ROOT / "packaging/rquickjs-LICENSE.txt", directory)
    registry = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/src"
    caches = list(registry.glob("index.crates.io-*"))
    records = []
    copies = {}
    for lock in ("Cargo.lock", "crates/au-script/guest/Cargo.lock"):
        records.append("\n" + lock + " (includes development and other platform dependencies)\n")
        for pkg in tomllib.loads((ROOT / lock).read_text(encoding="utf-8"))["package"]:
            name, version = pkg["name"], pkg["version"]
            label = name + "-" + version
            link = f"https://crates.io/crates/{name}/{version}" if "source" in pkg else "GPL-3.0-only"
            folder = next((d / label for d in caches if (d / label).is_dir()), None)
            refs = []
            if folder:
                for path in sorted(folder.iterdir()):
                    if path.is_file() and path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")):
                        key = sha(path)
                        if key not in copies:
                            filename = "licenses/" + label + "-" + path.name
                            (directory / "licenses").mkdir(exist_ok=True)
                            shutil.copy2(path, directory / filename)
                            copies[key] = filename
                        refs.append(copies[key])
            records.append(" ".join([label, link, *refs]))
    (directory / "dependencies.txt").write_text("\n".join(records) + "\n", encoding="utf-8")


def iscc():
    compiler = shutil.which("iscc")
    if compiler:
        return compiler
    for key in ("ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"):
        if key in os.environ:
            base = Path(os.environ[key])
            if key == "LOCALAPPDATA":
                base /= "Programs"
            for version in (7, 6):
                path = base / f"Inno Setup {version}/ISCC.exe"
                if path.is_file():
                    return str(path)
    raise FileNotFoundError("Install Inno Setup 6.3 or later or add ISCC.exe to PATH to build Windows Setup")


def check_setup(path):
    with path.open("rb") as exe:
        if exe.read(2) != b"MZ":
            raise ValueError("Invalid Windows Setup executable")


def pack(target, out, binary):
    out.mkdir(parents=True, exist_ok=True)
    if target == "android":
        apk = ROOT / "android/app/build/outputs/apk/release/app-release-unsigned.apk"
        with zipfile.ZipFile(apk) as archive:
            for abi in ("arm64-v8a", "x86_64"):
                archive.getinfo(f"lib/{abi}/libau_ffi.so")
        shutil.copy2(apk, out / f"{NAME}-android-unsigned.apk")
        return
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        folder = Path(tmp) / "aurestia"
        folder.mkdir()
        notices(folder)
        if target == "web":
            src = ROOT / "apps/web/dist"
            for name in ("index.html", "manifest.webmanifest", "precache.json", "sw.js"):
                if not (src / name).is_file():
                    raise ValueError("Missing web output " + name)
            shutil.copytree(src, folder / "web")
            shutil.copy2(ROOT / "deploy/README.md", folder / "SERVING.md")
        else:
            suffix = ".exe" if target.startswith("windows") else ""
            apps = ("aurestia-desktop", "aurestia-relay")
            if target in WINDOWS:
                apps = ("aurestia-relay",) if target == "windows-x86_64-relay" else ("aurestia-desktop",)
            for app in apps:
                src = binary / (app + suffix)
                if not src.stat().st_size:
                    raise ValueError("Empty binary")
                shutil.copy2(src, folder)
            if "aurestia-desktop" in apps:
                # Only official desktop packages opt into in-place replacement.
                marker = folder / "aurestia.updates"
                if target.startswith("macos"):
                    marker = folder / "Aurestia.app/Contents/Resources/aurestia.updates"
                    marker.parent.mkdir(parents=True)
                marker.write_bytes(b"1\n")
                shutil.copy2(ROOT / "assets/brand/aurestia.svg", folder)
            if target == "windows-x86_64-portable":
                (folder / "portable.txt").write_text(
                    "Keep this file beside aurestia-desktop.exe to store your profile here.\n", encoding="utf-8")
            if target.startswith("macos"):
                bundle = folder / "Aurestia.app/Contents"
                (bundle / "MacOS").mkdir(parents=True)
                (folder / "aurestia-desktop").rename(bundle / "MacOS/aurestia-desktop")
                import plistlib
                (bundle / "Info.plist").write_bytes(plistlib.dumps(dict(
                    CFBundleName="Aurestia", CFBundleExecutable="aurestia-desktop",
                    CFBundleIdentifier="dev.aurestia.desktop", CFBundlePackageType="APPL",
                    CFBundleShortVersionString=VERSION, CFBundleVersion=VERSION,
                    NSHighResolutionCapable=True)))
                subprocess.run(["codesign", "--force", "--sign", "-", bundle.parent], check=True)
        archive = out / filename(target)
        if target == "windows-x86_64-setup":
            subprocess.run([iscc(), f"/DAppVersion={VERSION}", f"/DInputDir={folder.resolve()}",
                            f"/DOutputDir={out.resolve()}", str(ROOT / "packaging/windows/aurestia.iss")],
                           check=True)
            check_setup(archive)
        elif archive.suffix == ".zip":
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, strict_timestamps=False) as z:
                for path in sorted(folder.rglob("*")):
                    if path.is_file():
                        z.write(path, path.relative_to(tmp))
        else:
            with tarfile.open(archive, "w:gz") as tar:
                tar.add(folder, arcname="aurestia")
        print(archive.name, sha(archive))


def aur(out):
    linux = out / filename("linux-x86_64")
    digest = sha(linux)
    package = out / "aurestia-bin"
    package.mkdir(exist_ok=True)
    for name in ("PKGBUILD", "aurestia.desktop"):
        template = (ROOT / "packaging/aur" / name).read_text(encoding="utf-8")
        (package / name).write_bytes(template.replace("@VERSION@", VERSION).replace(
            "@SHA256@", digest).replace("@DESKTOP@", sha(ROOT / "packaging/aur/aurestia.desktop")).encode())


def release_text(targets):
    heading, body = (ROOT / "docs/releases" / f"{TAG}.md").read_text(encoding="utf-8").split("\n", 1)
    title = heading.removeprefix("# ").strip()
    if not title or VERSION not in title:
        raise ValueError("Add a versioned title to the release notes")
    labels = {
        "windows-x86_64-setup": ("Windows Setup", "64-bit installer · no administrator rights needed"),
        "windows-x86_64-portable": ("Windows Portable", "Extract and run `aurestia-desktop.exe`"),
        "windows-x86_64-relay": ("Windows Relay", "Extract `aurestia-relay.exe` for the web client"),
        "linux-x86_64": ("Linux", "x86-64 · extract and run `aurestia-desktop`"),
        "macos-arm64": ("macOS", "Apple silicon · open `Aurestia.app`"),
        "macos-x86_64": ("macOS", "Intel · open `Aurestia.app`"),
        "android": ("Android", "Signed APK · Android 8+ on arm64 or x86-64"),
        "web": ("Web", "Self-hosted client · serve the extracted web folder"),
    }
    base = f"https://github.com/{REPO}/releases/download/{TAG}"
    rows = ["| Platform | Download | Getting started |", "| --- | --- | --- |"]
    for target in PLATFORMS:
        if target in targets:
            platform, hint = labels[target]
            name = filename(target)
            rows.append(f"| {platform} | [{name}]({base}/{name}) | {hint} |")
    table = "\n".join(rows) + f"\n\n[SHA-256 checksums]({base}/SHA256SUMS)"
    if "<!-- downloads -->" not in body:
        body += "\n\n## Downloads\n\n<!-- downloads -->"
    return title, body.strip().replace("<!-- downloads -->", table) + "\n"


def publish(out, targets, commit, *, prerelease=False):
    # Require a clean checkout of the reviewed commit and its exact remote tag.
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()
    if not targets or git("status", "--porcelain") or git("rev-parse", "HEAD") != commit:
        raise ValueError("Use a clean checkout and supply its full commit ID")
    if git("ls-remote", "origin", "refs/tags/" + TAG).split()[:1] != [commit]:
        raise ValueError("Expected a lightweight remote tag on this commit")
    paths = [out / filename(target) for target in sorted(set(targets))]
    for path in paths:
        if not path.stat().st_size:
            raise ValueError(f"Empty release file: {path.name}")
        if path.suffix == ".exe":
            check_setup(path)
        elif path.suffix == ".apk":
            subprocess.run([os.environ["APKSIGNER"], "verify", str(path)], check=True)
        elif path.suffix == ".zip":
            with zipfile.ZipFile(path) as z:
                if z.testzip() or "aurestia/LICENSE" not in z.namelist():
                    raise ValueError("Damaged ZIP")
        else:
            with tarfile.open(path) as tar:
                tar.getmember("aurestia/LICENSE")
    # Both Windows installs update just the player from the portable archive.
    desktop = [out / filename(t) for t in PLATFORMS
               if t in targets and (t == "windows-x86_64-portable" or t.startswith(("linux", "macos")))]
    if desktop:
        manifest = out / update_manifest.FILENAME
        manifest.write_bytes(update_manifest.sign(VERSION, desktop, update_manifest.signing_key()))
        paths.append(manifest)
    sums = out / "SHA256SUMS"
    sums.write_bytes("".join(f"{sha(p)}  {p.name}\n" for p in paths).encode())
    title, notes = release_text(targets)
    flags = ["--prerelease", "--latest=false"] if prerelease else []
    subprocess.run(["gh", "release", "create", TAG, "--repo", REPO, "--verify-tag",
                    "--title", title, "--notes-file", "-", *flags, *paths, sums],
                   input=notes.encode(), check=True)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("action", choices=["pack", "aur", "publish"])
    cli.add_argument("targets", nargs="*")
    cli.add_argument("--out", type=Path, required=True)
    cli.add_argument("--bin", type=Path, default=Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "dist")
    cli.add_argument("--commit")
    cli.add_argument("--prerelease", action="store_true", help="publish as a GitHub pre-release")
    args = cli.parse_args()
    if set(args.targets) - set(PLATFORMS):
        cli.error("unexpected target")
    if args.action == "aur":
        aur(args.out)
    elif args.action == "publish":
        publish(args.out, args.targets, args.commit, prerelease=args.prerelease)
    elif len(args.targets) == 1:
        pack(args.targets[0], args.out, args.bin)
    else:
        cli.error("pack needs one target")
