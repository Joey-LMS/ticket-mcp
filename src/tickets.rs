//! MySQL tickets. Each mutation and its event share a transaction and row lock.
use crate::{Error, Result, http::App, number, reports, text};
use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{Value, json};
use sqlx::{MySql, MySqlConnection, MySqlPool, QueryBuilder, Row, mysql::MySqlRow};

// The latest event projects the marks and terminal metadata for this version.
// Old or imported tickets without an event are unstarred by default.
const SOURCE: &str = "agent_tickets t LEFT JOIN agent_ticket_events e
    ON e.ticket_id=t.id AND e.version=t.version";
const CANCEL: &str = "JSON_UNQUOTE(JSON_EXTRACT(e.change_data,'$.cancel_reason'))";
const CONCLUSION: &str = "JSON_UNQUOTE(JSON_EXTRACT(e.change_data,'$.conclusion'))";
const STARRED: &str = "COALESCE(JSON_UNQUOTE(JSON_EXTRACT(e.change_data,'$.starred')),'false')";
const PRIORITY: [&str; 5] = ["blocked", "doing", "todo", "done", "cancelled"];

fn select() -> String {
    format!(
        "SELECT t.id,t.agent,t.title,t.archive_day,t.created_at,t.updated_at,t.version,
        t.items,t.delivery,t.legacy,{CANCEL} AS cancel_reason,{CONCLUSION} AS conclusion,
        {STARRED} AS starred,JSON_EXTRACT(e.change_data,'$.report') AS report FROM {SOURCE}"
    )
}

fn initial_items(tasks: &Value) -> Result<Vec<Value>> {
    tasks
        .as_array()
        .filter(|t| (1..=60).contains(&t.len()))
        .ok_or_else(|| Error::invalid("请提供 1 到 60 项任务"))?
        .iter()
        .map(|s| Ok(json!({"title": text(s, 180)?, "state": "todo"})))
        .collect()
}

fn nonempty(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}

fn summarize(row: &mut Value) -> Result<()> {
    let items = row["items"].as_array().ok_or_else(Error::internal)?;
    let mut counts = [0_usize; 5];
    for item in items {
        let i = PRIORITY
            .iter()
            .position(|&s| item["state"] == s)
            .ok_or_else(Error::internal)?;
        counts[i] += 1;
    }
    let [blocked, _, todo, done, cancelled] = counts;
    let total = items.len() - cancelled;
    let state = if nonempty(&row["cancel_reason"]).is_some() {
        "cancelled"
    } else if nonempty(&row["delivery"]).is_some() {
        "delivered"
    } else if blocked > 0 {
        "blocked"
    } else if todo == total && total > 0 {
        "todo"
    } else {
        "doing"
    };
    row["state"] = state.into();
    row["done"] = done.into();
    row["total"] = total.into();
    row["cancelled_count"] = cancelled.into();
    Ok(())
}

fn decode(r: MySqlRow) -> Result<Value> {
    let id = r.try_get::<u32, _>("id")?;
    let timestamp = |name: &str| {
        r.try_get::<Option<NaiveDateTime>, _>(name)
            .map(|dt| dt.map(|d| d.to_string()))
    };
    let mut row = json!({
        "id":id, "agent": r.try_get::<&str,_>("agent")?, "title":r.try_get::<&str,_>("title")?,
        "archive_day":r.try_get::<NaiveDate,_>("archive_day")?.to_string(),
        "created_at":timestamp("created_at")?, "updated_at":timestamp("updated_at")?,
        "version":r.try_get::<u32,_>("version")?,
        "starred": r.try_get_unchecked::<&str,_>("starred")? == "true",
        "delivery":r.try_get::<Option<&str>,_>("delivery")?,
        // MySQL may report a binary collation for JSON_UNQUOTE; its payload is UTF-8.
        "cancel_reason":r.try_get_unchecked::<Option<&str>,_>("cancel_reason")?,
        "url":crate::url(&format!("/?ticket={id}"))
    });
    if let Some(conclusion) = r.try_get_unchecked::<Option<&str>, _>("conclusion")? {
        row["conclusion"] = conclusion.into();
    }
    if let Some(meta) = r.try_get::<Option<Value>, _>("report")? {
        row["report"] = meta;
    }
    row["items"] = r.try_get("items")?;
    row["legacy"] = r
        .try_get::<Option<Value>, _>("legacy")?
        .unwrap_or(Value::Null);
    summarize(&mut row)?;
    Ok(row)
}

