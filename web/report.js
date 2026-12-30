// A separate dialog keeps the board filters and the open receipt's scroll position.
if (!isTodo) {
  const dialog = $("report"), scroll = $("reportScroll"), body = $("reportBody");
  const outline = $("reportOutline"), zoom = $("reportZoom"), pan = $("zoomPan");
  const picture = pan.querySelector("img");
  let ticket, request, headings = [], current;

  function updateIndex() {
    if (!headings.length) return;
    const top = scroll.scrollTop + 48;
    // Find the last heading reached, including when lazy images shift a section.
    let low = 0, high = headings.length;
    while (low < high) {
      const mid = (low + high) >> 1;
      if (headings[mid].offsetTop <= top) low = mid + 1;
      else high = mid;
    }
    const item = outline.children[low];
    if (item === current) return;
    current?.removeAttribute("aria-current");
    current = item;
    current.setAttribute("aria-current", "location");
    if (current.offsetTop < outline.scrollTop ||
        current.offsetTop + current.offsetHeight > outline.scrollTop + outline.clientHeight)
      current.scrollIntoView({block: "nearest"});
  }
  scroll.onscroll = updateIndex;
  new ResizeObserver(updateIndex).observe(body);

  function indexSections() {
    headings = Array.from(body.querySelectorAll("h1,h2,h3")).filter(h => h.textContent.trim());
    $("reportIndex").hidden = !headings.length;
    if (!headings.length) return;
    const top = headings.some(h => h.tagName === "H1") ? 1 : 2;
    for (const heading of [null, ...headings]) {
      const button = document.createElement("button");
      button.textContent = heading ? heading.textContent : "报告首页";
      button.classList.toggle("subsection", heading && Number(heading.tagName[1]) > top);
      button.onclick = () => {
        scroll.scrollTop = heading ? heading.offsetTop - 24 : 0;
        scroll.focus({preventScroll: true});
      };
      outline.append(button);
    }
    updateIndex();
  }

  function renderReport(r) {
    $("reportSerial").textContent = "No. " + serial(r.id);
    $("reportKind").textContent = r.state === "delivered" ? "研究报告" : "研究报告 · 草稿";
    $("reportDay").textContent = r.archive_day.replaceAll("-", ".");
    $("reportTitle").textContent = r.title;
    $("reportByline").textContent = r.agent + "　·　" + reportSize(r.report);
    $("reportSummary").hidden = !r.conclusion;
    $("reportSummary").querySelector("p").textContent = r.conclusion || "";
    // Use only the server's sanitized Markdown output, never the raw report.
    body.innerHTML = r.html;
    // Leave MathML layout to the browser. Only its wrapper can be display:block.
    for (const math of body.querySelectorAll('math[display="block"]')) {
      const wrapper = document.createElement("span");
      wrapper.className = "math-scroll";
      math.replaceWith(wrapper);
      wrapper.append(math);
    }
    for (const link of body.querySelectorAll("a")) {
      const href = link.getAttribute("href") || "";
      if (!/^(https?:|mailto:|\/|\?|#)/i.test(href)) {
        link.replaceWith(document.createTextNode(link.textContent));
        continue;
      }
      link.target = "_blank";
      link.rel = "noopener noreferrer";
    }
    for (const img of body.querySelectorAll("img")) {
      if (img.closest("a")) continue;
      img.tabIndex = 0;
      img.setAttribute("role", "button");
      img.setAttribute("aria-label", "放大图片 " + img.alt);
    }
    $("reportZip").href = "/reports/export?" + new URLSearchParams({id: r.id, v: r.report.version});
    $("reportZip").hidden = $("reportArticle").hidden = false;
    $("reportStatus").hidden = true;
    indexSections();
  }

  async function openReport(id) {
    ticket = id;
    request = new AbortController();
    const {signal} = request;
    history.replaceState(null, "", "/?report=" + id);
    dialog.returnValue = "";
    $("reportLink").textContent = "复制链接";
    $("reportStatus").textContent = "正在读取报告…";
    $("reportStatus").hidden = false;
    dialog.showModal();
    scroll.scrollTop = 0;
    try {
      const response = await fetch("/api/report?id=" + id, {signal});
      if (!response.ok) throw Error(response.status);
      const data = await response.json();
      if (!signal.aborted) renderReport(data);
    } catch {
      if (!signal.aborted) $("reportStatus").textContent = "无法读取研究报告，请核对工单号或稍后重试。";
    }
  }

  $("reportBack").onclick = () => dialog.close("ticket");
  $("reportLink").onclick = () => copyLink($("reportLink"));
  $("reportClose").onclick = () => dialog.close();
  dialog.onclick = e => { if (e.target === dialog) dialog.close(); };
  dialog.onclose = () => {
    request.abort();
    headings = [];
    current = null;
    body.replaceChildren();
    outline.replaceChildren();
    $("reportIndex").hidden = $("reportArticle").hidden = $("reportZip").hidden = true;
    if (dialog.returnValue === "ticket" && !$("reader").open) openTicket(ticket);
    else history.replaceState(null, "", $("reader").open ? "/?ticket=" + active : boardPath());
  };

  function openPicture(img) {
    if (!img.naturalWidth) return;
    picture.src = img.src;
    picture.alt = img.alt;
    $("zoomCaption").textContent = img.alt;
    pan.classList.remove("original");
    $("zoomScale").textContent = "原始尺寸";
    zoom.showModal();
    pan.scrollTo(0, 0);
  }
  body.onclick = e => {
    if (e.target.matches('img[role="button"]')) openPicture(e.target);
  };
  body.onkeydown = e => {
    if (e.target.matches('img[role="button"]') && ["Enter", " "].includes(e.key)) {
      e.preventDefault();
      openPicture(e.target);
    }
  };
  $("zoomScale").onclick = () => {
    const original = pan.classList.toggle("original");
    $("zoomScale").textContent = original ? "适应窗口" : "原始尺寸";
  };
  $("zoomClose").onclick = () => zoom.close();
  zoom.onclick = e => {
    if (e.target === zoom || e.target === picture || e.target === pan) zoom.close();
  };
  zoom.onclose = () => picture.removeAttribute("src");

  document.addEventListener("click", e => {
    const link = e.target.closest("a[data-report]");
    if (!link || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    openReport(Number(link.dataset.report));
  });
  const id = Number(new URLSearchParams(location.search).get("report"));
  if (!linked && Number.isSafeInteger(id) && id > 0) openReport(id);
}
