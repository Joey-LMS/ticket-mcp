"""Personal checklists, shared by the local board and MCP."""
import json
import logging
import sqlite3
import time
from contextlib import closing
from datetime import date, timedelta
from pathlib import Path

from tickets import URL, check, dump, now, number, text

DB = Path.home() / ".local/share/ticket-mcp/todos.sqlite3"


def initialize():
    DB.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    DB.touch(mode=0o600, exist_ok=True)
    with closing(sqlite3.connect(DB)) as db:
        db.executescript("""
            CREATE TABLE IF NOT EXISTS todos (
                id INTEGER PRIMARY KEY, agent TEXT NOT NULL, title TEXT NOT NULL,
                created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                version INTEGER NOT NULL, items TEXT NOT NULL, completed INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS changes (
                todo_id INTEGER, version INTEGER, at_time TEXT, action TEXT, note TEXT,
                PRIMARY KEY(todo_id, version)
            );
            CREATE TABLE IF NOT EXISTS trash (
                todo_id INTEGER PRIMARY KEY, expires_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS todo_sequence (key INTEGER PRIMARY KEY, last_id INTEGER);
            INSERT OR IGNORE INTO todo_sequence SELECT 1,coalesce(max(id),0) FROM todos;
        """)


def janitor():
    while True:
        try:
            with closing(sqlite3.connect(DB)) as db, db:
                db.execute("BEGIN IMMEDIATE")
                expired = "SELECT todo_id FROM trash WHERE expires_at<=?"
                cutoff = (str(now()),)
                db.execute(f"DELETE FROM changes WHERE todo_id IN ({expired})", cutoff)
                db.execute(f"DELETE FROM todos WHERE id IN ({expired})", cutoff)
                db.execute("DELETE FROM trash WHERE expires_at<=?", cutoff)
        except sqlite3.Error:
            logging.exception("待办回收站清理失败")
        time.sleep(60)


SOURCE = "todos LEFT JOIN trash ON todos.id=trash.todo_id"



def specs(tool):
    string = {"type": "string"}
    positive = {"type": "integer", "minimum": 1}
    item = {"type": "object", "properties": {"title": string, "done": {"type": "boolean"}},
            "required": ["title", "done"], "additionalProperties": False}
    return [
        tool("todo_create", "创建个人待办。可只给标题，或附 1 到 60 个分项。",
             {"agent": string, "title": string, "tasks": {"type": "array", "items": string}},
             ["agent", "title"]),
        tool("todo_list", "查询个人待办，每页 25 张。默认排除回收站，status=trash 单独查询已删除项。",
             {"query": string, "agent": string, "day": string,
              "status": {"type": "string", "enum": ["active", "done", "trash"]},
              "offset": {"type": "integer", "minimum": 0}}, []),
        tool("todo_delete", "用户明确要求删除整张待办时使用，移入回收站，7 天后永久清理。",
             {"id": positive, "version": positive}),
        tool("todo_restore", "恢复回收站内的待办，保留原进度。",
             {"id": positive, "version": positive}),
        tool("todo_get", "读取待办、版本和最近 100 次更新。", {"id": positive}),
        tool("todo_update", "按最新版本修改待办。task 从 1 开始，与 done 一起使用。也可改标题或用完整 items 替换清单，保留其他分项及完成状态。",
             {"id": positive, "version": positive, "task": positive, "done": {"type": "boolean"},
              "title": string, "items": {"type": "array", "items": item}}, ["id", "version"]),
    ]


def unpack(row):
    check(row is not None, "未找到待办")
    result = dict(row)
    result.pop("todo_id")
    result["deleted"] = result["expires_at"] is not None
    check(not result["deleted"] or result["expires_at"] > str(now()), "待办已过期")
    items = json.loads(result["items"])
    result.update(items=items, archive_day=result["created_at"][:10],
                  state="delivered" if result.pop("completed") else
                  "doing" if any(i["state"] == "done" for i in items) else "todo",
                  done=sum(i["state"] == "done" for i in items), total=len(items),
                  cancelled_count=0, url=URL + "todos?todo=" + str(result["id"]))
    return result


def get(db, id):
    result = unpack(db.execute(f"SELECT * FROM {SOURCE} WHERE id=?", (number(id),)).fetchone())
    result["events"] = [dict(row) for row in db.execute(
        "SELECT at_time AS at,version,action,note FROM changes WHERE todo_id=? ORDER BY version DESC LIMIT 100", (id,))]
    return result


