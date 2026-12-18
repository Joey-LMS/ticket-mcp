"""Read-only verification of the local ticket endpoint."""

import json
from urllib.request import ProxyHandler, Request, build_opener

URL = "http://127.0.0.1:8787/mcp"


def request(method, **params):
    data = json.dumps(dict(jsonrpc="2.0", id=1, method=method, params=params)).encode()
    with build_opener(ProxyHandler({})).open(
        Request(
            URL,
            data,
            {
                "Content-Type": "application/json",
                "Accept": "application/json, text/event-stream",
            },
        ),
        timeout=8,
    ) as res:
        return json.load(res)["result"]


def main():
    info = request(
        "initialize",
        protocolVersion="2025-06-18",
        capabilities={},
        clientInfo={"name": "ticket-check", "version": "1"},
    )
    if info["serverInfo"]["name"] != "ticket":
        raise SystemExit("服务名称不匹配")
    names = {t["name"] for t in request("tools/list")["tools"]}
    tickets = {
        "ticket_" + k
        for k in ("create", "update", "add", "finish", "cancel", "list", "get", "export", "mark",
                  "report_write", "report_get", "report_export", "report_discard")
    }
    notes = {
        "note_" + k
        for k in (
            "create",
            "update",
            "list",
            "get",
            "search",
            "archive",
            "restore",
            "export",
        )
    }
    todos = {"todo_" + k for k in ("create", "list", "get", "update", "delete", "restore")}
    if not (tickets | notes | todos) <= names:
        raise SystemExit("工具不全，请检查服务版本")
    for name in ("ticket_list", "note_list", "todo_list"):
        result = request("tools/call", name=name, arguments={})
        if result.get("isError") or "rows" not in json.loads(
            result["content"][0]["text"]
        ):
            raise SystemExit(name + " 查询失败")
    print(f"OK · ticket {info['serverInfo']['version']} · {len(names)} tools · ticket_list + note_list + todo_list")


if __name__ == "__main__":
    main()
