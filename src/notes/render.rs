use super::{Error, NAME, Result, require};
use math_core::{LatexToMathML, MathCoreConfig, MathDisplay, MaxExpansions};
use percent_encoding::percent_decode_str;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html};
use pulldown_cmark_escape::escape_html;
use regex::Regex;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env,
    io::{Read, Seek, Write},
    process::{Command, Stdio},
    sync::{LazyLock, Mutex},
    time::Duration,
};
use tempfile::tempfile;
use wait_timeout::ChildExt;

#[derive(Default)]
pub(crate) struct Rendered {
    pub html: String,
    pub diagrams: Vec<String>,
    pub files: BTreeSet<String>,
    pub invalid_images: bool,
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

fn local_file_link(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || url.starts_with(['/', '?', '#']) || !safe_link(url) {
        return false;
    }
    !url.contains(':')
}

pub(crate) fn snippet(markdown: &str) -> String {
    static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```.*?```").unwrap());
    static IMAGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"!\[([^\]]*)\]\([^)]*\)").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\([^)]*\)").unwrap());
    let text = FENCE.replace_all(markdown, " ");
    let text = IMAGE.replace_all(&text, "$1");
    let text = LINK.replace_all(&text, "$1");
    let text = text
        .replace(['|', '#', '*', '`', '>', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    text.chars().take(85).collect()
}

pub(crate) fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 24 {
        let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return (width > 0 && height > 0).then_some((width, height));
    }
    if (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) && bytes.len() >= 10 {
        let width = u16::from_le_bytes(bytes[6..8].try_into().ok()?) as u32;
        let height = u16::from_le_bytes(bytes[8..10].try_into().ok()?) as u32;
        return (width > 0 && height > 0).then_some((width, height));
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return jpeg_size(bytes);
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return webp_size(bytes);
    }
    None
}

fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xff {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xd8 || marker == 0xd9 || (0xd0..=0xd7).contains(&marker) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes(bytes.get(i + 2..i + 4)?.try_into().ok()?) as usize;
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let height = u16::from_be_bytes(bytes.get(i + 5..i + 7)?.try_into().ok()?) as u32;
            let width = u16::from_be_bytes(bytes.get(i + 7..i + 9)?.try_into().ok()?) as u32;
            return (width > 0 && height > 0).then_some((width, height));
        }
        if len < 2 {
            return None;
        }
        i += 2 + len;
    }
    None
}

fn webp_size(bytes: &[u8]) -> Option<(u32, u32)> {
    match bytes.get(12..16)? {
        b"VP8X" if bytes.len() >= 30 => {
            let width = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
            let height = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
            Some((width, height))
        }
        b"VP8L" if bytes.len() >= 25 && bytes[20] == 0x2f => {
            let bits = u32::from_le_bytes(bytes[21..25].try_into().ok()?);
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        b"VP8 " if bytes.len() >= 30 => {
            let width = u16::from_le_bytes(bytes[26..28].try_into().ok()?) as u32 & 0x3fff;
            let height = u16::from_le_bytes(bytes[28..30].try_into().ok()?) as u32 & 0x3fff;
            (width > 0 && height > 0).then_some((width, height))
        }
        _ => None,
    }
}

pub(crate) fn sized_html(html: &str, mut load: impl FnMut(&str) -> Option<Vec<u8>>) -> String {
    static IMG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<img loading="lazy" alt="([^"]*)" src="([^"]+)">"#).unwrap()
    });
    IMG.replace_all(html, |caps: &regex::Captures| {
        let src = &caps[2];
        let name = src
            .split("name=")
            .nth(1)
            .map(|name| percent_decode_str(name).decode_utf8_lossy());
        if let Some(name) = name
            && let Some(bytes) = load(name.as_ref())
            && let Some((width, height)) = image_size(&bytes)
        {
            format!(
                r#"<img loading="lazy" alt="{}" src="{src}" width="{width}" height="{height}">"#,
                &caps[1]
            )
        } else {
            caps[0].to_string()
        }
    })
    .into_owned()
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
            Event::Text(s)
            | Event::Code(s)
            | Event::Html(s)
            | Event::InlineHtml(s)
            | Event::InlineMath(s)
            | Event::DisplayMath(s) => text.push_str(&s),
            Event::SoftBreak | Event::HardBreak => text.push('\n'),
            _ => (),
        }
    }
    text
}

