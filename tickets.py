import json
from contextlib import contextmanager
from datetime import date, datetime
from zoneinfo import ZoneInfo

from connection import open_database

ZONE = ZoneInfo("Asia/Shanghai")
URL = "http://127.0.0.1:8787/"


def now():
    return datetime.now(ZONE).replace(tzinfo=None, microsecond=0)


def dump(v):
    return json.dumps(v, ensure_ascii=False, default=str, separators=(",", ":"))


@contextmanager
def cursor():
    with open_database() as db:
        with db.cursor() as c:
            yield c
        db.commit()


def check(ok, msg):
    if not ok:
        raise ValueError(msg)


def text(s, n):
    check(type(s) is str and 0 < len(s.strip()) <= n, f"需要 1 到 {n} 个字符")
    return s.strip()


def number(x):
    check(type(x) is int and 0 < x <= 4294967295, "编号或版本无效")
    return x


def decode(r):
    for k in ("items", "legacy"):
        if r.get(k):
            r[k] = json.loads(r[k])
    states = [x["state"] for x in r["items"] if x["state"] != "cancelled"]
    r.update(
        done=states.count("done"),
        total=len(states),
        cancelled_count=len(r["items"]) - len(states),
        url=URL + "?ticket=" + str(r["id"]),
    )
    r["state"] = (
        "cancelled"
        if r["cancel_reason"]
        else "delivered"
        if r["delivery"]
        else "blocked"
        if "blocked" in states
        else "todo"
        if set(states) == {"todo"}
        else "doing"
    )
    return r


# Cancellation is terminal, so the current version event holds its reason.
SOURCE = """agent_tickets t LEFT JOIN agent_ticket_events e
ON e.ticket_id=t.id AND e.version=t.version"""
CANCEL = "JSON_UNQUOTE(JSON_EXTRACT(e.change_data,'$.cancel_reason'))"
FIELDS = f"id,agent,title,archive_day,created_at,updated_at,t.version,items,delivery,legacy,{CANCEL} AS cancel_reason"


def get(c, id, lock=False):
    c.execute(
        f"SELECT {FIELDS} FROM {SOURCE} WHERE id=%s" + (" FOR UPDATE OF t" if lock else ""),
        (number(id),),
    )
    row = c.fetchone()
    check(row, "未找到工单")
    return decode(row)


def event(c, id, version, data):
    c.execute(
        "INSERT INTO agent_ticket_events VALUES (%s,%s,%s,%s)",
        (id, version, now(), dump(data)),
    )


def create(c, agent, title, tasks, *, legacy=None, key=None, day=None):
    agent, title = text(agent, 64), text(title, 120)
    check(type(tasks) is list and 1 <= len(tasks) <= 60, "请提供 1 到 60 项任务")
    ts = None if legacy else now()
    items = tasks if legacy else [dict(title=text(s, 180), state="todo") for s in tasks]
    delivery = (
        legacy["headline"]
        if legacy and all(i["state"] == "done" for i in items)
        else None
    )
    c.execute(
        """INSERT INTO agent_tickets(agent,title,archive_day,created_at,updated_at,version,items,delivery,legacy,source_key)
        VALUES (%s,%s,%s,%s,%s,1,%s,%s,%s,%s)""",
        (
            agent,
            title,
            day or ts.date(),
            ts,
            ts,
            dump(items),
            delivery,
            dump(legacy) if legacy else None,
            key,
        ),
    )
    id = c.lastrowid
    event(c, id, 1, dict(action="历史迁入" if legacy else "计划登记", count=len(items)))
    return get(c, id)


STATES = ("todo", "doing", "blocked", "done", "cancelled")


