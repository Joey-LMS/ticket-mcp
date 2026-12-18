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
    // Only markup generated here or by the CommonMark renderer reaches the viewer.
    let events = std::iter::from_fn(|| {
        Some(match parser.next()? {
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