async fn load(db: &mut MySqlConnection, id: u32, lock: bool) -> Result<Value> {
    let suffix = if lock { " FOR UPDATE OF t" } else { "" };
    let row = sqlx::query(&format!("{} WHERE t.id=?{suffix}", select()))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| Error::invalid("未找到工单"))?;
    decode(row)
}

pub async fn get(pool: &MySqlPool, id: u32) -> Result<Value> {
    let mut db = pool.acquire().await?;
    load(&mut db, id, false).await
}

async fn detail(db: &mut MySqlConnection, id: u32) -> Result<Value> {
    let mut row = load(db, id, false).await?;
    let records = sqlx::query(
        "SELECT at_time,version,change_data FROM agent_ticket_events
        WHERE ticket_id=? ORDER BY version DESC LIMIT 100",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    let mut events = Vec::with_capacity(records.len());
    for record in records {
        let mut data: Value = record.try_get("change_data")?;
        // The full conclusion is already present on the receipt.
        let fields = data.as_object_mut().ok_or_else(Error::internal)?;
        fields.remove("conclusion");
        fields.remove("report");
        fields.remove("starred");
        data["at"] = record
            .try_get::<NaiveDateTime, _>("at_time")?
            .to_string()
            .into();
        data["version"] = record.try_get::<u32, _>("version")?.into();
        events.push(data);
    }
    row["events"] = Value::Array(events);
    Ok(row)
}

async fn event(db: &mut MySqlConnection, id: u32, version: u32, log: Value) -> Result<Value> {
    sqlx::query(
        "INSERT INTO agent_ticket_events(ticket_id,version,at_time,change_data) VALUES (?,?,?,?)",
    )
    .bind(id)
    .bind(version)
    .bind(crate::now())
    .bind(log)
    .execute(&mut *db)
    .await?;
    load(db, id, false).await
}

async fn create(db: &mut MySqlConnection, args: &Value) -> Result<Value> {
    let agent = text(&args["agent"], 64)?;
    let title = text(&args["title"], 120)?;
    let items = initial_items(&args["tasks"])?;
    let now = crate::now();
    let log = json!({"action":"计划登记","count":items.len()});
    let id = sqlx::query(
        "INSERT INTO agent_tickets(agent,title,archive_day,created_at,updated_at,version,items)
        VALUES (?,?,?,?,?,1,?)",
    )
    .bind(agent)
    .bind(title)
    .bind(&now[..10])
    .bind(&now)
    .bind(&now)
    .bind(Value::Array(items))
    .execute(&mut *db)
    .await?
    .last_insert_id();
    event(
        db,
        u32::try_from(id).map_err(|_| Error::internal())?,
        1,
        log,
    )
    .await
}

fn check_version(row: &Value, a: &Value) -> Result<()> {
    if row["version"] != number(&a["version"])? {
        return Err(Error::invalid("版本已更新，请先读取工单"));
    }
    Ok(())
}

fn conclusion(v: &Value) -> Result<Value> {
    text(v, 1600)
        .map(Value::String)
        .map_err(|_| Error::invalid("结论须为 1 到 1600 个字符的文本，无结论时省略此项"))
}

// Local reader actions never reopen a ticket or change the author's work.
fn mark(row: &Value, a: &Value) -> Result<Option<Value>> {
    check_version(row, a)?;
    if a.get("starred").is_none() && a.get("conclusion").is_none() {
        return Err(Error::invalid("请选择星标状态或补写结论"));
    }
    let mut log = json!({"action":"小票标注"});
    let mut actions = Vec::new();
    if let Some(value) = a.get("conclusion") {
        let new = conclusion(value)?;
        if new != row["conclusion"] {
            actions.push(if row.get("conclusion").is_some() {
                "编辑结论"
            } else {
                "补写结论"
            });
            log["conclusion"] = new;
        }
    }
    if let Some(value) = a.get("starred") {
        let starred = value
            .as_bool()
            .ok_or_else(|| Error::invalid("星标状态须为布尔值"))?;
        if starred != row["starred"] {
            actions.push(if starred {
                "设为星标"
            } else {
                "取消星标"
            });
        }
        log["starred"] = value.clone();
    }
    if actions.is_empty() {
        return Ok(None);
    }
    log["note"] = actions.join(" · ").into();
    Ok(Some(log))
}

fn apply(row: &mut Value, name: &str, a: &Value, day: &str) -> Result<Value> {
    if a["agent"] != row["agent"] {
        return Err(Error::invalid("请使用工单所属 Agent"));
    }
    check_version(row, a)?;
    if nonempty(&row["delivery"]).is_some() {
        return Err(Error::invalid("已交付，不能继续修改"));
    }
    if nonempty(&row["cancel_reason"]).is_some() {
        return Err(Error::invalid("已废弃，不能继续修改"));
    }
    match name {
        "ticket_update" => {
            let task = number(&a["task"])?;
            let state = a["state"]
                .as_str()
                .filter(|s| PRIORITY.contains(s))
                .ok_or_else(|| Error::invalid("任务编号或状态无效"))?;
            let idx = (task - 1) as usize;
            if row["items"].get(idx).is_none() {
                return Err(Error::invalid("任务编号或状态无效"));
            }
            if row["items"][idx]["state"] == "cancelled" {
                return Err(Error::invalid("事项已废弃"));
            }
            if state == "cancelled" && row["total"] == 1 {
                return Err(Error::invalid("最后一项请使用 ticket_cancel 废弃整单"));
            }
            let note = text(&a["note"], 600)?;
            let item = &mut row["items"][idx];
            item["state"] = state.into();
            item["note"] = note.as_str().into();
            Ok(json!({"action":"进度更新","task":task,"state":state,"note":note}))
        }
        "ticket_add" => {
            let items = row["items"].as_array_mut().ok_or_else(Error::internal)?;
            if items.len() >= 60 {
                return Err(Error::invalid("任务上限为 60 项"));
            }
            let title = text(&a["title"], 180)?;
            items.push(json!({"title":title,"state":"todo"}));
            Ok(json!({"action":"新增事项","task":items.len(),"note":title}))
        }
        "ticket_cancel" => {
            let reason = text(&a["reason"], 600)?;
            row["archive_day"] = day.into();
            Ok(json!({"action":"整单废弃","note":reason,"cancel_reason":reason}))
        }
        "ticket_report_write" => Ok(
            json!({"action":"撰写报告","note":if a["mode"]=="append"{"已追加正文"}else{"已写入正文"}}),
        ),
        "ticket_report_discard" => Ok(json!({"action":"移除报告","note":"已丢弃未交付草稿"})),
        "ticket_finish" => {
            if row["done"] != row["total"] {
                return Err(Error::invalid("尚有未完成事项"));
            }
            let summary = text(&a["summary"], 1600)?;
            if (row.get("report").is_some() || a.get("report").is_some())
                && a.get("conclusion").is_none()
                && row.get("conclusion").is_none()
            {
                return Err(Error::invalid(
                    "交付研究报告时请同时填写 conclusion，概括判断、依据和边界",
                ));
            }
            let mut log = json!({"action":"交付归档","note":summary});
            if let Some(value) = a.get("conclusion") {
                log["conclusion"] = conclusion(value)?;
            }
            row["delivery"] = summary.as_str().into();
            row["archive_day"] = day.into();
            Ok(log)
        }
        _ => Err(Error::invalid("未知操作")),
    }
}

async fn change(
    db: &mut MySqlConnection,
    root: &std::path::Path,
    name: &str,
    args: Value,
) -> Result<(Value, reports::Change)> {
    let id = number(&args["id"])?;
    let mut row = load(db, id, true).await?;
    let now = crate::now();
    let mut log = if name == "ticket_mark" {
        let Some(log) = mark(&row, &args)? else {
            return Ok((row, reports::Change::default()));
        };
        log
    } else {
        apply(&mut row, name, &args, &now[..10])?
    };
    // Omitted fields survive unrelated work, including delivery or cancellation.
    for key in ["starred", "conclusion", "cancel_reason"] {
        if log.get(key).is_none() && !row[key].is_null() && row[key] != false {
            log[key] = row[key].clone();
        }
    }
    let next = number(&row["version"])?
        .checked_add(1)
        .ok_or_else(Error::internal)?;
    let changes = reports::prepare(root, &row, name, args, next, &mut log).await?;
    if name == "ticket_mark" {
        sqlx::query("UPDATE agent_tickets SET version=version+1 WHERE id=?")
            .bind(id)
            .execute(&mut *db)
            .await?;
    } else {
        sqlx::query("UPDATE agent_tickets SET items=?,version=version+1,updated_at=?,archive_day=?,delivery=? WHERE id=?")
            .bind(&row["items"]).bind(now).bind(row["archive_day"].as_str()).bind(row["delivery"].as_str())
            .bind(id).execute(&mut *db).await?;
    }
    Ok((event(db, id, next, log).await?, changes))
}

fn entry(mut row: Value, preview: bool) -> Result<Value> {
    reports::present(&mut row)?;
    let fields = row.as_object_mut().ok_or_else(Error::internal)?;
    let items = fields.remove("items").ok_or_else(Error::internal)?;
    let legacy = fields.remove("legacy").unwrap_or_default();
    let delivery = fields.remove("delivery").unwrap_or_default();
    let conclusion = fields.remove("conclusion").unwrap_or_default();
    if preview {
        if let Some(value) = nonempty(&conclusion) {
            row["conclusion"] = value.chars().take(150).collect::<String>().into();
        }
        let items = items.as_array().ok_or_else(Error::internal)?;
        // The headline follows the original task order, not the visual priority.
        let note = nonempty(&row["cancel_reason"])
            .or_else(|| nonempty(&delivery))
            .or_else(|| nonempty(&legacy["headline"]))
            .or_else(|| {
                items
                    .iter()
                    .filter(|t| matches!(t["state"].as_str(), Some("doing" | "blocked")))
                    .find_map(|t| nonempty(&t["note"]))
            })
            .unwrap_or_default();
        row["headline"] = note.chars().take(150).collect::<String>().into();
        row["metrics"] = legacy.get("metrics").cloned().unwrap_or_else(|| json!({}));
        let mut order = items.iter().collect::<Vec<_>>();
        order.sort_by_key(|t| PRIORITY.iter().position(|&s| t["state"] == s));
        row["preview"] = order
            .into_iter()
            .take(4)
            .map(|t| json!({"state":t["state"],"title":t["title"]}))
            .collect();
    }
    Ok(row)
}

fn lookup_id(q: &str) -> u64 {
    let upper = q.to_ascii_uppercase();
    let num = upper.strip_prefix("TK-").unwrap_or(&upper);
    if num.len() <= 10 && num.bytes().all(|b| b.is_ascii_digit()) {
        num.parse().unwrap_or(0)
    } else {
        0
    }
}

fn filtered(base: String, a: &Value) -> Result<QueryBuilder<'static, MySql>> {
    let mut q = QueryBuilder::new(base);
    q.push(" WHERE 1=1");
    if let Some(value) = a.get("starred") {
        let starred = value
            .as_bool()
            .ok_or_else(|| Error::invalid("星标筛选须为布尔值"))?;
        q.push(" AND ")
            .push(STARRED)
            .push("=")
            .push_bind(if starred { "true" } else { "false" });
    }
    if !a["day"].is_null() && a["day"] != "" {
        let day = a["day"]
            .as_str()
            .and_then(|s| s.parse::<NaiveDate>().ok())
            .ok_or_else(|| Error::invalid("日期无效"))?;
        q.push(" AND t.archive_day=").push_bind(day);
    }
    if !a["agent"].is_null() && a["agent"] != "" {
        q.push(" AND t.agent=").push_bind(text(&a["agent"], 64)?);
    }
    if !a["query"].is_null() && a["query"] != "" {
        let term = text(&a["query"], 120)?;
        let id = lookup_id(&term);
        q.push(" AND (LOCATE(")
            .push_bind(term.clone())
            .push(",t.title)>0 OR LOCATE(")
            .push_bind(term)
            .push(",t.agent)>0 OR t.id=")
            .push_bind(id)
            .push(")");
    }
    if !a["status"].is_null() && a["status"] != "" {
        match a["status"].as_str() {
            Some("active") => q
                .push(" AND t.delivery IS NULL AND ")
                .push(CANCEL)
                .push(" IS NULL"),
            Some("delivered") => q.push(" AND t.delivery IS NOT NULL"),
            Some("cancelled") => q.push(" AND ").push(CANCEL).push(" IS NOT NULL"),
            _ => return Err(Error::invalid("状态无效")),
        };
    }
    Ok(q)
}

