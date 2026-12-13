import os
from pathlib import Path

from . import HOME, URL, cli, conflict


def skill_dir():
    return Path(os.getenv("CLAUDE_CONFIG_DIR", HOME / ".claude")) / "skills"


def install():
    args = ("claude", "mcp", "get", "ticket")
    r = cli(*args)
    if r.returncode:
        if cli(
            "claude",
            "mcp",
            "add",
            "--scope",
            "user",
            "--transport",
            "http",
            "ticket",
            URL,
        ).returncode:
            conflict()
        r = cli(*args)
    if (
        r.returncode
        or not any(line.strip() == f"URL: {URL}" for line in r.stdout.splitlines())
        or "User config" not in r.stdout
    ):
        conflict()
