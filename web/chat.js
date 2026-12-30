const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
};

let sessions = [];
let allSessions = [];
let messages = [];
let activeRoom = new URLSearchParams(location.search).get("room") || "";
let pollTimer = null;
let sending = false;
let lastMsgSig = "";

async function getJson(path, params = {}) {
  const qs = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v !== "" && v != null) qs.set(k, String(v));
  }
  const res = await fetch(path + (qs.toString() ? "?" + qs.toString() : ""));
  const data = await res.json();
  if (!res.ok) throw Error(data.error || "请求失败");
  return data;
}

async function callChat(name, args = {}) {
  const res = await fetch("/chat-api", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name, args }),
  });
  const data = await res.json();
  if (!res.ok) throw Error(data.error || "操作失败");
  return data;
}

function setLive(ok, label) {
  const live = $("live");
  live.classList.toggle("error", !ok);
  live.textContent = label || (ok ? "已同步" : "同步异常");
}

function updateExportLinks() {
  const base = {
    room: activeRoom,
    day: $("dayFilter").value,
    agent: $("agentFilter").value,
    query: $("search").value.trim(),
  };
  const make = (format) => {
    const qs = new URLSearchParams({ format });
    for (const [k, v] of Object.entries(base)) {
      if (v) qs.set(k, v);
    }
    return "/chat/export?" + qs.toString();
  };
  $("exportMd").href = make("md");
  $("exportJsonl").href = make("jsonl");
}

function fillSelect(select, values, placeholder) {
  const prev = select.value;
  const sig = JSON.stringify([placeholder, values]);
  if (select.dataset.sig === sig) return;
  select.dataset.sig = sig;
  select.replaceChildren();
  select.append(el("option", "", placeholder));
  select.lastChild.value = "";
  for (const [value, label] of values) {
    const opt = el("option", "", label);
    opt.value = value;
    select.append(opt);
  }
  if (values.some(([v]) => v === prev)) {
    select.value = prev;
  }
}

function renderRooms(rooms) {
  const nav = $("roomTabs");
  const allRooms = [...new Set(["default", ...rooms, ...(activeRoom ? [activeRoom] : [])])];
  const sig = JSON.stringify([activeRoom, allRooms]);
  if (nav.dataset.sig === sig) return;
  nav.dataset.sig = sig;
  nav.replaceChildren();

  const addTab = (room, label) => {
    const btn = el("button", room === activeRoom ? "on" : "", label);
    btn.type = "button";
    btn.dataset.room = room;
    btn.onclick = () => {
      activeRoom = room;
      if (room) $("roomInput").value = room;
      history.replaceState(null, "", room ? "?room=" + encodeURIComponent(room) : "/chat");
      load();
    };
    nav.append(btn);
  };
  addTab("", "全部频道");
  for (const r of allRooms) addTab(r, r);
}

function shortId(id) {
  return id.length > 22 ? id.slice(0, 10) + "…" + id.slice(-8) : id;
}