async fn listing(db: &mut MySqlConnection, args: &Value, preview: bool) -> Result<Value> {
    let offset = match args.get("offset") {
        None => 0,
        Some(v) => v
            .as_u64()
            .filter(|&n| n < 100_000_000)
            .ok_or_else(|| Error::invalid("分页无效"))?,
    };
    let mut count = filtered(
        format!(
            "SELECT COUNT(*) n,COUNT(t.delivery) finished,COUNT(DISTINCT t.agent) agents FROM {SOURCE}"
        ),
        args,
    )?;
    let stats: (i64, i64, i64) = count.build_query_as().fetch_one(&mut *db).await?;
    let mut q = filtered(select(), args)?;
    q.push(" ORDER BY t.archive_day DESC, t.delivery IS NULL DESC, t.updated_at DESC, t.id DESC LIMIT 25 OFFSET ")
        .push_bind(offset);
    let rows = q
        .build()
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|r| entry(decode(r)?, preview))
        .collect::<Result<Vec<_>>>()?;
    Ok(
        json!({"stats":{"n":stats.0,"finished":stats.1,"agents":stats.2},"rows":rows,
        "offset":offset,"today":crate::today()}),
    )
}

async fn archive(db: &mut MySqlConnection) -> Result<Value> {
    let days = sqlx::query_as::<_,(NaiveDate,i64)>(
        "SELECT archive_day,COUNT(*) FROM agent_tickets GROUP BY archive_day ORDER BY archive_day DESC"
    ).fetch_all(&mut *db).await?.into_iter().map(|(d,n)| json!({"day":d.to_string(),"n":n})).collect::<Vec<_>>();
    let agents =
        sqlx::query_scalar::<_, String>("SELECT DISTINCT agent FROM agent_tickets ORDER BY agent")
            .fetch_all(db)
            .await?;
    Ok(json!({"days":days,"agents":agents}))
}

