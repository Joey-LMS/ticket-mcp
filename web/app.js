const $ = (id) => document.getElementById(id);
const esc = (v) =>
  String(v ?? "").replace(/[&<>"']/g, (c) => "&#" + c.charCodeAt(0) + ";");
const names = {
  cancelled: "已废弃",
  delivered: "已交付",
  doing: "进行中",
  done: "已完成",
  blocked: "受阻",
  todo: "待办",
};
const signs = { cancelled: "–", done: "✓", todo: "", doing: "●", blocked: "!" };
const serial = (id) => String(id).padStart(4, "0");
let offset = 0,
  statusKey = "",
  rows = [],
  version = 0,
  timer,
  active = 0,
  detailSeq = 0,
  lastHtml = "",
  lastDetail = "";
async function api(name, params = {}) {
  const res = await fetch("/api/" + name + "?" + new URLSearchParams(params));
  if (!res.ok) throw Error(res.status);
  return res.json();
}
function options(id, values, placeholder) {
  let old = $(id).value;
  const html =
    '<option value="">' +
    placeholder +
    "</option>" +
    values
      .map(([k, v]) => '<option value="' + esc(k) + '">' + esc(v) + "</option>")
      .join("");
  if ($(id).dataset.options !== html) {
    $(id).dataset.options = html;
    $(id).innerHTML = html;
    $(id).value = old;
  }
}
function receipt(r, full = false) {
  const tasks = full ? r.items : r.preview;
  const legacy = r.legacy || {};
  const headline =
    r.cancel_reason ||
    r.delivery ||
    legacy.headline ||
    r.headline ||
    tasks.find((t) => ["doing", "blocked"].includes(t.state))?.note ||
    "";
  let metrics = Object.entries(legacy.metrics || r.metrics || {});
  if (!metrics.length)
    metrics = [
      ["有效事项", r.total],
      ["已完成", r.done],
      r.state === "cancelled" ? ["未完成", r.total - r.done] : ["待完成", r.total - r.done],
    ];
  let group = "",
    i = 0;
  let body = tasks
    .map((t) => {
      let section = "";
      if (full && t.group && group !== t.group) {
        group = t.group;
        const members = tasks.filter((x) => x.group === group && x.state !== "cancelled");
        section =
          '<div class="section row">' +
          String(++i).padStart(2, "0") +
          " <b>" +
          esc(group) +
          "</b>" +
          members.filter((x) => x.state === "done").length +
          " / " +
          members.length +
          "</div>";
      }
      return (
        section +
        '<div class="task"><b class="mark ' +
        t.state +
        '" aria-label="' +
        names[t.state] +
        '">' +
        signs[t.state] +
        '</b><span title="' +
        esc(t.title) +
        '">' +
        esc(t.title) +
        "</span></div>" +
        (full && t.note ? '<p class="note">' + esc(t.note) + "</p>" : "")
      );
    })
    .join("");
  const more = r.total + r.cancelled_count - tasks.length;
  const timeline = full
    ? '<details class="history"><summary>更新记录 · ' +
      r.events.length +
      "</summary>" +
      r.events
        .map(
          (e) =>
            "<p><time>" +
            esc(e.at) +
            " · v" +
            e.version +
            "</time>" +
            esc(e.action) +
            (e.task ? " · " + esc(r.items[e.task - 1].title) : "") +
            (e.state ? " · " + names[e.state] : "") +
            '<span class="note" style="display:block">' +
            esc(e.note || "共 " + e.count + " 项") +
            "</span></p>",
        )
        .join("") +
      "</details>"
    : "";
  return `<article class="ticket ${full ? "full" : "compact"}">
 <div class="row number"><span>${r.archive_day.replaceAll("-", ".")}</span><span class="tag ${r.state}">${names[r.state]}</span><span>No. ${serial(r.id)}</span></div>
 <div class="intro"><h2><span>${esc(r.title)}</span></h2>${headline ? '<p class="headline">' + esc(headline) + "</p>" : ""}</div>
 <div class="metrics">${metrics.map(([label, n]) => "<div><b>" + esc(n) + "</b>" + esc(label) + "</div>").join("")}</div>
 <div class="items">${body}</div>
 ${full ? "" : '<button class="more" data-open="' + r.id + '" aria-label="展开 ' + esc(r.title) + '">' + (more ? "还有 " + more + " 项 · " : "") + "查看完整小票 ↗</button>"}
 <div class="total row"><div><b>完成进度</b><small>已完成 ${r.done} / ${r.total} 项${r.cancelled_count ? " · 废弃 " + r.cancelled_count : ""}</small></div><strong>${r.state === "cancelled" || !r.total ? "—" : Math.round((r.done * 100) / r.total) + "%"}</strong></div>
 <div class="barcode" aria-hidden="true"></div><div class="code">${r.archive_day.replaceAll("-", "") + serial(r.id)}</div>
 <div class="agent">${esc(r.agent)}${full && legacy.serial ? " · 原票 No. " + esc(legacy.serial) : ""}${full && legacy.motto ? "<br>" + esc(legacy.motto) : ""}</div>${timeline}</article>`;
}
function syncNav() {
  const i = rows.findIndex((x) => x.id === active);
  $("back").disabled = i <= 0;
  $("next").disabled = i < 0 || i >= rows.length - 1;
}
async function openTicket(id, refresh = false) {
  const token = ++detailSeq;
  active = id;
  if (!refresh) {
    history.replaceState(null, "", "?ticket=" + id);
    $("link").textContent = "复制链接";
    $("paper").innerHTML = '<div class="empty">读取中…</div>';
    lastDetail = "";
    if (!$("reader").open) $("reader").showModal();
  }
  syncNav();
  try {
    const r = await api("detail", { id });
    if (token !== detailSeq) return;
    let key = id + "/" + r.version;
    if (key !== lastDetail) {
      const expanded = $("paper").querySelector("details[open]");
      $("paper").innerHTML = receipt(r, true);
      if (expanded) $("paper").querySelector("details").open = true;
      if (!refresh) $("scroll").scrollTop = 0;
      lastDetail = key;
    }
  } catch {
    if (token === detailSeq) {
      lastDetail = "";
      $("paper").innerHTML =
        '<div class="empty" style="background:#fffbf2">无法读取小票，请检查单号或服务</div>';
    }
  }
}
function move(step) {
  let i = rows.findIndex((x) => x.id === active);
  if (i >= 0 && rows[i + step]) openTicket(rows[i + step].id);
}
$("reader").onclose = () => {
  active = 0;
  detailSeq++;
  history.replaceState(null, "", "/");
};
$("reader").onclick = (e) => {
  if (e.target === $("reader")) $("reader").close();
};
$("close").onclick = () => $("reader").close();
$("back").onclick = () => move(-1);
$("next").onclick = () => move(1);
$("reader").onkeydown = (e) => {
  if (e.key === "ArrowLeft") move(-1);
  if (e.key === "ArrowRight") move(1);
};
$("link").onclick = async () => {
  try {
    await navigator.clipboard.writeText(location.href);
    $("link").textContent = "已复制";
  } catch {
    prompt("复制工单链接", location.href);
  }
};
$("list").onclick = (e) => {
  let b = e.target.closest("[data-open]");
  if (b) openTicket(Number(b.dataset.open));
};
async function load() {
  const token = ++version;
  let params = { offset };
  for (let [k, v] of Object.entries({
    agent: $("agent").value,
    day: $("day").value,
    status: statusKey,
    query: $("search").value.trim(),
  }))
    if (v) params[k] = v;
  try {
    const [a, b] = await Promise.all([api("archive"), api("tickets", params)]);
    if (token !== version) return;
    options(
      "agent",
      a.agents.map((v) => [v, v]),
      "全部 Agent",
    );
    options(
      "day",
      a.days.map((v) => [
        v.day,
        v.day.replace(/^(....)-(..)-(..)$/, "$1 年 $2 月 $3 日") + " · " + v.n,
      ]),
      "全部日期",
    );
    rows = b.rows;
    const s = b.stats;
    if (offset && offset >= s.n) {
      offset = 0;
      return load();
    }
    let groups = new Map();
    for (let row of rows) {
      if (!groups.has(row.archive_day)) groups.set(row.archive_day, []);
      groups.get(row.archive_day).push(row);
    }
    const html =
      Array.from(
        groups,
        ([d, items]) =>
          '<div class="date">' +
          d.replaceAll("-", " / ") +
          " <span>" +
          (d === b.today ? "今天 · " : "") +
          ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][
            new Date(d + "T12:00:00").getDay()
          ] +
          "　" +
          items.length +
          ' 张</span></div><section class="shelf" data-day="' +
          d +
          '">' +
          items
            .map((r) => '<div class="sheet">' + receipt(r) + "</div>")
            .join("") +
          "</section>",
      ).join("") || '<div class="empty">没有符合条件的小票</div>';
    if (html !== lastHtml) {
      const pos = new Map();
      for (const shelf of document.querySelectorAll(".shelf")) {
        if (shelf.scrollLeft <= 0) continue;
        const current = Array.from(shelf.children).find(
          (x) => x.getBoundingClientRect().right > innerWidth / 2,
        );
        if (current)
          pos.set(
            shelf.dataset.day,
            current.querySelector("button").dataset.open,
          );
      }
      const focus = document.activeElement.dataset.open;
      $("list").innerHTML = html;
      lastHtml = html;
      for (const x of document.querySelectorAll(".shelf")) {
        const id = pos.get(x.dataset.day);
        const card =
          id && x.querySelector('[data-open="' + id + '"]')?.closest(".sheet");
        if (card)
          x.scrollLeft =
            card.getBoundingClientRect().left +
            card.offsetWidth / 2 -
            innerWidth / 2;
      }
      if (focus)
        document
          .querySelector('[data-open="' + focus + '"]')
          ?.focus({ preventScroll: true });
    }
    $("pages").innerHTML =
      s.n > 25
        ? '<button id="prev" ' +
          (!offset ? "disabled" : "") +
          ">上一页</button>" +
          (offset / 25 + 1) +
          " / " +
          Math.ceil(s.n / 25) +
          '<button id="forward" ' +
          (offset + 25 >= s.n ? "disabled" : "") +
          ">下一页</button>"
        : "";
    if (active) {
      syncNav();
      const r = rows.find((x) => x.id === active);
      if (!r || lastDetail !== active + "/" + r.version)
        openTicket(active, true);
    }
    $("live").className = "";
    $("live").textContent =
      "已同步 · " +
      new Date().toLocaleTimeString("zh-CN", {
        timeZone: "Asia/Shanghai",
        hour12: false,
      });
  } catch {
    $("live").className = "error";
    $("live").textContent = "同步失败 · 正在重试";
  }
}
function filter() {
  offset = 0;
  for (let shelf of document.querySelectorAll(".shelf")) shelf.scrollLeft = 0;
  load();
}
$("tabs").onclick = (e) => {
  if (e.target.tagName === "BUTTON") {
    statusKey = e.target.dataset.key;
    for (let b of $("tabs").children) b.classList.toggle("on", b === e.target);
    filter();
  }
};
$("search").oninput = () => {
  clearTimeout(timer);
  timer = setTimeout(filter, 220);
};
$("agent").onchange = $("day").onchange = filter;
$("reset").onclick = () => {
  for (let id of ["agent", "day", "search"]) $(id).value = "";
  $("tabs").firstElementChild.click();
};
$("pages").onclick = (e) => {
  if (e.target.tagName === "BUTTON") {
    offset += e.target.id === "forward" ? 25 : -25;
    load();
    window.scrollTo(0, 0);
  }
};
const linked = Number(new URLSearchParams(location.search).get("ticket"));
load().then(() => {
  if (linked) openTicket(linked);
});
setInterval(() => {
  if (!document.hidden) load();
}, 6000);
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) load();
});
