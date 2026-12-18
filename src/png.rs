//! Optional desktop renderer. Only a single current receipt crosses the pipe.
use crate::{Error, Result, tickets, url};
use serde_json::{Value, json};
use sqlx::MySqlPool;
use std::{process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command, sync::Semaphore, time::timeout};

static SLOT: Semaphore = Semaphore::const_new(1);

async fn render(row: &Value) -> Result<Vec<u8>> {
    let folder = tempfile::tempdir()?;
    for (file, body) in [
        ("ticket-image.mjs", include_str!("../web/ticket-image.mjs")),
        ("receipt.js", include_str!("../web/receipt.js")),
        ("style.css", include_str!("../web/style.css")),
    ] {
        tokio::fs::write(folder.path().join(file), body).await?;
    }
    let mut child = Command::new("node")
        .arg("ticket-image.mjs")
        .current_dir(folder.path())
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| Error::invalid("导出需要本机 Node.js"))?;
    let mut pipe = child.stdin.take().ok_or_else(Error::internal)?;
    pipe.write_all(&serde_json::to_vec(row)?).await?;
    drop(pipe);
    let result = child.wait_with_output().await?;
    if String::from_utf8_lossy(&result.stderr).contains("ticket too tall") {
        return Err(Error::invalid("小票超出单张图片高度限制，请在网页查看"));
    }
    if !result.status.success() || !result.stdout.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(Error::invalid(
            "工单图片生成失败，请检查本机 Chrome 和 Node.js",
        ));
    }
    Ok(result.stdout)
}

pub async fn export(db: &MySqlPool, id: u32, version: Option<u32>) -> Result<(Value, Vec<u8>)> {
    let _slot = timeout(Duration::from_secs(3), SLOT.acquire())
        .await
        .map_err(|_| Error::invalid("正在导出其他工单，请稍后再试"))?
        .map_err(|_| Error::internal())?;
    let mut row = tickets::get(db, id).await?;
    crate::reports::present(&mut row)?;
    let current = crate::number(&row["version"])?;
    if version.is_some_and(|v| v != current) {
        return Err(Error::invalid("工单已更新，请重新导出"));
    }
    let image = timeout(Duration::from_secs(20), render(&row))
        .await
        .map_err(|_| Error::invalid("工单图片生成超时，请重试"))??;
    let link = url(&format!("/api/ticket.png?id={id}&version={current}"));
    Ok((
        json!({"id":id,"version":current,"filename":format!("TK-{id:04}.png"),"url":link}),
        image,
    ))
}
