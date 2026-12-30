//! A report belongs to a ticket, never to an expiring note.
//! Each draft is staged privately. The ticket transaction publishes the pointer,
//! so an interrupted write cannot expose a mixture of old text and new images.
use crate::{
    Error, Result,
    http::App,
    notes::{self, Download, render, require},
    number, tickets, url,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const BODY_LIMIT: usize = 1024 * 1024;
const UPLOAD_LIMIT: usize = 4 * 1024 * 1024;
const ASSET_LIMIT: u64 = 32 * 1024 * 1024;

fn io_error(e: Error) -> Error {
    match e {
        Error(None) => Error::invalid("无法读写研究报告，请检查本机报告目录、附件和磁盘空间"),
        other => other,
    }
}

pub fn present(row: &mut Value) -> Result<()> {
    let id = row["id"].as_u64();
    if let Some(report) = row.get_mut("report") {
        let id = id.ok_or_else(Error::internal)?;
        let version = number(&report["version"])?;
        report
            .as_object_mut()
            .ok_or_else(Error::internal)?
            .remove("key");
        report["url"] = url(&format!("/?report={id}")).into();
        report["download_url"] = url(&format!("/reports/export?id={id}&v={version}")).into();
    }
    Ok(())
}

fn location(root: &Path, row: &Value) -> Result<PathBuf> {
    let id = number(&row["id"])?;
    let meta = row
        .get("report")
        .ok_or_else(|| Error::invalid("此工单没有研究报告"))?;
    let version = number(&meta["version"])?;
    let prefix = format!("r{id}v{version}-");
    let key = meta["key"]
        .as_str()
        .filter(|s| {
            s.starts_with(&prefix)
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        })
        .ok_or_else(|| Error::invalid("报告关联无效"))?;
    let base = root.join("reports");
    let dir = base.join(key);
    require(
        !base.is_symlink() && !dir.is_symlink() && !dir.join("index.md").is_symlink(),
        "不支持报告目录或正文链接",
    )?;
    Ok(dir)
}

fn source(dir: &Path) -> Result<String> {
    let index = dir.join("index.md");
    require(
        index.is_file() && index.metadata()?.len() <= BODY_LIMIT as u64,
        "报告文件缺失或超出大小限制",
    )?;
    Ok(fs::read_to_string(index)?)
}

fn mime(name: &str, bytes: &[u8]) -> Result<&'static str> {
    if name.ends_with(".gif") && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Ok("image/gif");
    }
    let kind = notes::picture(bytes).map_err(|_| Error::invalid("仅支持 PNG、JPEG、WebP、GIF"))?;
    require(
        matches!(
            (kind, name.rsplit('.').next()),
            ("image/png", Some("png"))
                | ("image/jpeg", Some("jpg" | "jpeg"))
                | ("image/webp", Some("webp"))
        ),
        "图片扩展名和内容不符",
    )?;
    Ok(kind)
}

fn asset_size(path: &Path) -> Result<u64> {
    require(path.is_file(), "报告引用了缺失的图片，请同时上传或修正引用")?;
    let bytes = path.metadata()?.len();
    require(
        bytes > 0 && bytes <= UPLOAD_LIMIT as u64,
        "单张图片应在 4 MiB 内且不能为空",
    )?;
    Ok(bytes)
}

