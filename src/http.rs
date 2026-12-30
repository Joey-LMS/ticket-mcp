use crate::{
    Error, Result, chat,
    notes::{self, Download},
    png, reports, rpc,
};
use axum::{
    Json, Router,
    body::{self, Body},
    extract::{Query, Request, State},
    http::{HeaderMap, Method, StatusCode as Status, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::MySqlPool;
use std::{collections::HashMap, path::PathBuf, time::Duration};
use tokio_util::io::ReaderStream;
use tower::limit::GlobalConcurrencyLimitLayer;

#[derive(Clone)]
pub struct App {
    pub pool: MySqlPool,
    pub root: PathBuf,
}

pub fn router(pool: MySqlPool, root: PathBuf) -> Router {
    Router::new()
        .route("/mcp", post(write))
        .route("/chat-api", post(write))
        .route("/notes-api", post(write))
        .route("/todos-api", post(write))
        .route("/tickets-api", post(write))
        .fallback(get(read))
        .layer(GlobalConcurrencyLimitLayer::new(16))
        .layer(middleware::from_fn(guard))
        .with_state(App { pool, root })
}

fn allowed(req: &Request) -> bool {
    let headers = req.headers();
    let single = |key: &str| -> Option<&str> {
        let mut all = headers.get_all(key).iter();
        let value = all.next()?.to_str().ok()?;
        all.next().is_none().then_some(value)
    };
    let Some(host) = single("host") else {
        return false;
    };
    let port = crate::PORT.get().unwrap_or(&8787);
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return false;
    }
    if headers.contains_key("sec-fetch-site")
        && !matches!(single("sec-fetch-site"), Some("none" | "same-origin"))
    {
        return false;
    }
    if req.method() == Method::POST
        && matches!(
            req.uri().path(),
            "/chat-api" | "/notes-api" | "/todos-api" | "/tickets-api"
        )
    {
        return single("origin").is_some_and(|s| s == format!("http://{host}"));
    }
    !headers.contains_key("origin")
}

async fn guard(request: Request, next: Next) -> Response {
    let mut response = if allowed(&request) {
        next.run(request).await
    } else {
        empty(Status::FORBIDDEN)
    };
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    h.insert(header::CONTENT_SECURITY_POLICY,"default-src 'self'; frame-ancestors 'none'; style-src 'self' 'unsafe-inline'; base-uri 'none'".parse().unwrap());
    response
}

fn empty(code: Status) -> Response {
    (code, Json(json!({}))).into_response()
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let code = if self.0.is_some() {
            Status::BAD_REQUEST
        } else {
            Status::SERVICE_UNAVAILABLE
        };
        (code, Json(json!({"error":self.to_string()}))).into_response()
    }
}

fn as_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/json")
        })
}

async fn write(State(app): State<App>, req: Request) -> Result<Response> {
    let path = req.uri().path().to_owned();
    if !as_json(req.headers()) {
        return Ok(empty(Status::BAD_REQUEST));
    }
    let limit = if path == "/todos-api" || path == "/tickets-api" {
        131072
    } else if path == "/chat-api" {
        262144
    } else if path == "/mcp" {
        // Allow the report text and one 4 MiB batch of Base64 images together.
        8 * 1024 * 1024
    } else {
        6 * 1024 * 1024
    };
    let Ok(Ok(bytes)) = tokio::time::timeout(
        Duration::from_secs(10),
        body::to_bytes(req.into_body(), limit),
    )
    .await
    else {
        return Ok(empty(Status::BAD_REQUEST));
    };
    let Ok(mut msg) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(empty(Status::BAD_REQUEST));
    };
    if !msg.is_object() {
        return Ok(empty(Status::BAD_REQUEST));
    }
    match path.as_str() {
        "/chat-api" => {
            let name = msg["name"].as_str().unwrap_or("").to_owned();
            if !name.starts_with("chat_") {
                return Err(Error::invalid("操作无效"));
            }
            let args = msg.get("args").cloned().unwrap_or_else(|| json!({}));
            Ok(Json(rpc::board(&app, &name, args, false).await?).into_response())
        }
        "/notes-api" => Ok(Json(rpc::invoke(&app, "notes-api", msg, false).await?).into_response()),
        "/tickets-api" => {
            Ok(Json(rpc::board(&app, "ticket_mark", msg, false).await?).into_response())
        }
        "/todos-api" => {
            let name = match msg.as_object_mut().unwrap().remove("action") {
                Some(action) if action == "delete" => "todo_delete",
                Some(action) if action == "restore" => "todo_restore",
                Some(_) => return Err(Error::invalid("操作无效")),
                None if msg.get("id").is_some() => "todo_update",
                None => {
                    msg["agent"] = json!("我");
                    "todo_create"
                }
            };
            Ok(Json(rpc::board(&app, name, msg, false).await?).into_response())
        }
        _ => {
            if msg["jsonrpc"] != "2.0" || msg.get("params").is_some_and(|p| !p.is_object()) {
                return Ok(empty(Status::BAD_REQUEST));
            }
            if msg.get("id").is_none() {
                return Ok(Status::ACCEPTED.into_response());
            }
            Ok(Json(rpc::reply(&app, &msg).await).into_response())
        }
    }
}

