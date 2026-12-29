import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import album
import render


class FlashTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.job = dict(title="01 Intro", prompt="Dry guitar:\nshort runs", bpm=126,
                        key="F# minor", duration=60, seed=42, engine="flash")

    def test_prompts_and_lyrics(self):
        args = render.flash_args(self.job, self.folder)
        self.assertNotIn("--lyrics-file", args)
        self.assertEqual(args[-1], "Instrumental. Dry guitar: short runs")
        self.assertEqual(args[args.index("--hissyfilter") + 1], "0")
        self.assertEqual(args[args.index("--seed") + 1], "42")
        plan = args[args.index("--plan") + 1]
        self.assertNotIn("language:", plan.read_text())
        for language in ("en", "es"):
            args = render.flash_args(dict(self.job, language=language, lyrics="[Verse]\nAsí"), self.folder)
            self.assertEqual(args[args.index("--lyrics-file") + 1].read_text(), "[Verse]\nAsí")
            self.assertEqual(dict(line.split(": ", 1) for line in plan.read_text().splitlines()),
                             dict(caption="Dry guitar: short runs", bpm="126", keyscale="F# minor",
                                  timesignature="4", duration="60", language=language))

    @patch("render.render_step")
    @patch("render.render_flash")
    def test_engine_selection(self, flash, step):
        render.render(self.job, self.folder)
        flash.assert_called_once()
        legacy = dict(self.job)
        del legacy["engine"]
        render.render(legacy, self.folder)
        step.assert_called_once_with(legacy, self.folder)
        with self.assertRaises(ValueError):
            render.render(dict(self.job, engine="invalid"), self.folder)

    def test_flash_duration_and_export(self):
        (self.folder / "album.json").write_text(json.dumps([self.job]))
        src = self.folder / "song.mp3"
        src.write_bytes(b"unchanged")
        render.save(src, self.folder, dict(self.job, actual_duration=53.2))
        path = self.folder / "01 Intro - 42.mp3"
        probe = dict(streams=[dict(channels=2, codec_name="mp3")], format=dict(duration=53.2))
        with patch("album.subprocess.check_output", return_value=json.dumps(probe)), \
                patch("album.subprocess.run"):
            tracks = album.collect(self.folder, resume=True)
            with self.assertRaises(ValueError):
                album.verify(path, dict(self.job, engine="step"))
        target = self.folder / "album.zip"
        album.pack(self.folder, tracks, target)
        with zipfile.ZipFile(target) as archive:
            self.assertEqual(archive.read("01 Intro.mp3"), b"unchanged")
            self.assertIn(b"0:53", archive.read("Tracklist.txt"))


if __name__ == "__main__":
    unittest.main()
