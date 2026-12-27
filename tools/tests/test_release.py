import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

from tools import release, update_manifest


class AndroidStages(unittest.TestCase):
    def test_only_clean_after_generated_files_are_ready(self):
        bash = shutil.which("bash")
        if os.name == "nt":
            # The system bash.exe is a WSL launcher. Use the shell shipped with Git.
            git = shutil.which("git")
            bash = git and shutil.which("bash.exe", path=str(Path(git).parents[1] / "bin"))
        if not bash:
            self.skipTest("Bash is unavailable")
        for missing, expected in [
            ("arm64-v8a", ["native"]),
            ("x86_64", ["native"]),
            ("bindings", ["native", "clean", "bindings"]),
            ("none", ["native", "clean", "bindings", "clean", "apk"]),
        ]:
            with self.subTest(missing=missing), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                script = Path("tools/ci/android-release.sh")
                (root / script.parent).mkdir(parents=True)
                shutil.copy(release.ROOT / script, root / script)
                (root / "android").mkdir()
                (root / "android/gradlew").write_text("""
set -eu
base=android/core-bridge/build/rust/release
case "$*" in
  *:app:assembleRelease*)
    test -s "$base/kotlin/bindings.kt"
    echo apk >> phases ;;
  *:core-bridge:generateUniFfiRelease*)
    test ! -e "$CARGO_TARGET_DIR"
    echo bindings >> phases
    mkdir -p "$base/kotlin"
    if [ "$MISSING" != bindings ]; then echo kotlin > "$base/kotlin/bindings.kt"; fi ;;
  *:core-bridge:cargoNdkRelease*)
    test ! -e "$CARGO_TARGET_DIR"
    echo native >> phases
    for abi in arm64-v8a x86_64; do
      mkdir -p "$base/jniLibs/$abi"
      if [ "$MISSING" != "$abi" ]; then echo lib > "$base/jniLibs/$abi/libau_ffi.so"; fi
    done ;;
  *) exit 1 ;;
esac
""", newline="\n")
                cargo = root / "cargo"
                cargo.write_text("""#!/bin/sh
set -eu
test "$*" = "clean --target-dir $CARGO_TARGET_DIR"
test "$(dirname "$(dirname "$CARGO_TARGET_DIR")")" = "$RUNNER_TEMP"
echo clean >> phases
""", newline="\n")
                cargo.chmod(0o755)
                result = subprocess.run(
                    [bash, "-c", 'PATH="$PWD:$PATH" RUNNER_TEMP="$PWD" bash tools/ci/android-release.sh'],
                    cwd=root, env=dict(os.environ, MISSING=missing),
                )
                self.assertEqual(result.returncode == 0, missing == "none")
                self.assertEqual((root / "phases").read_text().splitlines(), expected)