def change(c, name, a):
    r = get(c, a["id"], True)
    check(a["agent"] == r["agent"], "请使用工单所属 Agent")
    check(number(a["version"]) == r["version"], "版本已更新，请先读取工单")
    check(not r["delivery"], "已交付，不能继续修改")
    check(not r["cancel_reason"], "已废弃，不能继续修改")
    items = r["items"]
    if name == "ticket_update":
        idx = number(a["task"])
        check(idx <= len(items) and a["state"] in STATES, "任务编号或状态无效")
        check(items[idx - 1]["state"] != "cancelled", "事项已废弃")
        if a["state"] == "cancelled":
            check(r["total"] > 1, "最后一项请使用 ticket_cancel 废弃整单")
        note = text(a["note"], 600)
        items[idx - 1].update(state=a["state"], note=note)
        log = dict(action="进度更新", task=idx, state=a["state"], note=note)
    elif name == "ticket_add":
        check(len(items) < 60, "任务上限为 60 项")
        items.append(dict(title=text(a["title"], 180), state="todo"))
        log = dict(action="新增事项", task=len(items), note=items[-1]["title"])
    elif name == "ticket_cancel":
        reason = text(a["reason"], 600)
        r["archive_day"] = now().date()
        log = dict(action="整单废弃", note=reason, cancel_reason=reason)
    else:
        check(name == "ticket_finish", "未知操作")
        check(r["done"] == r["total"], "尚有未完成事项")
        r["delivery"] = text(a["summary"], 1600)
        r["archive_day"] = now().date()
        log = dict(action="交付归档", note=r["delivery"])
    c.execute(
        """UPDATE agent_tickets SET items=%s,version=version+1,updated_at=%s,archive_day=%s,delivery=%s WHERE id=%s""",
        (dump(items), now(), r["archive_day"], r["delivery"], r["id"]),
    )
    event(c, r["id"], r["version"] + 1, log)
    return get(c, r["id"])


def listing(
    c, day=None, agent=None, offset=0, query=None, status=None, *, preview=False
):
    cond = []
    params = []
    if day:
        cond.append("archive_day=%s")
        params.append(date.fromisoformat(day))
    if agent:
        cond.append("agent=%s")
        params.append(text(agent, 64))
    if query:
        cond.append("(locate(%s,title)>0 OR locate(%s,agent)>0 OR id=%s)")
        q = text(query, 120)
        num = q.upper().removeprefix("TK-")
        params.extend([q, q, int(num) if num.isdecimal() and len(num) < 11 else 0])
    if status:
        check(status in ("active", "delivered", "cancelled"), "状态无效")
        cond.append(
            {
                "active": f"delivery IS NULL AND {CANCEL} IS NULL",
                "delivered": "delivery IS NOT NULL",
                "cancelled": f"{CANCEL} IS NOT NULL",
            }[status]
        )
    check(type(offset) is int and 0 <= offset < 100000000, "分页无效")
    where = " WHERE " + " AND ".join(cond) if cond else ""
    c.execute(
        f"SELECT count(*) n,count(delivery) finished,count(distinct agent) agents FROM {SOURCE}"
        + where,
        params,
    )
    stats = c.fetchone()
    c.execute(
        f"SELECT {FIELDS} FROM {SOURCE}"
        + where
        + " ORDER BY archive_day DESC, delivery IS NULL DESC,updated_at DESC,id DESC LIMIT 25 OFFSET %s",
        params + [offset],
    )
    rows = []
    for row in c.fetchall():
        row = decode(row)
        entry = {
            k: v for k, v in row.items() if k not in ("items", "legacy", "delivery")
        }
        if preview:
            items = row["items"]
            rank = {"blocked": 0, "doing": 1, "todo": 2, "done": 3, "cancelled": 4}
            entry["preview"] = [
                {"title": t["title"], "state": t["state"]}
                for t in sorted(items, key=lambda t: rank[t["state"]])[:4]
            ]
            legacy = row["legacy"] or {}
            entry["metrics"] = legacy.get("metrics", {})
            entry["headline"] = (
                row["cancel_reason"]
                or row["delivery"]
                or legacy.get("headline")
                or next(
                    (
                        t.get("note")
                        for t in items
                        if t["state"] in ("doing", "blocked") and t.get("note")
                    ),
                    "",
                )
            )[:150]
        rows.append(entry)
    return dict(stats=stats, rows=rows, offset=offset, today=now().date())


def detail(c, id):
    row = get(c, id)
    c.execute(
        "SELECT at_time,version,change_data FROM agent_ticket_events WHERE ticket_id=%s ORDER BY version DESC LIMIT 100",
        (id,),
    )
    row["events"] = [
        dict(at=e["at_time"], version=e["version"], **json.loads(e["change_data"]))
        for e in c.fetchall()
    ]
    return row
