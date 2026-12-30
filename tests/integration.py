"""Exercise the release binary against a disposable local MySQL container.

Build with cargo build --release --locked first. Use --png for Node/Chrome.
No installed service or user configuration is used.
"""

import argparse
import base64
import json
import os
import re
import secrets
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from http.client import HTTPConnection
from pathlib import Path
from threading import Barrier

from chat import check_chat
from extra import check_extra
from marks import check_marks, check_saved_mark
from reports import check_reports, check_saved_report

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target" / "release" / ("ticket-mcp.exe" if os.name == "nt" else "ticket-mcp")
LOOPBACK = "127.0.0.1"


def docker(*args, env=None):
    return subprocess.check_output(["docker", *args], text=True, env=env).strip()


@contextmanager
def database(folder):
    endpoint = os.getenv("DOCKER_HOST")
    if not endpoint or os.getenv("DOCKER_CONTEXT"):
        endpoint = docker("context", "inspect", "--format", "{{.Endpoints.docker.Host}}")
    if not endpoint.startswith(("unix://", "npipe:////./pipe/")):
        raise RuntimeError("A local Docker socket is required")

    settings = {
        "user": "u" + secrets.token_hex(6),
        "database": "ticket_test",
        "password": secrets.token_urlsafe(24),
    }
    env = {**os.environ, "MYSQL_ROOT_PASSWORD": secrets.token_urlsafe(24)}
    for key, value in settings.items():
        env["MYSQL_" + key.upper()] = value
    cid = docker(
        "run",
        "--rm",
        "--detach",
        "--name",
        "ticket-test-" + secrets.token_hex(8),
        "--publish",
        f"{LOOPBACK}::3306",
        "-e",
        "MYSQL_ROOT_PASSWORD",
        "-e",
        "MYSQL_DATABASE",
        "-e",
        "MYSQL_USER",
        "-e",
        "MYSQL_PASSWORD",
        "mysql:8.0.46",
        env=env,
    )
    try:
        host, port = docker("port", cid, "3306/tcp").split(":")
        assert host == LOOPBACK
        config = folder / "connection.json"
        with os.fdopen(os.open(config, os.O_WRONLY | os.O_EXCL | os.O_CREAT, 0o600), "w") as out:
            json.dump({**settings, "port": int(port)}, out)

        def sql(statement):
            # Test SQL runs only inside this container. No password in argv.
            result = subprocess.run(
                [
                    "docker",
                    "exec",
                    "-i",
                    cid,
                    "sh",
                    "-ec",
                    (
                        'export MYSQL_PWD="$MYSQL_PASSWORD"; exec mysql --protocol=TCP '
                        '--default-character-set=utf8mb4 -NB -u "$MYSQL_USER" "$MYSQL_DATABASE"'
                    ),
                ],
                input=statement,
                encoding="utf-8",
                capture_output=True,
                timeout=15,
                check=True,
            )
            return result.stdout.strip()

        deadline = time.monotonic() + 90
        while True:
            try:
                assert sql("SELECT 1") == "1"
                break
            except subprocess.CalledProcessError:
                if time.monotonic() >= deadline:
                    raise RuntimeError("MySQL did not start") from None
                time.sleep(0.5)
        yield config, sql
    finally:
        docker("stop", cid)


