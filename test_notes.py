import base64
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import notes


class Notes(unittest.TestCase):
    def test_expiry(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(notes, "ROOT", Path(tmp)),
            patch("notes.time.time", return_value=1000) as clock,
        ):

            def command(name, r):
                return notes.invoke(
                    "note_" + name, {k: r[k] for k in ["id", "version"]}
                )

            args = dict(
                title="测试",
                agent="Demo",
                markdown="**内容** ![图](assets/a.png) <script>alert(1)</script>",
                images={"a.png": base64.b64encode(b"\x89PNG\r\n\x1a\nTEST").decode()},
            )
            r = notes.invoke("note_create", args)
            html, _ = notes.render(r)
            self.assertIn("<strong>", html)
            self.assertNotIn("<script>", html)
            self.assertEqual(r["agent"], "Demo")
            old = command("archive", r)
            with self.assertRaises(ValueError):
                command("restore", r)
            kept = command("restore", old)
            live = notes.invoke("note_create", args)
            dead = command("archive", notes.invoke("note_create", args))
            clock.return_value = dead["expires"] - 1
            notes.sweep()
            self.assertTrue((notes.find(dead["id"]) / "assets/a.png").exists())
            clock.return_value += 1
            notes.sweep()
            self.assertFalse(list(Path(tmp).glob(dead["id"] + "*")))
            for x in (live, kept):
                self.assertTrue((notes.find(x["id"]) / "assets/a.png").exists())
            with self.assertRaises(ValueError):
                notes.diagram("!include secret")
            with self.assertRaises(ValueError):
                notes.asset(notes.find(live["id"]), "../x.jpg")

    def test_export(self):
        import io
        import zipfile
        from unittest.mock import Mock
        from urllib.parse import parse_qsl, urlsplit

        from protocol import invoke

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(notes, "ROOT", Path(tmp)),
        ):
            raw = b"\x89PNG\r\n\x1a\nExample"
            md = "![example](assets/example.png)\n\n```plantuml\nA -> B\n```"
            r = invoke(
                "note_create",
                dict(
                    agent="Demo",
                    title="Example",
                    markdown=md,
                    images={"example.png": base64.b64encode(raw).decode()},
                ),
            )
            d = notes.find(r["id"])
            (d / "assets" / "unused.png").write_bytes(raw)
            result = invoke("note_export", {"id": r["id"]})
            query = dict(parse_qsl(urlsplit(result["download_url"]).query))
            sink = Mock(wfile=io.BytesIO())
            notes.export_zip(sink, query)
            with zipfile.ZipFile(sink.wfile) as z:
                self.assertEqual(z.namelist(), ["index.md", "assets/example.png"])
                self.assertIn(md, z.read("index.md").decode())
                self.assertEqual(z.read("assets/example.png"), raw)
            invoke("note_archive", dict(id=r["id"], version=r["version"]))
            with self.assertRaises(ValueError):
                notes.export_zip(sink, query)
