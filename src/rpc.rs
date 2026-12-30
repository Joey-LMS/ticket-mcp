//! Stateless JSON-RPC over Streamable HTTP. The board shares these commands.
use crate::{Error, Result, chat, http::App, notes, number, png, tickets, todos};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::LazyLock;

static TOOLS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("tools.json")).expect("embedded tool definitions")
});

fn validate(name: &str, a: &Value) -> Result<()> {
    let bad = || Error::invalid("工具名或参数不正确");
    let args = a.as_object().ok_or_else(bad)?;
    let tool = TOOLS
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == name)
        .ok_or_else(bad)?;
    let schema = &tool["inputSchema"];
    if !schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .all(|k| args.contains_key(k.as_str().unwrap()))
        || args.keys().any(|k| schema["properties"].get(k).is_none())
    {
        return Err(bad());
    }
    Ok(())
}

pub async fn invoke(app: &App, name: &str, args: Value, preview: bool) -> Result<Value> {
    if name.starts_with("ticket_") || name == "archive" {
        return tickets::invoke(app, name, args, preview).await;
    }
    if name.starts_with("chat_") {
        return chat::invoke(app, name, args).await;
    }
    let root = app.root.clone();
    let command = name.to_owned();
    tokio::task::spawn_blocking(move || match command.as_str() {
        "notes-api" => notes::post(&root, &args),
        "todo_archive" => todos::invoke(&root, "archive", &args),
        name if name.starts_with("todo_") => todos::invoke(&root, name, &args),
        name => notes::invoke(&root, name, &args),
    })
    .await?
}

pub async fn board(app: &App, name: &str, args: Value, preview: bool) -> Result<Value> {
    validate(name, &args)?;
    invoke(app, name, args, preview).await
}

async fn call(app: &App, params: &Value) -> Result<Value> {
    let name = params["name"].as_str().unwrap_or("");
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    validate(name, &args)?;
    if name == "ticket_export" {
        let (meta, image) = png::export(&app.pool, number(&args["id"])?, None).await?;
        return Ok(json!({"content":[{"type":"text","text":meta.to_string()},
            {"type":"image","mimeType":"image/png","data":STANDARD.encode(image)}]}));
    }
    let data = invoke(app, name, args, false).await?;
    Ok(json!({"content":[{"type":"text","text":data.to_string()}]}))
}

pub async fn reply(app: &App, msg: &Value) -> Value {
    let mut out = json!({"jsonrpc":"2.0","id":msg["id"]});
    let p = &msg["params"];
    out["result"] = match msg["method"].as_str() {
        Some("initialize") => {
            let version = p["protocolVersion"]
                .as_str()
                .filter(|v| matches!(*v, "2025-03-26" | "2025-06-18" | "2025-11-25"))
                .unwrap_or("2025-06-18");
            json!({"protocolVersion":version,"capabilities":{"tools":{}},
                "serverInfo":{"name":"ticket","version":env!("CARGO_PKG_VERSION")},
                "instructions":"按用户和项目规则决定是否建单。已有工单及时更新任务，完成后交付。禁止写入敏感凭据。"})
        }
        Some("ping") => json!({}),
        Some("tools/list") => json!({"tools":*TOOLS}),
        Some("tools/call") => call(app, p).await.unwrap_or_else(|e| {
            json!({
                "isError":true,"content":[{"type":"text","text":e.to_string()}]
            })
        }),
        _ => {
            out["error"] = json!({"code":-32601,"message":"Method not found"});
            return out;
        }
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_tools_only() {
        let names = TOOLS
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(names.len(), 32);
        assert!(!names.contains("archive"));
        assert!(!names.contains("todo_archive"));
        assert!(validate("ticket_get", &json!({})).is_err());
        assert!(validate("ticket_get", &json!({"id":1,"extra":false})).is_err());
        assert!(validate("ticket_get", &json!({"id":1})).is_ok());
    }
}
