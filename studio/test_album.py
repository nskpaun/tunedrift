import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from album import collect, digest, pack, verify


class AlbumTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.job = dict(title="01 Intro", seed=1, duration=60, lyrics="Test")
        (self.root / "album.json").write_text(json.dumps([self.job]))
        self.source = self.root / "01 Intro - 1.mp3"
        self.target = self.root / "out.zip"

    def test_unchanged_export(self):
        self.source.write_bytes(b"fixture")
        rows = [(self.source, digest(self.source), self.job)]
        pack(self.root, rows, self.target)
        with zipfile.ZipFile(self.target) as archive:
            self.assertEqual(archive.read("01 Intro.mp3"), b"fixture")
            self.assertIn(b"Test", archive.read("Vocal Cues.txt"))
        with self.assertRaises(FileExistsError):
            pack(self.root, rows, self.target)

    def test_wrong_hash(self):
        self.source.write_bytes(b"fixture")
        self.source.with_suffix(".json").write_text(json.dumps(dict(self.job, sha256="stale")))
        with self.assertRaisesRegex(ValueError, "Changed since generation"):
            verify(self.source, self.job)
        with self.assertRaisesRegex(ValueError, "Changed during export"):
            pack(self.root, [(self.source, "stale", self.job)], self.target)
        self.assertFalse(self.target.exists())

    @patch("album.generate")
    @patch("album.verify", return_value="test")
    def test_alternate_and_resume(self, check, generate):
        alt = self.root / "take.mp3"
        alt.with_suffix(".json").write_text(json.dumps(dict(self.job, seed=6)))
        tracks = collect(self.root, resume=True, takes=[alt])
        self.assertEqual(tracks[0][2]["seed"], 6)
        generate.assert_not_called()
        collect(self.root, resume=True)
        generate.assert_called_once_with(self.job, self.root)
        with self.assertRaises(ValueError):
            collect(self.root, takes=[alt, alt])


if __name__ == "__main__":
    unittest.main()