pub(super) fn markdown(note: &Value) -> Rendered {
    render(
        note["markdown"].as_str().unwrap(),
        note["id"].as_str().unwrap(),
        note["version"].as_str().unwrap(),
        false,
    )
}

pub(crate) fn report(markdown: &str, id: u32, version: u32) -> Rendered {
    render(markdown, &id.to_string(), &version.to_string(), true)
}

// No custom macro expansion, shared definitions or links in formulas. Bound
// recursive parser work and retain the original TeX if a formula cannot render.
fn math(source: &str, display: MathDisplay) -> Event<'static> {
    static CONVERTER: LazyLock<LatexToMathML> = LazyLock::new(|| {
        let config = MathCoreConfig {
            max_expansions: MaxExpansions(0),
            ..Default::default()
        };
        LatexToMathML::new(config, vec![]).expect("no user-defined commands")
    });
    // Unmatched opening fences cause the semantic parser to retry the remaining
    // expression recursively. Count Unicode opening punctuation and TeX forms,
    // excluding ordinary brace groups (bounded separately below).
    static FENCE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[\p{Ps}&&[^{]]|[⎰⌜⌞]|\\(?:\{|l|ulcorner|[Bb]igg?l)").unwrap()
    });
    if source.len() <= 1024
        && source.matches(['{', '\\']).count() <= 48
        && FENCE.find_iter(source).take(11).count() <= 10
        && let Ok(eq) = CONVERTER.convert_with_local_state(source, display)
        && !eq.mathml.contains("<a ")
        && !eq.mathml.contains(" id=")
    {
        return Event::InlineHtml(eq.mathml.into());
    }
    let mark = if display == MathDisplay::Block {
        "$$"
    } else {
        "$"
    };
    Event::Text(format!("{mark}{source}{mark}").into())
}

