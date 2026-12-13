import json
import os
from pathlib import Path

from . import HOME, URL, conflict, save


def skill_dir():
    return Path(os.getenv("XDG_CONFIG_HOME", HOME / ".config")) / "opencode" / "skills"


def install():
    root = skill_dir().parent
    if (
        os.getenv("OPENCODE_CONFIG")
        or os.getenv("OPENCODE_CONFIG_DIR")
        or any(
            (root / n).exists()
            for n in ["opencode.jsonc", "config.json", "opencode.toml"]
        )
    ):
        raise SystemExit("检测到自定义或其他格式配置，请按 README 合并。")
    path = root / "opencode.json"
    old = path.read_bytes().decode() if path.exists() else None
    data = json.loads(old.removeprefix("\ufeff")) if old is not None else {}
    servers = data.setdefault("mcp", {})
    if "ticket" in servers:
        entry = servers["ticket"]
        if (
            not isinstance(entry, dict)
            or entry.get("type") != "remote"
            or entry.get("url") != URL
            or not entry.get("enabled", True)
        ):
            conflict()
        return
    servers["ticket"] = {"type": "remote", "url": URL, "enabled": True, "oauth": False}
    save(path, old, json.dumps(data, indent=2, ensure_ascii=False) + "\n")
