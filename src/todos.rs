//! Personal checklists shared by the board and MCP. Times are local to UTC+8.
use std::{fs, path::Path};

use chrono::{Datelike, NaiveDate};
use rusqlite::{
    Connection, Row, TransactionBehavior, params, params_from_iter, types::Value as Sql,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Error, Result, now, number, text, today, url};

const DB: &str = "todos.sqlite3";
const SOURCE: &str = "todos LEFT JOIN trash ON todos.id=trash.todo_id";

pub fn init(root: &Path) -> Result<()> {
    let mut dir = fs::DirBuilder::new();
    let mut file = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        dir.mode(0o700);
        file.mode(0o600);
    }
    dir.recursive(true).create(root)?;
    file.create(true).append(true).open(root.join(DB))?;
    Connection::open(root.join(DB))?.execute_batch(
        "CREATE TABLE IF NOT EXISTS todos (
            id INTEGER PRIMARY KEY, agent TEXT NOT NULL, title TEXT NOT NULL,
            created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
            version INTEGER NOT NULL, items TEXT NOT NULL, completed INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS changes (
            todo_id INTEGER, version INTEGER, at_time TEXT, action TEXT, note TEXT,
            PRIMARY KEY(todo_id, version)
        );
        CREATE TABLE IF NOT EXISTS trash (
            todo_id INTEGER PRIMARY KEY, expires_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS todo_sequence (key INTEGER PRIMARY KEY, last_id INTEGER);
        INSERT OR IGNORE INTO todo_sequence SELECT 1,coalesce(max(id),0) FROM todos;",
    )?;
    Ok(())
}

pub fn purge(root: &Path) -> Result<()> {
    let mut db = Connection::open(root.join(DB))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let cutoff = now();
    let expired = "SELECT todo_id FROM trash WHERE expires_at<=?";
    tx.execute(
        &format!("DELETE FROM changes WHERE todo_id IN ({expired})"),
        [&cutoff],
    )?;
    tx.execute(
        &format!("DELETE FROM todos WHERE id IN ({expired})"),
        [&cutoff],
    )?;
    tx.execute("DELETE FROM trash WHERE expires_at<=?", [&cutoff])?;
    tx.commit()?;
    Ok(())
}

pub fn invoke(root: &Path, name: &str, args: &Value) -> Result<Value> {
    let mode = match name {
        "archive" | "todo_get" | "todo_list" => TransactionBehavior::Deferred,
        "todo_create" | "todo_update" | "todo_delete" | "todo_restore" => {
            TransactionBehavior::Immediate
        }
        _ => return Err(Error::invalid("未知操作")),
    };
    let mut db = Connection::open(root.join(DB))?;
    let tx = db.transaction_with_behavior(mode)?;
    let result = match name {
        "archive" => archive(&tx, args["trash"] == true)?,
        "todo_list" => listing(&tx, args)?,
        "todo_get" => detail(&tx, number(&args["id"])?)?,
        _ => save(&tx, name, args)?,
    };
    tx.commit()?;
    Ok(result)
}

#[derive(Deserialize, Serialize)]
struct Item {
    title: String,
    state: String,
}

impl Item {
    fn new(title: &Value, done: bool) -> Result<Self> {
        Ok(Self {
            title: text(title, 180)?,
            state: if done { "done" } else { "todo" }.into(),
        })
    }
}

struct Checklist {
    id: u32,
    agent: String,
    title: String,
    created_at: String,
    updated_at: String,
    version: u32,
    items: Vec<Item>,
    completed: bool,
    expires_at: Option<String>,
}

impl Checklist {
    fn read(row: &Row<'_>) -> Result<Self> {
        let expires_at = row.get::<_, Option<String>>("expires_at")?;
        if expires_at.as_ref().is_some_and(|expiry| expiry <= &now()) {
            return Err(Error::invalid("待办已过期"));
        }
        Ok(Self {
            id: row.get("id")?,
            agent: row.get("agent")?,
            title: row.get("title")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            version: row.get("version")?,
            items: serde_json::from_str(&row.get::<_, String>("items")?)?,
            completed: row.get("completed")?,
            expires_at,
        })
    }

