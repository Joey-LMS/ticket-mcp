import base64
import html
import json
import logging
import os
import re
import shutil
import subprocess
import tempfile
import threading
import time
import uuid
import zipfile
from pathlib import Path
from urllib.parse import unquote

from markdown_it import MarkdownIt

ROOT = Path.home() / ".local/share/ticket-mcp/notes"
RUN = Path(__file__).resolve().parent / ".runtime"
TTL = 7 * 86400
lock = threading.RLock()
slot = threading.BoundedSemaphore(1)
ID = r"[0-9a-f]{32}"
FILE = r"[\w-]{1,90}\.(?:png|jpg|jpeg|webp)"


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def sweep():
    with lock:
        ROOT.mkdir(parents=True, exist_ok=True, mode=0o700)
        for d in ROOT.iterdir():
            m = re.fullmatch(ID + r"\.(\d+)", d.name)
            if m and int(m[1]) <= time.time() and d.is_dir() and not d.is_symlink():
                shutil.rmtree(d)


def janitor():
    while True:
        try:
            sweep()
        except OSError:
            logging.error("便签清理失败，请检查目录权限")
        time.sleep(60)


def info(d):
    p = d / "index.md"
    require(not d.is_symlink() and not p.is_symlink(), "不支持链接")
    raw = p.read_text(encoding="utf8")
    agent = ""
    if raw.startswith("---\nagent: "):
        line, sep, raw = raw[len("---\nagent: ") :].partition("\n---\n")
        require(sep, "署名格式错误")
        agent = json.loads(line)
    title, _, body = raw.partition("\n")
    id, _, expiry = d.name.partition(".")
    return dict(
        id=id,
        agent=agent,
        title=title.removeprefix("# "),
        markdown=body.lstrip("\n"),
        version=str(p.stat().st_mtime_ns) + "." + expiry,
        updated=int(p.stat().st_mtime),
        expires=int(expiry or 0),
        url="http://127.0.0.1:8787/notes?id=" + id,
    )


def find(id):
    require(isinstance(id, str) and re.fullmatch(ID, id), "编号有误")
    for d in ROOT.glob(id + "*"):
        if (
            re.fullmatch(ID + r"(?:\.\d+)?", d.name)
            and not d.is_symlink()
            and (d / "index.md").is_file()
        ):
            return d
    raise ValueError("便签不存在或已过期")


def picture(data):
    if data.startswith(b"\x89PNG\r\n\x1a\n"):
        return "image/png"
    if data.startswith(b"\xff\xd8\xff"):
        return "image/jpeg"
    if data.startswith(b"RIFF") and data[8:12] == b"WEBP":
        return "image/webp"
    raise ValueError("仅支持 PNG、JPEG、WebP")


def asset(d, name):
    require(re.fullmatch(FILE, name), "附件名称有误")
    p = d / "assets" / name
    require(not p.parent.is_symlink() and not p.is_symlink(), "不支持链接")
    return p


def save(d, title, markdown, images, agent):
    require(
        isinstance(title, str)
        and 0 < len(title.strip()) <= 120
        and not re.search(r"[\r\n]", title),
        "标题需为单行，最多 120 字",
    )
    require(
        isinstance(markdown, str) and len(markdown.encode()) <= 262144,
        "正文上限 256 KiB",
    )
    require(isinstance(images, dict), "附件格式错误")
    pending = []
    for name, data in images.items():
        path = asset(d, name)
        require(
            "assets/" + name in markdown and not path.exists(),
            "图片必须被引用且不能覆盖已有图片",
        )
        b = base64.b64decode(data, validate=True)
        picture(b)
        pending.append((path, b))
    require(sum(len(b) for _, b in pending) <= 4 * 1024 * 1024, "附件总量限 4 MiB")
    d.mkdir(exist_ok=True, mode=0o700)
    tmp = d / ".writing"
    written = []
    try:
        for p, b in pending:
            p.parent.mkdir(exist_ok=True)
            with p.open("xb") as f:
                written.append(p)
                f.write(b)
        with tmp.open("x", encoding="utf8") as f:
            if agent:
                f.write(
                    "---\nagent: " + json.dumps(agent, ensure_ascii=False) + "\n---\n"
                )
            f.write("# " + title.strip() + "\n\n" + markdown)
        tmp.replace(d / "index.md")
    except Exception:
        for p in written:
            p.unlink(missing_ok=True)
        tmp.unlink(missing_ok=True)
        raise
    return info(d)


