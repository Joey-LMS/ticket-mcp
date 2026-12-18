"""Exercise reports through the same isolated MCP and HTTP client as tickets."""

import base64
import io
import json
import os
import zipfile
from html import unescape

# A one-pixel PNG, kept in memory throughout the test.
IMAGE = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
FILES = ["index.md", "assets/curve.png"]
CHART = "![曲线](assets/curve.png)"
DRAFT = {
    "markdown": "## 研究样本\n\n**逐期复算** " + CHART,
    "images": {"curve.png": IMAGE},
}
APPEND = """

| 样本 | 数量 |
| --- | ---: |
| 短窗 | 12 |

行内公式 $x^2$。

```plantuml
A -> B: Demo
```

```python
print("test")
```

<script>unsafe()</script>

正文分段测试
""" + "A中📊" * 22000
BODY = DRAFT["markdown"] + APPEND
FINISH = {"summary": "已逐期复算。", "conclusion": "短窗领先，样本仍少。"}


def check_saved_report(api, ticket):
    # A fresh process can have a different port. No old host should leak into a link.
    row = api.call("get", id=ticket)
    report = row["report"]
    assert row["state"] == "delivered" and row["conclusion"] == FINISH["conclusion"]
    assert report["url"] == f"{api.url}/?report={ticket}"
    assert report["characters"] == len(BODY) and report["images"] == report["diagrams"] == 1
    assert "正文分段测试" not in json.dumps(row, ensure_ascii=False)
    preview = api.get(f"/api/tickets?query=TK-{ticket:04}")["rows"][0]
    assert preview["report"] == report and "正文分段测试" not in json.dumps(preview, ensure_ascii=False)

    # Offsets count Unicode characters, including a non-BMP character across pages.
    first = api.call("report_get", id=ticket, limit=65536)
    assert first["next_offset"] == 65536 and first["markdown"] == BODY[:65536]
    last = api.call("report_get", id=ticket, offset=first["next_offset"], limit=65536)
    assert last["next_offset"] is None and last["markdown"] == BODY[65536:]
    assert first["report"] == last["report"] == report

    query = f"id={ticket}&v={report['version']}"
    path = f"/reports/export?{query}"
    export = api.call("report_export", id=ticket)
    assert export["download_url"] == report["download_url"] == api.url + path
    assert export["files"] == FILES
    with zipfile.ZipFile(io.BytesIO(api.request(path))) as archive:
        assert archive.namelist() == FILES
        assert archive.read("assets/curve.png") == base64.b64decode(IMAGE)
        assert BODY in archive.read("index.md").decode()


def check_viewer(api, row):
    ticket = row["id"]
    page = api.get(f"/api/report?id={ticket}")
    assert page["id"] == ticket and page["title"] == row["title"]
    assert page["state"] == "delivered" and page["report"] == row["report"]
    html = page["html"]
    for tag in ("<strong>", "<table>", "<code", "<math"):
        assert tag in html, tag
    assert "<script>" not in html and "&lt;script&gt;" in html
    query = f"id={ticket}&v={row['report']['version']}"
    image = f"/reports/image?{query}&name=curve.png"
    graph = f"/reports/diagram?{query}&n=0"
    assert image in unescape(html) and graph in unescape(html)
    assert api.request(image) == base64.b64decode(IMAGE)
    api.request(image, headers={"Sec-Fetch-Site": "cross-site"}, status=403)
    api.request(f"/reports/image?{query}&name=..%2Findex.md", status=404)
    if os.getenv("TICKET_TEST_RUNTIME"):
        assert api.request(graph).startswith(b"\x89PNG\r\n\x1a\n")