fn static_file(path: &str) -> Option<Response> {
    macro_rules! asset {
        ($file:literal,$mime:literal) => {
            (
                [(header::CONTENT_TYPE, concat!($mime, "; charset=utf-8"))],
                include_str!(concat!("../web/", $file)),
            )
                .into_response()
        };
    }
    Some(match path {
        "/" | "/todos" => asset!("index.html", "text/html"),
        "/notes" => asset!("notes.html", "text/html"),
        "/chat" => asset!("chat.html", "text/html"),
        "/receipt-icon.svg" => asset!("receipt-icon.svg", "image/svg+xml"),
        "/notes-icon.svg" => asset!("notes-icon.svg", "image/svg+xml"),
        "/chat-icon.svg" => asset!("chat-icon.svg", "image/svg+xml"),
        "/notes.css" => asset!("notes.css", "text/css"),
        "/chat.css" => asset!("chat.css", "text/css"),
        "/style.css" => asset!("style.css", "text/css"),
        "/app.js" => asset!("app.js", "text/javascript"),
        "/marks.js" => asset!("marks.js", "text/javascript"),
        "/receipt.js" => asset!("receipt.js", "text/javascript"),
        "/report.js" => asset!("report.js", "text/javascript"),
        "/report.css" => asset!("report.css", "text/css"),
        "/todos.js" => asset!("todos.js", "text/javascript"),
        "/notes.js" => asset!("notes.js", "text/javascript"),
        "/chat.js" => asset!("chat.js", "text/javascript"),
        _ => return None,
    })
}

fn download(filename: &str, mime: &str, content: Body) -> Response {
    (
        [
            (header::CONTENT_TYPE, mime.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        content,
    )
        .into_response()
}

async fn read(
    State(app): State<App>,
    Query(mut q): Query<HashMap<String, String>>,
    req: Request,
) -> Result<Response> {
    let path = req.uri().path();
    if let Some(file) = static_file(path) {
        return Ok(file);
    }
    q.retain(|_, v| !v.is_empty());
    let mut args = json!(q);
    if path.starts_with("/notes/") || path.starts_with("/reports/") {
        let result = if path.starts_with("/reports/") {
            reports::download(&app, path, args).await
        } else {
            let name = path.to_owned();
            tokio::task::spawn_blocking(move || notes::get(&app.root, &name, &args)).await?
        };
        return Ok(match result {
            Ok(Download::Data(mime, body)) => {
                ([(header::CONTENT_TYPE, mime)], body).into_response()
            }
            Ok(Download::Zip(name, file)) => {
                let stream = ReaderStream::new(tokio::fs::File::from_std(file));
                download(&name, "application/zip", Body::from_stream(stream))
            }
            Err(_) => empty(Status::NOT_FOUND),
        });
    }
    let id = |k: &str| {
        q.get(k)
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|i| *i > 0)
            .ok_or_else(|| Error::invalid("编号或版本无效"))
    };
    let data = match path {
        "/api/chat/sessions" => {
            if let Some(flag) = q.get("include_revoked") {
                args["include_revoked"] = flag
                    .parse::<bool>()
                    .map_err(|_| Error::invalid("include_revoked 须为 true 或 false"))?
                    .into();
            }
            chat::list_sessions(&app, &args).await?
        }
        "/api/chat/messages" => {
            if let Some(lim) = q.get("limit") {
                args["limit"] = json!(
                    lim.parse::<u32>()
                        .map_err(|_| Error::invalid("limit 无效"))?
                );
            }
            if let Some(bid) = q.get("before_id") {
                args["before_id"] = json!(
                    bid.parse::<u32>()
                        .map_err(|_| Error::invalid("before_id 无效"))?
                );
            }
            chat::history(&app, &args).await?
        }
        "/chat/export" => {
            let (mime, filename, bytes) = chat::export(&app, &args).await?;
            return Ok(download(&filename, mime, Body::from(bytes)));
        }
        "/api/report" => reports::read(&app, id("id")?, "view", json!({})).await?,
        "/api/archive" => rpc::invoke(&app, "archive", json!({}), false).await?,
        "/api/todos/archive" => {
            rpc::invoke(
                &app,
                "todo_archive",
                json!({"trash":args["status"]=="trash"}),
                false,
            )
            .await?
        }
        "/api/ticket.png" => {
            let (meta, png) = png::export(&app.pool, id("id")?, Some(id("version")?)).await?;
            return Ok(download(
                meta["filename"].as_str().unwrap(),
                "image/png",
                Body::from(png),
            ));
        }
        "/api/detail" | "/api/todos/detail" => {
            let name = if path == "/api/detail" {
                "ticket_get"
            } else {
                "todo_get"
            };
            rpc::board(&app, name, json!({"id":id("id")?}), false).await?
        }
        "/api/tickets" | "/api/todos/tickets" => {
            if let Some(flag) = q.get("starred") {
                args["starred"] = flag
                    .parse::<bool>()
                    .map_err(|_| Error::invalid("星标筛选须为 true 或 false"))?
                    .into();
            }
            let name = if path == "/api/tickets" {
                "ticket_list"
            } else {
                "todo_list"
            };
            args["offset"] = json!(
                q.get("offset")
                    .map(|n| n.parse::<u32>())
                    .transpose()
                    .map_err(|_| Error::invalid("分页无效"))?
                    .unwrap_or(0)
            );
            rpc::board(&app, name, args, true).await?
        }
        _ => return Ok(empty(Status::NOT_FOUND)),
    };
    Ok(Json(data).into_response())
}
