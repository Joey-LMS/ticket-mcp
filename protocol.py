import sqlite3

import pymysql

import notes
import todos
from tickets import (
    STATES,
    change,
    check,
    create,
    cursor,
    detail,
    dump,
    listing,
)

S = {"type": "string"}
POSITIVE_INT = {"type": "integer", "minimum": 1}
agent = {"agent": S}
write = {**agent, "id": POSITIVE_INT, "version": POSITIVE_INT}


def tool(name, desc, props, required=None):
    return dict(
        name=name,
        description=desc,
        inputSchema=dict(
            type="object",
            properties=props,
            required=list(props) if required is None else required,
            additionalProperties=False,
        ),
        annotations=dict(
            readOnlyHint=name
            in (
                "todo_get",
                "todo_list",
                "ticket_get",
                "ticket_list",
                "note_get",
                "note_list",
                "note_search",
                "note_export",
            ),
            destructiveHint=name
            in ("todo_delete", "todo_update", "ticket_cancel", "ticket_update", "note_archive", "note_update"),
            openWorldHint=False,
        ),
    )


tools = [
    tool(
        "ticket_create",
        "按用户和项目规则决定是否建单，tasks 按执行顺序排列。",
        {
            **agent,
            "title": S,
            "tasks": {"type": "array", "items": S, "minItems": 1, "maxItems": 60},
        },
    ),
    tool(
        "ticket_list",
        "按归档日期 YYYY-MM-DD、Agent 或状态查工单，每次返回 25 张。",
        {
            **agent,
            "day": S,
            "status": {"type": "string", "enum": ["active", "delivered", "cancelled"]},
            "offset": {"type": "integer", "minimum": 0},
            "query": S,
        },
        [],
    ),
    tool(
        "ticket_get",
        "查看一张工单的任务、最新版本和最近 100 次更新。",
        {"id": POSITIVE_INT},
    ),
    tool(
        "ticket_update",
        "废弃单项用 cancelled 并在 note 写原因，不能恢复。开始、受阻、完成时按 1 起算的任务编号更新，note 记录实际进展，version 为上次返回版本。",
        {
            **write,
            "task": POSITIVE_INT,
            "state": {"type": "string", "enum": list(STATES)},
            "note": S,
        },
    ),
    tool(
        "ticket_cancel",
        "废弃整单并锁定，reason 必填。保留历史，不停止进程。",
        {**write, "reason": S},
    ),
    tool("ticket_add", "追加新确认的事项。", {**write, "title": S}),
    tool(
        "ticket_finish",
        "所有未废弃事项完成后提交真实结果与验证边界，按 UTC+08:00 的交付日归档并锁定。",
        {**write, "summary": S},
    ),
]


tools.extend(notes.specs(tool))
tools.extend(todos.specs(tool))


def invoke(name, a):
    spec = next((x["inputSchema"] for x in tools if x["name"] == name), None)
    check(
        spec
        and type(a) is dict
        and set(spec["required"]) <= a.keys() <= spec["properties"].keys(),
        "工具名或参数不正确",
    )
    if name.startswith("todo_"):
        return todos.invoke(name, a)
    if name.startswith("note_"):
        return notes.invoke(name, a)
    with cursor() as c:
        if name == "ticket_create":
            return create(c, **a)
        if name == "ticket_list":
            return listing(c, **a)
        if name == "ticket_get":
            return detail(c, **a)
        return change(c, name, a)


def rpc(msg):
    method = msg.get("method")
    p = msg.get("params", {})
    if method == "initialize":
        v = p.get("protocolVersion")
        return dict(
            protocolVersion=v
            if v in ("2025-03-26", "2025-06-18", "2025-11-25")
            else "2025-06-18",
            capabilities={"tools": {}},
            serverInfo=dict(name="ticket", version="1.0.0"),
            instructions="按用户和项目规则决定是否建单。已有工单及时更新任务，完成后交付。禁止写入敏感凭据。",
        )
    if method == "ping":
        return {}
    if method == "tools/list":
        return dict(tools=tools)
    if method == "tools/call":
        try:
            result = invoke(p.get("name"), p.get("arguments", {}))
            return dict(content=[dict(type="text", text=dump(result))])
        except (
            ValueError,
            TypeError,
            AttributeError,
            OSError,
            KeyError,
            sqlite3.Error,
            pymysql.MySQLError,
        ) as exc:
            error = (
                str(exc)
                if isinstance(exc, ValueError)
                else "数据库不可用或请求无效，请查询后再试"
            )
            return dict(isError=True, content=[dict(type="text", text=error)])
    raise LookupError
