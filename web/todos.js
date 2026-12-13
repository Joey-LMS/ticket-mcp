if (isTodo) {
  let editing = null;
  let pending = false;

  async function saveTodo(payload) {
    const response = await fetch("/todos-api", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    const result = await response.json();
    if (!response.ok) throw Error(result.error || "保存失败，请重新加载");
    return result;
  }

  function addEntry(title = "", done = false) {
    const row = document.createElement("div");
    row.className = "row entry";
    row.innerHTML = '<input type="checkbox" aria-label="完成"><input type="text" maxlength="180" aria-label="分项" placeholder="填写分项"><button type="button" aria-label="移除分项">−</button>';
    row.children[0].hidden = !editing;
    row.children[0].checked = done;
    row.children[1].value = title;
    row.lastElementChild.onclick = () => {
      row.remove();
      $("append").disabled = false;
    };
    $("entries").append(row);
    $("append").disabled = $("entries").childElementCount >= 60;
    return row.children[1];
  }

  function edit(todo) {
    editing = todo;
    $("editTitle").textContent = todo ? "编辑待办" : "新建待办";
    $("todoTitle").value = todo?.title || "";
    $("formError").textContent = "";
    $("entries").replaceChildren();
    $("append").disabled = false;
    if (todo && !(todo.total === 1 && todo.title === todo.items[0].title)) {
      for (const item of todo.items) addEntry(item.title, item.state === "done");
    }
    $("editor").showModal();
  }

  $("createTodo").onclick = () => edit(null);
  $("append").onclick = () => addEntry().focus();
  $("dismiss").onclick = $("discard").onclick = () => $("editor").close();
  $("editor").oncancel = (event) => {
    if (pending) event.preventDefault();
  };
  $("todoForm").onsubmit = async (event) => {
    event.preventDefault();
    if (pending) return;
    const title = $("todoTitle").value.trim();
    const items = Array.from($("entries").children, (row) => ({
      title: row.children[1].value.trim(), done: row.children[0].checked,
    })).filter(item => item.title);
    if (!title || (editing && !items.length && !(editing.total === 1 && editing.title === editing.items[0].title))) {
      $("formError").textContent = !title ? "请填写标题" : "至少保留一个分项";
      return;
    }
    const payload = editing
      ? { id: editing.id, version: editing.version, title, ...(items.length ? { items } : {}) }
      : { title, tasks: items.length ? items.map(item => item.title) : [title] };
    pending = true;
    $("editor").inert = true;
    try {
      const saved = await saveTodo(payload);
      $("editor").close();
      if (!editing) $("reset").click();
      else await load();
      await openTicket(saved.id, Boolean(editing));
    } catch (error) {
      $("formError").textContent = error.message;
    } finally {
      $("editor").inert = false;
      pending = false;
    }
  };

  document.addEventListener("click", async (event) => {
    const actionButton = event.target.closest("[data-action]");
    if (actionButton && !pending) {
      const { action, id, version, title } = actionButton.dataset;
      if (action === "delete" && !confirm(`将「${title}」和全部分项移入回收站？\n7 天内可恢复，之后将永久删除。`)) return;
      pending = true;
      try {
        await saveTodo({ action, id: Number(id), version: Number(version) });
        if (active === Number(id)) $("reader").close();
      } catch (error) {
        alert(error.message);
      } finally {
        pending = false;
        await load();
      }
      return;
    }
    const tick = event.target.closest(".tick");
    if (pending || (!tick && event.target.id !== "editTodo")) return;
    pending = true;
    try {
      if (!tick) {
        const id = active;
        const todo = await api("detail", { id });
        if (active === id) edit(todo);
        return;
      }
      const { id, version, task } = tick.dataset;
      await saveTodo({
        id: Number(id), version: Number(version), task: Number(task),
        done: tick.getAttribute("aria-checked") !== "true",
      });
      await load();
    } catch (error) {
      alert(error.message);
      await load();
    } finally {
      pending = false;
    }
  });
}
