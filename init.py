"""Initialize the tables in an existing local MySQL database."""

import getpass
import json
import os
import socket
import sys

import pymysql

from connection import CONFIG, ROOT, open_database, read_settings


def configure():
    if CONFIG.exists():
        return read_settings()
    if CONFIG.is_symlink() or CONFIG.resolve().is_relative_to(ROOT):
        raise ValueError("配置路径必须在项目外")
    if not sys.stdin.isatty():
        raise ValueError("首次配置请在交互终端运行")
    values = dict(
        port=int(input("本机 MySQL 端口 [3306] ").strip() or 3306),
        database=input("已创建的数据库名称 ").strip(),
        user=input("数据库登录名 ").strip(),
        password=getpass.getpass("登录口令（不会回显） "),
    )
    if not all(values.values()) or not 1 <= values["port"] <= 65535:
        raise ValueError("请填写完整连接信息")
    with open_database(values):
        pass
    CONFIG.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with os.fdopen(
        os.open(CONFIG, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600),
        "w",
        encoding="utf-8",
    ) as out:
        json.dump(values, out)
    return values


def initialize():
    with open_database(configure()) as conn, conn.cursor() as cur:
        for sql in (ROOT / "schema.sql").read_text(encoding="utf-8").split(";"):
            if sql.strip():
                cur.execute(sql)
        cur.execute(
            "SELECT id,agent,title,archive_day,created_at,updated_at,version,items,delivery,legacy,source_key FROM agent_tickets LIMIT 0"
        )
        cur.execute(
            "SELECT ticket_id,version,at_time,change_data FROM agent_ticket_events LIMIT 0"
        )
    print("工单表已就绪，已有记录保留。")


if __name__ == "__main__":
    with socket.socket() as check:
        if check.connect_ex(("127.0.0.1", 8787)) == 0:
            raise SystemExit("本机 8787 端口已占用，请先确认服务来源。")
    try:
        initialize()
    except pymysql.MySQLError as exc:
        raise SystemExit(
            f"MySQL 操作失败（错误码 {exc.args[0]}），请检查服务、连接配置和授权。"
        ) from None
    except (ValueError, OSError) as exc:
        raise SystemExit(str(exc)) from None
