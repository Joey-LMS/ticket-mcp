use super::*;
use std::io::Read;
use tempfile::tempdir;
use zip::ZipArchive;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nTEST";
const MD: &str = "**内容** ![图](assets/图.png) <script>alert(1)</script>\n\n\x60\x60\x60plantuml\nA -> B\n\x60\x60\x60";

fn create(root: &Path) -> Value {
    invoke(
        root,
        "note_create",
        &json!({
            "title":" 示例 ", "agent":"Demo", "markdown": MD,
            "images":{"图.png":STANDARD.encode(PNG)}
        }),
    )
    .unwrap()
}

fn key(note: &Value) -> Value {
    json!({"id":note["id"],"version":note["version"]})
}

#[test]
fn old_files_and_casefold_search() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    init(root).unwrap();
    let id = Uuid::new_v4().simple().to_string();
    let dir = root.join("notes").join(&id);
    fs::create_dir(&dir).unwrap();
    let index = dir.join("index.md");
    fs::write(&index, "# Legacy\r\n\r\nStraße").unwrap();
    let old = invoke(root, "note_get", &json!({"id":id})).unwrap();
    let nanos = index
        .metadata()
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    assert_eq!(old["agent"], "");
    assert_eq!(old["version"], format!("{nanos}."));
    assert_eq!(old["markdown"], "Straße");
    let page = invoke(root, "note_search", &json!({"query":"STRASSE"})).unwrap();
    assert_eq!(page["total"], 1);
    assert_eq!(page["rows"][0]["snippet"], "Straße");
    assert!(page["rows"][0].get("markdown").is_none());
    fs::write(index, "---\nagent: \"作者\"\n---\n# 标题\n\n正文").unwrap();
    let current = invoke(root, "note_get", &json!({"id":id})).unwrap();
    assert_eq!(current["agent"], "作者");
    assert_eq!(current["title"], "标题");
    assert_eq!(current["markdown"], "正文");
}

#[test]
fn pagination_and_stale_edits() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let first = create(root);
    let edits = json!({"id": first["id"], "version":first["version"], "title":"修改", "markdown":"字".repeat(90)});
    let newer = invoke(root, "note_update", &edits).unwrap();
    assert_eq!(newer["agent"], "Demo");
    assert_ne!(newer["version"], first["version"]);
    assert!(invoke(root, "note_update", &edits).is_err());
    let page = invoke(root, "note_list", &json!({})).unwrap();
    assert_eq!(page["rows"][0]["snippet"], "字".repeat(85));
    for _ in 0..40 {
        create(root);
    }
    let page = invoke(root, "note_search", &json!({"query":"demo"})).unwrap();
    assert_eq!(page["total"], 41);
    assert_eq!(page["rows"].as_array().unwrap().len(), 40);
    let next = invoke(root, "note_list", &json!({"offset":40})).unwrap();
    assert_eq!(next["rows"].as_array().unwrap().len(), 1);
    assert!(invoke(root, "note_list", &json!({"offset":-1})).is_err());
}

#[test]
fn restore_and_purge_only_at_expiry() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let base = root.join("notes");
    let old = create(root);
    let archived = invoke(root, "note_archive", &key(&old)).unwrap();
    assert!(invoke(root, "note_restore", &key(&old)).is_err());
    let kept = invoke(root, "note_restore", &key(&archived)).unwrap();
    let live = create(root);
    let start = seconds().unwrap();
    let dead = invoke(root, "note_archive", &key(&create(root))).unwrap();
    let arch = invoke(root, "note_list", &json!({"archived":true})).unwrap();
    assert_eq!(arch["total"], 1);
    assert_eq!(arch["rows"][0]["id"], dead["id"]);
    assert!(invoke(root, "note_update", &key(&dead)).is_err());
    let dir = find(&base, &dead).unwrap();
    let expiry = dead["expires"].as_u64().unwrap();
    assert!(expiry > start + TTL && expiry <= seconds().unwrap() + TTL + 1);
    sweep_at(&base, expiry - 1).unwrap();
    assert!(dir.join("assets/图.png").is_file());
    sweep_at(&base, expiry).unwrap();
    assert!(!dir.exists());
    for note in [live, kept] {
        assert!(find(&base, &note).unwrap().join("assets/图.png").is_file());
    }
}

