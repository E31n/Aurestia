import hashlib
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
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


class Notices(unittest.TestCase):
    def test_reviewed_fallbacks_include_terms_and_credits(self):
        fallbacks = release.registry_fallbacks()
        files = {}
        with tempfile.TemporaryDirectory() as tmp:
            for (label, licence), entry in fallbacks.items():
                with self.subTest(crate=label):
                    folder = Path(tmp) / label
                    folder.mkdir()
                    (folder / "Cargo.toml").write_text(
                        f'[package]\nlicense = "{licence}"\nauthors = ["Example Author"]\n'
                    )
                    (folder / "NOTICE").write_text("additional attribution")
                    refs, found = release.registry_notices(folder, files, {}, fallbacks)
                    self.assertTrue(found)
                    self.assertEqual(refs[0], licence)
                    self.assertEqual(files["notices/" + refs[1]], b"additional attribution")
                    self.assertIn("[fallback:", refs[2])
                    self.assertIn("Cargo authors: Example Author", refs)
                    for name in entry["texts"]:
                        self.assertIn(name, refs)
                        self.assertTrue(files["notices/" + name].strip())
        self.assertIn(b"Copyright (c) 2016 Dropbox", files["notices/alloc-stdlib.txt"])
        self.assertIn(b"Redistribution and use", files["notices/AccessKit-Chromium.txt"])
        self.assertIn(b"Permission is hereby granted", files["notices/MIT.txt"])
        self.assertNotIn(b"Example Author", files["notices/MIT.txt"])
        self.assertIn(b"LLVM Exceptions", files["notices/Wasmtime.txt"])
        self.assertIn(b"Sections 4(a)", files["notices/Wasmtime.txt"])
        self.assertIn(b"GPLv2", files["notices/Wasmtime.txt"])

    def test_registry_licence_precedence_and_unknown_expressions(self):
        fallbacks = release.registry_fallbacks()
        with tempfile.TemporaryDirectory() as tmp:
            for label, licence, filename, expected in (
                ("block-0.1.6", "MIT", "LICENSE", True),
                ("ksni-0.3.9", "Unlicense", "UNLICENSE", True),
                ("block-0.1.7", "MIT", "AUTHORS", False),
                ("block-0.1.6", "MIT AND Apache-2.0", "NOTICE", False),
                ("cranelift-isle-0.139.1", "Apache-2.0 WITH other-exception", "NOTICE", False),
            ):
                with self.subTest(crate=label, licence=licence):
                    folder = Path(tmp) / filename / label
                    folder.mkdir(parents=True)
                    (folder / "Cargo.toml").write_text(f'[package]\nlicense = "{licence}"\n')
                    (folder / filename).write_bytes(b"upstream text")
                    files = {}
                    refs, found = release.registry_notices(folder, files, {}, fallbacks)
                    self.assertEqual(found, expected)
                    self.assertEqual(len(refs), 2)
                    self.assertEqual(files, {"notices/" + refs[1]: b"upstream text"})

    def test_local_licences_and_missing_registry_texts(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, {"CARGO_HOME": tmp}):
            root = Path(tmp)
            cache = root / "registry/src/index.crates.io-test"
            upstream = cache / "symphonia-codec-aac-0.6.1"
            upstream.mkdir(parents=True)
            (upstream / "LICENSE").write_text("unpatched registry copy")
            packages = tomllib.loads((release.ROOT / "Cargo.lock").read_text(encoding="utf-8"))["package"]
            registry = [f"{p['name']}-{p['version']}" for p in packages if "source" in p]
            crate = cache / registry[0]
            crate.mkdir()
            (crate / "NOTICE").write_text("credits only")
            (crate / "Cargo.toml").write_text('[package]\nlicense = "MIT"\n')
            other = cache / registry[1]
            (other / "legal").mkdir(parents=True)
            (other / "legal/terms.txt").write_text("licence text")
            (other / "Cargo.toml").write_text('[package]\nlicense-file = "legal/terms.txt"\n')
            with patch("tools.release.sys.stderr") as warning:
                release.notices(root)
            warning.write.assert_called()
            notices = root / "notices"
            index = (notices / "dependencies.txt").read_text(encoding="utf-8")
            self.assertRegex(index, r"au-audio-\S+ GPL-3.0-only")
            self.assertIn("symphonia-codec-aac-0.6.1 MPL-2.0 vendor/symphonia-codec-aac/LICENSE", index)
            for name in ("LICENSE", "NOTICE.md"):
                path = Path("vendor/symphonia-codec-aac") / name
                self.assertEqual((notices / path).read_bytes(), (release.ROOT / path).read_bytes())
            lines = {line.split()[0]: line for line in index.splitlines() if line}
            self.assertIn("[missing licence text]", lines[crate.name])
            self.assertIn("[missing licence text: crate not cached]", lines[registry[2]])
            self.assertNotIn("[missing", lines[other.name])
            self.assertEqual((notices / "licenses" / (other.name + "-legal-terms.txt")).read_text(), "licence text")
            self.assertFalse(any((notices / "licenses").glob("symphonia-codec-aac-*")))

    def test_offline_android_and_served_web_notices(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, {"CARGO_HOME": tmp}):
            root = Path(tmp)
            release.android_notices(root)
            files = json.loads((root / "notices.json").read_text(encoding="utf-8"))
            release.web_notices(root)
            web = (root / "notices.txt").read_bytes().decode()
            for name in ("LICENSE", "NOTICE.md", "notices/dependencies.txt",
                         "notices/android/live/NOTICE.md", "notices/android/feature-player/NOTICE.md",
                         "notices/ui/au-ui-kit/src/visualizer/NOTICE.md",
                         "notices/vendor/symphonia-codec-aac/NOTICE.md",
                         "notices/vendor/symphonia-codec-aac/LICENSE", "notices/QuickJS-LICENSE.txt"):
                self.assertEqual(files[name], (root / name).read_bytes().decode())
                self.assertIn(files[name], web)

    def test_macos_notices_travel_with_app(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, {"CARGO_HOME": tmp}):
            root = Path(tmp)
            for name in ("aurestia-desktop", "aurestia-relay"):
                (root / name).write_bytes(b"test")
            with patch.object(release.subprocess, "run"):
                release.pack("macos-arm64", root / "out", root)
            with tarfile.open(root / "out" / release.filename("macos-arm64")) as archive:
                for name in ("LICENSE", "NOTICE.md", "notices/dependencies.txt",
                             "notices/vendor/symphonia-codec-aac/NOTICE.md", "notices/vendor/symphonia-codec-aac/LICENSE"):
                    resource = "aurestia/Aurestia.app/Contents/Resources/" + name
                    self.assertEqual(archive.extractfile(resource).read(), archive.extractfile("aurestia/" + name).read())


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
        for suffix in ("setup.msi", "portable.zip", "relay.zip"):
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

    def test_msi_identity_is_versioned(self):
        msi = release.windows_msi
        self.assertEqual(msi.product_code("0.1.0"), "{C32DF765-C4BA-533E-A55C-BE9B61A73C74}")
        self.assertNotEqual(msi.product_code("0.1.0"), msi.product_code("0.1.1"))

    def test_setup_staging(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "aurestia-desktop.exe").write_bytes(b"test")
            out = root / "setup files"

            def compile_setup(args, check):
                self.assertTrue(check)
                if "validate" in args:
                    self.assertTrue(Path(args[-1]).is_file())
                    return
                self.assertIn("build", args)
                self.assertIn("x64", args)
                xml = Path(args[-1]).read_text(encoding="utf-8")
                self.assertIn('Scope="perUser"', xml)
                self.assertIn("RemoveFolder", xml)
                self.assertNotIn("portable.txt", xml)
                defines = dict(args[i + 1].split("=", 1) for i, flag in enumerate(args) if flag == "-d")
                self.assertEqual(defines["AppVersion"], release.VERSION)
                self.assertEqual(Path(args[args.index("-o") + 1]).parent, out.resolve())
                stage = Path(defines["InputDir"])
                self.assertEqual({p.name for p in stage.iterdir()},
                                 {"LICENSE", "NOTICE.md", "notices", "aurestia-desktop.exe", "aurestia.svg",
                                  "aurestia.updates"})
                self.assertEqual((stage / "aurestia.updates").read_bytes(), b"1\n")
                for notice in release.ROOT.glob("crates/*/src/**/NOTICE.md"):
                    packaged = stage / "notices" / notice.relative_to(release.ROOT)
                    self.assertEqual(packaged.read_bytes(), notice.read_bytes())
                (out / release.filename("windows-x86_64-setup")).write_bytes(release.windows_msi.SIGNATURE)

            with patch.object(release.subprocess, "run", side_effect=compile_setup) as compiler:
                release.pack("windows-x86_64-setup", out, root)
                self.assertEqual(compiler.call_count, 2)

    def test_setup_publish(self):
        target = "windows-x86_64-setup"
        with tempfile.TemporaryDirectory() as temp, patch.object(release.subprocess, "run") as run:
            path = Path(temp) / release.filename(target)
            for data in (b"", b"bad", b"MZtest", release.windows_msi.SIGNATURE):
                path.write_bytes(data)
                with patch.object(release.subprocess, "check_output", side_effect=["", "commit", "commit ref"]):
                    if data == release.windows_msi.SIGNATURE:
                        release.publish(path.parent, [target], "commit")
                        self.assertIn(path, run.call_args.args[0])
                    else:
                        with self.assertRaises(ValueError):
                            release.publish(path.parent, [target], "commit")
                        run.assert_not_called()

    def test_packager_must_match_tagged_version_and_update_key(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(subprocess, "run") as run:
            checkout = Path(tmp)
            cargo = checkout / "Cargo.toml"
            key = checkout / update_manifest.PUBLIC.relative_to(release.ROOT)
            key.parent.mkdir(parents=True)
            key.write_bytes(b"different public key")
            for version, error in (("0.0.0", "version"), (release.VERSION, "verification key")):
                cargo.write_text(f'[workspace.package]\nversion = "{version}"\n')
                with patch.object(subprocess, "check_output", side_effect=["", "commit", "commit ref"]), \
                        self.assertRaisesRegex(ValueError, error):
                    release.publish(checkout, ["windows-x86_64-setup"], "commit", checkout=checkout)
            run.assert_not_called()

    def test_windows_updates_use_only_the_portable_player_archive(self):
        with tempfile.TemporaryDirectory() as temp:
            out = Path(temp)
            (out / release.filename("windows-x86_64-setup")).write_bytes(release.windows_msi.SIGNATURE)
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
        responses = ["", "commit", f"other refs/tags/{release.TAG}"]
        with patch.object(release.subprocess, "check_output", side_effect=responses):
            with self.assertRaises(ValueError):
                release.publish(Path("."), ["android"], "commit")