class Distribution(unittest.TestCase):
    @unittest.skipUnless(shutil.which("openssl"), "Signing requires OpenSSL")
    def test_update_signature_covers_exact_package_and_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            key, public = directory / "test.pem", directory / "public.der"
            subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True)
            subprocess.run(["openssl", "pkey", "-in", key, "-pubout", "-outform", "DER", "-out", public], check=True)
            asset = directory / release.filename("windows-x86_64-portable")
            asset.write_bytes(b"test package")
            with self.assertRaises(ValueError):
                update_manifest.sign(release.VERSION, [asset], key)
            envelope = json.loads(update_manifest.sign(release.VERSION, [asset], key, public))
            message, signature = directory / "signed", directory / "signature"
            message.write_bytes(envelope["signed"].encode())
            signature.write_bytes(bytes(envelope["signature"]))
            manifest = json.loads(message.read_bytes())
            self.assertEqual(manifest["version"], release.VERSION)
            self.assertEqual(manifest["files"], {asset.name: {"size": 12, "sha256": release.sha(asset)}})
            subprocess.run(["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                            "-inkey", public, "-in", message, "-sigfile", signature], check=True)

    def test_notes_list_only_available_packages(self):
        targets = ["windows-x86_64-setup", "windows-x86_64-portable", "windows-x86_64-relay", "android"]
        title, body = release.release_text(targets)
        self.assertIn(release.VERSION, title)
        self.assertNotIn("<!-- downloads -->", body)
        self.assertNotIn("-unsigned.apk", body)
        base = f"https://github.com/{release.REPO}/releases/download/{release.TAG}"
        for target in release.PLATFORMS:
            link = base + "/" + release.filename(target)
            self.assertEqual(link in body, target in targets)
        for label in ("Windows Setup", "Windows Portable", "Windows Relay"):
            self.assertIn(f"| {label} |", body)
        self.assertIn(base + "/SHA256SUMS", body)

    def test_product_names(self):
        self.assertEqual(len(set(map(release.filename, release.PLATFORMS))), 8)
        for suffix in ("setup.exe", "portable.zip", "relay.zip"):
            target = "windows-x86_64-" + suffix.split(".")[0]
            self.assertEqual(release.filename(target), f"{release.NAME}-windows-x86_64-{suffix}")
        self.assertIn('versionName = "' + release.VERSION + '"',
                      (release.ROOT / "android/app/build.gradle.kts").read_text())

    def test_desktop_and_aur(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for suffix in ("", ".exe"):
                for app in ("aurestia-desktop", "aurestia-relay"):
                    (root / (app + suffix)).write_bytes(b"test")
            out = root / "products"
            (root / "aurestia.p12").write_bytes(b"do not package")
            release.pack("windows-x86_64-portable", out, root)
            with zipfile.ZipFile(out / release.filename("windows-x86_64-portable")) as archive:
                names = archive.namelist()
                self.assertIn("aurestia/aurestia-desktop.exe", names)
                self.assertIn("aurestia/aurestia.updates", names)
                self.assertIn("aurestia/LICENSE", names)
                self.assertIn("aurestia/notices/rquickjs-LICENSE.txt", names)
                self.assertFalse(any(n.endswith(".p12") for n in names))
                self.assertIn("aurestia/portable.txt", names)
                self.assertIn("aurestia/aurestia.svg", names)
                self.assertNotIn("aurestia/aurestia-relay.exe", names)
            release.pack("windows-x86_64-relay", out, root)
            with zipfile.ZipFile(out / release.filename("windows-x86_64-relay")) as archive:
                self.assertEqual({n for n in archive.namelist() if not n.startswith("aurestia/notices/")},
                                 {"aurestia/LICENSE", "aurestia/NOTICE.md", "aurestia/aurestia-relay.exe"})
            release.pack("linux-x86_64", out, root)
            release.aur(out)
            pkg = (out / "aurestia-bin/PKGBUILD").read_text()
            for path in (out / release.filename("linux-x86_64"), out / "aurestia-bin/aurestia.desktop"):
                self.assertIn(hashlib.sha256(path.read_bytes()).hexdigest(), pkg)
            self.assertNotIn("@VERSION@", pkg)

    def test_setup_compiler_locations(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(release.shutil, "which", return_value=None):
            for key, folder in (("ProgramFiles(x86)", "Inno Setup 6"),
                                ("ProgramFiles", "Inno Setup 7"),
                                ("LOCALAPPDATA", "Programs/Inno Setup 7")):
                with self.subTest(key=key), patch.dict(release.os.environ, {key: temp}, clear=True):
                    compiler = Path(temp) / folder / "ISCC.exe"
                    compiler.parent.mkdir(parents=True)
                    compiler.touch()
                    self.assertEqual(release.iscc(), str(compiler))

    def test_setup_staging(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "aurestia-desktop.exe").write_bytes(b"test")
            out = root / "setup files"

            def compile_setup(args, check):
                self.assertTrue(check)
                self.assertEqual(args[0], "iscc")
                self.assertTrue(Path(args[-1]).is_file())
                defines = dict(arg[2:].split("=", 1) for arg in args[1:-1])
                self.assertEqual(defines["AppVersion"], release.VERSION)
                self.assertEqual(Path(defines["OutputDir"]), out.resolve())
                stage = Path(defines["InputDir"])
                self.assertEqual({p.name for p in stage.iterdir()},
                                 {"LICENSE", "NOTICE.md", "notices", "aurestia-desktop.exe", "aurestia.svg",
                                  "aurestia.updates"})
                self.assertEqual((stage / "aurestia.updates").read_bytes(), b"1\n")
                for notice in release.ROOT.glob("crates/*/src/**/NOTICE.md"):
                    packaged = stage / "notices" / notice.relative_to(release.ROOT)
                    self.assertEqual(packaged.read_bytes(), notice.read_bytes())
                (out / release.filename("windows-x86_64-setup")).write_bytes(b"MZtest")

            with patch.object(release.shutil, "which", return_value="iscc"), \
                    patch.object(release.subprocess, "run", side_effect=compile_setup) as compiler:
                release.pack("windows-x86_64-setup", out, root)
                compiler.assert_called_once()

    def test_setup_publish(self):
        target = "windows-x86_64-setup"
        with tempfile.TemporaryDirectory() as temp, patch.object(release.subprocess, "run") as run:
            path = Path(temp) / release.filename(target)
            for data in (b"", b"bad", b"MZtest"):
                path.write_bytes(data)
                with patch.object(release.subprocess, "check_output", side_effect=["", "commit", "commit ref"]):
                    if data.startswith(b"MZ"):
                        release.publish(path.parent, [target], "commit")
                        self.assertIn(path, run.call_args.args[0])
                    else:
                        with self.assertRaises(ValueError):
                            release.publish(path.parent, [target], "commit")
                        run.assert_not_called()

    def test_windows_updates_use_only_the_portable_player_archive(self):
        with tempfile.TemporaryDirectory() as temp:
            out = Path(temp)
            (out / release.filename("windows-x86_64-setup")).write_bytes(b"MZtest")
            for product in ("windows-x86_64-portable", "windows-x86_64-relay"):
                with zipfile.ZipFile(out / release.filename(product), "w") as archive:
                    archive.writestr("aurestia/LICENSE", "test")
            with patch.object(subprocess, "check_output", side_effect=["", "commit", "commit ref"]), \
                    patch.object(subprocess, "run") as publish, \
                    patch.object(update_manifest, "signing_key", return_value="test-key"), \
                    patch.object(update_manifest, "sign", return_value=b"test") as manifest:
                release.publish(out, release.WINDOWS, "commit")
            manifest.assert_called_once_with(release.VERSION, [out / release.filename("windows-x86_64-portable")],
                                             "test-key")
            for product in release.WINDOWS:
                self.assertIn(out / release.filename(product), publish.call_args.args[0])

    def test_no_unverified_release(self):
        with patch.object(release.subprocess, "check_output", side_effect=["", "commit", "other refs/tags/v0.1.0"]):
            with self.assertRaises(ValueError):
                release.publish(Path("."), ["android"], "commit")
