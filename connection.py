"""Local configuration always lives outside the project."""

import json
import os
from pathlib import Path

import pymysql

CONFIG_DIR = (
    Path(os.environ["LOCALAPPDATA"]) if os.name == "nt" else Path.home() / ".config"
)
CONFIG = CONFIG_DIR / "ticket-mcp" / "connection.json"
ROOT = Path(__file__).resolve().parent


def read_settings():
    if CONFIG.resolve().is_relative_to(ROOT) or CONFIG.is_symlink():
        raise ValueError("连接配置必须存放在项目外，且不能是符号链接")
    if not CONFIG.is_file():
        raise ValueError("请先运行 init.py")
    if os.name == "posix" and CONFIG.stat().st_mode & 0o077:
        raise ValueError("连接文件权限过宽，请设为 600")
    data = json.loads(CONFIG.read_text(encoding="utf-8"))
    if not isinstance(data, dict) or set(data) != {
        "user",
        "password",
        "database",
        "port",
    }:
        raise ValueError("连接配置格式错误")
    return data


def open_database(settings=None):
    return pymysql.connect(
        host="127.0.0.1",
        **(settings if settings is not None else read_settings()),
        charset="utf8mb4",
        cursorclass=pymysql.cursors.DictCursor,
        connect_timeout=3,
        read_timeout=6,
        write_timeout=6,
    )