def listing(db, status=None, query=None, agent=None, day=None, offset=0):
    check(type(offset) is int and 0 <= offset < 100000000, "分页无效")
    filters, values = ["expires_at IS NULL"], []
    if status == "trash":
        filters, values = ["expires_at>?"], [str(now())]
    elif status is not None:
        check(status in ("active", "done"), "状态无效")
        filters.append("completed=?")
        values.append(status == "done")
    if day:
        filters.append("substr(created_at,1,10)=?")
        values.append(date.fromisoformat(day).isoformat())
    if agent:
        filters.append("agent=?")
        values.append(text(agent, 64))
    if query:
        filters.append("""(instr(lower(title),lower(?)) OR instr(lower(agent),lower(?))
            OR EXISTS (SELECT 1 FROM json_each(todos.items)
                       WHERE instr(lower(json_extract(value,'$.title')),lower(?))) OR cast(id AS TEXT)=?)""")
        values.extend([text(query, 120)] * 4)
    where = " WHERE " + " AND ".join(filters) if filters else ""
    count = db.execute(f"SELECT count(*) FROM {SOURCE}" + where, values).fetchone()[0]
    rows = [unpack(row) for row in db.execute(f"SELECT * FROM {SOURCE}" + where +
            " ORDER BY created_at DESC,id DESC LIMIT 25 OFFSET ?", [*values, offset])]
    return dict(rows=rows, stats=dict(n=count), today=now().date(), offset=offset)


def validate_items(items):
    check(type(items) is list and 1 <= len(items) <= 60, "请提供 1 到 60 项待办")
    result = []
    for item in items:
        check(type(item) is dict and set(item) == {"title", "done"} and type(item["done"]) is bool,
              "每项需提供 title 和布尔值 done")
        result.append(dict(title=text(item["title"], 180), state="done" if item["done"] else "todo"))
    return result


def save(db, name, args):
    ts = str(now())
    if name == "todo_create":
        title = text(args["title"], 120)
        tasks = args.get("tasks", [title])
        check(type(tasks) is list, "分项必须为列表")
        items = validate_items([dict(title=t, done=False) for t in tasks])
        # Expired links must never resolve to a newly created checklist.
        db.execute("UPDATE todo_sequence SET last_id=last_id+1 WHERE key=1")
        id = db.execute("SELECT last_id FROM todo_sequence WHERE key=1").fetchone()[0]
        db.execute("INSERT INTO todos VALUES(?,?,?,?,?,1,?,0)",
                   (id, text(args["agent"], 64), title, ts, ts, dump(items)))
        version, action, note = 1, "创建待办", title
    else:
        id = number(args["id"])
        current = get(db, id)
        check(number(args["version"]) == current["version"], "待办已更新，请重新打开后再编辑")
        version = current["version"] + 1
        title = text(args.get("title", current["title"]), 120)
        items = current["items"]
        check(current["deleted"] == (name == "todo_restore"), "待办状态已变化，请刷新")
        if name == "todo_delete":
            expiry = str(now() + timedelta(days=7))
            db.execute("INSERT INTO trash VALUES(?,?)", (id, expiry))
            action, note = "移入回收站", f"{expiry} 前可恢复"
        elif name == "todo_restore":
            db.execute("DELETE FROM trash WHERE todo_id=?", (id,))
            action, note = "恢复待办", title
        elif "task" in args or "done" in args:
            check(set(args) == {"id", "version", "task", "done"} and type(args["done"]) is bool,
                  "请同时指定 task 和 done，单独更新勾选状态")
            index = number(args["task"]) - 1
            check(index < len(items), "分项编号无效")
            items[index]["state"] = "done" if args["done"] else "todo"
            action, note = "完成" if args["done"] else "重新打开", items[index]["title"]
        else:
            check("title" in args or "items" in args, "请提供修改内容")
            if "items" in args:
                items = validate_items(args["items"])
            elif len(items) == 1 and items[0]["title"] == current["title"]:
                items[0]["title"] = title
            action, note = "编辑清单", f"{title} · {len(items)} 项"
        complete = all(i["state"] == "done" for i in items)
        db.execute("UPDATE todos SET title=?,updated_at=?,version=?,items=?,completed=? WHERE id=?",
                   (title, ts, version, dump(items), complete, id))
    db.execute("INSERT INTO changes VALUES(?,?,?,?,?)", (id, version, ts, action, note))
    return get(db, id)


def invoke(name, args):
    with closing(sqlite3.connect(DB)) as db, db:
        db.row_factory = sqlite3.Row
        if name == "archive":
            db.execute("BEGIN")
            scope = "expires_at IS NULL"
            values = ()
            if args.get("trash"):
                scope, values = "expires_at>?", (str(now()),)
            days = db.execute(f"SELECT substr(created_at,1,10) day,count(*) n FROM {SOURCE} WHERE {scope} GROUP BY day ORDER BY day DESC", values)
            return dict(days=[dict(r) for r in days], agents=[r[0] for r in db.execute(f"SELECT DISTINCT agent FROM {SOURCE} WHERE {scope} ORDER BY agent", values)])
        if name == "todo_get":
            db.execute("BEGIN")
            return get(db, **args)
        if name == "todo_list":
            db.execute("BEGIN")
            return listing(db, **args)
        check(name in ("todo_create", "todo_update", "todo_delete", "todo_restore"), "未知操作")
        db.execute("BEGIN IMMEDIATE")
        return save(db, name, args)