def invoke(name, a):
    require(isinstance(a, dict), "参数有误")
    with lock:
        sweep()
        if name in ("note_list", "note_search"):
            rows = []
            for d in ROOT.iterdir():
                if (
                    not re.fullmatch(ID + r"(?:\.\d+)?", d.name)
                    or not (d / "index.md").is_file()
                ):
                    continue
                if ("." in d.name) != a.get("archived", False):
                    continue
                r = info(d)
                if (
                    a.get("query", "").casefold()
                    not in (
                        r["agent"] + " " + r["title"] + " " + r["markdown"]
                    ).casefold()
                ):
                    continue
                r["snippet"] = r.pop("markdown")[:85]
                rows.append(r)
            rows.sort(key=lambda r: r["expires"] or r["updated"], reverse=True)
            offset = a.get("offset", 0)
            require(type(offset) is int and offset >= 0, "分页错误")
            return dict(rows=rows[offset : offset + 40], total=len(rows))
        if name == "note_create":
            agent = a.get("agent")
            require(
                isinstance(agent, str)
                and agent.isprintable()
                and 0 < len(agent.strip()) <= 64,
                "新便签请提供 Agent 署名",
            )
            agent = agent.strip()
            d = ROOT / uuid.uuid4().hex
        else:
            d = find(a["id"])
            r = info(d)
            if name == "note_get":
                return r
            if name == "note_export":
                files = attachments(r)
                return dict(
                    id=r["id"],
                    version=r["version"],
                    files=["index.md", *files],
                    download_url=f"http://127.0.0.1:8787/notes/export?id={r['id']}&v={r['version']}",
                )
            require(r["version"] == a["version"], "便签已更改，请重新打开")
            if name in ("note_archive", "note_restore"):
                archive = name == "note_archive"
                require(archive != bool(r["expires"]), "状态已改变")
                target = ROOT / (
                    r["id"] + (f".{int(time.time()) + TTL + 1}" if archive else "")
                )
                return info(d.rename(target))
            require(name == "note_update" and not r["expires"], "请先恢复便签")
            agent = r["agent"]
        return save(d, a["title"], a["markdown"], a.get("images", {}), agent)


def specs(tool):
    s = {"type": "string"}
    fields = {
        "title": s,
        "markdown": s,
        "images": {"type": "object", "additionalProperties": s},
    }
    page = {
        "query": s,
        "archived": {"type": "boolean"},
        "offset": {"type": "integer", "minimum": 0},
    }
    key = {"id": s, "version": s}
    return [
        tool(
            "note_create",
            "独立便签，agent 填作者名，Markdown 支持 plantuml 代码块。可选 images 为文件名到 Base64 的映射，正文使用 assets/文件名。",
            {**fields, "agent": s},
            ["agent", "title", "markdown"],
        ),
        tool(
            "note_update",
            "更新未归档便签，保留附件。",
            {**key, **fields},
            ["id", "version", "title", "markdown"],
        ),
        tool(
            "note_export",
            "导出指定版本的 Markdown 原文和引用图片。返回本机 ZIP 下载链接，修改或过期后请重新获取。",
            {"id": s},
        ),
        tool("note_get", "读取便签原文", {"id": s}),
        tool("note_list", "列出便签，每页40条", page, []),
        tool("note_search", "搜索署名、标题与正文", page, ["query"]),
        tool("note_archive", "归档后满七天自动永久删除正文和全部附件", key),
        tool("note_restore", "到期前恢复便签并取消删除", key),
    ]


def render(r, files=None):
    md = MarkdownIt("commonmark", {"html": False, "maxNesting": 24}).enable(
        ["table", "strikethrough"]
    )
    diagrams = []
    original = md.renderer.rules["fence"]

    def fence(tokens, i, options, env):
        token = tokens[i]
        if token.info.strip().lower() not in ("plantuml", "puml"):
            return original(tokens, i, options, env)
        diagrams.append(token.content)
        url = f"/notes/diagram?id={r['id']}&amp;n={len(diagrams) - 1}&amp;v={r['version']}"
        return f'<figure><img loading="lazy" src="{url}" alt="流程图渲染失败，请检查源码"><details><summary>PlantUML 源码</summary><pre>{html.escape(token.content)}</pre></details></figure>'

    def image(tokens, i, options, env):
        t = tokens[i]
        src = unquote(t.attrGet("src"))
        alt = html.escape(t.content)
        if not re.fullmatch("assets/" + FILE, src):
            return "〔未加载图片 " + alt + "〕"
        if files is not None:
            files.add(src)
        return f'<img loading="lazy" alt="{alt}" src="/notes/image?id={r["id"]}&amp;name={src[7:]}">'

    md.renderer.rules.update(fence=fence, image=image)
    return md.render(r["markdown"]), diagrams


