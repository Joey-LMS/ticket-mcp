import json
import os
from pathlib import Path

from . import HOME, URL, cli, conflict


def skill_dir():
    return Path(os.getenv("CODEX_HOME", HOME / ".codex")) / "skills"


def install():
    r = cli("codex", "mcp", "get", "ticket", "--json")
    if r.returncode:
        if cli("codex", "mcp", "add", "ticket", "--url", URL).returncode:
            conflict()
        r = cli("codex", "mcp", "get", "ticket", "--json")
    if r.returncode:
        conflict()
    item = json.loads(r.stdout)
    if not item.get("enabled") or item["transport"].get("url") != URL:
        conflict()
