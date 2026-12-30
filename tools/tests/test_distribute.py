"""Offline cases for the manual registry workflow. No registry credentials required."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from tools import distribute, release


class Distribution(unittest.TestCase):
    def test_requires_literal_tag(self):
        for tag in ["v1.2.3-rc1", "latest", "v1.2.3/..", "v01.2.3", "v1.2.3\n", "1.2.3"]:
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                distribute.version_number(tag)

    def test_requires_published_stable_with_both_files(self):
        name = "aurestia-1.2.3-linux-x86_64.tar.gz"
        assets = [dict(name=n, state="uploaded", size=10) for n in ("SHA256SUMS", name)]
        info = dict(tag_name="v1.2.3", draft=False, prerelease=False, assets=assets)
        self.assertEqual(distribute.select_assets(info, "v1.2.3", "aur"), name)
        for override in [dict(draft=True), dict(prerelease=True), dict(tag_name="v1.3.0"),
                         dict(assets=assets[:1]), dict(assets=assets[1:]), dict(assets=assets * 2)]:
            with self.subTest(override=override), self.assertRaises(ValueError):
                distribute.select_assets(info | override, "v1.2.3", "aur")

    def test_manifest_and_release_digest_must_agree(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            archive = root / "example.exe"
            sums = root / "SHA256SUMS"
            archive.write_bytes(b"MZtest")
            line = f"{release.sha(archive)}  {archive.name}\n"
            for contents, valid in [(line, True), (line * 2, False), ("0" * 64 + line[64:], False)]:
                sums.write_text(contents)
                assets = [dict(name=f.name, digest="sha256:" + release.sha(f), size=f.stat().st_size)
                          for f in [sums, archive]]
                if valid:
                    distribute.verify(root, archive.name, assets)
                    assets[0]["digest"] = None
                with self.assertRaises(ValueError):
                    distribute.verify(root, archive.name, assets)

    def test_selected_version_is_independent_of_the_checkout(self):
        with TemporaryDirectory() as tmp, patch.object(release, "VERSION", "9.9.9"):
            root = Path(tmp)
            archive = root / "aurestia-1.2.3-linux-x86_64.tar.gz"
            archive.write_bytes(b"package")
            release.aur(root, "1.2.3")
            recipe = (root / "aurestia-bin/PKGBUILD").read_text()
            self.assertIn("pkgver=1.2.3\n", recipe)
            self.assertIn(release.sha(archive), recipe)
            msi = root / "aurestia-1.2.3-windows-x86_64-setup.msi"
            msi.write_bytes(distribute.windows_msi.SIGNATURE)
            manifests = root / "E31n.Aurestia/1.2.3"
            distribute.winget(manifests, "1.2.3", msi)
            self.assertEqual(len(list(manifests.glob("*.yaml"))), 3)
            for suffix, kind in [("", "version"), (".installer", "installer"), (".locale.en-US", "defaultLocale")]:
                lines = (manifests / f"E31n.Aurestia{suffix}.yaml").read_text(encoding="utf-8").splitlines()
                schema = distribute.WINGET_SCHEMA_VERSION
                self.assertIn(f"ManifestVersion: {schema}", lines)
                self.assertIn(f"ManifestType: {kind}", lines)
                self.assertIn('PackageVersion: "1.2.3"', lines)
                self.assertIn(f"https://aka.ms/winget-manifest.{kind}.{schema}.schema.json", lines[0])
            installer = (manifests / "E31n.Aurestia.installer.yaml").read_text()
            self.assertIn("/releases/download/v1.2.3/" + msi.name, installer)
            self.assertIn(release.sha(msi).upper(), installer)
            self.assertIn("Scope: user", installer)
            self.assertIn(distribute.windows_msi.product_code("1.2.3"), installer)
            self.assertIn("InstallerType: wix", installer)
