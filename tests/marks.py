"""Personal ticket marks, exercised against the integration test's disposable database."""

import json


def key(row):
    return {"id": row["id"], "version": row["version"]}


def unchanged(before, after):
    for field in (
        "id", "agent", "title", "archive_day", "created_at", "updated_at", "items", "state",
        "delivery", "cancel_reason", "report", "legacy",
    ):
        assert before.get(field) == after.get(field), field
    if "conclusion" in before:
        assert after["conclusion"] == before["conclusion"]


def check_saved_mark(api, marked):
    ticket = marked["id"]
    detail = api.call("get", id=ticket)
    unchanged(marked, detail)
    assert detail["starred"] is True and detail["version"] == marked["version"]
    filters = dict(day=marked["archive_day"], agent=marked["agent"], status="delivered")
    result = api.call("list", starred=True, **filters)
    assert result["stats"] == {"n": 1, "finished": 1, "agents": 1}
    assert result["rows"][0]["id"] == ticket and result["rows"][0]["starred"] is True
    assert api.call("list", starred=False, **filters)["stats"]["n"] == 25
    assert not api.call("list", starred=True, status="active", agent=marked["agent"])["rows"]
    path = f"/api/tickets?starred=true&status=delivered&query=TK-{ticket:04}"
    (preview,) = api.get(path)["rows"]
    assert preview["id"] == ticket and preview["starred"] is True
    assert preview["conclusion"] == marked["conclusion"][:150]
    assert preview["headline"] == "Imported" and preview["metrics"] == {"items": 1}


def check_marks(api, sql, legacy, report):
    ticket = legacy["id"]
    old = key(legacy)
    assert legacy["starred"] is False
    api.reject("mark", **old)
    api.reject("list", starred="true")
    api.request("/api/tickets?starred=wrong", status=400)
    for value in (1, "true", None):
        api.reject("mark", **old, starred=value)
    for bad in (None, 1, "  \n", "字" * 1601):
        api.reject("mark", **old, starred=True, conclusion=bad)
    headers = {"Origin": api.url}
    payload = {**old, "starred": True, "conclusion": "结论 < 3%\n继续观察。" + "样" * 150}
    for bad_origin in (
        {},
        {"Origin": "https://example.invalid"},
        {**headers, "Sec-Fetch-Site": "cross-site"},
    ):
        api.request("/tickets-api", payload, headers=bad_origin, status=403)
    for field in ("agent", "action", "summary", "state", "report"):
        api.request("/tickets-api", {**payload, field: "invalid"}, headers=headers, status=400)
    assert api.call("get", id=ticket) == legacy

    # Reserve the next event key. A failed mark must not publish either field.
    next_version = old["version"] + 1
    sql(f"INSERT INTO agent_ticket_events VALUES ({ticket},{next_version},NOW(),JSON_OBJECT())")
    api.reject("mark", **payload)
    sql(f"DELETE FROM agent_ticket_events WHERE ticket_id={ticket} AND version={next_version}")
    assert api.call("get", id=ticket) == legacy

    marked = json.loads(api.request("/tickets-api", payload, headers=headers))
    unchanged(legacy, marked)
    assert marked["version"] == next_version and marked["conclusion"] == payload["conclusion"]
    assert api.call("mark", **key(marked), starred=True)["version"] == next_version
    api.reject("mark", **old, starred=False)
    api.reject("mark", **key(marked), starred=False, conclusion=" ")
    check_saved_mark(api, marked)
    unmarked = api.call("mark", **key(marked), starred=False)
    unchanged(marked, unmarked)
    assert unmarked["starred"] is False
    assert not api.get(f"/api/tickets?query=TK-{ticket:04}&starred=true")["rows"]
    marked = api.call("mark", **key(unmarked), starred=True)

    # Preserve an existing conclusion and the independently versioned report.
    for star in (True, False):
        current = api.call("mark", **key(report), starred=star)
        unchanged(report, current)
        assert current["starred"] is star
        report = current
    edited = api.call("mark", **key(report), conclusion="新的判断")
    assert edited["report"] == report["report"] and edited["starred"] is False
    assert edited["conclusion"] == "新的判断" and edited["state"] == "delivered"
    # Restore the original text for the existing restart and export checks.
    api.call("mark", **key(edited), conclusion=report["conclusion"])

    active = api.call("create", agent="demo", title="跟进", tasks=["复验"])
    first = api.call("mark", **key(active), conclusion="阶段性结论")
    unchanged(active, first)
    assert first["starred"] is False and first["state"] == "todo"
    active = first
    starred = api.call("mark", **key(active), starred=True)
    unchanged(active, starred)
    done = api.call("update", **key(starred), agent="demo", task=1, state="done", note="已验")
    delivered = api.call("finish", **key(done), agent="demo", summary="完成")
    assert done["starred"] is True and delivered["starred"] is True
    assert done["conclusion"] == delivered["conclusion"] == "阶段性结论"
    added = api.call("mark", **key(delivered), conclusion="研" * 1600)
    assert added["delivery"] == delivered["delivery"] and added["state"] == "delivered"
    assert added["conclusion"] == "研" * 1600 and added["starred"] is True
    api.reject("add", **key(added), agent="demo", title="不能重新打开")

    cancelled = api.call("list", status="cancelled")["rows"][0]
    cancelled = api.call("get", id=cancelled["id"])
    star = api.call("mark", **key(cancelled), starred=True)
    unchanged(cancelled, star)
    assert star["starred"] is True and star["state"] == "cancelled"
    reviewed = api.call("mark", **key(star), conclusion="停止原因已复核")
    unchanged(star, reviewed)
    assert reviewed["starred"] is True and reviewed["state"] == "cancelled"
    return marked