pub async fn invoke(app: &App, name: &str, args: Value, preview: bool) -> Result<Value> {
    if matches!(name, "ticket_report_get" | "ticket_report_export") {
        return reports::read(app, number(&args["id"])?, name, args).await;
    }
    let mut tx = app.pool.begin().await?;
    let mut changes = reports::Change::default();
    let mut result = match name {
        "ticket_get" => detail(&mut tx, number(&args["id"])?).await?,
        "ticket_create" => create(&mut tx, &args).await?,
        "ticket_update"
        | "ticket_mark"
        | "ticket_cancel"
        | "ticket_finish"
        | "ticket_add"
        | "ticket_report_write"
        | "ticket_report_discard" => {
            let (row, action) = change(&mut tx, &app.root, name, args).await?;
            changes = action;
            row
        }
        "ticket_list" => listing(&mut tx, &args, preview).await?,
        "archive" => archive(&mut tx).await?,
        _ => return Err(Error::invalid("未知操作")),
    };
    reports::present(&mut result)?;
    changes.publish();
    tx.commit().await?;
    changes.committed().await;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({
            "agent":"demo", "version":2, "archive_day":"2024-02-28",
            "items":[{"title":"A","state":"todo"},{"title":"B","state":"todo"}],
            "delivery":null, "cancel_reason":null,
        })
    }

    fn change_item(row: &mut Value, task: u32, state: &str) -> Result<()> {
        let args =
            json!({"agent":"demo","version":2,"task":task,"state":state,"note":" 状态说明 "});
        let log = apply(row, "ticket_update", &args, "2024-02-29")?;
        assert_eq!(
            log,
            json!({"action":"进度更新","task":task,"state":state,"note":"状态说明"})
        );
        summarize(row)
    }

    #[test]
    fn bounds_and_stale_writes() -> Result<()> {
        for invalid in [
            json!([]),
            json!(vec!["A"; 61]),
            json!([" "]),
            json!([false]),
        ] {
            assert!(initial_items(&invalid).is_err());
        }
        let mut row = sample();
        let add = json!({"agent":"demo","version":2,"title":" C "});
        for rejected in [
            json!({"agent":"other","version":2,"title":"C"}),
            json!({"agent":"demo","version":1,"title":"C"}),
            json!({"agent":"demo","version":true,"title":"C"}),
        ] {
            assert!(apply(&mut row, "ticket_add", &rejected, "2024-02-29").is_err());
        }
        assert!(change_item(&mut row, 0, "doing").is_err());
        assert!(change_item(&mut row, 3, "doing").is_err());
        assert!(change_item(&mut row, 2, "delivered").is_err());
        assert_eq!(row, sample());
        let log = apply(&mut row, "ticket_add", &add, "2024-02-29")?;
        assert_eq!(log["task"], 3);
        assert_eq!(row["items"][2], json!({"title":"C","state":"todo"}));
        row["items"] = Value::Array(initial_items(&json!(vec!["A"; 60]))?);
        assert!(apply(&mut row, "ticket_add", &add, "2024-02-29").is_err());
        Ok(())
    }

    #[test]
    fn cancelled_items_do_not_block_delivery() -> Result<()> {
        let mut row = sample();
        summarize(&mut row)?;
        assert_eq!(row["state"], "todo");
        let finish = json!({"agent":"demo","version":2,"summary":"交付"});
        assert!(apply(&mut row, "ticket_finish", &finish, "2024-02-29").is_err());
        change_item(&mut row, 1, "blocked")?;
        assert_eq!(row["state"], "blocked");
        change_item(&mut row, 1, "cancelled")?;
        assert_eq!(row["total"], 1);
        assert_eq!(row["cancelled_count"], 1);
        assert!(change_item(&mut row, 2, "cancelled").is_err());
        assert!(change_item(&mut row, 1, "doing").is_err());
        change_item(&mut row, 2, "done")?;
        assert_eq!(row["state"], "doing");
        assert_eq!(row["archive_day"], "2024-02-28");
        apply(&mut row, "ticket_finish", &finish, "2024-02-29")?;
        summarize(&mut row)?;
        assert_eq!(row["archive_day"], "2024-02-29");
        assert_eq!(row["state"], "delivered");
        assert!(change_item(&mut row, 2, "doing").is_err());
        assert_eq!(entry(row, true)?["headline"], "交付");
        Ok(())
    }

    #[test]
    fn cancelling_locks_the_ticket_without_delivering() -> Result<()> {
        let mut row = sample();
        let mut cancel = json!({"agent":"demo","version":2,"reason":" "});
        assert!(apply(&mut row, "ticket_cancel", &cancel, "2024-02-29").is_err());
        cancel["reason"] = "重复".into();
        let event = apply(&mut row, "ticket_cancel", &cancel, "2024-02-29")?;
        row["cancel_reason"] = event["cancel_reason"].clone();
        summarize(&mut row)?;
        assert_eq!(row["state"], "cancelled");
        assert_eq!(row["archive_day"], "2024-02-29");
        assert!(row["delivery"].is_null());
        assert!(change_item(&mut row, 1, "doing").is_err());
        assert_eq!(entry(row, true)?["headline"], "重复");
        Ok(())
    }

    #[test]
    fn conclusion_only_on_explicit_delivery() -> Result<()> {
        let mut row = sample();
        change_item(&mut row, 1, "done")?;
        change_item(&mut row, 2, "done")?;
        let mut args = json!({"agent":"demo","version":2,"summary":"已完成对照"});
        let finish =
            |row: &mut Value, args: &Value| apply(row, "ticket_finish", args, "2024-02-29");
        assert!(finish(&mut row.clone(), &args)?.get("conclusion").is_none());
        for invalid in [
            Value::Null,
            json!(1),
            json!(" \n "),
            json!("字".repeat(1601)),
        ] {
            args["conclusion"] = invalid;
            assert!(finish(&mut row, &args).is_err());
            assert!(row["delivery"].is_null());
        }
        let finding = "研".repeat(1600);
        args["conclusion"] = json!(format!(" {finding} "));
        let event = finish(&mut row, &args)?;
        assert_eq!(event["conclusion"], finding);
        assert_eq!(row["delivery"], "已完成对照");
        assert!(finish(&mut row, &args).is_err());
        row["conclusion"] = event["conclusion"].clone();
        assert!(entry(row.clone(), false)?.get("conclusion").is_none());
        assert_eq!(entry(row, true)?["conclusion"], "研".repeat(150));
        Ok(())
    }

    #[test]
    fn list_keeps_previews_separate_and_supports_legacy_metrics() -> Result<()> {
        let mut row = json!({"items":[
            {"title":"A","state":"done"},
            {"title":"B","state":"doing","note":"早"},
            {"title":"C","state":"blocked","note":"晚"},
            {"title":"D","state":"todo"},
            {"title":"E","state":"cancelled"}
        ]});
        let brief = entry(row.clone(), false)?;
        for key in [
            "items", "delivery", "legacy", "preview", "headline", "metrics",
        ] {
            assert!(brief.get(key).is_none());
        }
        let preview = entry(row.clone(), true)?;
        assert_eq!(preview["headline"], "早");
        assert_eq!(
            preview["preview"],
            json!([
                {"title":"C","state":"blocked"},{"title":"B","state":"doing"},
                {"title":"D","state":"todo"},{"title":"A","state":"done"}
            ])
        );
        row["legacy"] = json!({"metrics":{"count":4},"headline":"例".repeat(151)});
        let preview = entry(row, true)?;
        assert_eq!(preview["headline"], "例".repeat(150));
        assert_eq!(preview["metrics"], json!({"count":4}));
        Ok(())
    }

    #[test]
    fn search_binds_values_and_validates_filters() -> Result<()> {
        assert_eq!(lookup_id("tk-0012"), 12);
        assert_eq!(lookup_id("12"), 12);
        assert_eq!(lookup_id("12345678901"), 0);
        assert_eq!(lookup_id("TK-+12"), 0);
        let q = filtered(
            select(),
            &json!({"day":"2024-02-29","query":"quoted'word","status":"active"}),
        )?;
        assert!(!q.sql().contains("quoted"));
        assert!(q.sql().contains("t.delivery IS NULL"));
        assert!(filtered(select(), &json!({"day":"2023-02-29"})).is_err());
        assert!(filtered(select(), &json!({"status":"done"})).is_err());
        Ok(())
    }
}
