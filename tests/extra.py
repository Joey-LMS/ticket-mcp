"""Checklist and notebook integration tests for the isolated HTTP service."""

import base64
import io
import json
import os
import urllib.error
import urllib.request
import zipfile


def check_extra(base_url):
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    png = b"\x89PNG\r\n\x1a\n"
    seen = set()

    def request(path, msg=None, status=200, binary=False):
        headers = {"Content-Type": "application/json"}
        if path in ("/todos-api", "/notes-api"):
            headers["Origin"] = base_url
        req = urllib.request.Request(
            base_url + path, json.dumps(msg).encode() if msg is not None else None, headers
        )
        try:
            result = client.open(req, timeout=25)
        except urllib.error.HTTPError as exc:
            result = exc
        with result:
            assert result.status == status, (path, result.status, result.read()[:100])
            return result.read() if binary else json.load(result)

    def call(name, *, error=False, **args):
        result = request("/mcp", {
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": args},
        })["result"]
        assert bool(result.get("isError")) == error, (name, result)
        seen.add(name)
        if not error:
            return json.loads(result["content"][0]["text"])

    def key(row):
        return {"id": row["id"], "version": row["version"]}

    for path in ("/", "/todos", "/notes", "/app.js", "/todos.js", "/notes.js",
                 "/notes-icon.svg", "/receipt.js", "/style.css", "/notes.css"):
        assert request(path, binary=True)
    todo = call("todo_create", agent="Test", title="出行", tasks=["背包", "雨具"])
    item = call("todo_update", **key(todo), task=1, done=True)
    call("todo_update", **key(todo), task=2, done=True, error=True)
    assert call("todo_get", id=item["id"])["done"] == 1
    trash = call("todo_delete", **key(item))
    assert call("todo_list", status="trash")["rows"][0]["id"] == todo["id"]
    assert call("todo_restore", **key(trash))["done"] == 1
    web = request("/todos-api", {"title": "清单"})
    assert web["agent"] == "我"
    web = request("/todos-api", dict(key(web), task=1, done=True))
    assert request("/api/todos/detail?id=" + str(web["id"]))["state"] == "delivered"
    assert request("/api/todos/archive")["days"]
    assert request("/api/todos/tickets?status=done")["rows"][0]["id"] == web["id"]
    web = request("/todos-api", dict(key(web), action="delete"))
    assert request("/todos-api", dict(key(web), action="restore"))["done"] == 1

    image = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    )
    markdown = "**测试** ![图](assets/a.png)\n\n```plantuml\nA -> B: Demo\n```\n\n<script>bad()</script>"
    note = call("note_create", agent="Test", title="示例", markdown=markdown,
                images={"a.png": base64.b64encode(image).decode()})
    nid = note["id"]
    assert call("note_get", id=nid)["markdown"] == markdown
    assert call("note_list")["total"] >= 1
    assert call("note_search", query="示例")["rows"][0]["id"] == nid
    html = request("/notes-api", {"name": "note_get", "args": {"id": nid}})["html"]
    assert "<script>" not in html and "<strong>" in html and "/notes/diagram?" in html
    assert request("/notes/image?id=" + nid + "&name=a.png", binary=True) == image
    assert markdown in request("/notes/raw?id=" + nid, binary=True).decode()
    if os.getenv("TICKET_TEST_RUNTIME"):
        graph = request(f"/notes/diagram?id={nid}&n=0&v={note['version']}", binary=True)
        assert graph.startswith(png) and len(graph) > 200
        print("PlantUML PNG rendered")
    export = call("note_export", id=nid)
    link = export["download_url"]
    assert link.startswith(base_url + "/notes/export?")
    path = link[len(base_url):]
    with zipfile.ZipFile(io.BytesIO(request(path, binary=True))) as archive:
        assert archive.namelist() == export["files"] == ["index.md", "assets/a.png"]
        assert archive.read("assets/a.png") == image
        assert markdown in archive.read("index.md").decode()
    updated = call("note_update", **key(note), title="示例二", markdown=markdown)
    request(path, status=404)
    archived = call("note_archive", **key(updated))
    assert call("note_list", archived=True)["rows"][0]["id"] == nid
    call("note_restore", **key(updated), error=True)
    assert call("note_restore", **key(archived))["expires"] == 0
    assert len(seen) == 14
    print("14 checklist and note tools, board routes and versioned ZIP passed")