fn render(markdown: &str, id: &str, version: &str, is_report: bool) -> Rendered {
    let mut options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    if is_report {
        options |= Options::ENABLE_MATH;
    }
    let mut result = Rendered::default();
    let mut parser = Parser::new_ext(markdown, options);
    let mut drop_link = 0usize;
    // Only markup generated here or by the CommonMark renderer reaches the viewer.
    let events = std::iter::from_fn(|| {
        loop {
            let event = parser.next()?;
            if drop_link > 0 {
                match event {
                    Event::Start(Tag::Link { .. }) => drop_link += 1,
                    Event::End(TagEnd::Link) => drop_link -= 1,
                    other => return Some(other),
                }
                continue;
            }
            if let Event::Start(Tag::Link { dest_url, .. }) = &event
                && local_file_link(dest_url)
            {
                drop_link = 1;
                continue;
            }
            return Some(match event {
                Event::Html(s) | Event::InlineHtml(s) => Event::Text(s),
                Event::InlineMath(s) => math(&s, MathDisplay::Inline),
                Event::DisplayMath(s) => math(&s, MathDisplay::Block),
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
                    let mut label = parser.by_ref().inspect(|event| {
                        if matches!(event, Event::Start(Tag::Image { .. })) {
                            result.invalid_images = true;
                        }
                    });
                    let alt = escape(&plain(&mut label, TagEnd::Image));
                    let decoded = percent_decode_str(&dest_url).decode_utf8_lossy();
                    let image = if let Some(name) = decoded
                        .strip_prefix("assets/")
                        .filter(|name| NAME.is_match(name))
                    {
                        result.files.insert(decoded.to_string());
                        let src = if is_report {
                            format!("/reports/image?id={id}&amp;v={version}&amp;name={name}")
                        } else {
                            format!("/notes/image?id={id}&amp;name={name}")
                        };
                        format!(r#"<img loading="lazy" alt="{alt}" src="{src}">"#)
                    } else {
                        result.invalid_images = true;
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
                    let src = if is_report {
                        format!("/reports/diagram?id={id}&amp;v={version}&amp;n={n}")
                    } else {
                        format!("/notes/diagram?id={id}&amp;n={n}&amp;v={version}")
                    };
                    Event::Html(format!(r#"<figure><img loading="lazy" src="{src}" alt="流程图渲染失败，请检查源码"><details><summary>PlantUML 源码</summary><pre>{escaped}</pre></details></figure>"#).into())
                }
                event => event,
            });
        }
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

pub(crate) fn diagram(code: &str) -> Result<Vec<u8>> {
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

#[cfg(test)]
#[test]
fn report_local_media_table_and_math() {
    let rendered = report(
        r#"月收益 $r_t = p_t/p_{t-1}-1$。

$$
\overline{r} = \frac{1}{n}\sum_{t=1}^n r_t
$$

| 组 | 平均收益 |
| -- | -- |
| A | 2% |

![**图**](assets/%E5%9B%BE.png) ![同图](assets/图.png) ![流程](assets/flow.gif)

~~~plantuml
A -> B
~~~

~~~python
print("$x$")
~~~
"#,
        17,
        12,
    );
    assert!(!rendered.invalid_images);
    assert_eq!(rendered.files.len(), 2);
    assert!(rendered.files.contains("assets/图.png"));
    assert_eq!(rendered.diagrams, ["A -> B\n"]);
    for html in [
        "<math>",
        "<msub>",
        r#"<math display="block">"#,
        "<mfrac>",
        "<table>",
        "/reports/image?id=17&amp;v=12&amp;name=图.png",
        "/reports/diagram?id=17&amp;v=12&amp;n=0",
        "language-python",
        "$x$",
    ] {
        assert!(rendered.html.contains(html), "{html}: {}", rendered.html);
    }
    assert!(!rendered.html.contains("/notes/"));
    let note = markdown(&serde_json::json!({
        "id":"a", "version":"1.", "markdown":"$x$ ![图](assets/图.png)"
    }));
    assert!(note.html.contains("$x$"));
    assert!(note.html.contains("/notes/image?id=a&amp;name=图.png"));
}

#[cfg(test)]
#[test]
fn report_rejects_nonlocal_images_and_preserves_unsupported_tex_as_text() {
    for input in [
        "![x](https://example.org/a.png)",
        "![x](data:image/png;base64,AA)",
        "![x](assets/%2E%2E%2Fsecret.png)",
        "![x](assets/vector.svg)",
        "![![alt](https://example.org/a.png)](assets/x.png)",
    ] {
        let rendered = report(input, 1, 1);
        assert!(rendered.invalid_images, "{input}");
        assert!(!rendered.html.contains("example.org"));
    }
    let rendered = report(
        r#"$\badCommand{<script>}$ $\href{https://example.org}{x}$
$\text{<img src=x>}$ [x](javascript:foo)
<svg onload="x"></svg>"#,
        1,
        1,
    );
    assert!(rendered.html.contains(r#"$\badCommand{&lt;script&gt;}$"#));
    assert!(rendered.html.contains(r#"$\href{https://example.org}{x}$"#));
    for blocked in ["<script", "<svg", "<img", "javascript:", "href=\"https"] {
        assert!(!rendered.html.contains(blocked), "{}", rendered.html);
    }
    for excessive in ["(".repeat(96), "⟨".repeat(96), r"\langle".repeat(20)] {
        let formula = format!("$${excessive}x$$");
        assert!(report(&formula, 1, 1).html.contains(&formula));
    }
}

#[cfg(test)]
#[test]
fn snippet_plain_text_and_local_links() {
    assert_eq!(snippet("Straße"), "Straße");
    assert_eq!(snippet(&"字".repeat(90)), "字".repeat(85));
    let text = snippet("| 指标 | 它真正回答的问题 |\n|---|---|\n| IC | 线性关系 |");
    assert!(!text.contains('|'));
    assert!(text.contains("指标"));
    let rendered = markdown(&serde_json::json!({
        "id":"a", "version":"1.",
        "markdown":"请看[保留的网络研究](因子/H1.md)和[报告](/?report=179)。"
    }));
    assert!(rendered.html.contains("保留的网络研究"));
    assert!(!rendered.html.contains("因子/H1.md"));
    assert!(rendered.html.contains("href=\"/?report=179\""));
}

#[cfg(test)]
#[test]
fn reads_png_header_size() {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&[0, 0, 0, 13]);
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&1843u32.to_be_bytes());
    png.extend_from_slice(&1123u32.to_be_bytes());
    assert_eq!(image_size(&png), Some((1843, 1123)));
    let html = sized_html(
        r#"<p><img loading="lazy" alt="图" src="/reports/image?id=1&amp;v=1&amp;name=capital.png"></p>"#,
        |_| Some(png.clone()),
    );
    assert!(html.contains(r#"width="1843" height="1123""#));
}