#[test]
fn viewer_raw_image_and_versioned_export() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let note = create(root);
    let q = json!({"id": note["id"],"v":note["version"],"name":"图.png"});
    let display = post(root, &json!({"name":"note_get", "args":key(&note)})).unwrap();
    let html = display["html"].as_str().unwrap();
    assert!(html.contains("<strong>内容</strong>"));
    assert!(!html.contains("<script>"));
    assert!(html.contains("/notes/image?id="));
    assert!(html.contains("/notes/diagram?id="));
    assert_eq!(render::markdown(&note).diagrams[0], "A -> B\n");
    let Download::Data("image/png", image) = get(root, "/notes/image", &q).unwrap() else {
        panic!()
    };
    assert_eq!(image, PNG);
    let Download::Data("text/plain", raw) = get(root, "/notes/raw", &q).unwrap() else {
        panic!()
    };
    assert_eq!(raw, format!("# 示例\n\n{MD}").as_bytes());
    let dir = find(&root.join("notes"), &note).unwrap();
    fs::write(dir.join("assets/unused.png"), PNG).unwrap();
    let manifest = invoke(root, "note_export", &key(&note)).unwrap();
    assert_eq!(manifest["files"], json!(["index.md", "assets/图.png"]));
    let Download::Zip(name, file) = get(root, "/notes/export", &q).unwrap() else {
        panic!()
    };
    assert_eq!(name, format!("note-{}.zip", note["id"].as_str().unwrap()));
    let mut archive = ZipArchive::new(file).unwrap();
    assert_eq!(archive.len(), 2);
    let mut md = String::new();
    archive
        .by_name("index.md")
        .unwrap()
        .read_to_string(&mut md)
        .unwrap();
    assert_eq!(md, format!("---\nagent: \"Demo\"\n---\n# 示例\n\n{MD}"));
    let mut image = Vec::new();
    archive
        .by_name("assets/图.png")
        .unwrap()
        .read_to_end(&mut image)
        .unwrap();
    assert_eq!(image, PNG);
    invoke(root, "note_archive", &key(&note)).unwrap();
    assert!(get(root, "/notes/export", &q).is_err());
}

#[test]
fn untrusted_markup_and_files() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let mut note = create(root);
    note["markdown"] = json!(
        r#"![x](https://example.org/a) ![" onerror="x](assets/%E5%9B%BE.png)

[unsafe](java&#x73;cript:alert) <img src="x">

<svg><script>alert()</script></svg>
"#
    );
    let rendered = render::markdown(&note);
    assert_eq!(rendered.files.len(), 1);
    assert!(rendered.files.contains("assets/图.png"));
    for blocked in [
        "https://",
        "onerror=\"",
        "javascript:",
        "<svg>",
        "<script>",
        "<img src=",
    ] {
        assert!(!rendered.html.contains(blocked));
    }
    for invalid in ["../image.png", "a.svg", ".png", "x/y.png"] {
        let q = json!({"id": note["id"], "name": invalid});
        assert!(get(root, "/notes/image", &q).is_err());
    }
    let edits = json!({"id": note["id"],"version":note["version"],"title":"Changed",
        "markdown":MD, "images":{"图.png":STANDARD.encode(PNG)}});
    assert!(invoke(root, "note_update", &edits).is_err());
    assert!(
        invoke(
            root,
            "note_create",
            &json!({"title":"x", "agent":"a\nb","markdown":"x"})
        )
        .is_err()
    );
    assert_eq!(
        invoke(root, "note_get", &key(&note)).unwrap()["markdown"],
        MD
    );
}

#[cfg(unix)]
#[test]
fn links_do_not_escape_or_participate_in_purge() {
    use std::os::unix::fs::symlink;
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let note = create(root);
    let base = root.join("notes");
    let dir = find(&base, &note).unwrap();
    symlink(dir.join("index.md"), dir.join("assets/x.png")).unwrap();
    symlink(&dir, base.join(format!("{}.1", Uuid::new_v4().simple()))).unwrap();
    purge(root).unwrap();
    assert_eq!(invoke(root, "note_get", &key(&note)).unwrap(), note);
    assert!(asset(&dir, "x.png").is_err());
}
