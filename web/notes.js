const $ = (s) => document.querySelector(s),
  el = (t) => document.createElement(t),
  fmt = (t) => new Date(t * 1000).toLocaleString("zh-CN", { hour12: false });
let current,
  archived = false,
  rows = [],
  images = {},
  seq = 0,
  editing = false;
async function api(name, args = {}) {
  const res = await fetch("/notes-api", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: "note_" + name, args }),
  });
  const r = await res.json();
  if (!res.ok) throw Error(r.error || "操作失败");
  return r;
}
window.onunhandledrejection = (e) => alert(e.reason.message);
const viewer = $("#viewer");
function part(parent, tag, cls, value) {
  const item = el(tag);
  item.className = cls;
  if (value != null) item.textContent = value;
  parent.append(item);
  return item;
}
function plainSnippet(text) {
  return (text || "")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\|/g, " ")
    .replace(/[#>*_`~-]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}
function localHref(href) {
  return href && !/^(https?:|mailto:|\/|\?|#)/i.test(href);
}
function draw() {
  const list = $("#list");
  list.replaceChildren();
  if (!rows.length)
    part(
      list,
      "div",
      "empty",
      $("#search").value
        ? "没有匹配的便签"
        : archived
          ? "暂无归档便签"
          : "还没有便签，点击右上角记录一个想法。",
    );
  const groups = new Map();
  for (const r of rows) {
    const day = new Date(r.updated * 1000).toLocaleDateString("sv-SE", {
      timeZone: "Asia/Shanghai",
    });
    if (!groups.has(day)) groups.set(day, []);
    groups.get(day).push(r);
  }
  for (const [day, items] of groups) {
    const head = part(list, "div", "date", day.replaceAll("-", " / "));
    part(head, "span", "", items.length + " 张");
    const shelf = part(list, "div", "shelf");
    for (const r of items) {
      const sheet = part(shelf, "div", "sheet"),
        card = part(sheet, "div", "ticket memo"),
        line = part(card, "div", "number row");
      const serial = r.id.slice(0, 6).toUpperCase();
      part(line, "span", "", day.replaceAll("-", "."));
      part(
        line,
        "span",
        r.expires ? "tag blocked" : "tag delivered",
        r.expires ? "已归档" : "便签",
      );
      part(line, "span", "", "No. " + serial);
      const title = part(part(card, "div", "intro"), "h2", "");
      part(title, "span", "", r.title);
      const summary = part(card, "div", "summary");
      part(summary, "b", "", "摘要  /  SUMMARY");
      part(
        summary,
        "p",
        "",
        plainSnippet(r.snippet) || "打开便签查看完整内容",
      );
      const button = part(card, "button", "more");
      button.setAttribute("aria-label", "阅读 " + r.title);
      part(
        button,
        "small",
        "",
        r.expires
          ? "到期 " + fmt(r.expires).split(" ")[0]
          : new Date(r.updated * 1000).toLocaleTimeString("zh-CN", {
              hour12: false,
            }) + " 更新",
      );
      part(button, "strong", "", "阅读详情 ↗");
      part(card, "div", "barcode");
      part(card, "div", "code", day.replaceAll("-", "") + " · " + serial);
      part(card, "div", "agent", r.agent || "未署名");
      sheet.onclick = () => openNote(r.id);
    }
  }
  $("#old").classList.toggle("on", archived);
  $("#recent").classList.toggle("on", !archived);
}
function move(delta) {
  const i = rows.findIndex((r) => r.id === current?.id);
  if (i >= 0 && rows[i + delta]) openNote(rows[i + delta].id);
}
function closeNote() {
  if (!leave()) return;
  current = null;
  viewer.close();
  $("#zoom").close();
  $("#body").replaceChildren();
  $("form").reset();
  images = {};
  editing = false;
  history.replaceState(null, "", "/notes");
}
$("#prev").onclick = () => move(-1);
$("#nextNote").onclick = () => move(1);
$("#close").onclick = closeNote;
viewer.oncancel = (e) => {
  e.preventDefault();
  closeNote();
};
viewer.onclick = (e) => {
  if (e.target === viewer) closeNote();
};
viewer.onkeydown = (e) => {
  if (editing || e.target.closest("input, textarea")) return;
  if (e.key === "ArrowLeft") move(-1);
  if (e.key === "ArrowRight") move(1);
};
$("#reset").onclick = () => tab(false);
async function refresh(more = false) {
  const n = ++seq,
    r = await api("list", {
      archived,
      query: $("#search").value,
      offset: more ? rows.length : 0,
    });
  if (n !== seq) return;
  rows = more ? rows.concat(r.rows) : r.rows;
  $("#more").hidden = rows.length >= r.total;
  draw();
}
function leave() {
  return !editing || confirm("放弃未保存的修改？");
}
function show() {
  images = {};
  $("form").reset();
  $("#zoom").close();
  $("#zoom img").removeAttribute("src");
  editing = false;
  $("form").hidden = true;
  $("#reader").hidden = false;
  $("#tools").hidden = !current;
  $("#notice").hidden = !current?.expires;
  $("#title").textContent =
    current?.title || (archived ? "归档区" : "随手记下一个想法");
  $("#body").innerHTML = current?.html || "";
  if (!current)
    $("#body").textContent = archived
      ? "归档满 7 天后，正文与所有附件将自动永久删除。"
      : "点击右上角「新便签」，支持 Markdown、图片和 PlantUML。";
  else {
    const heading = $("#body").querySelector("h1");
    if (heading && heading.textContent.trim() === current.title.trim()) heading.hidden = true;
    for (const link of $("#body").querySelectorAll("a")) {
      if (localHref(link.getAttribute("href") || ""))
        link.replaceWith(document.createTextNode(link.textContent));
    }
    $("#date").textContent =
      (current.agent || "未署名") + " · " + fmt(current.updated);
    $("#edit").hidden = !!current.expires;
    $("#archive").textContent = current.expires ? "恢复" : "归档";
    $("#notice").textContent =
      "将于 " +
      fmt(current.expires) +
      " 自动永久删除正文及附件。恢复后取消删除。";
  }
  history.replaceState(
    null,
    "",
    current?.url?.replace(/^https?:\/\/[^/]+/, "") || "/notes",
  );
  const i = rows.findIndex((r) => r.id === current?.id);
  $("#prev").disabled = i <= 0;
  $("#nextNote").disabled = i < 0 || i >= rows.length - 1;
  if (!viewer.open) viewer.showModal();
  $("#scroll").scrollTop = 0;
}
async function openNote(id, force = false) {
  if (!force && !leave()) return;
  const r = id ? await api("get", { id }) : null;
  current = r;
  show();
}
async function tab(old) {
  if (!leave()) return;
  archived = old;
  $("#search").value = "";
  await refresh();
}
$("#old").onclick = () => tab(true);
$("#recent").onclick = () => tab(false);
let timer;
$("#search").oninput = () => {
  clearTimeout(timer);
  timer = setTimeout(() => refresh(), 170);
};
$("#more").onclick = () => refresh(true);
function edit(fresh) {
  if (!leave()) return;
  editing = true;
  images = {};
  $("form").hidden = false;
  $("#reader").hidden = $("#tools").hidden = $("#notice").hidden = true;
  $("#name").value = fresh ? "" : current.title;
  $("#md").value = fresh ? "" : current.markdown;
  $("form").dataset.mode = fresh ? "create" : "update";
  if (!viewer.open) viewer.showModal();
  $("#prev").disabled = $("#nextNote").disabled = true;
  $("#scroll").scrollTop = 0;
  $("#name").focus();
}
$("#new").onclick = () => edit(true);
$("#edit").onclick = () => edit(false);
$("#cancel").onclick = () => {
  editing = false;
  if (current) show();
  else closeNote();
};
const key = () => ({ id: current.id, version: current.version });
$("form").onsubmit = async (e) => {
  e.preventDefault();
  const mode = e.target.dataset.mode,
    markdown = $("#md").value;
  $(".save").disabled = true;
  try {
    const r = await api(mode, {
      ...(mode === "update" ? key() : { agent: "本人" }),
      title: $("#name").value,
      markdown,
      images: Object.fromEntries(
        Object.entries(images).filter(([k]) =>
          markdown.includes("assets/" + k),
        ),
      ),
    });
    editing = false;
    archived = false;
    $("#search").value = "";
    await refresh();
    await openNote(r.id, true);
  } finally {
    $(".save").disabled = false;
  }
};
$("#archive").onclick = async () => {
  const restore = !!current.expires;
  if (
    !restore &&
    !confirm("归档这篇便签？7 天后将永久删除正文和全部附件，期间可恢复。")
  )
    return;
  const r = await api(restore ? "restore" : "archive", key());
  archived = !!r.expires;
  $("#search").value = "";
  await refresh();
  await openNote(r.id, true);
};
$("#bundle").onclick = async () => {
  const result = await api("export", { id: current.id });
  if (result.version !== current.version) throw Error("便签已变更，请重新打开");
  const url = new URL(result.download_url);
  const a = el("a");
  a.href = url.pathname + url.search;
  a.download = "note-" + result.id + ".zip";
  a.click();
};
$("#raw").onclick = () => {
  const a = el("a");
  a.href = "/notes/raw?id=" + current.id;
  a.download = current.title + ".md";
  a.click();
};
function insert(s) {
  const m = $("#md");
  m.setRangeText("\n" + s + "\n", m.selectionStart, m.selectionEnd, "end");
  m.focus();
}
$("#uml").onclick = () =>
  insert(
    "```plantuml\n@startuml\n用户 -> Agent : 记录想法\nAgent -> 便签 : 保存 Markdown\n@enduml\n```",
  );
$("#attach").onclick = () => $("#image").click();
$("#image").onchange = (e) => {
  const f = e.target.files[0];
  if (!f) return;
  e.target.value = "";
  if (f.size > 4194304) return alert("单图最大 4 MiB");
  const reader = new FileReader(),
    name = crypto.randomUUID() + "." + f.type.split("/")[1];
  reader.onload = () => {
    images[name] = reader.result.split(",")[1];
    insert("![配图](assets/" + name + ")");
  };
  reader.readAsDataURL(f);
};
$("#body").onclick = (e) => {
  if (e.target.tagName === "IMG") {
    $("#zoom img").src = e.target.src;
    $("#zoom").showModal();
  }
};
$("#zoom button").onclick = () => $("#zoom").close();
window.onbeforeunload = (e) => {
  if (editing) {
    e.preventDefault();
    e.returnValue = true;
  }
};
(async () => {
  const id = new URLSearchParams(location.search).get("id");
  if (id) {
    await openNote(id);
    archived = !!current.expires;
  }
  await refresh();
  if (id) show();
})();
setInterval(async () => {
  if (editing) return;
  if (current?.expires && Date.now() >= current.expires * 1000) {
    closeNote();
    await refresh();
  } else if (archived) await refresh();
}, 30000);