@contextmanager
def service(config):
    runtime = Path(os.getenv("TICKET_TEST_RUNTIME", ROOT / ".runtime")).resolve()
    args = [
        "--port",
        "0",
        "--config",
        config,
        "--data-dir",
        config.parent / "data",
        "--runtime-dir",
        runtime,
    ]
    subprocess.run([BINARY, "init", *args], check=True, timeout=20, stdin=subprocess.DEVNULL)
    # Only use the endpoint reported by this exact process after a successful bind.
    log = config.parent / "startup.log"
    with log.open("wb") as output:
        child = subprocess.Popen([BINARY, "serve", *args], stdout=output, stdin=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + 15
        while child.poll() is None and time.monotonic() < deadline:
            match = re.search(rb"http://127\.0\.0\.1:(\d+)/", log.read_bytes())
            if match:
                yield int(match[1])
                return
            time.sleep(0.05)
        raise RuntimeError("Test server did not start")
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()


class Client:
    def __init__(self, port):
        self.port = port
        self.url = f"http://{LOOPBACK}:{port}"

    def request(self, path, payload=None, *, headers=None, status=200):
        conn = HTTPConnection(LOOPBACK, self.port, timeout=30)
        try:
            data = None if payload is None else json.dumps(payload).encode()
            conn.request(
                "GET" if data is None else "POST",
                path,
                data,
                {"Content-Type": "application/json", **(headers or {})},
            )
            res = conn.getresponse()
            body = res.read()
            assert res.status == status, (path, res.status, status)
            return body
        finally:
            conn.close()

    def get(self, path):
        return json.loads(self.request(path))

    def rpc(self, method, **params):
        msg = {"id": 1, "jsonrpc": "2.0", "method": method, "params": params}
        response = json.loads(self.request("/mcp", msg))
        assert response["id"] == 1 and response["jsonrpc"] == "2.0"
        return response["result"]

    def call(self, name, **args):
        result = self.rpc("tools/call", name="ticket_" + name, arguments=args)
        assert not result.get("isError"), (name, result)
        return json.loads(result["content"][0]["text"])

    def reject(self, name, **args):
        result = self.rpc("tools/call", name="ticket_" + name, arguments=args)
        assert result.get("isError") is True, name
        return result["content"][0]["text"]


def check_protocol(api):
    assert api.rpc("initialize", protocolVersion="2025-06-18")["serverInfo"]["name"] == "ticket"
    tools = {t["name"]: t["inputSchema"] for t in api.rpc("tools/list")["tools"]}
    assert len(tools) == 32
    assert set(tools["ticket_mark"]["properties"]) == {"id", "version", "starred", "conclusion"}
    assert set(tools["ticket_mark"]["required"]) == {"id", "version"}
    assert tools["ticket_list"]["properties"]["starred"]["type"] == "boolean"
    finish = tools["ticket_finish"]
    assert "conclusion" not in finish["required"]
    assert finish["properties"]["conclusion"]["maxLength"] == 1600
    assert "report" in finish["properties"] and "report" not in finish["required"]
    assert {t for t in tools if t.startswith("ticket_")} == {
        "ticket_" + name
        for name in (
            "create", "get", "list", "update", "add", "finish", "cancel", "export", "mark",
            "report_write", "report_get", "report_discard", "report_export",
        )
    }
    for headers in (
        {"Origin": "https://example.invalid"},
        {"Host": "example.invalid"},
        {"Sec-Fetch-Site": "cross-site"},
    ):
        api.request("/api/archive", headers=headers, status=403)
        api.request(
            "/mcp", {"jsonrpc": "2.0", "id": 1, "method": "ping"}, headers=headers, status=403
        )
    api.request("/mcp", status=405)
    api.request("/mcp", {"jsonrpc": "1.0", "id": 1}, status=400)
    api.request("/api/tickets?offset=-1", status=400)
    api.reject("list", offset=True)
    api.reject("get", id=0)
    api.reject("export", id=1, version=1)
    api.reject("create", agent="demo", title="Test", tasks=[])
    assert api.call("list")["stats"] == {"n": 0, "agents": 0, "finished": 0}


def check_transactions(api, sql):
    row = api.call("create", agent="demo", title="流程", tasks=["A"])
    key = {"id": row["id"], "agent": row["agent"]}
    ticket = row["id"]
    assert row["url"] == f"{api.url}/?ticket={ticket}" and row["state"] == "todo"
    assert row["created_at"][:10] == row["archive_day"]
    api.reject("finish", **key, version=1, summary="incomplete")
    api.reject("add", id=ticket, agent="other", version=1, title="B")
    gate = Barrier(2)

    def add(title):
        gate.wait(timeout=5)
        return api.rpc(
            "tools/call", name="ticket_add", arguments={**key, "version": 1, "title": title}
        )

    with ThreadPoolExecutor(2) as pool:
        attempts = list(pool.map(add, ["B", "C"]))
    errors = [r for r in attempts if r.get("isError")]
    assert len(errors) == 1 and "版本" in errors[0]["content"][0]["text"]
    before = api.call("get", id=ticket)
    assert before["version"] == 2 and len(before["items"]) == len(before["events"]) == 2

    # Reserve the next event key to force the INSERT to fail *after* the UPDATE.
    sql(f"INSERT INTO agent_ticket_events VALUES ({ticket},3,NOW(),JSON_OBJECT())")
    error = api.reject("update", **key, version=2, task=1, state="done", note="rollback")
    assert "数据库" in error and "INSERT" not in error
    sql(f"DELETE FROM agent_ticket_events WHERE ticket_id={ticket} AND version=3")
    assert api.call("get", id=ticket) == before

    def update(v, n, state):
        return api.call("update", **key, version=v, task=n, state=state, note="进展")

    assert update(2, 1, "blocked")["state"] == "blocked"
    preview = api.get(f"/api/tickets?query=TK-{ticket:04}")["rows"][0]
    assert preview["headline"] == "进展" and preview["preview"][0]["state"] == "blocked"
    assert update(3, 2, "cancelled")["cancelled_count"] == 1
    for task, state in [(2, "done"), (1, "cancelled")]:
        api.reject("update", **key, version=4, task=task, state=state, note="invalid")
    assert update(4, 1, "done")["done"] == 1
    delivered = api.call("finish", **key, version=5, summary="已交付")
    assert "conclusion" not in delivered
    assert "report" not in delivered
    assert (
        delivered["state"] == "delivered"
        and delivered["archive_day"] == delivered["updated_at"][:10]
    )
    api.reject("cancel", **key, version=6, reason="locked")
    result = api.call("get", id=ticket)
    assert api.get(f"/api/detail?id={ticket}") == result
    assert [event["version"] for event in result["events"]] == [6, 5, 4, 3, 2, 1]

    other = api.call("create", agent="demo", title="取消", tasks=["A"])
    key = {"id": other["id"], "agent": "demo"}
    cancelled = api.call("cancel", **key, version=1, reason="重复")
    assert cancelled["state"] == "cancelled" and cancelled["delivery"] is None
    api.reject("add", **key, version=2, title="locked")
    assert api.get("/api/tickets?status=cancelled")["rows"][0]["headline"] == "重复"
    assert not api.call("list", status="active")["rows"]
    assert api.call("list", status="delivered")["rows"][0]["id"] == ticket
    return result


def check_conclusion(api, sql):
    row = api.call("create", agent="demo", title="窗口对照", tasks=["核对样本"])
    key = {"id": row["id"], "agent": row["agent"]}
    ticket = row["id"]
    summary = "已核对相同区间内的两组样本。"
    finding = "短窗口的结果更稳定，长窗口仍需要补充样本。\n边界 < 5% & 仅供对照。" + "例🌱" * 60
    api.reject("finish", **key, version=1, summary=summary, conclusion=finding)
    api.call("update", **key, version=1, task=1, state="done", note="已复算")
    before = api.call("get", id=ticket)
    for invalid in (None, False, 42, "  \n", "结" * 1601):
        api.reject("finish", **key, version=2, summary=summary, conclusion=invalid)
    assert api.call("get", id=ticket) == before

    # The conclusion and the summary must commit together or neither can survive.
    sql(f"INSERT INTO agent_ticket_events VALUES ({ticket},3,NOW(),JSON_OBJECT())")
    api.reject("finish", **key, version=2, summary=summary, conclusion=finding)
    sql(f"DELETE FROM agent_ticket_events WHERE ticket_id={ticket} AND version=3")
    assert api.call("get", id=ticket) == before
    delivered = api.call("finish", **key, version=2, summary=summary, conclusion=" " + finding + " ")
    assert delivered["delivery"] == summary and delivered["conclusion"] == finding
    api.reject("finish", **key, version=3, summary="改写", conclusion="已锁定")
    detail = api.call("get", id=ticket)
    assert detail == api.get(f"/api/detail?id={ticket}")
    assert detail["conclusion"] == finding and detail["delivery"] == summary
    assert "report" not in detail
    assert detail["events"][0]["note"] == summary
    assert "conclusion" not in detail["events"][0]
    preview = api.get(f"/api/tickets?query=TK-{ticket:04}")["rows"][0]
    assert preview["headline"] == summary and preview["conclusion"] == finding[:150]
    assert "conclusion" not in api.call("list", query=f"TK-{ticket:04}")["rows"][0]
    return detail


def check_legacy(api, sql):
    # Imported rows have a day but no exact creation/update times.
    values = [
        f"""('archive','Receipt {n}','2001-01-02',1,
             JSON_ARRAY(JSON_OBJECT('title','Done','state','done')), 'Imported',
             JSON_OBJECT('headline','Imported','metrics',JSON_OBJECT('items',1)), 'import-{n}')"""
        for n in range(26)
    ]
    sql(
        """INSERT INTO agent_tickets
           (agent,title,archive_day,version,items,delivery,legacy,source_key) VALUES """
        + ",".join(values)
        + """;
           INSERT INTO agent_ticket_events
           SELECT id,1,NOW(),JSON_OBJECT('action','历史迁入','count',1)
           FROM agent_tickets WHERE agent='archive'"""
    )
    archive = api.get("/api/archive")
    assert archive["days"][-1] == {"day": "2001-01-02", "n": 26}
    assert archive["agents"] == ["archive", "demo"]
    first = api.call("list", day="2001-01-02", status="delivered")
    assert first["stats"] == {"n": 26, "finished": 26, "agents": 1}
    assert len(first["rows"]) == 25 and "preview" not in first["rows"][0]
    second = api.get("/api/tickets?agent=archive&offset=25")
    assert len(second["rows"]) == 1
    old = second["rows"][0]
    detail = api.call("get", id=old["id"])
    assert "conclusion" not in old and "conclusion" not in detail
    assert "report" not in old and "report" not in detail
    assert old["id"] < first["rows"][-1]["id"]
    assert old["metrics"] == {"items": 1} and old["headline"] == "Imported"
    assert old["created_at"] is None and old["updated_at"] is None
    assert detail["events"][0]["action"] == "历史迁入"
    return detail


def check_png(api, row):
    ticket = row["id"]
    version = row["version"]
    result = api.rpc("tools/call", name="ticket_export", arguments={"id": ticket})
    assert not result.get("isError"), result
    meta, image = result["content"]
    path = f"/api/ticket.png?id={ticket}&version={version}"
    assert json.loads(meta["text"]) == {
        "filename": f"TK-{ticket:04}.png",
        "id": ticket,
        "version": version,
        "url": api.url + path,
    }
    assert image["type"] == "image" and image["mimeType"] == "image/png"
    for data in [base64.b64decode(image["data"], validate=True), api.request(path)]:
        assert data.startswith(b"\x89PNG\r\n\x1a\n") and b"IEND" in data[-12:]
    api.request(f"/api/ticket.png?id={ticket}&version={version - 1}", status=400)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--png", action="store_true", help="Also render and download a ticket")
    args = parser.parse_args()
    if not __debug__:
        raise SystemExit("Assertions are required")
    if not BINARY.is_file():
        raise SystemExit("Run cargo build --release --locked first")
    with tempfile.TemporaryDirectory() as tmp, database(Path(tmp)) as (config, sql):
        with service(config) as port:
            api = Client(port)
            check_protocol(api)
            row = check_transactions(api, sql)
            research = check_conclusion(api, sql)
            legacy = check_legacy(api, sql)
            report = check_reports(api, sql)
            if args.png:
                check_png(api, row)
                check_png(api, research)
                check_png(api, report)
            marked = check_marks(api, sql, legacy, report)
            if args.png:
                check_png(api, marked)
            check_extra(api.url)
            check_chat(api.url, config.parent / "data")
        with service(config) as port:
            api = Client(port)
            check_saved_report(api, report["id"])
            check_saved_mark(api, marked)
    print(
        "PASS · ticket HTTP/MCP, marks, conclusions, reports, restart, concurrency, rollback, "
        "archive, pagination, legacy, access guards"
    )
    print("PNG · " + ("PASS" if args.png else "not run (use --png)"))


if __name__ == "__main__":
    main()
