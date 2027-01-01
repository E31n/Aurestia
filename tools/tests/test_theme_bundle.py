"""Offline checks for the desktop theme distribution tool."""

import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools import theme_bundle


class ThemeBundleTest(unittest.TestCase):
    def test_rejects_cdn_credentials_before_download(self):
        with tempfile.TemporaryDirectory() as tmp:
            catalog = Path(tmp) / "catalog.json"
            entry = {"sha256": "0" * 64, "size": 1}
            catalog.write_text(json.dumps({"demo": entry}), encoding="utf8")
            with patch("urllib.request.build_opener") as opener:
                for userinfo in ("user:pass", ":pass", ""):
                    cdn = f"https://{userinfo}@example.invalid/themes/"
                    with self.subTest(userinfo=userinfo), self.assertRaisesRegex(
                        ValueError, "Expected an HTTPS directory URL"
                    ):
                        theme_bundle.install(catalog, "demo", Path(tmp), cdn)
                opener.assert_not_called()

    def test_install_is_selective_and_rejects_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "packs"
            data = Path(tmp) / "profile"
            theme_bundle.build(out)
            catalog = out / "catalog.json"
            entries = json.loads(catalog.read_text(encoding="utf8"))
            self.assertNotIn("signal", entries)
            theme_bundle.install(catalog, "snowline", data, None)
            self.assertEqual([p.name for p in (data / "themes").iterdir()], ["snowline"])
            with self.assertRaises(FileExistsError):
                theme_bundle.install(catalog, "snowline", data, None)
            archive = out / entries["velvet"]["file"]
            raw = bytearray(archive.read_bytes())
            raw[-1] ^= 1
            archive.write_bytes(raw)
            with self.assertRaises(ValueError):
                theme_bundle.install(catalog, "velvet", data, None)
            self.assertFalse((data / "themes/velvet").exists())

    def test_each_optional_layout_is_packaged_once(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "packs"
            theme_bundle.build(out)
            catalog = out / "catalog.json"
            layouts = {p.stem for p in (theme_bundle.SKINS.parent / "presets").glob("*.json")}
            entries = json.loads(catalog.read_text(encoding="utf8"))
            self.assertEqual(set(entries), layouts - {"signal"})
            for name in entries:
                theme_bundle.install(catalog, name, Path(tmp) / "data", None)
