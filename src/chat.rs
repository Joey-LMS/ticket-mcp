//! Reusable Codex / AGY session registry, invocation bridge, and local chat archive.
use crate::{Error, Result, http::App, notes::require, now, today, url};
use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{Value, json};
use sqlx::{MySqlPool, QueryBuilder, Row, mysql::MySqlRow};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use tokio::{process::Command, sync::Mutex as AsyncMutex};

const DEFAULT_ROOM: &str = "default";
const DEFAULT_TIMEOUT_SECS: u64 = 180;
const MAX_TIMEOUT_SECS: u64 = 600;
const MESSAGE_LIMIT: usize = 64 * 1024;
const ARCHIVE_DIR: &str = "chat";

static LOCKS: LazyLock<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn session_lock(name: &str) -> Arc<AsyncMutex<()>> {
    let mut map = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(name.to_owned())
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

fn is_busy(name: &str) -> bool {
    let map = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    map.get(name)
        .is_some_and(|lock| lock.try_lock().is_err())
}

pub fn init(root: &Path) -> Result<()> {
    let dir = root.join(ARCHIVE_DIR);
    require(!dir.is_symlink(), "不支持聊天归档目录链接")?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(&dir)?;
    Ok(())
}

fn append_archive(root: &Path, entry: &Value) -> Result<()> {
    let day = entry["archive_day"]
        .as_str()
        .filter(|s| s.len() == 10 && s.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        .ok_or_else(Error::internal)?;
    let dir = root.join(ARCHIVE_DIR);
    init(root)?;
    let path = dir.join(format!("{day}.jsonl"));
    require(!path.is_symlink(), "不支持归档文件链接")?;
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.create(true).append(true).open(&path)?;
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    file.write_all(&line)?;
    Ok(())
}

fn clean_text(v: &Value, field: &str, limit: usize) -> Result<String> {
    let s = v
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= limit)
        .ok_or_else(|| Error::invalid(format!("{field} 需要 1 到 {limit} 个字符")))?;
    Ok(s.to_owned())
}

fn opt_text(v: Option<&Value>, field: &str, limit: usize) -> Result<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(val) => {
            let s = val.as_str().map(str::trim).unwrap_or("");
            if s.is_empty() {
                return Ok(None);
            }
            if s.chars().count() > limit {
                return Err(Error::invalid(format!("{field} 不能超过 {limit} 个字符")));
            }
            Ok(Some(s.to_owned()))
        }
    }
}

fn validate_name(v: &Value, field: &str) -> Result<String> {
    let s = clean_text(v, field, 64)?;
    if s.chars().any(|c| c.is_control() || matches!(c, '/' | '\\')) {
        return Err(Error::invalid(format!("{field} 含无效字符")));
    }
    Ok(s)
}

fn validate_room(v: Option<&Value>) -> Result<String> {
    match opt_text(v, "room", 64)? {
        None => Ok(DEFAULT_ROOM.to_owned()),
        Some(s) => {
            if s.chars().any(|c| c.is_control() || matches!(c, '/' | '\\')) {
                return Err(Error::invalid("room 含无效字符"));
            }
            Ok(s)
        }
    }
}

fn validate_kind(v: &Value) -> Result<String> {
    let s = clean_text(v, "kind", 16)?.to_ascii_lowercase();
    match s.as_str() {
        "codex" | "agy" => Ok(s),
        _ => Err(Error::invalid("kind 仅支持 codex 或 agy")),
    }
}

fn validate_session_id(v: &Value) -> Result<String> {
    let s = clean_text(v, "session_id", 128)?;
    if s.starts_with('-')
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        return Err(Error::invalid(
            "session_id 仅允许字母、数字及 - _ . :，且不能以 - 开头",
        ));
    }
    Ok(s)
}

fn validate_cwd(v: &Value) -> Result<String> {
    let raw = clean_text(v, "cwd", 512)?;
    let path = PathBuf::from(&raw);
    if !path.is_absolute() {
        return Err(Error::invalid("cwd 必须是绝对路径"));
    }
    let canonical = path
        .canonicalize()
        .map_err(|_| Error::invalid("cwd 工作目录不存在或无法访问"))?;
    if !canonical.is_dir() {
        return Err(Error::invalid("cwd 不是有效目录"));
    }
    canonical
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::invalid("cwd 路径编码无效"))
}