    fn into_json(self) -> Value {
        let done = self.items.iter().filter(|i| i.state == "done").count();
        let state = if self.completed {
            "delivered"
        } else if done != 0 {
            "doing"
        } else {
            "todo"
        };
        json!({
            "id": self.id, "agent": self.agent, "title": self.title,
            "created_at": self.created_at, "updated_at": self.updated_at,
            "archive_day": self.created_at.get(..10), "version": self.version,
            "items": self.items, "expires_at": self.expires_at, "deleted": self.expires_at.is_some(),
            "state": state, "done": done, "total": self.items.len(), "cancelled_count": 0,
            "url": url(&format!("/todos?todo={}", self.id)),
        })
    }
}

fn get(db: &Connection, id: u32) -> Result<Checklist> {
    let mut stmt = db.prepare(&format!("SELECT * FROM {SOURCE} WHERE id=?"))?;
    let mut rows = stmt.query([id])?;
    Checklist::read(rows.next()?.ok_or_else(|| Error::invalid("未找到待办"))?)
}

fn detail(db: &Connection, id: u32) -> Result<Value> {
    let mut result = get(db, id)?.into_json();
    let mut stmt = db.prepare(
        "SELECT at_time,version,action,note FROM changes WHERE todo_id=? ORDER BY version DESC LIMIT 100",
    )?;
    let events = stmt
        .query_map([id], |row| {
            Ok(json!({
                "at": row.get::<_, String>(0)?, "version": row.get::<_, i64>(1)?,
                "action": row.get::<_, String>(2)?, "note": row.get::<_, String>(3)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    result["events"] = Value::Array(events);
    Ok(result)
}

fn scope(trash: bool) -> (&'static str, Vec<Sql>) {
    if trash {
        ("expires_at>?", vec![now().into()])
    } else {
        ("expires_at IS NULL", vec![])
    }
}

fn archive(db: &Connection, trash: bool) -> Result<Value> {
    let (filter, values) = scope(trash);
    let days = db.prepare(&format!(
        "SELECT substr(created_at,1,10) day,count(*) FROM {SOURCE} WHERE {filter} GROUP BY day ORDER BY day DESC"
    ))?.query_map(params_from_iter(&values), |row| {
        Ok(json!({"day": row.get::<_, String>(0)?, "n": row.get::<_, i64>(1)?}))
    })?.collect::<rusqlite::Result<Vec<_>>>()?;
    let agents = db
        .prepare(&format!(
            "SELECT DISTINCT agent FROM {SOURCE} WHERE {filter} ORDER BY agent"
        ))?
        .query_map(params_from_iter(&values), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"days": days, "agents": agents}))
}

fn listing(db: &Connection, args: &Value) -> Result<Value> {
    let offset = args
        .get("offset")
        .unwrap_or(&Value::from(0))
        .as_i64()
        .filter(|i| (0..100_000_000).contains(i))
        .ok_or_else(|| Error::invalid("分页无效"))?;
    let status = &args["status"];
    let (filter, mut values) = scope(status == "trash");
    let mut filters = vec![filter];
    if !status.is_null() && status != "trash" {
        if status != "active" && status != "done" {
            return Err(Error::invalid("状态无效"));
        }
        filters.push("completed=?");
        values.push((status == "done").into());
    }
    let supplied = |v: &&Value| !v.is_null() && *v != "";
    if let Some(day) = args.get("day").filter(supplied) {
        let raw = day.as_str().unwrap_or_default();
        let date = ["%Y-%m-%d", "%Y%m%d", "%G-W%V-%u", "%GW%V%u"]
            .iter()
            .find_map(|fmt| {
                NaiveDate::parse_from_str(raw, fmt)
                    .ok()
                    .filter(|d| (1..=9999).contains(&d.year()) && d.format(fmt).to_string() == raw)
            })
            .ok_or_else(|| Error::invalid("日期无效"))?;
        filters.push("substr(created_at,1,10)=?");
        values.push(date.to_string().into());
    }
    if let Some(agent) = args.get("agent").filter(supplied) {
        filters.push("agent=?");
        values.push(text(agent, 64)?.into());
    }
    if let Some(query) = args.get("query").filter(supplied) {
        filters.push("(instr(lower(title),lower(?)) OR instr(lower(agent),lower(?))
              OR EXISTS (SELECT 1 FROM json_each(todos.items)
                        WHERE instr(lower(json_extract(value,'$.title')),lower(?))) OR cast(id AS TEXT)=?)");
        values.extend(vec![Sql::Text(text(query, 120)?); 4]);
    }
    let source = format!("{SOURCE} WHERE {}", filters.join(" AND "));
    let n: i64 = db.query_row(
        &format!("SELECT count(*) FROM {source}"),
        params_from_iter(&values),
        |row| row.get(0),
    )?;
    let mut stmt = db.prepare(&format!(
        "SELECT * FROM {source} ORDER BY created_at DESC,id DESC LIMIT 25 OFFSET ?"
    ))?;
    values.push(offset.into());
    let mut cursor = stmt.query(params_from_iter(&values))?;
    let mut rows = vec![];
    while let Some(row) = cursor.next()? {
        rows.push(Checklist::read(row)?.into_json());
    }
    Ok(json!({"rows": rows, "stats": {"n": n}, "today": today(), "offset": offset}))
}

fn checked_items(value: &Value, create: bool) -> Result<Vec<Item>> {
    if create && !value.is_array() {
        return Err(Error::invalid("分项必须为列表"));
    }
    let items = value
        .as_array()
        .filter(|items| (1..=60).contains(&items.len()))
        .ok_or_else(|| Error::invalid("请提供 1 到 60 项待办"))?;
    items
        .iter()
        .map(|item| {
            if create {
                return Item::new(item, false);
            }
            let done = item["done"]
                .as_bool()
                .filter(|_| {
                    item.get("title").is_some() && item.as_object().is_some_and(|o| o.len() == 2)
                })
                .ok_or_else(|| Error::invalid("每项需提供 title 和布尔值 done"))?;
            Item::new(&item["title"], done)
        })
        .collect()
}

fn edit(todo: &mut Checklist, args: &Value) -> Result<(&'static str, String)> {
    if args.get("task").is_some() || args.get("done").is_some() {
        let done = args["done"]
            .as_bool()
            .filter(|_| {
                args.get("task").is_some() && args.as_object().is_some_and(|o| o.len() == 4)
            })
            .ok_or_else(|| Error::invalid("请同时指定 task 和 done，单独更新勾选状态"))?;
        let index = number(&args["task"])? as usize - 1;
        let item = todo
            .items
            .get_mut(index)
            .ok_or_else(|| Error::invalid("分项编号无效"))?;
        item.state = if done { "done" } else { "todo" }.into();
        return Ok((if done { "完成" } else { "重新打开" }, item.title.clone()));
    }
    if args.get("title").is_none() && args.get("items").is_none() {
        return Err(Error::invalid("请提供修改内容"));
    }
    let old_title = todo.title.clone();
    if let Some(title) = args.get("title") {
        todo.title = text(title, 120)?;
    }
    if let Some(items) = args.get("items") {
        todo.items = checked_items(items, false)?;
    } else if todo.items.len() == 1 && todo.items[0].title == old_title {
        todo.items[0].title.clone_from(&todo.title);
    }
    Ok((
        "编辑清单",
        format!("{} · {} 项", todo.title, todo.items.len()),
    ))
}

fn save(db: &Connection, name: &str, args: &Value) -> Result<Value> {
    let ts = now();
    let (id, version, action, note) = if name == "todo_create" {
        let title = text(&args["title"], 120)?;
        let items = match args.get("tasks") {
            Some(tasks) => checked_items(tasks, true)?,
            None => vec![Item::new(&args["title"], false)?],
        };
        let agent = text(&args["agent"], 64)?;
        // Do not reuse old links when the last checklist expires.
        let id: u32 = db.query_row(
            "UPDATE todo_sequence SET last_id=last_id+1 WHERE key=1 RETURNING last_id",
            [],
            |row| row.get(0),
        )?;
        db.execute(
            "INSERT INTO todos VALUES(?,?,?,?,?,1,?,0)",
            params![id, agent, title, ts, ts, serde_json::to_string(&items)?],
        )?;
        (id, 1, "创建待办", title)
    } else {
        let id = number(&args["id"])?;
        let mut todo = get(db, id)?;
        if number(&args["version"])? != todo.version {
            return Err(Error::invalid("待办已更新，请重新打开后再编辑"));
        }
        if todo.expires_at.is_some() != (name == "todo_restore") {
            return Err(Error::invalid("待办状态已变化，请刷新"));
        }
        let version = todo.version.checked_add(1).ok_or_else(Error::internal)?;
        let (action, note) = match name {
            "todo_delete" => {
                let expiry: String = db.query_row(
                    "INSERT INTO trash VALUES(?, datetime(?, '+7 days')) RETURNING expires_at",
                    params![id, ts],
                    |row| row.get(0),
                )?;
                ("移入回收站", format!("{expiry} 前可恢复"))
            }
            "todo_restore" => {
                db.execute("DELETE FROM trash WHERE todo_id=?", [id])?;
                ("恢复待办", todo.title.clone())
            }
            _ => edit(&mut todo, args)?,
        };
        let completed = todo.items.iter().all(|item| item.state == "done");
        db.execute(
            "UPDATE todos SET title=?,updated_at=?,version=?,items=?,completed=? WHERE id=?",
            params![
                todo.title,
                ts,
                version,
                serde_json::to_string(&todo.items)?,
                completed,
                id
            ],
        )?;
        (id, version, action, note)
    };
    db.execute(
        "INSERT INTO changes VALUES(?,?,?,?,?)",
        params![id, version, ts, action, note],
    )?;
    detail(db, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_checklist_can_be_edited_and_searched() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        init(root)?;
        let db = Connection::open(root.join(DB))?;
        db.execute_batch(
            r#"INSERT INTO todos VALUES(8,'A','清单','2024-05-01 23:59:59','2024-05-01 23:59:59',1,
                      '[{"title":"清单","state":"todo"}]',0);
                DROP TABLE todo_sequence;"#,
        )?;
        init(root)?;
        let edit = invoke(
            root,
            "todo_update",
            &json!({"id":8,"version":1,"title":" 更新 "}),
        )?;
        assert_eq!(edit["items"][0]["title"], "更新");
        let edit = invoke(
            root,
            "todo_update",
            &json!({
                "id":8,"version":2,"items":[{"title":"先做","done":true},{"title":"Next","done":false}]
            }),
        )?;
        assert_eq!(edit["state"], "doing");
        assert_eq!(edit["archive_day"], "2024-05-01");
        let list = invoke(
            root,
            "todo_list",
            &json!({
                "agent":"A","day":"2024-05-01","status":"active","query":"next"
            }),
        )?;
        assert_eq!(list["stats"]["n"], 1);
        assert_eq!(list["rows"][0]["id"], 8);
        assert!(list["rows"][0].get("events").is_none());
        let created = invoke(root, "todo_create", &json!({"agent":"B","title":"单项"}))?;
        assert_eq!(created["id"], 9);
        assert_eq!(
            invoke(root, "archive", &json!({}))?["agents"],
            json!(["A", "B"])
        );
        Ok(())
    }

    #[test]
    fn only_one_editor_can_change_a_version() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        init(root)?;
        invoke(
            root,
            "todo_create",
            &json!({"agent":"A","title":"合计","tasks":["甲","乙"]}),
        )?;
        for patch in [
            json!({"id":1,"version":1,"task":1,"done":false,"title":"新标题"}),
            json!({"id":1,"version":1,"items":[{"title":"甲","done":1}]}),
            json!({"id":1,"version":1,"task":3,"done":true}),
        ] {
            assert!(invoke(root, "todo_update", &patch).is_err());
        }
        std::thread::scope(|s| {
            let workers = [1, 2].map(|task| {
                s.spawn(move || {
                    invoke(
                        root,
                        "todo_update",
                        &json!({"id":1,"version":1,"task":task,"done":true}),
                    )
                    .is_ok()
                })
            });
            let [a, b] = workers.map(|w| w.join().unwrap());
            assert_ne!(a, b);
        });
        let current = invoke(root, "todo_get", &json!({"id":1}))?;
        assert_eq!(current["version"], 2);
        assert_eq!(current["events"].as_array().unwrap().len(), 2);
        assert_eq!(current["done"], 1);
        Ok(())
    }

    #[test]
    fn failed_event_rolls_back_the_entire_edit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        init(root)?;
        let original = invoke(root, "todo_create", &json!({"agent":"A","title":"清单"}))?;
        Connection::open(root.join(DB))?.execute_batch(
            "CREATE TRIGGER reject_event BEFORE INSERT ON changes
             BEGIN SELECT RAISE(ABORT, 'test'); END;",
        )?;
        assert!(invoke(root, "todo_delete", &json!({"id":1,"version":1})).is_err());
        assert_eq!(invoke(root, "todo_get", &json!({"id":1}))?, original);
        Ok(())
    }

    #[test]
    fn restore_retains_progress_and_purge_never_reuses_ids() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        init(root)?;
        invoke(root, "todo_create", &json!({"agent":"A","title":"清单"}))?;
        invoke(
            root,
            "todo_update",
            &json!({"id":1,"version":1,"task":1,"done":true}),
        )?;
        let deleted = invoke(root, "todo_delete", &json!({"id":1,"version":2}))?;
        let db = Connection::open(root.join(DB))?;
        let deleted_at = chrono::NaiveDateTime::parse_from_str(
            deleted["updated_at"].as_str().unwrap(),
            "%Y-%m-%d %H:%M:%S",
        )
        .unwrap();
        assert_eq!(
            deleted["expires_at"],
            (deleted_at + chrono::Days::new(7)).to_string()
        );
        assert_eq!(invoke(root, "archive", &json!({}))?["days"], json!([]));
        assert_eq!(
            invoke(root, "archive", &json!({"trash":true}))?["agents"],
            json!(["A"])
        );
        purge(root)?;
        let restored = invoke(root, "todo_restore", &json!({"id":1,"version":3}))?;
        assert_eq!(restored["state"], "delivered");
        assert_eq!(restored["events"][0]["action"], "恢复待办");
        assert!(restored["expires_at"].is_null());
        invoke(root, "todo_delete", &json!({"id":1,"version":4}))?;
        db.execute("UPDATE trash SET expires_at=?", [now()])?;
        assert!(invoke(root, "todo_restore", &json!({"id":1,"version":5})).is_err());
        assert_eq!(
            invoke(root, "todo_list", &json!({"status":"trash"}))?["stats"]["n"],
            0
        );
        purge(root)?;
        for table in ["todos", "changes", "trash"] {
            let count: i64 = db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })?;
            assert_eq!(count, 0);
        }
        init(root)?;
        let created = invoke(root, "todo_create", &json!({"agent":"A","title":"另一项"}))?;
        assert_eq!(created["id"], 2);
        Ok(())
    }
}
