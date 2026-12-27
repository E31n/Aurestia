import hashlib
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

from tools import release


class Distribution(unittest.TestCase):
    def test_notes_list_only_available_packages(self):
        title, body = release.release_text(["windows-x86_64", "android"])
        self.assertIn(release.VERSION, title)
        self.assertNotIn("<!-- downloads -->", body)
        self.assertNotIn("-unsigned.apk", body)
        base = f"https://github.com/{release.REPO}/releases/download/{release.TAG}"
        for target in release.PLATFORMS:
            link = base + "/" + release.filename(target)
            self.assertEqual(link in body, target in ("windows-x86_64", "android"))
        self.assertIn(base + "/SHA256SUMS", body)

    def test_product_names(self):
        self.assertEqual(len(set(map(release.filename, release.PLATFORMS))), 6)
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
            release.pack("windows-x86_64", out, root)
            with zipfile.ZipFile(out / release.filename("windows-x86_64")) as archive:
                names = archive.namelist()
                self.assertIn("aurestia/aurestia-desktop.exe", names)
                self.assertIn("aurestia/LICENSE", names)
                self.assertIn("aurestia/notices/rquickjs-LICENSE.txt", names)
                self.assertFalse(any(n.endswith(".p12") for n in names))
            release.pack("linux-x86_64", out, root)
            release.aur(out)
            pkg = (out / "aurestia-bin/PKGBUILD").read_text()
            for path in (out / release.filename("linux-x86_64"), out / "aurestia-bin/aurestia.desktop"):
                self.assertIn(hashlib.sha256(path.read_bytes()).hexdigest(), pkg)
            self.assertNotIn("@VERSION@", pkg)

    def test_no_unverified_release(self):
        with patch.object(release.subprocess, "check_output", side_effect=["", "commit", "other refs/tags/v0.1.0"]):
            with self.assertRaises(ValueError):
                release.publish(Path("."), ["android"], "commit")
