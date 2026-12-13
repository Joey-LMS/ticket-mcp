from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import Mock, patch

from clients.skill import sync_skill


class SkillTests(TestCase):
    def test_upgrade_and_verification(self):
        with TemporaryDirectory() as tmp:
            client = Mock()
            client.skill_dir.return_value = Path(tmp)
            dest = Path(tmp) / "ticket-report" / "SKILL.md"
            source = Path(tmp) / "source.md"
            with patch("clients.skill.SKILL", source):
                source.write_text(
                    "---\nname: ticket-report\ndescription: Test\n---\nFirst",
                    encoding="utf8",
                )
                with self.assertRaises(SystemExit):
                    sync_skill(client, verify_only=True)
                client.install.assert_not_called()
                self.assertEqual(sync_skill(client), "installed")
                old = dest.read_bytes()
                dest.write_bytes(old.replace(b"\n", b"\r\n"))
                self.assertEqual(sync_skill(client), "verified")
                source.write_bytes(old + b" update")
                with self.assertRaises(SystemExit):
                    sync_skill(client, verify_only=True)
                self.assertEqual(sync_skill(client), "upgraded")
                self.assertEqual(dest.read_bytes(), source.read_bytes())
                self.assertEqual(
                    (dest.parent / ".previous").read_bytes(),
                    old.replace(b"\n", b"\r\n"),
                )
                self.assertEqual(sync_skill(client, verify_only=True), "verified")
                dest.write_bytes(old.replace(b"ticket-report", b"unrelated"))
                with self.assertRaises(SystemExit):
                    sync_skill(client)
                self.assertIn(b"unrelated", dest.read_bytes())