fn stage(
    root: &Path,
    ticket: &Value,
    version: u32,
    input: &Value,
    append: bool,
) -> Result<(TempDir, Value)> {
    let id = number(&ticket["id"])?;
    let old = ticket
        .get("report")
        .map(|_| location(root, ticket))
        .transpose()?;
    let mut body = match (&old, append) {
        (Some(dir), true) => source(dir)?,
        _ => String::new(),
    };
    let part = input["markdown"]
        .as_str()
        .filter(|s| !s.is_empty() && !s.contains('\0'))
        .ok_or_else(|| Error::invalid("请提供 Markdown 正文"))?;
    require(
        body.len() + part.len() <= BODY_LIMIT,
        "报告正文累计上限 1 MiB",
    )?;
    body.push_str(part);
    require(!body.trim().is_empty(), "报告正文不能为空")?;
    let rendered = render::report(&body, id, version);
    require(
        !rendered.invalid_images,
        "图片须使用本地 assets/文件名，支持 PNG、JPEG、WebP、GIF",
    )?;
    require(rendered.files.len() <= 128, "每份报告最多引用 128 张图片")?;
    let images = input
        .get("images")
        .map(|v| {
            v.as_object()
                .ok_or_else(|| Error::invalid("images 须为文件名到 Base64 的映射"))
        })
        .transpose()?;
    if let Some(images) = images {
        require(
            images
                .keys()
                .all(|name| rendered.files.contains(&format!("assets/{name}"))),
            "上传的每张图片都必须在正文中引用",
        )?;
    }

    let base = root.join("reports");
    notes::private_dir(&base)?;
    let tmp = tempfile::Builder::new()
        .prefix(&format!("r{id}v{version}-"))
        .rand_bytes(20)
        .tempdir_in(&base)?;
    if !rendered.files.is_empty() {
        notes::private_dir(&tmp.path().join("assets"))?;
    }
    let mut remaining = UPLOAD_LIMIT;
    let mut total = 0u64;
    for item in &rendered.files {
        let name = &item["assets/".len()..];
        let target = notes::asset(tmp.path(), name)?;
        let prior = old
            .as_ref()
            .map(|dir| notes::asset(dir, name))
            .transpose()?;
        if let Some(raw) = images.and_then(|m| m.get(name)) {
            require(
                !append || !prior.as_ref().is_some_and(|p| p.exists()),
                "追加时请使用新图片名，替换已有图片请使用 replace",
            )?;
            let value = raw
                .as_str()
                .ok_or_else(|| Error::invalid("图片须为 Base64 字符串"))?;
            require(
                value.len() <= remaining.div_ceil(3) * 4,
                "单次上传图片合计最多 4 MiB",
            )?;
            let bytes = STANDARD
                .decode(value)
                .map_err(|_| Error::invalid("图片 Base64 无效"))?;
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or_else(|| Error::invalid("单次上传图片合计最多 4 MiB"))?;
            mime(name, &bytes)?;
            total += bytes.len() as u64;
            let mut file = fs::File::create_new(target)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        } else {
            let src = prior.ok_or_else(|| Error::invalid("请同时上传正文引用的图片"))?;
            total += asset_size(&src)?;
            // Draft replacement never edits a file in place. Unchanged images
            // share storage until the previous draft is unlinked after commit.
            if fs::hard_link(&src, &target).is_err() {
                fs::copy(&src, &target)?;
            }
        }
        require(total <= ASSET_LIMIT, "报告图片合计最多 32 MiB")?;
    }
    let mut index = fs::File::create_new(tmp.path().join("index.md"))?;
    index.write_all(body.as_bytes())?;
    index.sync_all()?;
    let meta = json!({"key":tmp.path().file_name().and_then(|s|s.to_str()).ok_or_else(Error::internal)?,
        "version":version,"characters":body.chars().count(),
        "images":rendered.files.len(),"diagrams":rendered.diagrams.len()});
    Ok((tmp, meta))
}

fn check_files(dir: &Path, rendered: &render::Rendered) -> Result<()> {
    for f in &rendered.files {
        let path = notes::asset(dir, &f["assets/".len()..])?;
        asset_size(&path)?;
    }
    Ok(())
}

#[derive(Default)]
pub struct Change {
    pending: Option<TempDir>,
    retired: Option<PathBuf>,
}

impl Change {
    pub fn publish(&mut self) {
        // A COMMIT transport failure has an unknown outcome. Never remove a
        // possibly committed directory on loss of the database connection.
        if let Some(dir) = self.pending.take() {
            let _ = dir.keep();
        }
    }

    pub async fn committed(self) {
        if let Some(dir) = self.retired
            && tokio::fs::remove_dir_all(dir).await.is_err()
        {
            eprintln!("原报告草稿清理未完成，请检查报告目录权限");
        }
    }
}

pub async fn prepare(
    root: &Path,
    row: &Value,
    name: &str,
    args: Value,
    next: u32,
    log: &mut Value,
) -> Result<Change> {
    let mut change = Change::default();
    let existing = row.get("report");
    if name == "ticket_report_discard" {
        change.retired = Some(location(root, row)?);
        return Ok(change);
    }
    if name == "ticket_report_write" || (name == "ticket_finish" && args.get("report").is_some()) {
        let (input, append) = if name == "ticket_finish" {
            require(
                existing.is_none(),
                "已有报告草稿，直接交付或先用 ticket_report_write 替换",
            )?;
            let mut args = args;
            let input = args["report"].take();
            require(
                input.as_object().is_some_and(|o| {
                    o.keys()
                        .all(|k| matches!(k.as_str(), "markdown" | "images"))
                }),
                "report 只接受 markdown 和 images",
            )?;
            (input, false)
        } else {
            let mode = match args["mode"].as_str() {
                Some("append") => true,
                Some("replace") => false,
                _ => return Err(Error::invalid("请选择 replace 或 append")),
            };
            (args, mode)
        };
        if existing.is_some() {
            change.retired = Some(location(root, row)?);
        }
        let (folder, ticket) = (root.to_owned(), row.clone());
        let (tmp, meta) =
            tokio::task::spawn_blocking(move || stage(&folder, &ticket, next, &input, append))
                .await?
                .map_err(io_error)?;
        log["report"] = meta;
        change.pending = Some(tmp);
    } else if let Some(meta) = existing {
        if name == "ticket_finish" {
            let dir = location(root, row)?;
            let id = number(&row["id"])?;
            let v = number(&meta["version"])?;
            tokio::task::spawn_blocking(move || {
                check_files(&dir, &render::report(&source(&dir)?, id, v))
            })
            .await?
            .map_err(io_error)?;
        }
        log["report"] = meta.clone();
    }
    Ok(change)
}