def diagram(code):
    require(
        len(code) < 12000
        and not re.search(
            r"!|%|<img|<image|https?://|file:|@start(?!uml)|@end(?!uml)", code, re.I
        ),
        "仅支持本地安全图形语法",
    )
    if not code.strip().startswith("@startuml"):
        code = "@startuml\n" + code + "\n@enduml"
    require(code.count("@startuml") == code.count("@enduml") == 1, "每块仅一张图")
    with slot:
        try:
            proc = subprocess.run(
                [
                    str(RUN / "java")
                    if (RUN / "java").is_file()
                    else (shutil.which("java") or "java"),
                    "-Xmx96m",
                    "-Djava.awt.headless=true",
                    "-DPLANTUML_SECURITY_PROFILE=SANDBOX",
                    "-DPLANTUML_LIMIT_SIZE=2048",
                    "-jar",
                    os.environ.get("PLANTUML_JAR", str(RUN / "plantuml.jar")),
                    "-pipe",
                    "-tpng",
                    "-charset",
                    "UTF-8",
                    "-nometadata",
                ],
                input=code.encode(),
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                timeout=12,
            )
        except subprocess.TimeoutExpired:
            raise ValueError("渲染超时")
    require(proc.returncode == 0 and proc.stdout.startswith(b"\x89PNG"), "渲染失败")
    return proc.stdout


def attachments(r):
    files = set()
    render(r, files)
    return sorted(files)


def export_zip(h, q):
    # Stream a temporary bundle. Never persist exports in the notes library.
    with tempfile.TemporaryFile() as buf:
        with lock, zipfile.ZipFile(buf, "w") as archive:
            r = invoke("note_get", q)
            require(q["v"] == r["version"], "版本变化")
            d = find(r["id"])
            archive.writestr("index.md", (d / "index.md").read_bytes())
            for src in attachments(r):
                with asset(d, src[7:]).open("rb") as f, archive.open(src, "w") as dest:
                    shutil.copyfileobj(f, dest)
        h.send_response(200)
        h.send_header("Content-Type", "application/zip")
        h.send_header(
            "Content-Disposition", 'attachment; filename="note-' + r["id"] + '.zip"'
        )
        h.send_header("Content-Length", str(buf.tell()))
        h.send_header("Cache-Control", "no-store")
        h.end_headers()
        buf.seek(0)
        shutil.copyfileobj(buf, h.wfile)


def get_http(h, path, q):
    try:
        if path == "/notes/export":
            return export_zip(h, q)
        if path == "/notes/image":
            with lock:
                sweep()
                data = asset(find(q["id"]), q["name"]).read_bytes()
            return h.reply(data, kind=picture(data))
        r = invoke("note_get", q)
        if path == "/notes/diagram":
            require(r["version"] == q["v"], "版本变化")
            return h.reply(diagram(render(r)[1][int(q["n"])]), kind="image/png")
        if path == "/notes/raw":
            return h.reply(
                ("# " + r["title"] + "\n\n" + r["markdown"]).encode(), kind="text/plain"
            )
        return h.reply({}, 404)
    except (ValueError, OSError, KeyError, IndexError):
        return h.reply({}, 404)


def post_http(h):
    try:
        size = int(h.headers.get("Content-Length", 0))
        require(
            0 < size <= 6 * 1024 * 1024
            and h.headers.get_content_type() == "application/json",
            "附件总量限 4 MiB",
        )
        msg = json.loads(h.rfile.read(size))
        name = msg["name"]
        require(
            name in {x["name"] for x in specs(lambda n, *_: dict(name=n))}, "无效操作"
        )
        r = invoke(name, msg["args"])
        if name == "note_get":
            r["html"] = render(r)[0]
        return h.reply(r)
    except ValueError as e:
        return h.reply(dict(error=str(e)), 400)
    except (KeyError, TypeError, AttributeError, OSError):
        return h.reply(dict(error="无法读写便签"), 400)
