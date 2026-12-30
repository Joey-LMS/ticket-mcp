const $ = (id) => document.getElementById(id);
let onlyStars = !isTodo && new URLSearchParams(location.search).get("starred") === "true";
function boardPath() {
  return location.pathname + (onlyStars ? "?starred=true" : "");
}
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
  const res = await fetch((isTodo ? "/api/todos/" : "/api/") + name + "?" + new URLSearchParams(params));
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
function syncNav() {
  const i = rows.findIndex((x) => x.id === active);
  $("back").disabled = i <= 0;
  $("next").disabled = i < 0 || i >= rows.length - 1;
}
async function openTicket(id, refresh = false) {
  const token = ++detailSeq;
  active = id;
  if (!refresh) {
    history.replaceState(null, "", "?" + linkKey + "=" + id);
    $("link").textContent = "复制链接";
    $("exportPng").hidden = true;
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
      if (!isTodo) {
        $("exportPng").href = "/api/ticket.png?" + new URLSearchParams({id: r.id, version: r.version});
        $("exportPng").hidden = false;
      }
      if (expanded) $("paper").querySelector("details").open = true;
      if (!refresh) $("scroll").scrollTop = 0;
      lastDetail = key;
    }
  } catch {
    if (token === detailSeq) {
      lastDetail = "";
      $("exportPng").hidden = true;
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
  history.replaceState(null, "", boardPath());
  if (!document.hidden) load();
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
async function copyLink(button) {
  try {
    await navigator.clipboard.writeText(location.href);
    button.textContent = "已复制";
  } catch {
    prompt("复制工单链接", location.href);
  }
}
$("link").onclick = () => copyLink($("link"));
$("list").onclick = (e) => {
  let b = e.target.closest("[data-open]");
  if (b) openTicket(Number(b.dataset.open));
};
async function load() {
  const token = ++version;
  let params = { offset };
  if (onlyStars) params.starred = true;
  for (let [k, v] of Object.entries({
    agent: $("agent").value,
    day: $("day").value,
    status: statusKey,
    query: $("search").value.trim(),
  }))
    if (v) params[k] = v;
  try {
    const [a, b] = await Promise.all([api("archive", isTodo ? { status: statusKey } : {}), api("tickets", params)]);
    if (token !== version) return;
    options(
      "agent",
      a.agents.map((v) => [v, v]),
      isTodo ? "全部创建人" : "全部 Agent",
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
      ).join("") || (isTodo ? '<div class="empty">暂无符合条件的待办</div>' :
        onlyStars ? '<div class="empty">没有符合条件的星标小票</div>' : '<div class="empty">没有符合条件的小票</div>');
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
            current.querySelector("[data-open]").dataset.open,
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
  const button = e.target.closest("button[data-key]");
  if (button) {
    if (isTodo && (statusKey === "trash") !== (button.dataset.key === "trash")) {
      $("agent").value = $("day").value = $("search").value = "";
    }
    statusKey = button.dataset.key;
    for (let b of $("tabs").children) b.classList.toggle("on", b === button);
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
  if (!isTodo && onlyStars) {
    onlyStars = false;
    $("onlyStars").setAttribute("aria-pressed", "false");
    history.replaceState(null, "", boardPath());
  }
  $("tabs").firstElementChild.click();
};
$("pages").onclick = (e) => {
  if (e.target.tagName === "BUTTON") {
    offset += e.target.id === "forward" ? 25 : -25;
    load();
    window.scrollTo(0, 0);
  }
};
document.querySelector(`.sections a[href="${isTodo ? "/todos" : "/"}"]`).setAttribute("aria-current", "page");
if (isTodo) {
  document.body.classList.add("todos");
  document.title = "票据室 · 待办";
  document.querySelector("h1 span").textContent = "TO-DO";
  $("tabs").innerHTML = '<button class="on" data-key="">全部</button><button data-key="active">未完成</button><button data-key="done">已完成</button><button data-key="trash">回收站</button>';
  $("createTodo").hidden = false;
  $("search").placeholder = "搜索待办、分项、创建人";
  $("search").setAttribute("aria-label", "搜索待办");
  $("day").setAttribute("aria-label", "创建日期");
  $("agent").setAttribute("aria-label", "创建人");
}
const linked = Number(new URLSearchParams(location.search).get(linkKey));
load().then(() => {
  if (linked) openTicket(linked);
});
function overlayOpen() {
  return Boolean(document.querySelector("dialog[open]"));
}
function syncBoard() {
  if (!document.hidden && !overlayOpen()) load();
}
setInterval(syncBoard, 6000);
document.addEventListener("visibilitychange", syncBoard);
document.addEventListener(
  "close",
  (event) => {
    if (event.target instanceof HTMLDialogElement) syncBoard();
  },
  true,
);