pub async fn read(app: &App, id: u32, name: &str, args: Value) -> Result<Value> {
    let mut row = tickets::get(&app.pool, id).await?;
    let dir = location(&app.root, &row)?;
    let version = number(&row["report"]["version"])?;
    if let Some(v) = args.get("report_version") {
        require(number(v)? == version, "报告已更新，请从头读取")?;
    }
    present(&mut row)?;
    let name = name.to_owned();
    tokio::task::spawn_blocking(move || {
        let body = source(&dir)?;
        let rendered = render::report(&body, id, version);
        check_files(&dir, &rendered)?;
        let mut data = json!({
            "id": id, "version": row["version"], "report": row["report"],
            "title": row["title"], "agent": row["agent"],
            "archive_day": row["archive_day"], "state": row["state"]
        });
        if let Some(s) = row.get("conclusion") {
            data["conclusion"] = s.clone();
        }
        if name == "view" {
            data["html"] = render::sized_html(&rendered.html, |file| {
                notes::asset(&dir, file)
                    .ok()
                    .and_then(|path| fs::read(path).ok())
            })
            .into();
            return Ok(data);
        }
        let mut files = vec!["index.md".to_owned()];
        files.extend(rendered.files);
        data["files"] = json!(files);
        if name == "ticket_report_export" {
            data["download_url"] = row["report"]["download_url"].clone();
        } else {
            page(&mut data, &args, &body)?;
        }
        Ok(data)
    })
    .await?
    .map_err(io_error)
}

fn page(data: &mut Value, args: &Value, body: &str) -> Result<()> {
    let offset = args
        .get("offset")
        .map_or(Some(0), Value::as_u64)
        .filter(|&n| n <= body.chars().count() as u64)
        .ok_or_else(|| Error::invalid("正文偏移量无效"))? as usize;
    let limit = args
        .get("limit")
        .map_or(Some(12000), Value::as_u64)
        .filter(|n| (1..=65536).contains(n))
        .ok_or_else(|| Error::invalid("每页可读 1 至 65536 字符"))? as usize;
    let mut chars = body.chars().skip(offset);
    data["markdown"] = chars.by_ref().take(limit).collect::<String>().into();
    data["next_offset"] = if chars.next().is_some() {
        json!(offset + limit)
    } else {
        Value::Null
    };
    Ok(())
}

pub async fn download(app: &App, path: &str, q: Value) -> Result<Download> {
    let param = |key: &str| {
        q[key]
            .as_str()
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or_else(|| Error::invalid("参数无效"))
    };
    let id = param("id")?;
    let v = param("v")?;
    let row = tickets::get(&app.pool, id).await?;
    let dir = location(&app.root, &row)?;
    require(number(&row["report"]["version"])? == v, "报告版本已变化")?;
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        if path == "/reports/image" {
            let name = q["name"]
                .as_str()
                .ok_or_else(|| Error::invalid("缺少图片名"))?;
            let file = notes::asset(&dir, name)?;
            asset_size(&file)?;
            let bytes = fs::read(file)?;
            return Ok(Download::Data(mime(name, &bytes)?, bytes));
        }
        let doc = render::report(&source(&dir)?, id, v);
        match path.as_str() {
            "/reports/export" => {
                check_files(&dir, &doc)?;
                notes::archive(&dir, doc.files, format!("TK-{id:04}-report.zip"))
            }
            "/reports/diagram" => {
                let code = q["n"]
                    .as_str()
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|i| doc.diagrams.get(i))
                    .ok_or_else(|| Error::invalid("图表不存在"))?;
                Ok(Download::Data("image/png", render::diagram(code)?))
            }
            _ => Err(Error::invalid("无效操作")),
        }
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn documents_are_private_and_outlive_note_cleanup() -> Result<()> {
        let root = tempdir()?;
        let row = json!({"id":41});
        let input = json!({"markdown": "## 结果\n\n![图](assets/走势.gif)",
            "images":{"走势.gif":"R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="}});
        let (draft, meta) = stage(root.path(), &row, 2, &input, false)?;
        let mut ticket = json!({"id":41,"report":meta});
        let prior = location(root.path(), &ticket)?;
        assert_eq!(draft.path(), prior);
        notes::purge(root.path())?;
        assert_eq!(source(&prior)?, input["markdown"]);
        ticket["id"] = 42.into();
        assert!(location(root.path(), &ticket).is_err());
        ticket["report"]["key"] = "r42v2-../notes".into();
        assert!(location(root.path(), &ticket).is_err());
        Ok(())
    }

    #[test]
    fn report_limits_and_missing_attachments() -> Result<()> {
        let root = tempdir()?;
        let row = json!({"id":11});
        let too_large = json!({"markdown":"长".repeat(BODY_LIMIT/3+1)});
        assert!(stage(root.path(), &row, 2, &too_large, false).is_err());
        let rejected = json!({"markdown":"![错](assets/p.jpg)","images":{"p.jpg":"R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="}});
        assert!(stage(root.path(), &row, 2, &rejected, false).is_err());
        assert_eq!(fs::read_dir(root.path().join("reports"))?.count(), 0);
        let mut files = render::report("![丢失](assets/p.jpg)", 11, 2);
        assert!(check_files(root.path(), &files).is_err());
        files.files.clear();
        assert!(check_files(root.path(), &files).is_ok());
        Ok(())
    }
}