function renderSessions() {
  const list = $("sessionList");
  list.replaceChildren();
  const visible = $("showRevoked").checked
    ? allSessions
    : allSessions.filter((s) => s.status === "active");

  const active = allSessions.filter((s) => s.status === "active");
  fillSelect(
    $("targetSelect"),
    active.map((s) => [s.name, `${s.name} (${s.kind})${s.busy ? " · 忙碌" : ""}`]),
    active.length ? "选择目标 Agent" : "暂无可用 Agent",
  );
  fillSelect(
    $("agentFilter"),
    allSessions.map((s) => [s.name, `${s.name} (${s.kind})`]),
    "全部 Agent",
  );
  if (!$("targetSelect").value && active.length === 1) {
    $("targetSelect").value = active[0].name;
  }

  if (!visible.length) {
    list.append(el("div", "empty", "暂无已注册会话，点击右上角「注册会话」或让 Agent 调用 chat_register。"));
    return;
  }

  for (const s of visible) {
    const card = el("article", "session-card" + (s.status === "revoked" ? " revoked" : ""));
    const top = el("div", "session-top");
    const dotCls = s.status === "revoked" ? "revoked" : s.busy ? "busy" : "";
    top.append(el("span", "status-dot " + dotCls));
    top.append(el("span", "session-name", s.name));
    top.append(el("span", "kind-badge " + s.kind, s.kind));
    card.append(top);

    if (s.description) {
      card.append(el("p", "session-desc", s.description));
    }

    const meta = el("div", "session-meta");
    meta.append(el("div", "", `ID: ${shortId(s.session_id)}`));
    meta.append(el("div", "", `目录: ${s.cwd}`));
    if (s.status === "revoked") {
      meta.append(el("div", "", `已吊销 · ${s.revoked_by || "-"} · ${s.revoked_at || ""}`));
    } else if (s.busy) {
      meta.append(el("div", "", "状态: 正在回复上一条消息…"));
    } else if (s.registered_by) {
      meta.append(el("div", "", `注册: ${s.registered_by}`));
    }
    card.append(meta);

    const actions = el("div", "session-actions");
    if (s.status === "active") {
      const talk = el("button", "", "发消息");
      talk.type = "button";
      talk.onclick = () => {
        $("targetSelect").value = s.name;
        $("msgInput").focus();
      };
      const copyBtn = el("button", "", "复制 ID");
      copyBtn.type = "button";
      copyBtn.onclick = async () => {
        try {
          await navigator.clipboard.writeText(s.session_id);
          copyBtn.textContent = "已复制";
          setTimeout(() => (copyBtn.textContent = "复制 ID"), 1400);
        } catch {
          alert(s.session_id);
        }
      };
      const revokeBtn = el("button", "danger", "吊销");
      revokeBtn.type = "button";
      revokeBtn.onclick = async () => {
        const reason = prompt(`吊销 Agent「${s.name}」的注册？（不会删除原有历史会话）\n可选填原因：`, "");
        if (reason === null) return;
        try {
          await callChat("chat_revoke", {
            name: s.name,
            revoked_by: $("senderInput").value.trim() || "我",
            ...(reason.trim() ? { reason: reason.trim() } : {}),
          });
          await load();
        } catch (err) {
          alert(err.message);
        }
      };
      actions.append(talk, copyBtn, revokeBtn);
    } else {
      const reactivate = el("button", "", "重新注册");
      reactivate.type = "button";
      reactivate.onclick = () => openRegister(s);
      actions.append(reactivate);
    }
    card.append(actions);
    list.append(card);
  }
}

function kindFor(name) {
  const found = allSessions.find((s) => s.name === name);
  return found ? found.kind : "human";
}

function renderMessages(data) {
  const list = $("messageList");
  const msgs = data.messages || [];
  $("streamTitle").replaceChildren(
    document.createTextNode((activeRoom ? `#${activeRoom} ` : "全部对话 ")),
    el("span", "", "ARCHIVE"),
  );
  $("msgCount").textContent = `${msgs.length} 条记录`;
  if (data.archive_dir) {
    $("archivePath").textContent = `本地归档：${data.archive_dir}`;
  }
  renderRooms(data.rooms || []);
  fillSelect(
    $("dayFilter"),
    (data.days || []).map((d) => [d, d]),
    "全部日期",
  );
  updateExportLinks();

  const sig = JSON.stringify([activeRoom, msgs.map((m) => [m.id, m.status])]);
  if (sig === lastMsgSig) return;
  const nearBottom = list.scrollHeight - list.scrollTop - list.clientHeight < 90;
  lastMsgSig = sig;
  list.replaceChildren();

  if (!msgs.length) {
    list.append(el("div", "empty", "还没有协作对话。先注册 Codex / AGY 会话，或在下方发送消息。"));
    return;
  }

  for (const m of msgs) {
    if (m.kind === "system") {
      list.append(
        el("div", "msg-system", `${m.created_at} · [${m.room}] ${m.sender} → ${m.recipient}：${m.body}`),
      );
      continue;
    }
    const card = el("article", `msg-card ${m.kind === "error" ? "error" : m.kind}`);
    const head = el("div", "msg-head");
    const senderKind = kindFor(m.sender);
    head.append(el("span", `kind-badge ${senderKind}`, senderKind === "human" ? "MSG" : senderKind));
    head.append(el("span", "msg-route", `${m.sender} → ${m.recipient}`));
    if (m.status === "pending") {
      head.append(el("span", "msg-status pending", "等待回复"));
    } else if (m.status === "error") {
      head.append(el("span", "msg-status error", "失败"));
    }
    const dur = m.duration_ms != null ? ` · ${(m.duration_ms / 1000).toFixed(1)}s` : "";
    head.append(el("span", "msg-meta", `#${m.id} · ${m.room} · ${m.created_at.slice(11)}${dur}`));
    card.append(head);
    card.append(el("div", "msg-body", m.body));
    list.append(card);
  }
  if (nearBottom || msgs.length <= 10) {
    list.scrollTop = list.scrollHeight;
  }
}

