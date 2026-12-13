"""Install the bundled skill and verify the file independently of MCP."""

import os
import tempfile

import yaml

from . import SKILL, save


def normalize(raw):
    text = raw.removeprefix("\ufeff").replace("\r\n", "\n")
    parts = text.split("\n---\n", 1)
    if len(parts) == 2 and text.startswith("---\n"):
        meta = yaml.safe_load(parts[0][4:])
        if (
            isinstance(meta, dict)
            and meta.get("name") == "ticket-report"
            and meta.get("description")
            and parts[1].strip()
        ):
            return text
    raise SystemExit("Invalid or unrelated SKILL.md. No replacement made.")


def sync_skill(adapter, *, verify_only=False):
    folder = adapter.skill_dir() / "ticket-report"
    dest = folder / "SKILL.md"
    if folder.is_symlink() or dest.is_symlink():
        raise SystemExit("Symlinked skill detected. Manage this installation manually.")
    source = normalize(SKILL.read_bytes().decode())
    old = dest.read_bytes().decode() if dest.exists() else None
    same = old is not None and normalize(old) == source
    if verify_only and not same:
        raise SystemExit("Skill missing or outdated. Run registration again.")
    if not verify_only:
        adapter.install()
        if not same:
            if old is not None:
                # Keep one recoverable copy outside the active instructions.
                with tempfile.NamedTemporaryFile(dir=folder, delete=False) as tmp:
                    tmp.write(old.encode())
                os.replace(tmp.name, folder / ".previous")
            save(dest, old, source)
    if normalize(dest.read_bytes().decode()) != source:
        raise SystemExit("Installed skill differs from the bundled version.")
    return "verified" if same else "upgraded" if old is not None else "installed"
