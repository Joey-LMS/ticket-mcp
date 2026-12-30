//! Notes keep their original on-disk format. A rename starts or cancels expiry.
pub(crate) mod render;
#[cfg(test)]
mod tests;

use crate::{Error, Result, url};
use base64::{Engine, engine::general_purpose::STANDARD};
use caseless::default_case_fold_str;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Seek, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use uuid::Uuid;
use zip::{ZipWriter, write::SimpleFileOptions};

const TTL: u64 = 7 * 86400;
const IMAGE_LIMIT: usize = 4 * 1024 * 1024;
const STALE: &str = "便签已更改，请重新打开";
static LOCK: Mutex<()> = Mutex::new(());
static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\pL\pN_-]{1,90}\.(?:png|jpg|jpeg|webp|gif)$").unwrap());
static AUTHOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\pL\pM\pN\pP\pS ]+$").unwrap());

pub enum Download {
    Data(&'static str, Vec<u8>),
    Zip(String, File),
}

fn note_error(err: Error) -> Error {
    match err {
        Error(None) => Error::invalid("无法读写便签，请检查目录权限与磁盘空间"),
        other => other,
    }
}

pub(crate) fn require(ok: bool, msg: &str) -> Result<()> {
    if !ok {
        return Err(Error::invalid(msg));
    }
    Ok(())
}

pub(crate) fn private_dir(dir: &Path) -> Result<()> {
    require(!dir.is_symlink(), "不支持链接")?;
    let mut create = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        create.mode(0o700);
    }
    create.recursive(true).create(dir)?;
    Ok(())
}

fn seconds() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| Error::internal())
}

fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn entry(dir: &Path) -> Option<(&str, &str)> {
    let name = dir.file_name()?.to_str()?;
    let (id, expiry) = match name.split_once('.') {
        Some((id, e)) if !e.is_empty() && e.bytes().all(|b| b.is_ascii_digit()) => (id, e),
        Some(_) => return None,
        None => (name, ""),
    };
    valid_id(id).then_some((id, expiry))
}

fn sweep_at(base: &Path, now: u64) -> Result<()> {
    for item in fs::read_dir(base)? {
        let item = item?;
        let path = item.path();
        let Some((_, expiry)) = entry(&path) else {
            continue;
        };
        if expiry.parse::<u64>().is_ok_and(|t| t <= now) && item.file_type()?.is_dir() {
            fs::remove_dir_all(path)?;
        }
    }
    Ok(())
}

fn open(root: &Path) -> Result<(MutexGuard<'static, ()>, PathBuf)> {
    let guard = LOCK.lock().map_err(|_| Error::internal())?;
    let base = root.join("notes");
    private_dir(&base)?;
    sweep_at(&base, seconds()?)?;
    Ok((guard, base))
}

pub fn init(root: &Path) -> Result<()> {
    private_dir(&root.join("notes")).map_err(note_error)
}

pub fn purge(root: &Path) -> Result<()> {
    open(root).map(drop)
}

fn find(base: &Path, args: &Value) -> Result<PathBuf> {
    let id = args["id"]
        .as_str()
        .filter(|id| valid_id(id))
        .ok_or_else(|| Error::invalid("编号有误"))?;
    for item in fs::read_dir(base)? {
        let item = item?;
        let path = item.path();
        if entry(&path).is_some_and(|(key, _)| key == id) && item.file_type()?.is_dir() {
            let index = path.join("index.md");
            require(!index.is_symlink(), "不支持链接")?;
            if index.is_file() {
                return Ok(path);
            }
        }
    }
    Err(Error::invalid("便签不存在或已过期"))
}

fn info(dir: &Path) -> Result<Value> {
    let (id, expiry) = entry(dir).ok_or_else(|| Error::invalid("编号有误"))?;
    let expires = if expiry.is_empty() {
        0
    } else {
        expiry
            .parse::<u64>()
            .map_err(|_| Error::invalid("便签到期时间无效"))?
    };
    let path = dir.join("index.md");
    require(!dir.is_symlink() && !path.is_symlink(), "不支持链接")?;
    let mtime = path
        .metadata()?
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::internal())?;
    let raw = fs::read_to_string(path)?
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let (agent, text) = match raw.strip_prefix("---\nagent: ") {
        Some(header) => {
            let (line, text) = header
                .split_once("\n---\n")
                .ok_or_else(|| Error::invalid("署名格式错误"))?;
            let agent =
                serde_json::from_str::<String>(line).map_err(|_| Error::invalid("署名格式错误"))?;
            (agent, text)
        }
        None => (String::new(), raw.as_str()),
    };
    let (title, body) = text.split_once('\n').unwrap_or((text, ""));
    Ok(json!({
        "id": id, "agent": agent, "title": title.strip_prefix("# ").unwrap_or(title),
        "markdown": body.trim_start_matches('\n'), "version": format!("{}.{expiry}", mtime.as_nanos()),
        "updated": mtime.as_secs(), "expires": expires, "url": url(&format!("/notes?id={id}")),
    }))
}

