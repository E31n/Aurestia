"""Offline checks for the desktop theme distribution tool."""

import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools import theme_bundle


class ThemeBuildTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.out = root / "out"
        self.demo = root / "skins" / "demo"
        self.demo.mkdir(parents=True)
        self.presets = root / "presets"
        self.presets.mkdir()
        for layout in ("night", "shelf"):
            (self.presets / f"{layout}.json").write_text("{}")
        skins = patch.object(theme_bundle, "SKINS", root / "skins")
        skins.start()
        self.addCleanup(skins.stop)

    def test_build_rejects_incomplete_or_uninstallable_skins(self):
        with self.assertRaisesRegex(ValueError, "Missing skin.json"):
            theme_bundle.build(self.out)
        (self.demo / "skin.json").write_text("{}")
        (self.demo / "bad name.webp").write_bytes(b"image")
        with self.assertRaisesRegex(ValueError, "Invalid theme path"):
            theme_bundle.build(self.out)
        self.assertFalse((self.out / "catalog.json").exists())

    def test_skin_cannot_replace_a_layout(self):
        (self.demo / "skin.json").write_text("{}")
        self.demo.rename(self.demo.with_name("night"))
        with self.assertRaisesRegex(ValueError, "Duplicate theme name"):
            theme_bundle.build(self.out)

    def test_late_build_failure_preserves_previous_output(self):
        (self.demo / "skin.json").write_bytes(b"{}")
        self.out.mkdir()
        catalog = self.out / "catalog.json"
        catalog.write_bytes(b"previous catalog")
        (self.presets / "shelf.json").write_bytes(b"x" * 513)
        with patch.object(theme_bundle, "LIMIT", 512):
            with self.assertRaisesRegex(ValueError, "Theme too large"):
                theme_bundle.build(self.out)
        self.assertEqual(list(self.out.iterdir()), [catalog])
        self.assertEqual(catalog.read_bytes(), b"previous catalog")

    def test_build_rejects_linked_assets(self):
        (self.demo / "skin.json").write_text("{}")
        # Simulate a linked file even on Windows hosts without symlink privileges.
        with patch.object(Path, "is_symlink", autospec=True, side_effect=lambda path: path.name == "skin.json"):
            with self.assertRaisesRegex(ValueError, "Linked theme input"):
                theme_bundle.build(self.out)

    def test_build_checks_expanded_and_compressed_sizes(self):
        (self.demo / "skin.json").write_bytes(b"{}")
        with patch.object(theme_bundle, "LIMIT", 64):
            (self.demo / "art").write_bytes(b"x" * 63)
            with self.assertRaisesRegex(ValueError, "Theme too large"):
                theme_bundle.build(self.out)
            (self.demo / "art").write_bytes(b"x")
            with self.assertRaisesRegex(ValueError, "Theme archive too large"):
                theme_bundle.build(self.out)
        self.assertFalse((self.out / "catalog.json").exists())
        self.assertEqual(list(self.out.glob("*.zip")), [])


class ThemeBundleTest(unittest.TestCase):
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
