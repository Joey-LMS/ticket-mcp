import json
import sqlite3
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import BoundedSemaphore
from urllib.parse import parse_qs, urlsplit

import pymysql

import notes
import todos
from protocol import invoke, rpc
from tickets import (
    check,
    cursor,
    detail,
    dump,
    listing,
)

BASE = Path(__file__).parent / "web"


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, obj, status=200, kind="application/json"):
        data = obj if isinstance(obj, bytes) else dump(obj).encode()
        self.send_response(status)
        self.send_header("Content-Type", kind + "; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'self'; frame-ancestors 'none'; style-src 'self' 'unsafe-inline'; base-uri 'none'",
        )
        self.end_headers()
        self.wfile.write(data)

    def allowed(self):
        return (
            self.headers.get("Host") in ("127.0.0.1:8787", "localhost:8787")
            and not self.headers.get("Origin")
            and self.headers.get("Sec-Fetch-Site", "none") in ("none", "same-origin")
        )

    def do_GET(self):
        if not self.allowed():
            return self.reply({}, 403)
        u = urlsplit(self.path)
        if u.path == "/mcp":
            return self.reply({}, 405)
        if u.path.startswith("/notes/"):
            return notes.get_http(
                self, u.path, {k: v[0] for k, v in parse_qs(u.query).items()}
            )
        static = {
            "/todos": ("index.html", "text/html"),
            "/todos.js": ("todos.js", "text/javascript"),
            "/notes-icon.svg": ("notes-icon.svg", "image/svg+xml"),
            "/notes": ("notes.html", "text/html"),
            "/notes.css": ("notes.css", "text/css"),
            "/notes.js": ("notes.js", "text/javascript"),
            "/": ("index.html", "text/html"),
            "/app.js": ("app.js", "text/javascript"),
            "/style.css": ("style.css", "text/css"),
        }
        if u.path in static:
            path, mime = static[u.path]
            return self.reply((BASE / path).read_bytes(), kind=mime)
        args = {k: v[0] for k, v in parse_qs(u.query).items()}
        try:
            if u.path == "/api/todos/archive":
                return self.reply(todos.invoke("archive", {"trash": args.get("status") == "trash"}))
            if u.path == "/api/todos/detail":
                return self.reply(invoke("todo_get", {"id": int(args["id"])}))
            if u.path == "/api/todos/tickets":
                args["offset"] = int(args.get("offset", 0))
                return self.reply(invoke("todo_list", args))
            with cursor() as c:
                if u.path == "/api/tickets":
                    args["offset"] = int(args.get("offset", 0))
                    data = listing(c, **args, preview=True)
                elif u.path == "/api/detail":
                    data = detail(c, int(args["id"]))
                elif u.path == "/api/archive":
                    c.execute(
                        "SELECT archive_day day, count(*) n FROM agent_tickets GROUP BY archive_day ORDER BY archive_day DESC"
                    )
                    data = dict(days=c.fetchall())
                    c.execute("SELECT DISTINCT agent FROM agent_tickets ORDER BY agent")
                    data["agents"] = [r["agent"] for r in c.fetchall()]
                else:
                    return self.reply({}, 404)
        except (sqlite3.Error, pymysql.MySQLError):
            return self.reply({}, 503)
        except (ValueError, KeyError, TypeError):
            return self.reply({}, 400)
        self.reply(data)

    def do_POST(self):
        if self.path in ("/notes-api", "/todos-api"):
            if (
                self.headers.get("Host") not in ("127.0.0.1:8787", "localhost:8787")
                or self.headers.get("Origin") != "http://" + self.headers["Host"]
            ):
                return self.reply({}, 403)
            if self.path == "/notes-api":
                return notes.post_http(self)
            try:
                size = int(self.headers.get("Content-Length", 0))
                check(0 < size <= 131072 and self.headers.get_content_type() == "application/json", "请求格式无效")
                args = json.loads(self.rfile.read(size))
                check(type(args) is dict, "参数无效")
                action = args.pop("action", None)
                if action is not None:
                    check(action in ("delete", "restore"), "操作无效")
                    result = invoke("todo_" + action, args)
                elif "id" in args:
                    result = invoke("todo_update", args)
                else:
                    result = invoke("todo_create", {**args, "agent": "我"})
                return self.reply(result)
            except (ValueError, TypeError, KeyError) as exc:
                return self.reply({"error": str(exc)}, 400)
            except sqlite3.Error:
                return self.reply({"error": "待办存储暂不可用"}, 503)
        if self.path != "/mcp" or not self.allowed():
            return self.reply({}, 403)
        try:
            size = int(self.headers.get("Content-Length", 0))
            check(
                0 < size <= 6 * 1024 * 1024
                and self.headers.get_content_type() == "application/json",
                "bad input",
            )
            msg = json.loads(self.rfile.read(size))
            check(
                type(msg) is dict
                and msg.get("jsonrpc") == "2.0"
                and type(msg.get("params", {})) is dict,
                "bad message",
            )
        except (ValueError, TypeError):
            return self.reply({}, 400)
        if "id" not in msg:
            return self.reply(b"", 202)
        out = {"jsonrpc": "2.0", "id": msg["id"]}
        try:
            out["result"] = rpc(msg)
        except LookupError:
            out["error"] = dict(code=-32601, message="Method not found")
        self.reply(out)


class Server(ThreadingHTTPServer):
    slots = BoundedSemaphore(6)

    def process_request(self, request, address):
        request.settimeout(10)
        self.slots.acquire()
        try:
            super().process_request(request, address)
        except BaseException:
            self.slots.release()
            raise

    def process_request_thread(self, *args):
        try:
            super().process_request_thread(*args)
        finally:
            self.slots.release()


if __name__ == "__main__":
    todos.initialize()
    threading.Thread(target=todos.janitor, daemon=True).start()
    threading.Thread(target=notes.janitor, daemon=True).start()
    Server(("127.0.0.1", 8787), Handler).serve_forever()
