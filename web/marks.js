// Local reader controls share the ticket's optimistic version with MCP edits.
if (!isTodo) {
  const toggle = $("onlyStars"), dialog = $("annotate"), form = $("annotationForm");
  const input = $("conclusionText"), error = $("annotationError");
  let target, previous, pending = false, conflict = false;
  toggle.insertAdjacentHTML("afterbegin", starIcon);
  toggle.setAttribute("aria-pressed", String(onlyStars));
  toggle.onclick = () => {
    onlyStars = !onlyStars;
    toggle.setAttribute("aria-pressed", String(onlyStars));
    history.replaceState(null, "", boardPath());
    filter();
  };

  async function saveMark(data) {
    const res = await fetch("/tickets-api", {
      method: "POST",
      headers: {"Content-Type": "application/json"},
      body: JSON.stringify(data)
    });
    const saved = await res.json();
    if (!res.ok) throw Error(saved.error || "无法保存，请检查工单状态");
    return saved;
  }

  async function setStar(button) {
    const id = Number(button.dataset.star);
    const wasFocused = button === document.activeElement;
    const parent = button.closest("#paper, #list");
    button.disabled = true;
    try {
      await saveMark({id, version: Number(button.dataset.version), starred: button.getAttribute("aria-pressed") !== "true"});
      if (active === id) await openTicket(id, true);
      await load();
      if (wasFocused && document.activeElement === document.body) {
        const next = parent.querySelector('[data-star="' + id + '"]');
        (next || toggle).focus({preventScroll: true});
      }
    } catch (e) {
      const message = document.createElement("p");
      message.className = "mark-error";
      message.setAttribute("role", "alert");
      message.textContent = e.message;
      const ticket = button.closest(".ticket");
      ticket.querySelector(".mark-error")?.remove();
      ticket.querySelector(".number").after(message);
      setTimeout(() => message.remove(), 6000);
    } finally {
      button.disabled = false;
    }
  }

  function count() {
    const n = Array.from(input.value.trim()).length;
    $("annotationCount").textContent = n + " / 1600";
    $("annotationCount").classList.toggle("mark-error", n > 1600);
    for (const b of form.querySelectorAll('[type="submit"]'))
      b.disabled = pending || conflict || !n || n > 1600;
  }

  function prepare(button) {
    const receipt = button.closest(".ticket");
    target = {id: Number(button.dataset.supplement), version: Number(button.dataset.version)};
    const starred = receipt.querySelector("[data-star]").getAttribute("aria-pressed") === "true";
    $("annotationTicket").textContent = "No. " + serial(target.id) + " · " + receipt.querySelector("h2").textContent;
    $("saveStar").hidden = starred;
    $("saveConclusion").classList.toggle("primary", starred);
    previous = receipt.querySelector(".conclusion p")?.textContent || "";
    $("annotationTitle").textContent = previous ? "编辑结论" : "补写结论";
    input.value = previous;
    error.textContent = "";
    conflict = false;
    count();
    dialog.showModal();
  }

  input.oninput = count;
  $("cancelAnnotation").onclick = () => dialog.close();
  dialog.oncancel = e => { if (pending) e.preventDefault(); };
  form.onsubmit = async e => {
    e.preventDefault();
    if (pending || conflict) return;
    const payload = {...target, conclusion: input.value.trim()};
    if (e.submitter === $("saveStar")) payload.starred = true;
    error.textContent = "";
    pending = input.readOnly = $("cancelAnnotation").disabled = true;
    count();
    try {
      await saveMark(payload);
      dialog.close();
      if (active === target.id) await openTicket(target.id, true);
      await load();
    } catch (err) {
      error.textContent = err.message;
      // Preserve the draft. Never overwrite a concurrent edit on retry.
      try {
        const latest = await api("detail", {id: target.id});
        if ((latest.conclusion || "") !== previous) {
          conflict = true;
          error.textContent = "结论已更新，请复制需要保留的文字后关闭窗口查看。";
          if (active === target.id) await openTicket(target.id, true);
        } else if (latest.version !== target.version) {
          target.version = latest.version;
          $("saveStar").hidden = latest.starred;
          $("saveConclusion").classList.toggle("primary", latest.starred);
          error.textContent = "工单有更新，核对后可再次保存。";
        }
      } catch { /* Keep the original write error visible. */ }
    } finally {
      pending = input.readOnly = $("cancelAnnotation").disabled = false;
      count();
    }
  };
  document.addEventListener("click", e => {
    const button = e.target.closest("button[data-star], button[data-supplement]");
    if (!button) return;
    if (button.hasAttribute("data-star")) setStar(button);
    else prepare(button);
  });
}