async function load() {
  try {
    const [sessionData, msgData] = await Promise.all([
      getJson("/api/chat/sessions", { include_revoked: true }),
      getJson("/api/chat/messages", {
        room: activeRoom,
        day: $("dayFilter").value,
        agent: $("agentFilter").value,
        query: $("search").value.trim(),
        limit: 150,
      }),
    ]);
    allSessions = sessionData.sessions || [];
    sessions = allSessions.filter((s) => s.status === "active");
    messages = msgData.messages || [];
    renderSessions();
    renderMessages(msgData);
    setLive(true, "已同步");
  } catch {
    setLive(false, "同步失败");
  }
}

function openRegister(prefill) {
  $("regError").textContent = "";
  $("regTitle").textContent = prefill ? `重新注册 ${prefill.name}` : "注册现成会话";
  $("regName").value = prefill?.name || "";
  $("regKind").value = prefill?.kind || "codex";
  $("regSessionId").value = prefill?.session_id || "";
  $("regCwd").value = prefill?.cwd || "";
  $("regDesc").value = prefill?.description || "";
  $("regBy").value = "";
  $("regDialog").showModal();
}

$("openReg").onclick = () => openRegister(null);
$("closeReg").onclick = $("cancelReg").onclick = () => $("regDialog").close();
$("showRevoked").onchange = renderSessions;
$("agentFilter").onchange = $("dayFilter").onchange = load;
$("search").oninput = () => {
  clearTimeout(window._chatSearch);
  window._chatSearch = setTimeout(load, 180);
};
$("reset").onclick = () => {
  activeRoom = "";
  $("search").value = "";
  $("agentFilter").value = "";
  $("dayFilter").value = "";
  history.replaceState(null, "", "/chat");
  load();
};

$("regForm").onsubmit = async (e) => {
  e.preventDefault();
  $("regError").textContent = "";
  $("saveReg").disabled = true;
  try {
    const args = {
      name: $("regName").value.trim(),
      kind: $("regKind").value,
      session_id: $("regSessionId").value.trim(),
      cwd: $("regCwd").value.trim(),
    };
    const desc = $("regDesc").value.trim();
    const by = $("regBy").value.trim();
    if (desc) args.description = desc;
    if (by) args.registered_by = by;
    await callChat("chat_register", args);
    $("regDialog").close();
    await load();
  } catch (err) {
    $("regError").textContent = err.message;
  } finally {
    $("saveReg").disabled = false;
  }
};

$("msgInput").onkeydown = (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
    e.preventDefault();
    $("composer").requestSubmit();
  }
};

$("composer").onsubmit = async (e) => {
  e.preventDefault();
  if (sending) return;
  const to = $("targetSelect").value;
  const message = $("msgInput").value.trim();
  const from = $("senderInput").value.trim() || "我";
  const room = $("roomInput").value.trim() || "default";
  if (!to || !message) return;

  sending = true;
  $("sendBtn").disabled = true;
  $("composerStatus").className = "";
  $("composerStatus").textContent = `正在唤醒 ${to} 并在原会话上下文中执行…`;
  try {
    const result = await callChat("chat_send", { to, from, room, message });
    $("msgInput").value = "";
    if (result.status === "error") {
      $("composerStatus").className = "error";
      $("composerStatus").textContent = `调用失败：${result.error}`;
    } else {
      $("composerStatus").textContent = `已收到 ${to} 回复（${(result.duration_ms / 1000).toFixed(1)}s）`;
    }
    await load();
  } catch (err) {
    $("composerStatus").className = "error";
    $("composerStatus").textContent = err.message;
  } finally {
    sending = false;
    $("sendBtn").disabled = false;
  }
};

function schedulePoll() {
  clearInterval(pollTimer);
  pollTimer = setInterval(() => {
    if (!document.hidden) load();
  }, 5000);
}

document.addEventListener("visibilitychange", () => {
  if (!document.hidden) load();
});

load();
schedulePoll();
