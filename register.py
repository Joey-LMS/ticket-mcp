import argparse
from pathlib import Path

import yaml

from clients import claude, codex, deepseek, opencode
from clients.skill import sync_skill


def main():
    options = {"codex": codex, "claude": claude, "opencode": opencode}
    p = argparse.ArgumentParser()
    p.add_argument("client", choices=[*options, "deepseek-harness"])
    p.add_argument("--config", type=Path)
    p.add_argument(
        "--verify-skill",
        action="store_true",
        help="Check the installed SKILL.md without changing client settings",
    )
    a = p.parse_args()
    if a.client == "deepseek-harness":
        if a.verify_skill:
            p.error("Harness uses manual skill configuration")
        if not a.config or not a.config.is_file():
            p.error("请指定现有 --config /path/to/cordis.yml")
        deepseek.install(a.config)
    else:
        if a.config:
            p.error("--config 仅用于 deepseek-harness")
        result = sync_skill(options[a.client], verify_only=a.verify_skill)
        print(f"{a.client} · ticket-report SKILL.md · {result}")
        if a.verify_skill:
            return
    print("Reload the client and verify skill discovery and ticket_list separately.")


if __name__ == "__main__":
    try:
        main()
    except (yaml.YAMLError, ValueError, KeyError, TypeError, OSError) as exc:
        raise SystemExit(
            f"无法处理配置（{type(exc).__name__}），请检查格式和权限。"
        ) from None
