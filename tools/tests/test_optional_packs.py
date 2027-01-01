import hashlib
import json
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

from tools import optional_packs as packs


class OptionalPacks(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.out = self.root / "out"
        self.model = self.root / "model.json"
        self.key = packs.MODELS[0]
        manifest = {"models": {self.key: self.model.name, "unrelated": "missing"}}
        (self.root / "manifest.json").write_text(json.dumps(manifest))
        self.data = {
            "skeleton": {"file": "skeleton.skel"},
            "atlas": {"file": "skeleton.atlas"},
            "textures": [{"file": "page0.webp"}, {"file": "page1.webp"}],
        }
        self.model.write_text(json.dumps(self.data))
        self.art = {
            "skeleton.skel", "skeleton.atlas", "page0.webp", "page1.webp",
            "layers.json", "layerParticles.json", "layer3.webp",
        }
        for name in self.art | {"entrance.mp4", "voice.ogg", "unrelated.txt"}:
            (self.root / name).write_bytes(b"sample")

    def test_repeatable_and_only_selected_content(self):
        entries = packs.build(self.out, models=self.root)
        self.assertEqual(entries.keys(), {self.key})
        entry = entries[self.key]
        file = self.out / (entry["sha256"] + ".zip")
        self.assertEqual(hashlib.sha256(file.read_bytes()).hexdigest(), entry["sha256"])
        self.assertEqual(file.stat().st_size, entry["bytes"])
        with zipfile.ZipFile(file) as archive:
            self.assertEqual(set(archive.namelist()), self.art | {"model.json"})
        self.assertEqual(packs.build(self.out, models=self.root), entries)
        self.assertIsNone(json.loads((self.out / "catalog.json").read_bytes())["base"])

    def test_dictionary_includes_notice(self):
        for name in packs.DICTIONARY:
            (self.root / name).write_bytes(b"sample")
        packs.build(self.out, dictionary=self.root, cdn="https://example.invalid/packs/")
        with zipfile.ZipFile(next(self.out.glob("*.zip"))) as archive:
            self.assertIn("NOTICE.txt", archive.namelist())
            self.assertEqual(set(archive.namelist()), set(packs.DICTIONARY))

    def test_rejects_oversized_pack_contents_and_zip(self):
        for name in packs.DICTIONARY:
            (self.root / name).write_bytes(b"x")
        with patch.object(packs, "LIMIT", len(packs.DICTIONARY) - 1):
            with self.assertRaisesRegex(ValueError, "pack contents too large"):
                packs.build(self.out, dictionary=self.root)
        with patch.object(packs, "LIMIT", len(packs.DICTIONARY)):
            with self.assertRaisesRegex(ValueError, "archive too large"):
                packs.build(self.out, dictionary=self.root)
        self.assertFalse((self.out / "catalog.json").exists())
        self.assertEqual(list(self.out.glob("*.zip")), [])

    def test_reject_paths_and_bad_bases(self):
        for base in ("http://example.invalid/", "https://u:p@example.invalid/", "https://example.invalid"):
            with self.assertRaises(ValueError):
                packs.build(self.out, models=self.root, cdn=base)
        self.data["atlas"]["file"] = "../escape"
        self.model.write_text(json.dumps(self.data))
        with self.assertRaises(ValueError):
            packs.build(self.out, models=self.root)
        self.assertFalse((self.out / "catalog.json").exists())
