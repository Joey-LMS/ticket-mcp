use crate::{Error, Result};
use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};
use sqlx::mysql::{MySqlConnectOptions, MySqlPool, MySqlPoolOptions};
use std::{
    fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Action {
    /// Create missing MySQL tables in an existing database.
    Init,
    /// Run the loopback HTTP and MCP service. Never creates MySQL tables.
    Serve,
}

#[derive(Parser)]
#[command(version, about = "Ticket MCP · local receipts, checklists and notes")]
pub struct Options {
    #[arg(default_value = "serve")]
    pub action: Action,
    #[arg(long, default_value_t = 8787)]
    pub port: u16,
    #[arg(long)]
    pub config: Option<PathBuf>,
    #[arg(long)]
    pub data_dir: Option<PathBuf>,
    #[arg(long)]
    pub runtime_dir: Option<PathBuf>,
}

pub fn home() -> Result<PathBuf> {
    std::env::home_dir().ok_or_else(|| Error::invalid("未找到用户目录"))
}

fn default_path() -> Result<PathBuf> {
    #[cfg(windows)]
    let folder = PathBuf::from(
        std::env::var_os("LOCALAPPDATA").ok_or_else(|| Error::invalid("没有本地配置目录"))?,
    );
    #[cfg(not(windows))]
    let folder = home()?.join(".config");
    Ok(folder.join("ticket-mcp/connection.json"))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    user: String,
    database: String,
    port: u16,
    password: String,
}

fn from_env() -> Result<Option<(String, Credentials)>> {
    let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let host_env = get("TICKET_MYSQL_HOST");
    let port_env = get("TICKET_MYSQL_PORT");
    let user_env = get("TICKET_MYSQL_USER");
    let db_env = get("TICKET_MYSQL_DATABASE");
    let pass_env = get("TICKET_MYSQL_PASSWORD");

    if host_env.is_none()
        && port_env.is_none()
        && user_env.is_none()
        && db_env.is_none()
        && pass_env.is_none()
    {
        return Ok(None);
    }
    let host = host_env.unwrap_or_else(|| "127.0.0.1".to_owned());
    let port = match port_env {
        Some(raw) => raw
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0)
            .ok_or_else(|| Error::invalid("TICKET_MYSQL_PORT 端口无效"))?,
        None => 3306,
    };
    let user = user_env
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::invalid("使用环境变量时必须设置 TICKET_MYSQL_USER"))?;
    let database = db_env
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::invalid("使用环境变量时必须设置 TICKET_MYSQL_DATABASE"))?;
    let password = pass_env.ok_or_else(|| Error::invalid("使用环境变量时必须设置 TICKET_MYSQL_PASSWORD"))?;
    Ok(Some((
        host.trim().to_owned(),
        Credentials {
            user,
            database,
            port,
            password,
        },
    )))
}

fn prompt(s: &str) -> Result<String> {
    print!("{s} ");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

fn configure() -> Result<Credentials> {
    if !io::stdin().is_terminal() {
        return Err(Error::invalid("首次配置请在交互终端运行 init"));
    }
    let port = prompt("本机 MySQL 端口 [3306]")?;
    Ok(Credentials {
        port: if port.is_empty() {
            3306
        } else {
            port.parse().map_err(|_| Error::invalid("端口无效"))?
        },
        database: prompt("已创建的数据库名称")?,
        user: prompt("数据库登录名")?,
        password: rpassword::prompt_password("登录口令（不会回显） ")?,
    })
}

fn read_config(path: &Path) -> Result<Credentials> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(path)?.permissions().mode() & 0o077 != 0 {
            return Err(Error::invalid("连接文件权限过宽，请设为 600"));
        }
    }
    serde_json::from_slice(&fs::read(path)?).map_err(|_| Error::invalid("连接配置格式错误"))
}

fn save(path: &Path, c: &Credentials) -> Result<()> {
    let mut opts = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.create_new(true)
        .write(true)
        .open(path)?
        .write_all(&serde_json::to_vec(c)?)?;
    Ok(())
}

pub async fn database(config: Option<PathBuf>, action: Action) -> Result<MySqlPool> {
    let (host, c, file_to_save) = if let Some((env_host, env_creds)) = from_env()? {
        (env_host, env_creds, None)
    } else {
        let file = match config {
            Some(path) => path,
            None => default_path()?,
        };
        let exists = file.try_exists()?;
        if !exists && action != Action::Init {
            return Err(Error::invalid("缺少连接配置，请先运行 ticket-mcp init 或设置 TICKET_MYSQL_* 环境变量"));
        }
        let dir = file
            .parent()
            .ok_or_else(|| Error::invalid("配置路径无效"))?;
        if !exists {
            let mut opts = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                opts.mode(0o700);
            }
            opts.recursive(true).create(dir)?;
        }
        let canonical = dir.canonicalize()?;
        for ancestor in canonical.ancestors() {
            if ancestor.join(".git").exists()
                || (ancestor.join("Cargo.toml").is_file() && ancestor.join("schema.sql").is_file())
            {
                return Err(Error::invalid("连接配置必须存放在项目外"));
            }
        }
        if file.is_symlink() || (exists && !file.is_file()) {
            return Err(Error::invalid("连接配置必须是普通文件"));
        }
        let c = if exists {
            read_config(&file)?
        } else {
            configure()?
        };
        let save_target = (!exists).then_some(file);
        ("127.0.0.1".to_owned(), c, save_target)
    };
    if c.user.trim().is_empty()
        || c.database.trim().is_empty()
        || c.port == 0
        || c.password.is_empty()
        || host.is_empty()
    {
        return Err(Error::invalid("请填写完整连接信息"));
    }
    let opts = MySqlConnectOptions::new()
        .host(&host)
        .port(c.port)
        .database(&c.database)
        .username(&c.user)
        .password(&c.password)
        .charset("utf8mb4")
        .collation("utf8mb4_general_ci");
    let pool = MySqlPoolOptions::new()
        .max_connections(6)
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(opts)
        .await
        .map_err(|_| Error::invalid("无法连接本机 MySQL，请检查服务、配置和授权"))?;
    if action == Action::Init {
        sqlx::raw_sql(include_str!("../schema.sql"))
            .execute(&pool)
            .await
            .map_err(|_| Error::invalid("建表失败，请检查数据库版本和 CREATE 权限"))?;
    }
    for sql in [
        "SELECT id,agent,title,archive_day,created_at,updated_at,version,items,delivery,legacy,source_key FROM agent_tickets LIMIT 0",
        "SELECT ticket_id,version,at_time,change_data FROM agent_ticket_events LIMIT 0",
        "SELECT name,kind,session_id,cwd,description,registered_by,status,created_at,updated_at,revoked_at,revoked_by FROM agent_sessions LIMIT 0",
        "SELECT id,room,sender,recipient,body,kind,status,session_ref,duration_ms,archive_day,created_at FROM agent_messages LIMIT 0",
    ] {
        sqlx::query(sql)
            .execute(&pool)
            .await
            .map_err(|_| Error::invalid("数据库表未就绪，请先运行 ticket-mcp init 补建新表，已有记录保留"))?;
    }
    if let Some(file) = file_to_save {
        save(&file, &c)?;
    }
    Ok(pool)
}
