mod chat;
mod config;
mod http;
mod notes;
mod png;
mod reports;
mod rpc;
mod tickets;
mod todos;

use chrono::{FixedOffset, Utc};
use clap::Parser;
use serde_json::Value;
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use tokio::net::TcpListener;

static PORT: OnceLock<u16> = OnceLock::new();
static RUNTIME: OnceLock<PathBuf> = OnceLock::new();

fn runtime() -> &'static Path {
    RUNTIME.get_or_init(|| PathBuf::from(".runtime"))
}

fn url(path: &str) -> String {
    format!("http://127.0.0.1:{}{path}", PORT.get().unwrap_or(&8787))
}

fn now() -> String {
    Utc::now()
        .with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap())
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

fn today() -> String {
    now()[..10].to_owned()
}

fn text(value: &Value, limit: usize) -> Result<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= limit)
        .map(str::to_owned)
        .ok_or_else(|| Error::invalid(format!("需要 1 到 {limit} 个字符")))
}

fn number(v: &Value) -> Result<u32> {
    v.as_u64()
        .and_then(|x| u32::try_from(x).ok())
        .filter(|x| *x > 0)
        .ok_or_else(|| Error::invalid("编号或版本无效"))
}

type Result<T> = std::result::Result<T, Error>;

// Only explicit, user-facing validation errors can reach the web or MCP client.
#[derive(Debug)]
struct Error(Option<String>);

impl Error {
    fn invalid(message: impl ToString) -> Self {
        Self(Some(message.to_string()))
    }
    fn internal() -> Self {
        Self(None)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            self.0
                .as_deref()
                .unwrap_or("数据库不可用或请求无效，请查询后再试"),
        )
    }
}

macro_rules! opaque {
    ($($kind:ty),*) => { $(impl From<$kind> for Error {
        fn from(_: $kind) -> Self { Self::internal() }
    })* }
}
opaque!(
    sqlx::Error,
    rusqlite::Error,
    std::io::Error,
    serde_json::Error,
    zip::result::ZipError,
    tokio::task::JoinError
);

async fn janitor(root: PathBuf) {
    loop {
        let dir = root.clone();
        if !matches!(
            tokio::task::spawn_blocking(move || {
                let notes = notes::purge(&dir);
                let todos = todos::purge(&dir);
                notes.and(todos)
            })
            .await,
            Ok(Ok(()))
        ) {
            eprintln!("过期清理未完成，请检查数据目录权限");
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

async fn run() -> Result<()> {
    let args = config::Options::parse();
    let pool = config::database(args.config, args.action).await?;
    if args.action == config::Action::Init {
        println!("工单表已就绪，已有记录保留。");
        return Ok(());
    }
    let listener = TcpListener::bind(("127.0.0.1", args.port))
        .await
        .map_err(|_| Error::invalid("无法监听本机端口，请确认占用情况"))?;
    let port = listener.local_addr()?.port();
    PORT.set(port).unwrap();
    let root = args
        .data_dir
        .unwrap_or(config::home()?.join(".local/share/ticket-mcp"));
    RUNTIME
        .set(
            args.runtime_dir
                .unwrap_or_else(|| PathBuf::from(".runtime")),
        )
        .unwrap();
    todos::init(&root)?;
    notes::init(&root)?;
    chat::init(&root)?;
    tokio::spawn(janitor(root.clone()));
    println!("Ticket MCP {} · {}", env!("CARGO_PKG_VERSION"), url("/"));
    axum::serve(listener, http::router(pool, root))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[tokio::main(worker_threads = 2)]
async fn main() -> std::process::ExitCode {
    if let Err(err) = run().await {
        eprintln!("{err}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
