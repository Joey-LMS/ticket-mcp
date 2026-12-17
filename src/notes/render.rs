use super::{Error, NAME, Result, require};
use percent_encoding::percent_decode_str;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html};
use pulldown_cmark_escape::escape_html;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env,
    io::{Read, Seek, Write},
    process::{Command, Stdio},
    sync::Mutex,
    time::Duration,
};
use tempfile::tempfile;
use wait_timeout::ChildExt;

#[derive(Default)]
pub(super) struct Rendered {
    pub html: String,
    pub diagrams: Vec<String>,
    pub files: BTreeSet<String>,
}

fn escape(text: &str) -> String {
    let mut escaped = String::new();
    escape_html(&mut escaped, text).expect("writing to a string cannot fail");
    escaped
}

fn safe_link(url: &str) -> bool {
    if url.chars().any(char::is_control) {
        return false;
    }
    let first = url.trim().split(['/', '?', '#']).next().unwrap_or_default();
    match first.split_once(':') {
        Some((protocol, _)) => matches!(
            protocol.to_ascii_lowercase().as_str(),
            "http" | "https" | "mailto"
        ),
        None => true,
    }
}

// Consume image labels (including nested markup) and fenced source as plain text.
fn plain<'a>(events: &mut impl Iterator<Item = Event<'a>>, end: TagEnd) -> String {
    let mut text = String::new();
    let mut depth = 1;
    for event in events {
        match event {
            Event::Start(t) if t.to_end() == end => depth += 1,
            Event::End(t) if t == end => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Event::Text(s) | Event::Code(s) | Event::Html(s) | Event::InlineHtml(s) => {
                text.push_str(&s)
            }
            Event::SoftBreak | Event::HardBreak => text.push('\n'),
            _ => (),
        }
    }
    text
}

pub(super) fn markdown(note: &Value) -> Rendered {
    let id = note["id"].as_str().unwrap();
    let version = note["version"].as_str().unwrap();
    let mut result = Rendered::default();
    let mut parser = Parser::new_ext(
        note["markdown"].as_str().unwrap(),
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    );
    // Only markup generated here or by the CommonMark renderer reaches the viewer.
    let events = std::iter::from_fn(|| {
        Some(match parser.next()? {
            Event::Html(s) | Event::InlineHtml(s) => Event::Text(s),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) if !safe_link(&dest_url) => Event::Start(Tag::Link {
                link_type,
                dest_url: "#".into(),
                title,
                id,
            }),
            Event::Start(Tag::Image { dest_url, .. }) => {
                let alt = escape(&plain(&mut parser, TagEnd::Image));
                let decoded = percent_decode_str(&dest_url).decode_utf8_lossy();
                let image = if let Some(name) = decoded
                    .strip_prefix("assets/")
                    .filter(|name| NAME.is_match(name))
                {
                    result.files.insert(decoded.to_string());
                    format!(
                        r#"<img loading="lazy" alt="{alt}" src="/notes/image?id={id}&amp;name={name}">"#
                    )
                } else {
                    format!("〔未加载图片 {alt}〕")
                };
                Event::InlineHtml(image.into())
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                if matches!(
                    lang.trim().to_ascii_lowercase().as_str(),
                    "plantuml" | "puml"
                ) =>
            {
                let n = result.diagrams.len();
                let code = plain(&mut parser, TagEnd::CodeBlock);
                let escaped = escape(&code);
                result.diagrams.push(code);
                Event::Html(format!(r#"<figure><img loading="lazy" src="/notes/diagram?id={id}&amp;n={n}&amp;v={version}" alt="流程图渲染失败，请检查源码"><details><summary>PlantUML 源码</summary><pre>{escaped}</pre></details></figure>"#).into())
            }
            event => event,
        })
    });
    html::push_html(&mut result.html, events);
    result
}

fn diagram_source(code: &str) -> Result<String> {
    let lower = code.to_ascii_lowercase();
    let blocked = ["!", "%", "<img", "<image", "http://", "https://", "file:"];
    require(
        code.chars().count() < 12000
            && !blocked.iter().any(|key| lower.contains(key))
            && !lower.replace("@startuml", "").contains("@start")
            && !lower.replace("@enduml", "").contains("@end"),
        "仅支持本地安全图形语法",
    )?;
    let source = if code.trim_start().starts_with("@startuml") {
        code.to_owned()
    } else {
        format!("@startuml\n{code}\n@enduml")
    };
    let lower = source.to_ascii_lowercase();
    require(
        lower.matches("@startuml").count() == 1 && lower.matches("@enduml").count() == 1,
        "每块仅一张图",
    )?;
    Ok(source)
}

pub(super) fn diagram(code: &str) -> Result<Vec<u8>> {
    static SLOT: Mutex<()> = Mutex::new(());
    let source = diagram_source(code)?;
    let _guard = SLOT.lock().map_err(|_| Error::internal())?;
    let java = crate::runtime().join(if cfg!(windows) { "java.exe" } else { "java" });
    let jar = env::var_os("PLANTUML_JAR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::runtime().join("plantuml.jar"));
    require(jar.is_file(), "未找到 PlantUML，请检查安装")?;

    // Anonymous files avoid deadlock if Java blocks on input or produces a large PNG.
    let mut input = tempfile()?;
    input.write_all(source.as_bytes())?;
    input.rewind()?;
    let mut output = tempfile()?;
    let mut proc = Command::new(if java.is_file() { java } else { "java".into() })
        .args([
            "-Xmx96m",
            "-Djava.awt.headless=true",
            "-DPLANTUML_SECURITY_PROFILE=SANDBOX",
            "-DPLANTUML_LIMIT_SIZE=2048",
            "-jar",
        ])
        .arg(jar)
        .args(["-pipe", "-tpng", "-charset", "UTF-8", "-nometadata"])
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::invalid("Java 启动失败，请检查安装"))?;
    let exit = match proc.wait_timeout(Duration::from_secs(12)) {
        Ok(Some(exit)) => exit,
        result => {
            let _ = proc.kill();
            let _ = proc.wait();
            result?;
            return Err(Error::invalid("渲染超时"));
        }
    };
    require(exit.success(), "渲染失败")?;
    output.rewind()?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes)?;
    require(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "渲染失败")?;
    Ok(bytes)
}

#[cfg(test)]
#[test]
fn only_local_single_diagrams() {
    for source in [
        "!include extra",
        "@startjson",
        "A -> B: https://example.org",
        "<img src=x>",
        "file:resource",
        "%getenv()",
        "@startuml\n@enduml\n@startuml\n@enduml",
    ] {
        assert!(diagram_source(source).is_err());
    }
    assert_eq!(
        diagram_source("A -> B").unwrap(),
        "@startuml\nA -> B\n@enduml"
    );
}