fn decode_session(r: MySqlRow) -> Result<Value> {
    let name: String = r.try_get("name")?;
    let ts = |k: &str| {
        r.try_get::<Option<NaiveDateTime>, _>(k)
            .map(|dt| dt.map(|d| d.to_string()))
    };
    let status: String = r.try_get("status")?;
    Ok(json!({
        "name": name,
        "kind": r.try_get::<String, _>("kind")?,
        "session_id": r.try_get::<String, _>("session_id")?,
        "cwd": r.try_get::<String, _>("cwd")?,
        "description": r.try_get::<Option<String>, _>("description")?,
        "registered_by": r.try_get::<Option<String>, _>("registered_by")?,
        "status": status,
        "busy": status == "active" && is_busy(&name),
        "created_at": ts("created_at")?,
        "updated_at": ts("updated_at")?,
        "revoked_at": ts("revoked_at")?,
        "revoked_by": r.try_get::<Option<String>, _>("revoked_by")?,
    }))
}

fn decode_message(r: MySqlRow) -> Result<Value> {
    let ts: NaiveDateTime = r.try_get("created_at")?;
    let day: NaiveDate = r.try_get("archive_day")?;
    Ok(json!({
        "id": r.try_get::<u32, _>("id")?,
        "room": r.try_get::<String, _>("room")?,
        "sender": r.try_get::<String, _>("sender")?,
        "recipient": r.try_get::<String, _>("recipient")?,
        "body": r.try_get::<String, _>("body")?,
        "kind": r.try_get::<String, _>("kind")?,
        "status": r.try_get::<String, _>("status")?,
        "session_ref": r.try_get::<Option<String>, _>("session_ref")?,
        "duration_ms": r.try_get::<Option<u32>, _>("duration_ms")?,
        "archive_day": day.to_string(),
        "created_at": ts.to_string(),
    }))
}