pub(crate) fn picture(bytes: &[u8]) -> Result<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Ok("image/jpeg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Ok("image/webp")
    } else {
        Err(Error::invalid("仅支持 PNG、JPEG、WebP"))
    }
}

pub(crate) fn asset(dir: &Path, name: &str) -> Result<PathBuf> {
    require(NAME.is_match(name), "附件名称有误")?;
    let assets = dir.join("assets");
    let path = assets.join(name);
    require(!assets.is_symlink() && !path.is_symlink(), "不支持链接")?;
    Ok(path)
}

fn save(dir: &Path, args: &Value, agent: &str) -> Result<Value> {
    let title = args["title"].as_str().unwrap_or_default();
    require(
        (1..=120).contains(&title.trim().chars().count()) && !title.contains(['\r', '\n']),
        "标题需为单行，最多 120 字",
    )?;
    let body = args["markdown"]
        .as_str()
        .filter(|v| v.len() <= 262144)
        .ok_or_else(|| Error::invalid("正文上限 256 KiB"))?;
    let mut pending = Vec::new();
    let mut remaining = IMAGE_LIMIT;
    if let Some(images) = args.get("images") {
        for (name, data) in images
            .as_object()
            .ok_or_else(|| Error::invalid("附件格式错误"))?
        {
            let path = asset(dir, name)?;
            require(
                body.contains(&format!("assets/{name}")) && !path.try_exists()?,
                "图片必须被引用且不能覆盖已有图片",
            )?;
            let encoded = data
                .as_str()
                .ok_or_else(|| Error::invalid("附件格式错误"))?;
            require(
                encoded.len() <= remaining.div_ceil(3) * 4,
                "附件总量限 4 MiB",
            )?;
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|_| Error::invalid("附件格式错误"))?;
            picture(&bytes)?;
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or_else(|| Error::invalid("附件总量限 4 MiB"))?;
            pending.push((path, bytes));
        }
    }

    private_dir(dir)?;
    let index = dir.join("index.md");
    let mut temp = NamedTempFile::new_in(dir)?;
    if !agent.is_empty() {
        writeln!(temp, "---\nagent: {}\n---", serde_json::to_string(agent)?)?;
    }
    write!(temp, "# {}\n\n{body}", title.trim())?;
    // Preserve the nanosecond version contract even on a coarse filesystem clock.
    if index.try_exists()? {
        let prior = index.metadata()?.modified()?;
        if temp.as_file().metadata()?.modified()? == prior {
            temp.as_file()
                .set_modified(prior + Duration::from_secs(1))?;
        }
    }
    if !pending.is_empty() {
        private_dir(&dir.join("assets"))?;
    }
    let mut written = Vec::new();
    let result = (|| -> Result<()> {
        for (path, bytes) in pending {
            let mut file = File::create_new(&path)?;
            written.push(path);
            file.write_all(&bytes)?;
        }
        temp.persist(index).map_err(|e| e.error)?;
        Ok(())
    })();
    if let Err(err) = result {
        for file in written {
            fs::remove_file(file)?;
        }
        return Err(err);
    }
    info(dir)
}

fn listing(base: &Path, args: &Value) -> Result<Value> {
    let offset = args
        .get("offset")
        .map_or(Some(0), Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| Error::invalid("分页错误"))?;
    let archived = args
        .get("archived")
        .map_or(Some(false), Value::as_bool)
        .ok_or_else(|| Error::invalid("参数有误"))?;
    let query = default_case_fold_str(
        args.get("query")
            .map_or(Some(""), Value::as_str)
            .ok_or_else(|| Error::invalid("参数有误"))?,
    );
    let mut rows = Vec::new();
    for item in fs::read_dir(base)? {
        let item = item?;
        let path = item.path();
        let Some((_, expiry)) = entry(&path) else {
            continue;
        };
        if expiry.is_empty() == archived
            || !item.file_type()?.is_dir()
            || !path.join("index.md").is_file()
        {
            continue;
        }
        let mut row = info(&path)?;
        let body = row.as_object_mut().unwrap().remove("markdown").unwrap();
        let body = body.as_str().unwrap();
        if !query.is_empty() {
            let text = [
                row["agent"].as_str().unwrap(),
                row["title"].as_str().unwrap(),
                body,
            ]
            .join(" ");
            if !default_case_fold_str(&text).contains(&query) {
                continue;
            }
        }
        row["snippet"] = Value::String(render::snippet(body));
        rows.push(row);
    }
    let sort_key = if archived { "expires" } else { "updated" };
    rows.sort_by_key(|row| std::cmp::Reverse(row[sort_key].as_u64()));
    let total = rows.len();
    let page: Vec<_> = rows.into_iter().skip(offset).take(40).collect();
    Ok(json!({"rows": page, "total": total}))
}