def check_discard_and_inline(api):
    row = api.call("create", agent="demo", title="单次交付", tasks=["核对"])
    ticket = row["id"]
    key = {"id": ticket, "agent": row["agent"]}
    api.call("report_write", **key, version=1, mode="replace", **DRAFT)
    # Reuse the original picture when replacing the text.
    api.call("report_write", **key, version=2, mode="replace", markdown=CHART)
    assert api.call("report_get", id=ticket)["markdown"] == CHART
    removed = api.call("report_discard", **key, version=3)
    assert removed["version"] == 4 and "report" not in removed
    api.reject("report_get", id=ticket)
    api.request(f"/reports/image?id={ticket}&v=3&name=curve.png", status=404)
    api.call("update", **key, version=4, task=1, state="done", note="已核对")
    api.reject("finish", **key, version=5, summary="缺结论", report=DRAFT)
    api.reject("finish", **key, version=5, **FINISH, report={"markdown": CHART})
    delivered = api.call("finish", **key, version=5, **FINISH, report=DRAFT)
    assert delivered["state"] == "delivered" and delivered["report"]["version"] == 6
    assert api.call("report_get", id=ticket)["markdown"] == DRAFT["markdown"]


def check_reports(api, sql):
    row = api.call("create", agent="demo", title="研究报告", tasks=["复算"])
    ticket = row["id"]
    key = {"id": ticket, "agent": row["agent"]}
    api.reject("report_write", id=ticket, agent="other", version=1, mode="replace", **DRAFT)
    for md, images in (
        (CHART, {}),
        ("![图](https://example.invalid/image.png)", {}),
        ("![图](assets/../curve.png)", {"../curve.png": IMAGE}),
        ("未引用", DRAFT["images"]),
        (CHART, {"curve.png": "YmFk"}),
        (CHART, {"curve.png": "!"}),
    ):
        api.reject("report_write", **key, version=1, mode="replace", markdown=md, images=images)
    draft = api.call("report_write", **key, version=1, mode="replace", **DRAFT)
    assert draft["version"] == draft["report"]["version"] == 2
    api.reject("report_discard", **key, version=1)
    api.reject("report_write", **key, version=1, mode="append", markdown="过期")
    for paging in ({"offset": -1}, {"limit": 0}, {"limit": 65537}):
        api.reject("report_get", id=ticket, **paging)

    # Fail the event insert after staging a replacement. The old text and image
    # must still be readable, and a retry of version 2 must succeed exactly once.
    before = api.call("report_get", id=ticket)
    sql(f"INSERT INTO agent_ticket_events VALUES ({ticket},3,NOW(),JSON_OBJECT())")
    api.reject("report_write", **key, version=2, mode="replace", markdown="不得发布")
    sql(f"DELETE FROM agent_ticket_events WHERE ticket_id={ticket} AND version=3")
    assert api.call("report_get", id=ticket) == before
    assert api.request(f"/reports/image?id={ticket}&v=2&name=curve.png") == base64.b64decode(IMAGE)
    appended = api.call("report_write", **key, version=2, mode="append", markdown=APPEND)
    assert appended["report"]["version"] == 3
    api.reject("report_get", id=ticket, report_version=2, offset=1)
    assert api.call("report_get", id=ticket, report_version=3, limit=10)["markdown"] == BODY[:10]
    api.reject("report_write", **key, version=3, mode="append", **DRAFT)
    assert "key" not in appended["report"]
    api.request(f"/reports/export?id={ticket}&v=2", status=404)
    api.request(f"/reports/image?id={ticket}&v=2&name=curve.png", status=404)
    updated = api.call("update", **key, version=3, task=1, state="done", note="完成")
    assert updated["report"] == appended["report"]
    api.reject("finish", **key, version=4, summary="缺结论")
    api.reject("finish", **key, version=4, **FINISH, report=DRAFT)
    delivered = api.call("finish", **key, version=4, **FINISH)
    assert delivered["report"] == appended["report"]
    api.reject("report_write", **key, version=5, mode="replace", **DRAFT)
    api.reject("report_discard", **key, version=5)
    check_viewer(api, delivered)
    check_discard_and_inline(api)
    return delivered
