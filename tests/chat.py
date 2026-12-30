"""Chat room and reusable session registry integration tests."""

import json
import os
import stat
import tempfile
import urllib.error
import urllib.request


def check_chat(base_url, data_dir):
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def request(path, msg=None, status=200, binary=False):
        headers = {"Content-Type": "application/json"}
        if path == "/chat-api":
            headers["Origin"] = base_url
        req = urllib.request.Request(
            base_url + path,
            json.dumps(msg).encode() if msg is not None else None,
            headers,
        )
        try:
            result = client.open(req, timeout=25)
        except urllib.error.HTTPError as exc:
            result = exc
        with result:
            assert result.status == status, (path, result.status, result.read()[:200])
            return result.read() if binary else json.load(result)

    def call(tool, *, error=False, **args):
        result = request(
            "/mcp",
            {
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {"name": tool, "arguments": args},
            },
        )["result"]
        assert bool(result.get("isError")) == error, (tool, result)
        if not error:
            return json.loads(result["content"][0]["text"])

    for path in ("/chat", "/chat.css", "/chat.js", "/chat-icon.svg"):
        assert request(path, binary=True)

    with tempfile.TemporaryDirectory() as tmp:
        # Register a codex session (self-register) and an agy session (registered by codex-main)
        s1 = call(
            "chat_register",
            name="codex-main",
            kind="codex",
            session_id="019abc-codex",
            cwd=tmp,
            description="后端与测试",
        )
        assert s1["status"] == "active" and s1["registered_by"] == "codex-main"

        s2 = call(
            "chat_register",
            name="agy-review",
            kind="agy",
            session_id="conv-agy-1",
            cwd=tmp,
            description="架构 Review",
            registered_by="codex-main",
        )
        assert s2["status"] == "active" and s2["registered_by"] == "codex-main"

        listed = call("chat_list")["sessions"]
        names = {s["name"] for s in listed}
        assert {"codex-main", "agy-review"} <= names

        # Web API read check
        api_sessions = request("/api/chat/sessions")["sessions"]
        assert {s["name"] for s in api_sessions} >= {"codex-main", "agy-review"}

        # End-to-end send through stub CLI binaries when configured
        if os.getenv("TICKET_CODEX_BIN") and os.getenv("TICKET_AGY_BIN"):
            reply1 = call(
                "chat_send",
                to="codex-main",
                **{"from": "agy-review"},
                room="collab",
                message="帮我看一下接口",
            )
            assert reply1["status"] == "ok" and reply1["reply"] == "codex-stub-ok"
            reply2 = call(
                "chat_send",
                to="agy-review",
                **{"from": "codex-main"},
                room="collab",
                message="已改好，请 review",
            )
            assert reply2["status"] == "ok" and reply2["reply"] == "agy-stub-ok"

            collab_hist = call("chat_history", room="collab")
            assert len(collab_hist["messages"]) == 4

        # Cross-agent revoke
        revoked = call(
            "chat_revoke",
            name="agy-review",
            revoked_by="codex-main",
            reason="协作结束",
        )
        assert revoked["status"] == "revoked" and revoked["revoked_by"] == "codex-main"
        assert "agy-review" not in {s["name"] for s in call("chat_list")["sessions"]}
        assert "agy-review" in {s["name"] for s in call("chat_list", include_revoked=True)["sessions"]}

        # Sending to a revoked session must fail cleanly
        call("chat_send", to="agy-review", **{"from": "codex-main"}, message="ping", error=True)

        # History & export checks
        hist = call("chat_history")
        assert len(hist["messages"]) >= 3
        md_export = request("/chat/export?format=md", binary=True).decode()
        assert "Agent 协作聊天归档" in md_export and "codex-main" in md_export
        jsonl_export = request("/chat/export?format=jsonl", binary=True).decode()
        assert len([line for line in jsonl_export.splitlines() if line.strip()]) >= 3

        # Web CSRF guard on /chat-api (missing Origin must be forbidden)
        bad_req = urllib.request.Request(
            base_url + "/chat-api",
            json.dumps({"name": "chat_list", "args": {}}).encode(),
            {"Content-Type": "application/json"},
        )
        try:
            with client.open(bad_req, timeout=10) as resp:
                assert resp.status == 403
        except urllib.error.HTTPError as exc:
            assert exc.code == 403

        # Local JSONL archive exists on disk with 0600 mode
        archive_files = list((data_dir / "chat").glob("*.jsonl"))
        assert archive_files, "expected local JSONL archive file"
        if os.name == "posix":
            assert stat.S_IMODE(archive_files[0].stat().st_mode) == 0o600
    print("5 chat tools, web routes, MySQL registry and local JSONL archive passed")