pub fn invoke(root: &Path, name: &str, args: &Value) -> Result<Value> {
    command(root, name, args).map_err(note_error)
}

fn command(root: &Path, name: &str, args: &Value) -> Result<Value> {
    require(args.is_object(), "参数有误")?;
    let (_guard, base) = open(root)?;
    match name {
        "note_search" | "note_list" => return listing(&base, args),
        "note_create" => {
            let agent = args["agent"].as_str().unwrap_or_default();
            require(
                (1..=64).contains(&agent.trim().chars().count()) && AUTHOR.is_match(agent),
                "新便签请提供 Agent 署名",
            )?;
            return save(
                &base.join(Uuid::new_v4().simple().to_string()),
                args,
                agent.trim(),
            );
        }
        "note_get" | "note_export" | "note_update" | "note_archive" | "note_restore" => (),
        _ => return Err(Error::invalid("无效操作")),
    }
    let dir = find(&base, args)?;
    let note = info(&dir)?;
    let id = note["id"].as_str().unwrap();
    let version = note["version"].as_str().unwrap();
    if name == "note_get" {
        return Ok(note);
    }
    if name == "note_export" {
        let mut files = vec!["index.md".to_owned()];
        files.extend(render::markdown(&note).files);
        return Ok(json!({"id": id, "version": version,"files": files,
            "download_url": url(&format!("/notes/export?id={id}&v={version}"))}));
    }
    require(args["version"] == version, STALE)?;
    let archived = note["expires"] != 0;
    if name == "note_update" {
        require(!archived, "请先恢复便签")?;
        return save(&dir, args, note["agent"].as_str().unwrap());
    }
    let archive = name == "note_archive";
    require(archive != archived, "状态已改变")?;
    let target = if archive {
        base.join(format!("{id}.{}", seconds()? + TTL + 1))
    } else {
        base.join(id)
    };
    require(!target.try_exists()?, "状态已改变")?;
    fs::rename(dir, &target)?;
    info(&target)
}

pub fn post(root: &Path, msg: &Value) -> Result<Value> {
    let name = msg["name"]
        .as_str()
        .ok_or_else(|| Error::invalid("无效操作"))?;
    let mut result = invoke(root, name, &msg["args"])?;
    if name == "note_get" {
        let rendered = render::markdown(&result);
        let html = match open(root) {
            Ok((_guard, base)) => match find(&base, &result) {
                Ok(dir) => render::sized_html(&rendered.html, |name| {
                    fs::read(asset(&dir, name).ok()?).ok()
                }),
                Err(_) => rendered.html,
            },
            Err(_) => rendered.html,
        };
        result["html"] = Value::String(html);
    }
    Ok(result)
}

fn export(dir: &Path, note: &Value) -> Result<Download> {
    archive(
        dir,
        render::markdown(note).files,
        format!("note-{}.zip", note["id"].as_str().unwrap()),
    )
}

pub(crate) fn archive(
    dir: &Path,
    files: std::collections::BTreeSet<String>,
    filename: String,
) -> Result<Download> {
    let mut archive = ZipWriter::new(tempfile::tempfile()?);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    archive.start_file("index.md", opts)?;
    io::copy(&mut File::open(dir.join("index.md"))?, &mut archive)?;
    for name in files {
        let path = asset(dir, &name["assets/".len()..])?;
        archive.start_file(name, opts)?;
        io::copy(&mut File::open(path)?, &mut archive)?;
    }
    let mut file = archive.finish()?;
    file.rewind()?;
    Ok(Download::Zip(filename, file))
}

pub fn get(root: &Path, path: &str, q: &Value) -> Result<Download> {
    download(root, path, q).map_err(note_error)
}

fn download(root: &Path, path: &str, q: &Value) -> Result<Download> {
    let (guard, base) = open(root)?;
    let dir = find(&base, q)?;
    if path == "/notes/image" {
        let bytes = fs::read(asset(&dir, q["name"].as_str().unwrap_or_default())?)?;
        return Ok(Download::Data(picture(&bytes)?, bytes));
    }
    let note = info(&dir)?;
    if path == "/notes/raw" {
        let body = format!(
            "# {}\n\n{}",
            note["title"].as_str().unwrap(),
            note["markdown"].as_str().unwrap()
        );
        return Ok(Download::Data("text/plain", body.into_bytes()));
    }
    require(note["version"] == q["v"], "版本变化")?;
    match path {
        "/notes/export" => export(&dir, &note),
        "/notes/diagram" => {
            drop(guard);
            let n: usize = q["n"]
                .as_str()
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| Error::invalid("编号有误"))?;
            let rendered = render::markdown(&note);
            let code = rendered
                .diagrams
                .get(n)
                .ok_or_else(|| Error::invalid("图形不存在"))?;
            Ok(Download::Data("image/png", render::diagram(code)?))
        }
        _ => Err(Error::invalid("无效操作")),
    }
}
