const esc = (v) =>
  String(v ?? "").replace(/[&<>"']/g, (c) => "&#" + c.charCodeAt(0) + ";");
const isTodo = typeof location !== "undefined" && location.pathname === "/todos";
const linkKey = isTodo ? "todo" : "ticket";
const names = {
  cancelled: "已废弃",
  delivered: isTodo ? "已完成" : "已交付",
  doing: "进行中",
  done: "已完成",
  blocked: "受阻",
  todo: "待办",
  trash: "回收站",
};
const signs = { cancelled: "–", done: "✓", todo: "", doing: "●", blocked: "!" };
const serial = (id) => String(id).padStart(4, "0");
const starIcon = '<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"><path d="m12 2 3.12 6.45 7.1 1.02-5.13 5.01L18.3 21.5 12 18.15 5.7 21.5l1.21-7.02-5.13-5.01 7.1-1.02Z"/></svg>';
function receiptNumber(r) {
  const number = "No. " + serial(r.id);
  if (isTodo || (typeof document === "undefined" && !r.starred)) return number;
  if (typeof document === "undefined") return number + ' <span class="marked">★</span>';
  const label = r.starred ? "取消星标" : "设为星标";
  return `<span class="receipt-number">${number}<button type="button" class="star"
    aria-label="${label}" aria-pressed="${r.starred === true}" title="${label}"
    data-star="${r.id}" data-version="${r.version}">${starIcon}</button></span>`;
}
function reportSize({characters, images, diagrams}) {
  const figures = images + diagrams;
  return characters.toLocaleString("zh-CN") + " 字" + (figures ? " · " + figures + " 张图" : "");
}
function reportLink(ticket) {
  const stats = esc(reportSize(ticket.report));
  const draft = ticket.state !== "delivered";
  // The PNG renderer imports this template from Node, without a browser DOM.
  if (typeof document === "undefined")
    return `<div class="report-link">研究报告${draft ? "草稿" : ""} · ${stats}</div>`;
  return `<a class="report-link row" data-report="${ticket.id}" href="/?report=${ticket.id}">
    <b>${draft ? "预览草稿" : "阅读报告"} ↗</b><span>${stats}</span></a>`;
}
function receipt(r, full = false) {
  const tasks = isTodo ? r.items.map((item, index) => ({...item, task: index + 1}))
    : full ? r.items : r.preview;
  if (isTodo && !full) {
    tasks.sort((a, b) => Number(a.state === "done") - Number(b.state === "done"));
    tasks.splice(4);
  }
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
      if (isTodo) {
        return `<button class="task tick" ${r.deleted ? "disabled" : ""} role="checkbox" aria-checked="${t.state === "done"}"
          data-id="${r.id}" data-version="${r.version}" data-task="${t.task}">
          <b class="mark ${t.state}" aria-hidden="true">${signs[t.state]}</b><span>${esc(t.title)}</span></button>`;
      }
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
  const timeline = full && r.events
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
  const single = isTodo && r.total === 1 && r.title === r.items[0].title;
  const state = r.deleted ? "trash" : r.state;
  let conclusion = "";
  if (!isTodo) {
    const edit = full && typeof document !== "undefined"
      ? `<button class="supplement" data-supplement="${r.id}" data-version="${r.version}" type="button">${r.conclusion ? "编辑结论" : "＋ 补写结论"}</button>` : "";
    conclusion = r.conclusion
      ? `<section class="conclusion"><div class="row"><h3>结论</h3>${edit}</div><p>${esc(r.conclusion)}</p></section>`
      : edit;
  }
  const controls = isTodo && full ? `<div class="row todo-actions">
    ${r.deleted ? "" : '<button id="editTodo">编辑待办</button>'}
    <button data-action="${r.deleted ? "restore" : "delete"}" data-id="${r.id}" data-version="${r.version}"
      data-title="${esc(r.title)}">${r.deleted ? "恢复待办" : "删除整张待办"}</button>
    </div>` : "";
  return `<article class="ticket ${full ? "full" : "compact"} ${single ? "single" : ""}">
 <div class="row number"><span>${r.archive_day.replaceAll("-", ".")}</span><span class="tag ${state}">${names[state]}</span><span>${receiptNumber(r)}</span></div>
 ${r.deleted ? `<p class="expiry">${esc(r.expires_at)} 前可恢复</p>` : ""}
 <div class="intro"><h2><span>${esc(r.title)}</span></h2>${headline ? '<p class="headline">' + esc(headline) + "</p>" : ""}</div>
 <div class="metrics">${metrics.map(([label, n]) => "<div><b>" + esc(n) + "</b>" + esc(label) + "</div>").join("")}</div>
 <div class="items">${body}</div>
 ${full ? "" : '<button class="more" data-open="' + r.id + '" aria-label="展开 ' + esc(r.title) + '">' + (more ? "还有 " + more + " 项 · " : "") + "查看完整小票 ↗</button>"}
 ${controls}
 <div class="total row"><div><b>完成进度</b><small>已完成 ${r.done} / ${r.total} 项${r.cancelled_count ? " · 废弃 " + r.cancelled_count : ""}</small></div><strong>${r.state === "cancelled" || !r.total ? "—" : Math.round((r.done * 100) / r.total) + "%"}</strong></div>
 ${conclusion}${!isTodo && r.report ? reportLink(r) : ""}<div class="barcode" aria-hidden="true"></div><div class="code">${r.archive_day.replaceAll("-", "") + serial(r.id)}</div>
 <div class="agent">${esc(r.agent)}${full && legacy.serial ? " · 原票 No. " + esc(legacy.serial) : ""}${full && legacy.motto ? "<br>" + esc(legacy.motto) : ""}</div>${timeline}</article>`;
}

if (typeof module !== "undefined") module.exports = receipt;
