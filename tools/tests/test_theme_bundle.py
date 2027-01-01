"""Offline checks for the desktop theme distribution tool."""

import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools import theme_bundle


class ThemeBundleTest(unittest.TestCase):
    def test_build_checks_expanded_and_compressed_sizes(self):
        with tempfile.TemporaryDirectory() as tmp:
            skins = Path(tmp) / "skins"
            demo = skins / "demo"
            demo.mkdir(parents=True)
            out = Path(tmp) / "out"
            (demo / "skin.json").write_bytes(b"{}")
            with patch.object(theme_bundle, "SKINS", skins), patch.object(theme_bundle, "LIMIT", 64):
                (demo / "art").write_bytes(b"x" * 63)
                with self.assertRaisesRegex(ValueError, "Theme too large"):
                    theme_bundle.build(out)
                (demo / "art").write_bytes(b"x")
                with self.assertRaisesRegex(ValueError, "Theme archive too large"):
                    theme_bundle.build(out)
            self.assertFalse((out / "catalog.json").exists())
            self.assertEqual(list(out.glob("*.zip")), [])

    def test_invalid_catalog_entries_fail_before_download(self):
        invalid = [
            [], {}, {"demo": None}, {"demo": {}},
            {"demo": {"size": 1, "sha256": 42}},
            {"demo": {"size": 1, "sha256": "short"}},
        ]
        for size in (None, True, 1.5, "1", 0, theme_bundle.LIMIT + 1):
            invalid.append({"demo": {"sha256": "0" * 64, "size": size}})
        with tempfile.TemporaryDirectory() as tmp, patch("urllib.request.build_opener") as opener:
            catalog = Path(tmp) / "catalog.json"
            for entries in invalid:
                with self.subTest(entries=entries):
                    catalog.write_text(json.dumps(entries), encoding="utf8")
                    with self.assertRaisesRegex(ValueError, "Invalid theme catalog"):
                        theme_bundle.install(catalog, "demo", Path(tmp), "https://example.invalid/")
            opener.assert_not_called()
            self.assertFalse((Path(tmp) / "themes").exists())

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