async fn record_message(
    pool: &MySqlPool,
    root: &Path,
    room: &str,
    sender: &str,
    recipient: &str,
    body: &str,
    kind: &str,
    status: &str,
    session_ref: Option<&str>,
    duration_ms: Option<u32>,
) -> Result<Value> {
    let ts = now();
    let day = today();
    let res = sqlx::query(
        "INSERT INTO agent_messages
        (room,sender,recipient,body,kind,status,session_ref,duration_ms,archive_day,created_at)
        VALUES (?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(room)
    .bind(sender)
    .bind(recipient)
    .bind(body)
    .bind(kind)
    .bind(status)
    .bind(session_ref)
    .bind(duration_ms)
    .bind(&day)
    .bind(&ts)
    .execute(pool)
    .await?;
    let id = res.last_insert_id() as u32;
    let entry = json!({
        "id": id,
        "room": room,
        "sender": sender,
        "recipient": recipient,
        "body": body,
        "kind": kind,
        "status": status,
        "session_ref": session_ref,
        "duration_ms": duration_ms,
        "archive_day": day,
        "created_at": ts,
    });
    let root_buf = root.to_path_buf();
    let archive_entry = entry.clone();
    if let Err(err) = tokio::task::spawn_blocking(move || append_archive(&root_buf, &archive_entry))
        .await
        .unwrap_or_else(|_| Err(Error::internal()))
    {
        eprintln!("聊天本地归档写入失败: {err}");
    }
    Ok(entry)
}

async fn update_message_status(pool: &MySqlPool, id: u32, status: &str) -> Result<()> {
    sqlx::query("UPDATE agent_messages SET status=? WHERE id=?")
        .bind(status)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

async fn register(app: &App, args: &Value) -> Result<Value> {
    let name = validate_name(&args["name"], "name")?;
    let kind = validate_kind(&args["kind"])?;
    let session_id = validate_session_id(&args["session_id"])?;
    let cwd = validate_cwd(&args["cwd"])?;
    let description = opt_text(args.get("description"), "description", 240)?;
    let registered_by = opt_text(args.get("registered_by"), "registered_by", 64)?
        .unwrap_or_else(|| name.clone());
    let ts = now();

    sqlx::query(
        "INSERT INTO agent_sessions
        (name,kind,session_id,cwd,description,registered_by,status,created_at,updated_at,revoked_at,revoked_by)
        VALUES (?,?,?,?,?,?,'active',?,?,NULL,NULL)
        ON DUPLICATE KEY UPDATE
          kind=VALUES(kind),
          session_id=VALUES(session_id),
          cwd=VALUES(cwd),
          description=VALUES(description),
          registered_by=VALUES(registered_by),
          status='active',
          updated_at=VALUES(updated_at),
          revoked_at=NULL,
          revoked_by=NULL",
    )
    .bind(&name)
    .bind(&kind)
    .bind(&session_id)
    .bind(&cwd)
    .bind(&description)
    .bind(&registered_by)
    .bind(&ts)
    .bind(&ts)
    .execute(&app.pool)
    .await?;

    let notice = if registered_by == name {
        format!("已注册 {kind} 会话 {session_id}（目录：{cwd}）")
    } else {
        format!("已由 {registered_by} 注册 {kind} 会话 {session_id}（目录：{cwd}）")
    };
    record_message(
        &app.pool,
        &app.root,
        DEFAULT_ROOM,
        &registered_by,
        &name,
        &notice,
        "system",
        "ok",
        Some(&session_id),
        None,
    )
    .await?;

    let row = sqlx::query(
        "SELECT name,kind,session_id,cwd,description,registered_by,status,created_at,updated_at,revoked_at,revoked_by
        FROM agent_sessions WHERE name=?",
    )
    .bind(&name)
    .fetch_one(&app.pool)
    .await?;
    let mut session = decode_session(row)?;
    session["url"] = url("/chat").into();
    Ok(session)
}

async fn revoke(app: &App, args: &Value) -> Result<Value> {
    let name = validate_name(&args["name"], "name")?;
    let revoked_by = opt_text(args.get("revoked_by"), "revoked_by", 64)?
        .unwrap_or_else(|| name.clone());
    let reason = opt_text(args.get("reason"), "reason", 240)?;
    let ts = now();

    let res = sqlx::query(
        "UPDATE agent_sessions
        SET status='revoked', updated_at=?, revoked_at=?, revoked_by=?
        WHERE name=? AND status='active'",
    )
    .bind(&ts)
    .bind(&ts)
    .bind(&revoked_by)
    .bind(&name)
    .execute(&app.pool)
    .await?;
    if res.rows_affected() == 0 {
        return Err(Error::invalid("未找到有效注册的 Agent，或已被吊销"));
    }

    let notice = match reason {
        Some(ref r) => format!("已由 {revoked_by} 吊销注册（原因：{r}），原历史会话保留"),
        None => format!("已由 {revoked_by} 吊销注册，原历史会话保留"),
    };
    record_message(
        &app.pool,
        &app.root,
        DEFAULT_ROOM,
        &revoked_by,
        &name,
        &notice,
        "system",
        "ok",
        None,
        None,
    )
    .await?;

    let row = sqlx::query(
        "SELECT name,kind,session_id,cwd,description,registered_by,status,created_at,updated_at,revoked_at,revoked_by
        FROM agent_sessions WHERE name=?",
    )
    .bind(&name)
    .fetch_one(&app.pool)
    .await?;
    let mut session = decode_session(row)?;
    session["url"] = url("/chat").into();
    Ok(session)
}

pub async fn list_sessions(app: &App, args: &Value) -> Result<Value> {
    let include_revoked = args
        .get("include_revoked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let kind = match opt_text(args.get("kind"), "kind", 16)? {
        Some(k) => Some(validate_kind(&Value::String(k))?),
        None => None,
    };
    let mut qb = QueryBuilder::new(
        "SELECT name,kind,session_id,cwd,description,registered_by,status,created_at,updated_at,revoked_at,revoked_by
        FROM agent_sessions WHERE 1=1",
    );
    if !include_revoked {
        qb.push(" AND status='active'");
    }
    if let Some(k) = kind {
        qb.push(" AND kind=").push_bind(k);
    }
    qb.push(" ORDER BY FIELD(status,'active','revoked'), updated_at DESC, name ASC");
    let rows = qb.build().fetch_all(&app.pool).await?;
    let sessions = rows
        .into_iter()
        .map(decode_session)
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({
        "sessions": sessions,
        "url": url("/chat"),
    }))
}

fn format_prompt(from: &str, room: &str, message: &str) -> String {
    format!(
        "[协作消息 · 聊天室: {room} · 来自: {from}]\n请结合当前会话上下文直接回复对方，不要无意义地回 ping。\n\n{message}"
    )
}

fn trim_output(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw).trim().to_owned();
    if text.chars().count() <= MESSAGE_LIMIT {
        return text;
    }
    text.chars().take(MESSAGE_LIMIT).collect::<String>() + "\n…（内容过长已截断）"
}

fn codex_bin() -> String {
    std::env::var("TICKET_CODEX_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "codex".to_owned())
}

fn agy_bin() -> String {
    std::env::var("TICKET_AGY_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "agy".to_owned())
}

fn agy_app_data_dir(session_id: &str) -> Option<String> {
    if let Ok(explicit) = std::env::var("TICKET_AGY_APP_DATA_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    let home = std::env::home_dir()?;
    let gemini = home.join(".gemini");
    let filename = format!("{session_id}.db");
    if gemini.join("antigravity/conversations").join(&filename).is_file() {
        return Some("antigravity".to_owned());
    }
    if gemini
        .join("antigravity-cli/conversations")
        .join(&filename)
        .is_file()
    {
        return Some("antigravity-cli".to_owned());
    }
    None
}

async fn invoke_cli(
    kind: &str,
    session_id: &str,
    cwd: &str,
    prompt: &str,
    timeout_secs: u64,
) -> std::result::Result<String, String> {
    let bin = match kind {
        "codex" => codex_bin(),
        "agy" => agy_bin(),
        _ => return Err("不支持的 Agent 类型".to_owned()),
    };
    invoke_cli_with(kind, &bin, session_id, cwd, prompt, timeout_secs).await
}

async fn invoke_cli_with(
    kind: &str,
    bin: &str,
    session_id: &str,
    cwd: &str,
    prompt: &str,
    timeout_secs: u64,
) -> std::result::Result<String, String> {
    let timeout = Duration::from_secs(timeout_secs);
    match kind {
        "codex" => {
            let tmp = NamedTempFile::new().map_err(|e| format!("无法创建临时输出文件: {e}"))?;
            let out_path = tmp.path().to_path_buf();
            let mut cmd = Command::new(bin);
            cmd.current_dir(cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .args(["exec", "resume", "--json", "--skip-git-repo-check", "-o"])
                .arg(&out_path)
                .arg("--")
                .arg(session_id)
                .arg(prompt);
            let output = tokio::time::timeout(timeout, cmd.output())
                .await
                .map_err(|_| format!("调用 Codex 超时（超过 {timeout_secs} 秒）"))?
                .map_err(|e| format!("无法启动 codex 命令: {e}"))?;
            let last_msg = fs::read_to_string(&out_path).unwrap_or_default();
            if !output.status.success() {
                let err_detail = if !output.stderr.is_empty() {
                    trim_output(&output.stderr)
                } else if !last_msg.trim().is_empty() {
                    last_msg.trim().to_owned()
                } else {
                    trim_output(&output.stdout)
                };
                return Err(format!(
                    "codex 返回错误（退出码 {:?}）：{err_detail}",
                    output.status.code()
                ));
            }
            if !last_msg.trim().is_empty() {
                Ok(trim_output(last_msg.as_bytes()))
            } else {
                Ok(trim_output(&output.stdout))
            }
        }
        "agy" => {
            let mut cmd = Command::new(bin);
            cmd.current_dir(cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            if let Some(app_data_dir) = agy_app_data_dir(session_id) {
                cmd.arg(format!("--app_data_dir={app_data_dir}"));
            }
            cmd.args(["--conversation", session_id, "--output-format", "text", "--print"])
                .arg(prompt);
            let output = tokio::time::timeout(timeout, cmd.output())
                .await
                .map_err(|_| format!("调用 AGY 超时（超过 {timeout_secs} 秒）"))?
                .map_err(|e| format!("无法启动 agy 命令: {e}"))?;
            if !output.status.success() {
                let err_detail = if !output.stderr.is_empty() {
                    trim_output(&output.stderr)
                } else {
                    trim_output(&output.stdout)
                };
                return Err(format!(
                    "agy 返回错误（退出码 {:?}）：{err_detail}",
                    output.status.code()
                ));
            }
            Ok(trim_output(&output.stdout))
        }
        _ => Err("不支持的 Agent 类型".to_owned()),
    }
}

async fn send(app: &App, args: &Value) -> Result<Value> {
    let to = validate_name(&args["to"], "to")?;
    let from = match opt_text(args.get("from"), "from", 64)? {
        Some(s) => validate_name(&Value::String(s), "from")?,
        None => "我".to_owned(),
    };
    let room = validate_room(args.get("room"))?;
    let message = clean_text(&args["message"], "message", MESSAGE_LIMIT)?;
    let timeout_secs = args
        .get("timeout_secs")
        .and_then(Value::as_u64)
        .map(|s| s.clamp(10, MAX_TIMEOUT_SECS))
        .unwrap_or(DEFAULT_TIMEOUT_SECS);

    let row = sqlx::query(
        "SELECT name,kind,session_id,cwd,description,registered_by,status,created_at,updated_at,revoked_at,revoked_by
        FROM agent_sessions WHERE name=?",
    )
    .bind(&to)
    .fetch_optional(&app.pool)
    .await?
    .ok_or_else(|| Error::invalid(format!("未找到已注册的 Agent：{to}")))?;
    let target = decode_session(row)?;
    if target["status"] != "active" {
        return Err(Error::invalid(format!("Agent「{to}」已被吊销，请先重新注册")));
    }

    let kind = target["kind"].as_str().unwrap_or("").to_owned();
    let session_id = target["session_id"].as_str().unwrap_or("").to_owned();
    let cwd = target["cwd"].as_str().unwrap_or("").to_owned();
    if !Path::new(&cwd).is_dir() {
        return Err(Error::invalid(format!("Agent「{to}」的工作目录已不存在：{cwd}")));
    }

    let lock = session_lock(&to);
    let Ok(_guard) = lock.try_lock() else {
        return Err(Error::invalid(format!(
            "Agent「{to}」正在处理上一条消息，请稍后再试"
        )));
    };

    let req_msg = record_message(
        &app.pool,
        &app.root,
        &room,
        &from,
        &to,
        &message,
        "chat",
        "pending",
        Some(&session_id),
        None,
    )
    .await?;
    let req_id = req_msg["id"].as_u64().unwrap_or(0) as u32;

    let prompt = format_prompt(&from, &room, &message);
    let started = Instant::now();
    let outcome = invoke_cli(&kind, &session_id, &cwd, &prompt, timeout_secs).await;
    let duration_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;

    match outcome {
        Ok(reply_text) => {
            let reply_body = if reply_text.is_empty() {
                "（对方已完成处理，但未返回文本内容）".to_owned()
            } else {
                reply_text
            };
            let _ = update_message_status(&app.pool, req_id, "ok").await;
            let reply_msg = record_message(
                &app.pool,
                &app.root,
                &room,
                &to,
                &from,
                &reply_body,
                "reply",
                "ok",
                Some(&session_id),
                Some(duration_ms),
            )
            .await?;
            Ok(json!({
                "room": room,
                "from": from,
                "to": to,
                "kind": kind,
                "status": "ok",
                "message_id": req_id,
                "reply_id": reply_msg["id"],
                "reply": reply_body,
                "duration_ms": duration_ms,
                "url": url(&format!("/chat?room={room}")),
            }))
        }
        Err(err_text) => {
            let _ = update_message_status(&app.pool, req_id, "error").await;
            let reply_msg = record_message(
                &app.pool,
                &app.root,
                &room,
                &to,
                &from,
                &err_text,
                "error",
                "error",
                Some(&session_id),
                Some(duration_ms),
            )
            .await?;
            Ok(json!({
                "room": room,
                "from": from,
                "to": to,
                "kind": kind,
                "status": "error",
                "message_id": req_id,
                "reply_id": reply_msg["id"],
                "error": err_text,
                "duration_ms": duration_ms,
                "url": url(&format!("/chat?room={room}")),
            }))
        }
    }
}

pub async fn history(app: &App, args: &Value) -> Result<Value> {
    let room = opt_text(args.get("room"), "room", 64)?;
    let day = opt_text(args.get("day"), "day", 10)?;
    let agent = opt_text(args.get("agent"), "agent", 64)?;
    let query = opt_text(args.get("query"), "query", 120)?;
    let before_id = args.get("before_id").and_then(Value::as_u64).map(|v| v as u32);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 500) as u32)
        .unwrap_or(100);

    if let Some(ref d) = day
        && NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err()
    {
        return Err(Error::invalid("日期格式须为 YYYY-MM-DD"));
    }

    let mut qb = QueryBuilder::new(
        "SELECT id,room,sender,recipient,body,kind,status,session_ref,duration_ms,archive_day,created_at
        FROM agent_messages WHERE 1=1",
    );
    if let Some(ref r) = room {
        qb.push(" AND room=").push_bind(r.as_str());
    }
    if let Some(ref d) = day {
        qb.push(" AND archive_day=").push_bind(d.as_str());
    }
    if let Some(ref a) = agent {
        qb.push(" AND (sender=")
            .push_bind(a.as_str())
            .push(" OR recipient=")
            .push_bind(a.as_str())
            .push(")");
    }
    if let Some(ref q) = query {
        let pattern = format!("%{q}%");
        qb.push(" AND (body LIKE ")
            .push_bind(pattern.clone())
            .push(" OR sender LIKE ")
            .push_bind(pattern.clone())
            .push(" OR recipient LIKE ")
            .push_bind(pattern)
            .push(")");
    }
    if let Some(bid) = before_id {
        qb.push(" AND id<").push_bind(bid);
    }
    qb.push(" ORDER BY id DESC LIMIT ").push_bind(limit);
    let mut messages = qb
        .build()
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .map(decode_message)
        .collect::<Result<Vec<_>>>()?;
    messages.reverse();

    let rooms = sqlx::query_scalar::<_, String>(
        "SELECT DISTINCT room FROM agent_messages ORDER BY room ASC",
    )
    .fetch_all(&app.pool)
    .await?;
    let days = sqlx::query_scalar::<_, NaiveDate>(
        "SELECT DISTINCT archive_day FROM agent_messages ORDER BY archive_day DESC LIMIT 90",
    )
    .fetch_all(&app.pool)
    .await?
    .into_iter()
    .map(|d| d.to_string())
    .collect::<Vec<_>>();

    Ok(json!({
        "messages": messages,
        "rooms": rooms,
        "days": days,
        "archive_dir": app.root.join(ARCHIVE_DIR).to_string_lossy(),
        "url": url("/chat"),
    }))
}

pub async fn export(app: &App, args: &Value) -> Result<(&'static str, String, Vec<u8>)> {
    let format = args
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("md")
        .to_ascii_lowercase();
    let mut query_args = args.clone();
    if let Some(obj) = query_args.as_object_mut() {
        obj.remove("format");
        obj.insert("limit".to_owned(), json!(500));
    }
    let data = history(app, &query_args).await?;
    let messages = data["messages"].as_array().ok_or_else(Error::internal)?;
    let room_label = args
        .get("room")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("all");
    let day_label = args
        .get("day")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("archive");
    let safe = |s: &str| {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect::<String>()
    };
    let stem = format!("chat-{}-{}", safe(room_label), safe(day_label));

    if format == "jsonl" {
        let mut out = Vec::new();
        for msg in messages {
            out.extend_from_slice(&serde_json::to_vec(msg)?);
            out.push(b'\n');
        }
        return Ok(("application/x-ndjson; charset=utf-8", format!("{stem}.jsonl"), out));
    }

    let mut md = String::from("# Agent 协作聊天归档\n\n");
    for msg in messages {
        let id = msg["id"].as_u64().unwrap_or(0);
        let ts = msg["created_at"].as_str().unwrap_or("");
        let room = msg["room"].as_str().unwrap_or("");
        let sender = msg["sender"].as_str().unwrap_or("");
        let recipient = msg["recipient"].as_str().unwrap_or("");
        let kind = msg["kind"].as_str().unwrap_or("");
        let body = msg["body"].as_str().unwrap_or("");
        let dur = msg["duration_ms"]
            .as_u64()
            .map(|ms| format!(" · {:.1}s", ms as f64 / 1000.0))
            .unwrap_or_default();
        if kind == "system" {
            md.push_str(&format!("---\n*{ts} [{room}] {sender} → {recipient}：{body}*\n\n"));
        } else {
            md.push_str(&format!(
                "### #{id} {sender} → {recipient}\n`{ts}` · `{room}` · `{kind}`{dur}\n\n{body}\n\n"
            ));
        }
    }
    Ok(("text/markdown; charset=utf-8", format!("{stem}.md"), md.into_bytes()))
}

pub async fn invoke(app: &App, name: &str, args: Value) -> Result<Value> {
    match name {
        "chat_register" => register(app, &args).await,
        "chat_revoke" => revoke(app, &args).await,
        "chat_list" => list_sessions(app, &args).await,
        "chat_send" => send(app, &args).await,
        "chat_history" => history(app, &args).await,
        _ => Err(Error::invalid("工具名或参数不正确")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_identifiers_and_paths() {
        assert_eq!(validate_kind(&json!("Codex")).unwrap(), "codex");
        assert_eq!(validate_kind(&json!("agy")).unwrap(), "agy");
        assert!(validate_kind(&json!("claude")).is_err());

        assert_eq!(validate_session_id(&json!("019abc_def-123:4.5")).unwrap(), "019abc_def-123:4.5");
        assert!(validate_session_id(&json!("--exec")).is_err());
        assert!(validate_session_id(&json!("id with space")).is_err());
        assert!(validate_session_id(&json!("id;rm")).is_err());

        assert_eq!(validate_name(&json!("codex-main"), "name").unwrap(), "codex-main");
        assert!(validate_name(&json!("bad/name"), "name").is_err());
        assert!(validate_name(&json!("   "), "name").is_err());

        let tmp = tempfile::tempdir().unwrap();
        let cwd = validate_cwd(&json!(tmp.path().to_str().unwrap())).unwrap();
        assert!(Path::new(&cwd).is_dir());
        assert!(validate_cwd(&json!("relative/path")).is_err());
        assert!(validate_cwd(&json!(tmp.path().join("missing").to_str().unwrap())).is_err());
    }

    #[test]
    fn appends_local_jsonl_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let entry1 = json!({
            "id": 1,
            "room": "default",
            "sender": "codex-main",
            "recipient": "agy-review",
            "body": "第一条消息",
            "archive_day": "2026-12-30",
        });
        let entry2 = json!({
            "id": 2,
            "room": "default",
            "sender": "agy-review",
            "recipient": "codex-main",
            "body": "收到，回复中",
            "archive_day": "2026-12-30",
        });
        append_archive(tmp.path(), &entry1).unwrap();
        append_archive(tmp.path(), &entry2).unwrap();

        let archive = tmp.path().join("chat/2026-12-30.jsonl");
        let lines = fs::read_to_string(&archive).unwrap();
        let parsed: Vec<Value> = lines
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0]["body"], "第一条消息");
        assert_eq!(parsed[1]["body"], "收到，回复中");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&archive).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn session_lock_prevents_concurrent_resume() {
        let lock = session_lock("unit-test-busy-agent");
        assert!(!is_busy("unit-test-busy-agent"));
        let guard = lock.try_lock().unwrap();
        assert!(is_busy("unit-test-busy-agent"));
        assert!(lock.try_lock().is_err());
        drop(guard);
        assert!(!is_busy("unit-test-busy-agent"));
    }

    #[tokio::test]
    async fn invokes_codex_and_agy_stubs() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let codex_stub = tmp.path().join("codex-stub");
        fs::write(
            &codex_stub,
            "#!/bin/sh\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-o\" ]; then out=\"$2\"; shift 2; else shift; fi\ndone\nprintf 'codex-reply-ok' > \"$out\"\n",
        )
        .unwrap();
        fs::set_permissions(&codex_stub, fs::Permissions::from_mode(0o755)).unwrap();

        let agy_stub = tmp.path().join("agy-stub");
        fs::write(&agy_stub, "#!/bin/sh\nprintf 'agy-reply-ok'\n").unwrap();
        fs::set_permissions(&agy_stub, fs::Permissions::from_mode(0o755)).unwrap();

        let codex_res = invoke_cli_with(
            "codex",
            codex_stub.to_str().unwrap(),
            "sess-123",
            tmp.path().to_str().unwrap(),
            "hi codex",
            10,
        )
        .await
        .unwrap();
        assert_eq!(codex_res, "codex-reply-ok");

        let agy_res = invoke_cli_with(
            "agy",
            agy_stub.to_str().unwrap(),
            "conv-456",
            tmp.path().to_str().unwrap(),
            "hi agy",
            10,
        )
        .await
        .unwrap();
        assert_eq!(agy_res, "agy-reply-ok");
    }
}
