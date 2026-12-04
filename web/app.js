/* AegisLAN — embedded web client. Same-origin only, no third-party code. */
(() => {
  "use strict";

  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

  function loadSort() {
    try {
      const saved = JSON.parse(localStorage.getItem("aegislan.sort") || "null");
      if (saved && ["name", "size", "date", "type"].includes(saved.key)) {
        return { key: saved.key, dir: saved.dir === -1 ? -1 : 1 };
      }
    } catch { /* fall through to default */ }
    return { key: "name", dir: 1 };
  }

  const state = {
    info: null,
    session: null,
    path: "/",
    entries: [],
    view: localStorage.getItem("aegislan.view") === "grid" ? "grid" : "list",
    theme: localStorage.getItem("aegislan.theme") || "dark",
    searching: false,
    query: "",
    pathBeforeSearch: null,
    sort: loadSort(),
    selected: new Set(),
    lastSelectedIndex: -1,
    logTimer: null,
    activeView: "files",
    uploading: 0,
    connection: "checking",
    renderLimit: 400,
  };

  // Large-directory windowing: renderEntries() only materialises the first
  // state.renderLimit entries; the rest are revealed a page at a time.
  const RENDER_PAGE = 400;

  // Monotonic token for list/search requests: a response whose token is no
  // longer current is stale and must never overwrite newer state.
  let listSeq = 0;

  const el = {
    shell: $("#shell"),
    sidebar: $("#sidebar"),
    scrim: $("#scrim"),
    menuBtn: $("#menuBtn"),
    brandHome: $("#brandHome"),
    vaultName: $("#vaultName"),
    vaultMeta: $("#vaultMeta"),
    statFiles: $("#statFiles"),
    statDirs: $("#statDirs"),
    statBytes: $("#statBytes"),
    serverMode: $("#serverMode"),
    serverPill: $("#serverPill"),
    serverConn: $("#serverConn"),
    connectionLabel: $("#connectionLabel"),
    connectionDots: $$("[data-connection-dot]"),
    offlineBanner: $("#offlineBanner"),
    retryConnection: $("#retryConnection"),
    staleNote: $("#staleNote"),
    openQr: $("#openQr"),
    versionLabel: $("#versionLabel"),
    crumbs: $("#crumbs"),
    search: $("#search"),
    themeToggle: $("#themeToggle"),
    lockBtn: $("#lockBtn"),
    lockLabel: $("#lockLabel"),
    uploadBtn: $("#uploadBtn"),
    pageTitle: $("#pageTitle"),
    chipItems: $("#chipItems"),
    chipMode: $("#chipMode"),
    chipSecurity: $("#chipSecurity"),
    filesToolbar: $("#filesToolbar"),
    folderName: $("#folderName"),
    folderCount: $("#folderCount"),
    newFolderBtn: $("#newFolderBtn"),
    // Seat A shells (W6): may be absent until A's HTML lands — always guard.
    sortSelect: $("#sortSelect"),
    sortDir: $("#sortDir"),
    refreshFiles: $("#refreshFiles"),
    contextMenu: $("#contextMenu"),
    selectionBar: null, // created lazily by renderSelectionBar()
    content: $("#content"),
    fileArea: $("#fileArea"),
    emptyState: $("#emptyState"),
    emptyTitle: $("#emptyTitle"),
    emptyText: $("#emptyText"),
    emptyUpload: $("#emptyUpload"),
    activityView: $("#activityView"),
    activityBadge: $("#activityBadge"),
    activityState: $("#activityState"),
    refreshLogs: $("#refreshLogs"),
    logTable: $("#logTable"),
    dropHint: $("#dropHint"),
    uploadTray: $("#uploadTray"),
    modalRoot: $("#modalRoot"),
    toastRoot: $("#toastRoot"),
    filePicker: $("#filePicker"),
    navItems: $$(".nav-item"),
    viewButtons: $$("[data-viewmode]"),
  };

  const icons = {
    folder: "i-folder",
    image: "i-image",
    video: "i-video",
    audio: "i-audio",
    pdf: "i-pdf",
    archive: "i-archive",
    code: "i-code",
    text: "i-text",
    apk: "i-apk",
    file: "i-file",
  };

  const modeCopy = {
    balanced: "browse open · writes need PIN",
    "read-only": "browse only · writes disabled",
    locked: "browse and writes need PIN",
    "open-rw": "trusted LAN · writes open",
  };

  function esc(value) {
    return String(value ?? "").replace(/[&<>"']/g, (ch) => ({
      "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;",
    }[ch]));
  }

  function icon(name, cls = "") {
    return `<svg class="icon ${cls}" aria-hidden="true"><use href="#${name}"></use></svg>`;
  }

  function formatBytes(bytes) {
    const n = Number(bytes) || 0;
    if (n < 1024) return `${n} B`;
    const units = ["KB", "MB", "GB", "TB"];
    let value = n / 1024;
    let i = 0;
    while (value >= 1024 && i < units.length - 1) { value /= 1024; i += 1; }
    return `${value >= 10 ? value.toFixed(0) : value.toFixed(1)} ${units[i]}`;
  }

  function relativeTime(ms) {
    const diff = Date.now() - Number(ms || 0);
    if (!Number.isFinite(diff) || diff < 0) return "just now";
    const sec = Math.floor(diff / 1000);
    if (sec < 60) return "just now";
    const min = Math.floor(sec / 60);
    if (min < 60) return `${min}m ago`;
    const hr = Math.floor(min / 60);
    if (hr < 24) return `${hr}h ago`;
    const day = Math.floor(hr / 24);
    if (day < 30) return `${day}d ago`;
    return new Date(Number(ms)).toLocaleDateString();
  }

  function joinPath(dir, name) {
    return dir === "/" ? `/${name}` : `${dir}/${name}`;
  }

  function parentPath(path) {
    if (!path || path === "/") return "/";
    const idx = path.lastIndexOf("/");
    return idx <= 0 ? "/" : path.slice(0, idx);
  }

  function baseName(path) {
    if (!path || path === "/") return "/";
    return path.slice(path.lastIndexOf("/") + 1);
  }

  function toast(message, kind = "success") {
    const node = document.createElement("div");
    node.className = `toast${kind === "error" ? " is-error" : kind === "info" ? " is-info" : ""}`;
    const iconName = kind === "error" ? "i-alert" : kind === "info" ? "i-activity" : "i-check";
    node.innerHTML = `${icon(iconName, "icon-sm")}<span>${esc(message)}</span>`;
    el.toastRoot.appendChild(node);
    window.setTimeout(() => {
      node.classList.add("is-leaving");
      window.setTimeout(() => node.remove(), 260);
    }, 3200);
  }

  /* Screen-reader announcements (W9): a visually-hidden live region,
     created lazily (index.html is not ours to edit). Toasts already have
     their own aria-live container; this one carries navigation and
     connection changes that are not toasts. */
  let srStatusEl = null;
  function announce(message) {
    if (!srStatusEl) {
      srStatusEl = document.createElement("div");
      srStatusEl.id = "srStatus";
      srStatusEl.className = "sr-only";
      srStatusEl.setAttribute("role", "status");
      srStatusEl.setAttribute("aria-live", "polite");
      document.body.appendChild(srStatusEl);
    }
    // Clear first so a repeated identical message is announced again.
    srStatusEl.textContent = "";
    window.setTimeout(() => { srStatusEl.textContent = message; }, 40);
  }

  class ApiError extends Error {
    constructor(status, code, message) {
      super(message || "Request failed");
      this.status = status;
      this.code = code;
    }
  }

  /* ---- Connectivity monitor (W5, contracts §4) -------------------------
     Ground truth is a real GET /api/health probe — never navigator.onLine
     (online/offline events only trigger a sooner probe). A 401 is an HTTP
     response: the server is reachable, so it never marks us offline. */
  const HEALTH_TIMEOUT_MS = 4000;
  const API_TIMEOUT_MS = 10000;
  const PROBE_INTERVAL_MS = 20000;
  const PROBE_BACKOFF_MS = [2000, 5000, 10000, 20000, 30000];
  let probeTimer = null;
  let probeInFlight = false;
  let probeBackoffStep = 0;
  let connectionFailed = false; // a failure happened since the last good probe
  let outage = false;           // an outage was observed; next success = recovery
  let recovering = false;

  function isNetworkError(err) {
    return Boolean(err?.network);
  }

  function setConnection(next) {
    state.connection = next;
    renderConnection();
  }

  let lastAnnouncedConn = null;
  function renderConnection() {
    const conn = state.connection;
    // W9: announce connection transitions to the sr live region. This only
    // observes the state the W5 monitor already computed — no logic change.
    if (conn === "offline" && lastAnnouncedConn !== "offline") announce("Server unreachable");
    else if (conn === "online" && lastAnnouncedConn === "offline") announce("Reconnected");
    if (conn !== "checking") lastAnnouncedConn = conn;
    // Shelf: connection state is wording, never colour (no status dot in
    // the markup anymore — connectionDots is simply empty).
    const label = conn === "online" ? "Ready · Session secure"
      : conn === "checking" ? "Checking connection…" : "Server unreachable";
    if (el.connectionLabel) el.connectionLabel.textContent = label;
    if (el.serverConn) el.serverConn.textContent = label;
    el.connectionDots.forEach((dot) => {
      dot.classList.toggle("is-checking", conn === "checking");
      dot.classList.toggle("is-offline", conn === "offline");
    });
    if (el.offlineBanner) el.offlineBanner.hidden = conn !== "offline";
    updateStaleUI();
  }

  function updateStaleUI() {
    const stale = state.connection === "offline"
      || (state.connection === "checking" && connectionFailed);
    el.fileArea.classList.toggle("is-stale", stale);
    el.content.classList.toggle("is-stale", stale);
    if (el.staleNote) el.staleNote.hidden = !(stale && state.entries.length > 0);
  }

  function showUnreachableEmpty() {
    el.fileArea.hidden = true;
    el.emptyState.hidden = false;
    el.emptyTitle.textContent = "Server unreachable";
    el.emptyText.textContent = "Can't reach the AegisLAN server. Retrying automatically.";
    el.emptyUpload.hidden = true;
  }

  function scheduleProbe(delay) {
    if (probeTimer) window.clearTimeout(probeTimer);
    probeTimer = window.setTimeout(() => {
      if (document.hidden) { scheduleProbe(PROBE_INTERVAL_MS); return; }
      probeHealth();
    }, delay);
  }

  async function probeHealth() {
    if (probeInFlight) return;
    probeInFlight = true;
    if (state.connection !== "online") setConnection("checking");
    const controller = new AbortController();
    const timer = window.setTimeout(() => controller.abort(), HEALTH_TIMEOUT_MS);
    try {
      const res = await fetch("/api/health", {
        credentials: "same-origin",
        cache: "no-store",
        signal: controller.signal,
      });
      if (!res.ok) throw new Error(`health probe HTTP ${res.status}`);
      await res.json().catch(() => null);
      const recovered = outage;
      probeBackoffStep = 0;
      connectionFailed = false;
      outage = false;
      setConnection("online");
      scheduleProbe(PROBE_INTERVAL_MS);
      if (recovered) onReconnected();
    } catch {
      connectionFailed = true;
      outage = true;
      setConnection("offline");
      const delay = PROBE_BACKOFF_MS[Math.min(probeBackoffStep, PROBE_BACKOFF_MS.length - 1)];
      probeBackoffStep += 1;
      scheduleProbe(delay);
    } finally {
      window.clearTimeout(timer);
      probeInFlight = false;
    }
  }

  /* Any transport failure (fetch TypeError / abort, XHR error/abort) routes
     here: mark checking (stale if we had data) and probe for ground truth. */
  function onNetworkFailure() {
    connectionFailed = true;
    outage = true;
    if (state.connection === "online") setConnection("checking");
    else renderConnection();
    probeHealth();
  }

  async function onReconnected() {
    toast("Reconnected");
    if (recovering) return;
    recovering = true;
    try {
      await loadInfo();
      if (state.activeView === "activity") await loadLogs();
    } catch {
      /* the monitor keeps probing; the next success retries the refresh */
    } finally {
      recovering = false;
    }
  }

  function startMonitor() {
    document.addEventListener("visibilitychange", () => {
      if (!document.hidden) probeHealth();
    });
    window.addEventListener("online", () => probeHealth());
    window.addEventListener("offline", () => probeHealth());
    renderConnection();
    probeHealth();
  }

  async function api(path, options = {}) {
    const { timeoutMs = API_TIMEOUT_MS, signal: callerSignal, ...rest } = options;
    const init = { credentials: "same-origin", ...rest };
    init.headers = { ...(rest.headers || {}) };
    if (init.body && typeof init.body === "string") {
      init.headers["Content-Type"] = "application/json";
    }
    if ((init.method || "GET").toUpperCase() !== "GET") {
      init.headers["X-AegisLAN"] = "1";
    }
    const controller = new AbortController();
    const timer = window.setTimeout(() => controller.abort(), timeoutMs);
    if (callerSignal) {
      if (callerSignal.aborted) controller.abort();
      else callerSignal.addEventListener("abort", () => controller.abort(), { once: true });
    }
    init.signal = controller.signal;
    let res;
    try {
      res = await fetch(path, init);
    } catch (cause) {
      // TypeError (unreachable/DNS/CORS) or AbortError (our timeout): both
      // are transport failures, distinguishable from HTTP errors via .network.
      const err = new Error(cause?.name === "AbortError"
        ? "Request timed out — the server did not respond"
        : "Network error — the server is unreachable");
      err.network = true;
      err.cause = cause;
      onNetworkFailure();
      throw err;
    } finally {
      window.clearTimeout(timer);
    }
    const type = res.headers.get("content-type") || "";
    let data = null;
    if (type.includes("application/json")) {
      data = await res.json().catch(() => null);
    }
    if (!res.ok) {
      const err = new ApiError(res.status, data?.code || `HTTP_${res.status}`,
        data?.error || `Request failed (${res.status})`);
      if (err.status === 401) handleLocked();
      throw err;
    }
    return data;
  }

  function applyTheme() {
    document.documentElement.dataset.theme = state.theme;
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.setAttribute("content", state.theme === "dark" ? "#1D140D" : "#F6F0E4");
    const use = el.themeToggle.querySelector("use");
    if (use) use.setAttribute("href", state.theme === "dark" ? "#i-sun" : "#i-moon");
  }

  function setView(view) {
    state.view = view;
    localStorage.setItem("aegislan.view", view);
    el.viewButtons.forEach((b) => b.classList.toggle("is-active", b.dataset.viewmode === view));
    state.renderLimit = RENDER_PAGE;
    renderEntries();
  }

  function setNav(open) {
    el.shell.classList.toggle("nav-open", open);
    el.scrim.hidden = !open;
    el.menuBtn.setAttribute("aria-expanded", String(open));
  }

  function switchView(name) {
    state.activeView = name;
    el.navItems.forEach((b) => b.classList.toggle("is-active", b.dataset.view === name));
    const files = name === "files";
    el.filesToolbar.hidden = !files;
    el.content.hidden = !files;
    el.activityView.hidden = files;
    el.pageTitle.textContent = files ? (state.searching ? "Search" : "Files") : "Activity";
    if (!files) {
      loadLogs();
      startLogTimer();
    } else {
      stopLogTimer();
    }
    setNav(false);
  }

  function renderShell() {
    const info = state.info;
    if (!info) return;
    el.vaultName.textContent = info.root_name || "Vault";
    el.vaultMeta.textContent = `${info.hostname || "local"} · ${info.port || location.port || 80}`;
    el.versionLabel.textContent = `AegisLAN ${info.version || ""}`;
    el.serverMode.textContent = (info.mode || "balanced").replace("_", "-");
    el.chipMode.textContent = modeCopy[info.mode] || info.mode || "";
    el.chipMode.className = "chip" + (info.mode === "open-rw" ? " chip-warn" : "");

    const summary = info.summary || {};
    el.statFiles.textContent = summary.files != null ? summary.files.toLocaleString() : "—";
    el.statDirs.textContent = summary.dirs != null ? summary.dirs.toLocaleString() : "—";
    el.statBytes.textContent = (summary.bytes != null ? formatBytes(summary.bytes) : "—") + (summary.truncated ? " (partial count)" : "");
    // Real vault stats as text (W6): the old log10 "meter" depicted a fake
    // quota and is gone from the markup entirely (W10 audit cleanup).

    const needsPin = Boolean(info.requires_pin);
    el.lockBtn.hidden = !needsPin;
    el.lockBtn.classList.toggle("is-locked", needsPin && !info.authenticated);
    el.lockLabel.textContent = info.authenticated ? "Lock" : "Unlock";
    el.lockBtn.querySelector("use")?.setAttribute("href", info.authenticated ? "#i-lock" : "#i-unlock");
    el.activityBadge.textContent = info.authenticated || info.mode === "open-rw" ? "live" : "locked";
    el.activityBadge.classList.toggle("is-open", info.authenticated || info.mode === "open-rw");
    el.chipSecurity.innerHTML = `${icon("i-shield", "icon-xs")}<span>${info.mode === "open-rw" ? "open LAN" : "LAN only"}</span>`;
    el.chipSecurity.className = "chip " + (info.mode === "open-rw" ? "chip-warn" : "chip-secure");
    el.uploadBtn.hidden = !info.can_write;
    el.newFolderBtn.hidden = !info.can_write;
  }

  function skeleton() {
    el.fileArea.classList.remove("is-grid");
    el.fileArea.innerHTML = Array.from({ length: 6 }, () => `
      <div class="skeleton-row">
        <div class="skeleton"></div>
        <div class="skeleton-lines"><div class="skeleton"></div><div class="skeleton"></div></div>
      </div>`).join("");
    el.emptyState.hidden = true;
  }

  function crumbsFor(path, searching) {
    const parts = path === "/" ? [] : path.split("/").filter(Boolean);
    const items = [{ name: "Vault", path: "/" }];
    let acc = "";
    for (const part of parts) {
      acc += `/${part}`;
      items.push({ name: part, path: acc });
    }
    let html = "";
    items.forEach((item, index) => {
      if (index > 0) html += `<span class="crumb-sep">/</span>`;
      const isLast = index === items.length - 1 && !searching;
      html += `<button class="crumb" type="button" data-path="${esc(item.path)}" ${isLast ? 'aria-current="page"' : ""}>
        ${index === 0 ? icon("i-home", "icon-xs") : ""}<span>${esc(item.name)}</span></button>`;
    });
    if (searching) {
      html += `<span class="crumb-sep">/</span><span class="crumb crumb-static">Search: ${esc(state.query)}</span>`;
    }
    el.crumbs.innerHTML = html;
    $$(".crumb[data-path]", el.crumbs).forEach((btn) => {
      btn.addEventListener("click", () => {
        el.search.value = "";
        state.searching = false;
        state.query = "";
        navigate(btn.dataset.path);
      });
    });
  }

  /* ---- Sorting (W6) ----------------------------------------------------
     Folders always come first, regardless of direction; `dir` flips only
     the within-group order. */
  function sortedEntries() {
    const { key, dir } = state.sort;
    const byKey = (a, b) => {
      let cmp = 0;
      if (key === "size") cmp = (Number(a.size) || 0) - (Number(b.size) || 0);
      else if (key === "date") cmp = (Number(a.modified_ms) || 0) - (Number(b.modified_ms) || 0);
      else if (key === "type") cmp = String(a.kind || "file").localeCompare(String(b.kind || "file"))
        || a.name.localeCompare(b.name);
      else cmp = a.name.localeCompare(b.name);
      return cmp * dir;
    };
    return [...state.entries].sort((a, b) => {
      if (Boolean(a.is_dir) !== Boolean(b.is_dir)) return a.is_dir ? -1 : 1;
      return byKey(a, b);
    });
  }

  function saveSort() {
    localStorage.setItem("aegislan.sort", JSON.stringify(state.sort));
  }

  function updateSortUI() {
    if (el.sortSelect) el.sortSelect.value = state.sort.key;
    if (el.sortDir) {
      const label = state.sort.dir === 1 ? "Ascending — click for descending" : "Descending — click for ascending";
      el.sortDir.setAttribute("aria-label", label);
      el.sortDir.setAttribute("aria-pressed", String(state.sort.dir === -1));
      el.sortDir.title = label;
      el.sortDir.dataset.dir = String(state.sort.dir);
      el.sortDir.classList.toggle("is-desc", state.sort.dir === -1);
    }
  }

  /* ---- Selection (W6) -------------------------------------------------- */
  function setSelected(path, on, index) {
    if (on) state.selected.add(path);
    else state.selected.delete(path);
    if (index != null && index >= 0) state.lastSelectedIndex = index;
    $$(`[data-path="${CSS.escape(path)}"]`, el.fileArea).forEach((node) => {
      if (!node.classList.contains("file-row") && !node.classList.contains("file-card")) return;
      node.classList.toggle("is-selected", on);
      const box = $(".entry-check", node);
      if (box) box.checked = on;
    });
    renderSelectionBar();
  }

  function clearSelection() {
    state.selected.clear();
    state.lastSelectedIndex = -1;
    $$(".file-row.is-selected, .file-card.is-selected", el.fileArea)
      .forEach((node) => node.classList.remove("is-selected"));
    $$(".entry-check", el.fileArea).forEach((box) => { box.checked = false; });
    renderSelectionBar();
  }

  function renderSelectionBar() {
    const count = state.selected.size;
    if (!el.selectionBar) {
      if (!count) return;
      const bar = document.createElement("div");
      bar.className = "selection-bar";
      bar.setAttribute("role", "toolbar");
      bar.setAttribute("aria-label", "Selection actions");
      bar.innerHTML = `<span class="selection-count"></span>
        <button class="btn" type="button" data-sel="download">${icon("i-download", "icon-sm")} Download</button>
        <button class="btn btn-danger" type="button" data-sel="delete">${icon("i-trash", "icon-sm")} Delete</button>
        <button class="btn" type="button" data-sel="clear">Clear</button>`;
      el.filesToolbar.after(bar);
      el.selectionBar = bar;
      $("[data-sel='download']", bar).addEventListener("click", downloadSelected);
      $("[data-sel='delete']", bar).addEventListener("click", openDeleteSelected);
      $("[data-sel='clear']", bar).addEventListener("click", clearSelection);
    }
    el.selectionBar.hidden = count === 0;
    if (count > 0) {
      $(".selection-count", el.selectionBar).textContent = `${count} selected`;
      const del = $("[data-sel='delete']", el.selectionBar);
      if (del) del.hidden = !state.info?.can_write;
    }
  }

  function downloadSelected() {
    // Sequential anchor downloads (small stagger so the browser does not
    // swallow rapid successive downloads). Folders are skipped.
    const files = sortedEntries().filter((e) => state.selected.has(e.path) && !e.is_dir);
    if (!files.length) { toast("No files in the selection", "info"); return; }
    files.forEach((entry, i) => {
      window.setTimeout(() => download(entry.path), i * 350);
    });
    toast(`Downloading ${files.length} ${files.length === 1 ? "file" : "files"}`);
  }

  function openDeleteSelected() {
    if (!state.info?.can_write) { toast("Writes are disabled", "error"); return; }
    const targets = sortedEntries().filter((e) => state.selected.has(e.path));
    if (!targets.length) return;
    const backdrop = modal({
      title: `Delete ${targets.length} ${targets.length === 1 ? "item" : "items"}?`,
      body: `<p class="confirm-copy">The selected items will be permanently removed${targets.some((e) => e.is_dir) ? ", including everything inside any selected folders" : ""}. This cannot be undone.</p>`,
      actions: `<button class="btn" type="button" data-close>Cancel</button>
        <button class="btn btn-danger" type="button" id="confirmDeleteSelected">Delete</button>`,
    });
    $("#confirmDeleteSelected", backdrop).addEventListener("click", async () => {
      closeModal();
      let failed = 0;
      for (const entry of targets) {
        try {
          await api(`/api/entry?path=${encodeURIComponent(entry.path)}&confirm=1`, { method: "DELETE" });
        } catch { failed += 1; }
      }
      clearSelection();
      if (failed) toast(`${failed} item${failed === 1 ? "" : "s"} could not be deleted`, "error");
      else toast("Deleted");
      await refresh();
    });
  }

  /* ---- Context menu (W6) ----------------------------------------------- */
  function contextMenuEl() {
    if (el.contextMenu && document.contains(el.contextMenu)) return el.contextMenu;
    let menu = $("#contextMenu");
    if (!menu) {
      menu = document.createElement("div");
      menu.id = "contextMenu";
      menu.className = "context-menu";
      menu.setAttribute("role", "menu");
      menu.setAttribute("aria-label", "File actions");
      menu.hidden = true;
      document.body.appendChild(menu);
    }
    el.contextMenu = menu;
    return menu;
  }

  function closeContextMenu() {
    const menu = el.contextMenu;
    if (menu) menu.hidden = true;
  }

  function openContextMenu(entry, x, y) {
    const menu = contextMenuEl();
    const canWrite = Boolean(state.info?.can_write);
    const items = [
      { act: "open", label: entry.is_dir ? "Open" : "Preview" },
      ...(entry.is_dir ? [] : [{ act: "download", label: "Download" }]),
      ...(canWrite ? [{ act: "rename", label: "Rename" }] : []),
      ...(canWrite ? [{ act: "delete", label: "Delete", danger: true }] : []),
    ];
    menu.innerHTML = items.map((item) => `<button class="context-menu-item${item.danger ? " danger" : ""}" type="button" role="menuitem" data-menu-act="${item.act}">${esc(item.label)}</button>`).join("");
    menu.hidden = false;
    // Menus take focus on open so keyboard users land on the first item.
    menu.querySelector("[data-menu-act]")?.focus();
    // Position at the cursor, clamped to the viewport.
    const rect = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(4, Math.min(x, window.innerWidth - rect.width - 8))}px`;
    menu.style.top = `${Math.max(4, Math.min(y, window.innerHeight - rect.height - 8))}px`;
    $$("[data-menu-act]", menu).forEach((btn) => {
      btn.addEventListener("click", () => {
        closeContextMenu();
        if (btn.dataset.menuAct === "open") openEntry(entry.path, entry.is_dir);
        else if (btn.dataset.menuAct === "download") download(entry.path);
        else if (btn.dataset.menuAct === "rename") openRename(entry.path);
        else if (btn.dataset.menuAct === "delete") openDelete(entry.path);
      });
    });
  }

  /* Shelf folder cover: a fan of three flat plates on a ledge, centre
     plate carrying the folder glyph. The list/search APIs return only the
     current folder's entries, so a folder's child thumbnails are NOT
     fetched (that would be one request per folder); the fan is built from
     the folder entry itself. Real thumbnails appear where the API already
     provides them: image entries in grid view use /api/file directly. */
  function folderCover() {
    return `<span class="cover-fan" aria-hidden="true"><span class="fan"><i class="fv"></i><i class="fv">${icon(icons.folder)}</i><i class="fv"></i></span><span class="ledge"></span></span>`;
  }

  function entryRow(entry, index) {
    const kind = entry.kind || "file";
    const meta = entry.is_dir
      ? `<span>Folder</span><span class="dot">·</span><span>${relativeTime(entry.modified_ms)}</span>`
      : `<span>${relativeTime(entry.modified_ms)}</span>${state.searching ? `<span class="dot">·</span><span>${esc(parentPath(entry.path))}</span>` : ""}`;
    // Download is a READ: always rendered for files. Rename/Delete are
    // writes and stay gated on can_write (W1 fix).
    const downloadBtn = entry.is_dir ? "" : `<button class="icon-btn" type="button" data-act="download" data-path="${esc(entry.path)}" title="Download" aria-label="Download ${esc(entry.name)}">${icon("i-download", "icon-sm")}</button>`;
    const writeBtns = state.info?.can_write ? `
        <button class="icon-btn" type="button" data-act="rename" data-path="${esc(entry.path)}" title="Rename" aria-label="Rename ${esc(entry.name)}">${icon("i-edit", "icon-sm")}</button>
        <button class="icon-btn danger" type="button" data-act="delete" data-path="${esc(entry.path)}" title="Delete" aria-label="Delete ${esc(entry.name)}">${icon("i-trash", "icon-sm")}</button>` : "";
    const checked = state.selected.has(entry.path);
    return `<div class="file-row${checked ? " is-selected" : ""}" role="button" tabindex="0" data-path="${esc(entry.path)}" data-dir="${entry.is_dir}" data-kind="${esc(kind)}" data-index="${index}">
      <input class="entry-check" type="checkbox" data-path="${esc(entry.path)}" ${checked ? "checked" : ""} aria-label="Select ${esc(entry.name)}">
      ${entry.is_dir ? folderCover() : `<span class="file-icon kind-${esc(kind)}">${icon(icons[kind] || "i-file")}</span>`}
      <span class="file-main">
        <span class="file-name" title="${esc(entry.name)}">${esc(entry.name)}</span>
        <span class="file-meta">${meta}</span>
      </span>
      ${entry.is_dir ? `<span class="file-size"></span>` : `<span class="file-size">${formatBytes(entry.size)}</span>`}
      <div class="row-actions">${downloadBtn}${writeBtns}</div>
      <span class="row-chevron">${entry.is_dir ? icon("i-chevron-right", "icon-sm") : ""}</span>
    </div>`;
  }

  function entryCard(entry, index) {
    const kind = entry.kind || "file";
    // No server thumbnail endpoint exists: /api/file serves the full image.
    // loading="lazy" + async decoding keep the grid from blocking on them.
    const thumb = entry.is_dir
      ? folderCover()
      : kind === "image"
      ? `<img loading="lazy" src="/api/file?path=${encodeURIComponent(entry.path)}" alt="" decoding="async">`
      : `<span class="file-icon kind-${esc(kind)}">${icon(icons[kind] || "i-file")}</span>`;
    const downloadBtn = entry.is_dir ? "" : `<button class="icon-btn" type="button" data-act="download" data-path="${esc(entry.path)}" title="Download" aria-label="Download ${esc(entry.name)}">${icon("i-download", "icon-sm")}</button>`;
    const writeBtns = state.info?.can_write ? `
        <button class="icon-btn" type="button" data-act="rename" data-path="${esc(entry.path)}" title="Rename" aria-label="Rename ${esc(entry.name)}">${icon("i-edit", "icon-sm")}</button>
        <button class="icon-btn danger" type="button" data-act="delete" data-path="${esc(entry.path)}" title="Delete" aria-label="Delete ${esc(entry.name)}">${icon("i-trash", "icon-sm")}</button>` : "";
    const actions = (downloadBtn || writeBtns) ? `<div class="card-actions">${downloadBtn}${writeBtns}</div>` : "";
    const checked = state.selected.has(entry.path);
    return `<div class="file-card${checked ? " is-selected" : ""}" role="button" tabindex="0" data-path="${esc(entry.path)}" data-dir="${entry.is_dir}" data-kind="${esc(kind)}" data-index="${index}">
      <input class="entry-check" type="checkbox" data-path="${esc(entry.path)}" ${checked ? "checked" : ""} aria-label="Select ${esc(entry.name)}">
      <span class="thumb">${thumb}</span>
      ${actions}
      <span class="card-body">
        <span class="file-name" title="${esc(entry.name)}">${esc(entry.name)}</span>
        <span class="file-meta"><span>${entry.is_dir ? "Folder" : formatBytes(entry.size)}</span><span class="dot">·</span><span>${relativeTime(entry.modified_ms)}</span></span>
      </span>
    </div>`;
  }

  function entryNodes() {
    return $$(".file-row, .file-card", el.fileArea);
  }

  function focusEntryAt(index) {
    let nodes = entryNodes();
    // Keyboard target beyond the rendered window: expand the window a page
    // at a time until the target exists, then focus it.
    while (nodes.length > 0 && index >= nodes.length && state.entries.length > nodes.length) {
      state.renderLimit += RENDER_PAGE;
      renderEntries();
      nodes = entryNodes();
    }
    if (!nodes.length) return;
    const clamped = Math.max(0, Math.min(index, nodes.length - 1));
    nodes[clamped].focus();
  }

  function focusedEntry() {
    const node = document.activeElement?.closest?.(".file-row, .file-card");
    if (!node || !el.fileArea.contains(node)) return null;
    return state.entries.find((e) => e.path === node.dataset.path) || null;
  }

  function renderEntries() {
    const entries = sortedEntries();
    // Drop selections that no longer exist in this listing.
    const visible = new Set(state.entries.map((e) => e.path));
    state.selected.forEach((p) => { if (!visible.has(p)) state.selected.delete(p); });
    const showEmpty = entries.length === 0;
    el.fileArea.classList.toggle("is-grid", state.view === "grid");
    // DOM windowing only: sorting/selection above operate on the full set.
    const windowEntries = entries.slice(0, state.renderLimit);
    el.fileArea.innerHTML = windowEntries.map((e, i) => state.view === "grid" ? entryCard(e, i) : entryRow(e, i)).join("");
    if (entries.length > windowEntries.length) {
      const remaining = entries.length - windowEntries.length;
      const more = document.createElement("button");
      more.type = "button";
      more.className = "btn show-more";
      more.textContent = `Show more (${remaining} remaining)`;
      more.addEventListener("click", () => {
        const firstNew = windowEntries.length;
        state.renderLimit += RENDER_PAGE;
        renderEntries();
        // Keep focus usable: the next Show-more if there is one, else the
        // first newly revealed entry.
        const next = $(".show-more", el.fileArea);
        if (next) next.focus();
        else focusEntryAt(firstNew);
      });
      el.fileArea.appendChild(more);
    }
    el.emptyState.hidden = !showEmpty;
    el.fileArea.hidden = showEmpty;
    if (showEmpty) {
      if (state.searching) {
        el.emptyTitle.textContent = "No matches";
        el.emptyText.textContent = `Nothing in this vault matches “${state.query}”.`;
        el.emptyUpload.hidden = true;
      } else {
        el.emptyTitle.textContent = "This folder is empty";
        el.emptyText.textContent = "Upload something, or drop files anywhere on this page.";
        el.emptyUpload.hidden = !state.info?.can_write;
      }
    }
    el.chipItems.textContent = `${entries.length} ${entries.length === 1 ? "item" : "items"}`;
    el.folderCount.textContent = state.searching ? `${entries.length} results` : `${entries.length} items`;
    el.folderName.textContent = state.searching ? `Search results` : (state.path === "/" ? "All files" : baseName(state.path));
    entryNodes().forEach((node) => {
      const path = node.dataset.path;
      const isDir = node.dataset.dir === "true";
      const index = Number(node.dataset.index);
      let suppressClickUntil = 0;
      // Click behaviour (W6 decision): folders navigate on single click
      // (unchanged). Files: single click only focuses/selects the row,
      // double click previews. Ctrl/Cmd+click toggles selection without
      // opening; Shift+click range-selects in the current (sorted) order.
      node.addEventListener("click", (event) => {
        if (event.target.closest("[data-act]") || event.target.closest(".entry-check")) return;
        if (Date.now() < suppressClickUntil) return; // long-press just fired
        if (event.ctrlKey || event.metaKey) {
          event.preventDefault();
          setSelected(path, !state.selected.has(path), index);
          node.focus();
          return;
        }
        if (event.shiftKey && state.lastSelectedIndex >= 0) {
          event.preventDefault();
          const [lo, hi] = [Math.min(state.lastSelectedIndex, index), Math.max(state.lastSelectedIndex, index)];
          entries.slice(lo, hi + 1).forEach((e) => setSelected(e.path, true));
          node.focus();
          return;
        }
        clearSelection();
        if (isDir) openEntry(path, true);
        else node.focus();
      });
      node.addEventListener("dblclick", (event) => {
        if (event.target.closest("[data-act]") || event.target.closest(".entry-check")) return;
        if (!isDir) openEntry(path, false);
      });
      node.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          if (event.target !== node) return; // let inner controls keep their keys
          event.preventDefault();
          openEntry(path, isDir);
        }
      });
      node.addEventListener("contextmenu", (event) => {
        event.preventDefault();
        const entry = state.entries.find((e) => e.path === path);
        if (entry) openContextMenu(entry, event.clientX, event.clientY);
      });
      // Long-press (>=500ms, no move) opens the context menu on touch.
      let pressTimer = null;
      let pressX = 0;
      let pressY = 0;
      node.addEventListener("pointerdown", (event) => {
        if (event.pointerType !== "touch") return;
        pressX = event.clientX;
        pressY = event.clientY;
        pressTimer = window.setTimeout(() => {
          pressTimer = null;
          suppressClickUntil = Date.now() + 600;
          const entry = state.entries.find((e) => e.path === path);
          if (entry) openContextMenu(entry, pressX, pressY);
        }, 500);
      });
      node.addEventListener("pointermove", (event) => {
        if (pressTimer && (Math.abs(event.clientX - pressX) > 10 || Math.abs(event.clientY - pressY) > 10)) {
          window.clearTimeout(pressTimer);
          pressTimer = null;
        }
      });
      const cancelPress = () => {
        if (pressTimer) { window.clearTimeout(pressTimer); pressTimer = null; }
      };
      node.addEventListener("pointerup", cancelPress);
      node.addEventListener("pointercancel", cancelPress);
    });
    $$(".entry-check", el.fileArea).forEach((box) => {
      box.addEventListener("click", (event) => event.stopPropagation());
      box.addEventListener("change", () => {
        const node = box.closest(".file-row, .file-card");
        setSelected(box.dataset.path, box.checked, node ? Number(node.dataset.index) : -1);
      });
    });
    $$("[data-act]", el.fileArea).forEach((btn) => {
      btn.addEventListener("click", (event) => {
        event.stopPropagation();
        const path = btn.dataset.path;
        if (btn.dataset.act === "download") download(path);
        else if (btn.dataset.act === "rename") openRename(path);
        else if (btn.dataset.act === "delete") openDelete(path);
      });
    });
    renderSelectionBar();
    updateStaleUI();
  }

  function openEntry(path, isDir) {
    if (isDir) {
      el.search.value = "";
      state.searching = false;
      state.query = "";
      navigate(path);
      return;
    }
    const entry = state.entries.find((e) => e.path === path);
    if (entry) openPreview(entry);
  }

  async function navigate(path) {
    const seq = ++listSeq;
    state.path = path || "/";
    state.searching = false;
    state.query = "";
    state.pathBeforeSearch = null;
    state.renderLimit = RENDER_PAGE;
    clearSelection();
    el.search.value = "";
    el.pageTitle.textContent = "Files";
    crumbsFor(state.path, false);
    skeleton();
    try {
      const data = await api(`/api/list?path=${encodeURIComponent(state.path)}`);
      if (seq !== listSeq) return; // a newer navigation/search superseded us
      state.entries = data.entries || [];
      renderEntries();
      const folderLabel = state.path === "/" ? (state.info?.root_name || "Vault") : baseName(state.path);
      announce(`Folder ${folderLabel}, ${state.entries.length} ${state.entries.length === 1 ? "item" : "items"}`);
    } catch (err) {
      if (seq !== listSeq) return;
      if (isNetworkError(err)) {
        // Transport failure: KEEP the last known listing (flagged stale by
        // the monitor + banner). Never render the misleading empty-folder
        // state for a folder we simply could not reach.
        if (state.entries.length) renderEntries();
        else showUnreachableEmpty();
        updateStaleUI();
        return;
      }
      if (err.status !== 401) toast(err.message, "error");
      state.entries = [];
      renderEntries();
    }
  }

  async function loadInfo() {
    const info = await api("/api/info");
    state.info = info;
    renderShell();
    if (!info.authenticated && info.read_requires_auth) {
      showLockedState();
      openAuth();
    } else {
      await navigate(state.path);
    }
  }

  function showLockedState() {
    state.entries = [];
    el.fileArea.innerHTML = "";
    el.fileArea.hidden = true;
    el.emptyState.hidden = false;
    el.emptyTitle.textContent = "Vault locked";
    el.emptyText.textContent = "Enter the pairing PIN shown on the server to browse this vault.";
    el.emptyUpload.hidden = true;
    el.chipItems.textContent = "locked";
    el.folderName.textContent = "Protected vault";
    el.folderCount.textContent = "";
    el.crumbs.innerHTML = `<span class="crumb crumb-static">${icon("i-lock", "icon-xs")}<span>Locked</span></span>`;
  }

  function handleLocked() {
    if (!state.info) return;
    state.info.authenticated = false;
    state.info.can_write = false;
    renderShell();
    if (state.info.read_requires_auth) showLockedState();
    else renderEntries(); // write-gated buttons must disappear immediately
  }

  async function search(query) {
    const seq = ++listSeq;
    // Remember the folder we came from so clearing the search (or Esc)
    // restores it instead of losing it (W6 fix). state.path itself is left
    // untouched while searching.
    if (!state.searching) state.pathBeforeSearch = state.path;
    const previousEntries = state.entries;
    state.query = query;
    state.searching = true;
    state.renderLimit = RENDER_PAGE;
    clearSelection();
    el.pageTitle.textContent = "Search";
    crumbsFor(state.path, true);
    skeleton();
    try {
      const data = await api(`/api/search?q=${encodeURIComponent(query)}`);
      if (seq !== listSeq) return; // stale result — a newer request owns the UI
      state.entries = data.results || [];
      renderEntries();
      el.folderName.textContent = "Search results";
      el.folderCount.textContent = `${data.count || 0} matches${data.truncated ? " (truncated)" : ""}`;
    } catch (err) {
      if (seq !== listSeq) return;
      if (isNetworkError(err)) {
        // Restore the previous listing (flagged stale) — never a stuck skeleton.
        state.entries = previousEntries;
        if (state.entries.length) renderEntries();
        else showUnreachableEmpty();
        updateStaleUI();
        return;
      }
      if (err.status !== 401) toast(err.message, "error");
      // Restore the previous entries so the skeleton never sticks.
      state.entries = previousEntries;
      renderEntries();
    }
  }

  function clearSearch() {
    const target = state.pathBeforeSearch || state.path || "/";
    state.pathBeforeSearch = null;
    state.searching = false;
    state.query = "";
    el.search.value = "";
    navigate(target);
  }

  function download(path) {
    const a = document.createElement("a");
    a.href = `/api/file?path=${encodeURIComponent(path)}&download=1`;
    a.rel = "noopener";
    a.download = baseName(path);
    document.body.appendChild(a);
    a.click();
    a.remove();
  }

  /* Modal focus management (W9): trap Tab inside the open dialog and
     return focus to the element that invoked it on close. Esc-to-close is
     handled by the global keydown in bind() (verified: it runs before the
     typing guard and closes el.modalRoot's child). */
  let modalReturnFocus = null;

  function modalFocusable(backdrop) {
    return $$("a[href], button:not([disabled]), input:not([disabled]), textarea:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex='-1'])", backdrop)
      .filter((node) => node.getClientRects().length > 0);
  }

  function modal({ title, subtitle = "", body = "", actions = "", wide = false, preview = false, onMount }) {
    // Capture the invoker before closeModal() can restore/move focus.
    const invoker = document.activeElement;
    closeModal();
    modalReturnFocus = invoker && invoker !== document.body && !el.modalRoot.contains(invoker)
      ? invoker : null;
    const backdrop = document.createElement("div");
    backdrop.className = "modal-backdrop";
    backdrop.innerHTML = `<div class="modal${wide ? " is-wide" : ""}${preview ? " is-preview" : ""}" role="dialog" aria-modal="true" aria-label="${esc(title)}" tabindex="-1">
      <div class="modal-head">
        <div class="modal-title-wrap">
          <h2 class="modal-title">${esc(title)}</h2>
          ${subtitle ? `<p class="modal-sub">${esc(subtitle)}</p>` : ""}
        </div>
        <button class="icon-btn modal-close" type="button" data-close aria-label="Close">${icon("i-close", "icon-sm")}</button>
      </div>
      <div class="modal-body">${body}</div>
      ${actions ? `<div class="modal-actions">${actions}</div>` : ""}
    </div>`;
    el.modalRoot.appendChild(backdrop);
    backdrop.addEventListener("mousedown", (event) => {
      if (event.target === backdrop) closeModal();
    });
    backdrop.addEventListener("keydown", (event) => {
      if (event.key !== "Tab") return;
      const focusables = modalFocusable(backdrop);
      const dialog = $(".modal", backdrop);
      if (!focusables.length) { event.preventDefault(); dialog?.focus(); return; }
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      if (!backdrop.contains(document.activeElement)) {
        event.preventDefault();
        first.focus();
      } else if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    });
    $$("[data-close]", backdrop).forEach((b) => b.addEventListener("click", closeModal));
    if (onMount) onMount(backdrop);
    const focusable = backdrop.querySelector("input, button:not([data-close]), textarea");
    if (focusable) focusable.focus();
    else $(".modal", backdrop)?.focus();
    return backdrop;
  }

  function closeModal() {
    el.modalRoot.innerHTML = "";
    if (modalReturnFocus) {
      const target = modalReturnFocus;
      modalReturnFocus = null;
      if (document.contains(target) && typeof target.focus === "function") target.focus();
    }
  }

  function openAuth() {
    const backdrop = modal({
      title: "Unlock AegisLAN",
      subtitle: "Enter the pairing PIN displayed in the server terminal.",
      body: `<div class="auth-hero">
          <span class="auth-icon">${icon("i-shield-check")}</span>
          <strong>Private vault access</strong>
          <span>Writes are rate-limited after repeated attempts.</span>
        </div>
        <form id="authForm" novalidate>
          <div class="field pin-field">
            <label for="pinInput">Pairing PIN</label>
            <input id="pinInput" name="pin" type="password" inputmode="numeric" autocomplete="one-time-code" maxlength="32" placeholder="••••••" required>
          </div>
          <div class="pin-error" id="pinError"></div>
          <button class="btn btn-primary btn-block" id="pinSubmit" type="submit">Unlock vault</button>
        </form>`,
    });
    const form = $("#authForm", backdrop);
    const input = $("#pinInput", backdrop);
    const error = $("#pinError", backdrop);
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const pin = input.value.trim();
      if (!pin) { error.textContent = "Enter the PIN shown on the server."; return; }
      const submit = $("#pinSubmit", backdrop);
      submit.disabled = true;
      submit.textContent = "Checking…";
      try {
        await api("/api/auth", { method: "POST", body: JSON.stringify({ pin }) });
        closeModal();
        toast("Vault unlocked");
        state.path = "/";
        await loadInfo();
      } catch (err) {
        error.textContent = err.message;
        input.select();
      } finally {
        submit.disabled = false;
        submit.textContent = "Unlock vault";
      }
    });
  }

  function openNewFolder() {
    const backdrop = modal({
      title: "New folder",
      subtitle: `Created inside ${state.path}`,
      body: `<form id="mkdirForm">
        <div class="field"><label for="folderInput">Folder name</label>
          <input id="folderInput" maxlength="128" placeholder="Design references" autocomplete="off" required>
          <span class="hint">Names cannot contain slashes or control characters.</span>
        </div>
        <button class="btn btn-primary" type="submit" class="btn-block">Create folder</button>
      </form>`,
    });
    $("#mkdirForm", backdrop).addEventListener("submit", async (event) => {
      event.preventDefault();
      const name = $("#folderInput", backdrop).value.trim();
      if (!name) return;
      try {
        await api("/api/mkdir", { method: "POST", body: JSON.stringify({ path: state.path, name }) });
        closeModal();
        toast("Folder created");
        await refresh();
      } catch (err) {
        toast(err.message, "error");
      }
    });
  }

  function openRename(path) {
    const name = baseName(path);
    const backdrop = modal({
      title: "Rename",
      subtitle: path,
      body: `<form id="renameForm">
        <div class="field"><label for="renameInput">New name</label>
          <input id="renameInput" maxlength="128" value="${esc(name)}" autocomplete="off" required>
        </div>
        <button class="btn btn-primary" type="submit" class="btn-block">Save name</button>
      </form>`,
    });
    const input = $("#renameInput", backdrop);
    input.focus();
    input.select();
    $("#renameForm", backdrop).addEventListener("submit", async (event) => {
      event.preventDefault();
      const next = input.value.trim();
      if (!next || next === name) { closeModal(); return; }
      try {
        await api("/api/rename", { method: "POST", body: JSON.stringify({ path, name: next }) });
        closeModal();
        toast("Renamed");
        await refresh();
      } catch (err) {
        toast(err.message, "error");
      }
    });
  }

  function openDelete(path) {
    const name = baseName(path);
    const isDir = state.entries.find((e) => e.path === path)?.is_dir;
    const backdrop = modal({
      title: isDir ? "Delete folder?" : "Delete file?",
      subtitle: path,
      body: `<p class="confirm-copy">
          <strong>${esc(name)}</strong> will be permanently removed${isDir ? " with everything inside it" : ""}. This cannot be undone.
        </p>`,
      actions: `<button class="btn" type="button" data-close>Cancel</button>
        <button class="btn btn-danger" type="button" id="confirmDelete">Delete</button>`,
    });
    $("#confirmDelete", backdrop).addEventListener("click", async () => {
      try {
        await api(`/api/entry?path=${encodeURIComponent(path)}&confirm=1`, { method: "DELETE" });
        closeModal();
        toast("Deleted");
        await refresh();
      } catch (err) {
        toast(err.message, "error");
      }
    });
  }

  function openPreview(entry) {
    const src = `/api/file?path=${encodeURIComponent(entry.path)}`;
    let body = "";
    if (entry.kind === "image") {
      body = `<div class="preview-media"><img src="${src}" alt="${esc(entry.name)}"></div>`;
    } else if (entry.kind === "video") {
      body = `<div class="preview-media"><video src="${src}" controls playsinline preload="metadata"></video></div>`;
    } else if (entry.kind === "audio") {
      body = `<div class="preview-media"><audio src="${src}" controls preload="metadata"></audio></div>`;
    } else if (entry.kind === "pdf") {
      body = `<div class="preview-media"><iframe src="${src}" title="${esc(entry.name)}"></iframe></div>`;
    } else if (entry.kind === "text" || entry.kind === "code") {
      body = `<pre class="preview-text" id="previewText">Loading preview…</pre>`;
    } else {
      body = `<div class="preview-fallback">
          <span class="file-icon kind-${esc(entry.kind || "file")}">${icon(icons[entry.kind] || "i-file")}</span>
          <strong>No inline preview</strong>
          <span>${esc(entry.mime || "Unknown type")} · ${formatBytes(entry.size)}</span>
        </div>`;
    }
    const backdrop = modal({
      title: entry.name,
      subtitle: `${formatBytes(entry.size)} · ${new Date(entry.modified_ms).toLocaleString()}`,
      body,
      preview: true,
      actions: `<button class="btn" type="button" data-close>Close</button>
        <button class="btn btn-primary" type="button" id="previewDownload">${icon("i-download", "icon-sm")} Download</button>`,
    });
    $("#previewDownload", backdrop)?.addEventListener("click", () => download(entry.path));
    if (entry.kind === "text" || entry.kind === "code") {
      api(`/api/preview?path=${encodeURIComponent(entry.path)}`)
        .then((data) => {
          const pre = $("#previewText", backdrop);
          if (!pre) return;
          pre.textContent = data.text || "";
          if (data.truncated) {
            const note = document.createElement("div");
            note.className = "hint preview-note";
            note.textContent = "Preview truncated to the first 512 KB.";
            pre.after(note);
          }
        })
        .catch((err) => {
          const pre = $("#previewText", backdrop);
          if (pre) pre.textContent = err.message;
        });
    }
  }

  function openQr() {
    const url = location.origin;
    modal({
      title: "Scan to connect",
      subtitle: "Open this vault on another device on the same network.",
      body: `<div class="qr-modal">
          <img src="/api/qr.svg" alt="QR code linking to ${esc(url)}" width="220" height="220">
          <div class="qr-url"><span>${esc(url)}</span><button class="icon-btn icon-btn-xs" type="button" id="copyUrl" title="Copy" aria-label="Copy URL">${icon("i-copy", "icon-xs")}</button></div>
          <p class="qr-note">When this session is unlocked, the QR is a one-time pairing code: scanning it with the AegisLAN app signs that device in automatically. Before unlock it contains just the server's address, and the app will ask for the PIN. Pairing codes expire after 5 minutes — reopen this dialog for a fresh one.</p>
        </div>`,
    });
    $("#copyUrl", el.modalRoot)?.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(url);
        toast("Address copied");
      } catch {
        toast("Copy unavailable in this browser", "error");
      }
    });
  }

  function openServerInfo() {
    const info = state.info;
    if (!info) return;
    const urls = (info.urls || []).map((u) => `<div class="qr-url mt-6"><span>${esc(u)}</span></div>`).join("");
    const uptime = Number(info.uptime_sec || 0);
    const uptimeText = uptime > 3600 ? `${Math.floor(uptime / 3600)}h ${Math.floor((uptime % 3600) / 60)}m` : `${Math.floor(uptime / 60)}m ${uptime % 60}s`;
    modal({
      title: "Server details",
      subtitle: info.hostname,
      body: `<div class="field"><label>Mode</label><div>${esc(modeCopy[info.mode] || info.mode)}</div></div>
        <div class="field"><label>Addresses</label>${urls || "<div>—</div>"}</div>
        <div class="field"><label>Uptime</label><div>${esc(uptimeText)}</div></div>
        <div class="field"><label>Upload limit</label><div>${formatBytes(info.upload_limit)} per file</div></div>
        <div class="field"><label>Version</label><div>AegisLAN ${esc(info.version)}</div></div>`,
    });
  }

  async function refresh() {
    await loadInfo();
  }

  function addUpload(file) {
    const item = document.createElement("div");
    item.className = "upload-item";
    item.innerHTML = `<div class="upload-top">${icon("i-upload", "icon-sm")}
        <span class="upload-name">${esc(file.name)}</span>
        <span class="upload-state">queued</span></div>
      <div class="upload-bar"><progress max="100" value="0"></progress></div>`;
    el.uploadTray.appendChild(item);
    el.uploadTray.hidden = false;
    return item;
  }

  function uploadFile(file, dir) {
    return new Promise((resolve) => {
      const item = addUpload(file);
      const bar = $(".upload-bar progress", item);
      const label = $(".upload-state", item);
      const xhr = new XMLHttpRequest();
      xhr.open("PUT", `/api/file?path=${encodeURIComponent(dir)}&name=${encodeURIComponent(file.name)}`);
      xhr.setRequestHeader("X-AegisLAN", "1");
      xhr.setRequestHeader("Content-Type", "application/octet-stream");
      xhr.upload.addEventListener("progress", (event) => {
        if (!event.lengthComputable) return;
        const pct = Math.round((event.loaded / event.total) * 100);
        bar.value = pct;
        label.textContent = `${pct}%`;
      });
      xhr.addEventListener("load", () => {
        if (xhr.status >= 200 && xhr.status < 300) {
          item.classList.add("is-done");
          bar.value = 100;
          label.textContent = "stored";
          window.setTimeout(() => item.remove(), 2600);
          resolve(true);
        } else {
          let message = `Upload failed (${xhr.status})`;
          try {
            const data = JSON.parse(xhr.responseText);
            if (data?.error) message = data.error;
          } catch { /* ignore */ }
          item.classList.add("is-error");
          label.textContent = "failed";
          toast(`${file.name}: ${message}`, "error");
          if (xhr.status === 401) handleLocked();
          resolve(false);
        }
      });
      xhr.addEventListener("error", () => {
        item.classList.add("is-error");
        label.textContent = "failed";
        toast(`${file.name}: network error`, "error");
        onNetworkFailure();
        resolve(false);
      });
      xhr.addEventListener("abort", () => {
        item.classList.add("is-error");
        label.textContent = "failed";
        toast(`${file.name}: upload aborted`, "error");
        onNetworkFailure();
        resolve(false);
      });
      xhr.send(file);
    });
  }

  async function uploadFiles(files, dir = state.path) {
    if (!state.info?.can_write) {
      toast("Writes are disabled on this server", "error");
      return;
    }
    const list = Array.from(files || []);
    if (!list.length) return;
    state.uploading += list.length;
    for (const file of list) {
      if (file.size > Number(state.info.upload_limit || Infinity)) {
        toast(`${file.name} exceeds the ${formatBytes(state.info.upload_limit)} limit`, "error");
        continue;
      }
      await uploadFile(file, dir);
    }
    state.uploading = Math.max(0, state.uploading - list.length);
    if (state.uploading === 0) {
      window.setTimeout(() => { el.uploadTray.hidden = true; }, 2800);
    }
    await loadInfo();
  }

  function startLogTimer() {
    stopLogTimer();
    state.logTimer = window.setInterval(() => {
      if (state.activeView === "activity") loadLogs();
    }, 5000);
  }

  function stopLogTimer() {
    if (state.logTimer) window.clearInterval(state.logTimer);
    state.logTimer = null;
  }

  async function loadLogs() {
    try {
      const data = await api("/api/logs?limit=100");
      const entries = data.entries || [];
      el.activityState.textContent = "live";
      if (!entries.length) {
        el.logTable.innerHTML = `<div class="log-empty">No activity recorded yet.</div>`;
        return;
      }
      el.logTable.innerHTML = entries.map((entry) => {
        const level = String(entry.level || "info").toLowerCase();
        const status = Number(entry.status) || 0;
        return `<div class="log-row">
          <span class="log-time">${esc((entry.ts || "").replace("T", " ").slice(0, 19))}</span>
          <span class="log-level level-${esc(level)}">${esc(level)}</span>
          <span class="log-main">
            <span class="log-method">${esc(entry.method || entry.category || "")}</span>
            <span class="log-status status-${String(status).slice(0, 1)}">${status || ""}</span>
            <span class="log-path" title="${esc(entry.path)}">${esc(entry.path)}</span>
            <span class="log-detail" title="${esc(entry.detail)}">${esc(entry.detail)}</span>
          </span>
          <span class="log-ip">${esc(entry.ip || "")}</span>
        </div>`;
      }).join("");
    } catch (err) {
      if (isNetworkError(err)) {
        // Keep the logs already on screen; the banner/monitor own the story.
        el.activityState.textContent = "offline";
        return;
      }
      el.activityState.textContent = "locked";
      if (err.status === 401) {
        el.logTable.innerHTML = `<div class="log-empty">Unlock the vault to view the activity log.<br><br>
          <button class="btn btn-primary" type="button" id="logUnlock">Unlock</button></div>`;
        $("#logUnlock", el.logTable)?.addEventListener("click", openAuth);
      } else {
        el.logTable.innerHTML = `<div class="log-empty">${esc(err.message)}</div>`;
      }
    }
  }

  function bind() {
    el.brandHome.addEventListener("click", (event) => {
      event.preventDefault();
      state.path = "/";
      switchView("files");
      navigate("/");
    });
    el.menuBtn.addEventListener("click", () => setNav(!el.shell.classList.contains("nav-open")));
    el.scrim.addEventListener("click", () => setNav(false));
    el.navItems.forEach((btn) => btn.addEventListener("click", () => switchView(btn.dataset.view)));
    el.themeToggle.addEventListener("click", () => {
      state.theme = state.theme === "dark" ? "light" : "dark";
      localStorage.setItem("aegislan.theme", state.theme);
      applyTheme();
    });
    el.lockBtn.addEventListener("click", async () => {
      if (state.info?.authenticated) {
        try {
          await api("/api/logout", { method: "POST" });
          toast("Vault locked", "info");
          state.path = "/";
          await loadInfo();
        } catch (err) {
          toast(err.message, "error");
        }
      } else {
        openAuth();
      }
    });
    el.uploadBtn.addEventListener("click", () => {
      if (!state.info?.can_write) { toast("Writes are disabled", "error"); return; }
      el.filePicker.click();
    });
    el.emptyUpload.addEventListener("click", () => el.filePicker.click());
    el.filePicker.addEventListener("change", () => {
      const files = el.filePicker.files;
      el.filePicker.value = "";
      uploadFiles(files);
    });
    el.newFolderBtn.addEventListener("click", openNewFolder);
    el.openQr.addEventListener("click", openQr);
    el.retryConnection?.addEventListener("click", () => probeHealth());
    el.serverPill.addEventListener("click", openServerInfo);
    el.refreshLogs.addEventListener("click", loadLogs);
    el.viewButtons.forEach((b) => b.addEventListener("click", () => setView(b.dataset.viewmode)));
    el.search.addEventListener("input", () => {
      const q = el.search.value.trim();
      window.clearTimeout(el.search._timer);
      el.search._timer = window.setTimeout(() => {
        if (!q) {
          if (state.searching) clearSearch();
          return;
        }
        search(q);
      }, 260);
    });
    el.search.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        el.search.blur();
        if (state.searching) clearSearch();
        else el.search.value = "";
      }
    });

    // Sort controls (Seat A shells; guarded until the HTML lands).
    updateSortUI();
    el.sortSelect?.addEventListener("change", () => {
      state.sort.key = el.sortSelect.value;
      saveSort();
      state.renderLimit = RENDER_PAGE;
      renderEntries();
    });
    el.sortDir?.addEventListener("click", () => {
      state.sort.dir = state.sort.dir === 1 ? -1 : 1;
      saveSort();
      updateSortUI();
      state.renderLimit = RENDER_PAGE;
      renderEntries();
    });
    el.refreshFiles?.addEventListener("click", () => refresh());

    // Context menu: close on outside click / Esc / scroll / resize.
    document.addEventListener("mousedown", (event) => {
      if (el.contextMenu && !el.contextMenu.hidden && !event.target.closest("#contextMenu")) {
        closeContextMenu();
      }
    });
    window.addEventListener("scroll", closeContextMenu, true);
    window.addEventListener("resize", closeContextMenu);
    window.addEventListener("blur", closeContextMenu);

    let dragDepth = 0;
    window.addEventListener("dragenter", (event) => {
      if (!state.info?.can_write || !event.dataTransfer?.types?.includes("Files")) return;
      dragDepth += 1;
      el.dropHint.classList.add("is-visible");
    });
    window.addEventListener("dragleave", () => {
      dragDepth = Math.max(0, dragDepth - 1);
      if (dragDepth === 0) el.dropHint.classList.remove("is-visible");
    });
    window.addEventListener("dragover", (event) => {
      if (state.info?.can_write) event.preventDefault();
    });
    window.addEventListener("drop", (event) => {
      if (!state.info?.can_write) return;
      event.preventDefault();
      dragDepth = 0;
      el.dropHint.classList.remove("is-visible");
      if (event.dataTransfer?.files?.length) uploadFiles(event.dataTransfer.files);
    });

    window.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        if (el.contextMenu && !el.contextMenu.hidden) { closeContextMenu(); return; }
        if (el.modalRoot.firstChild) closeModal();
        else setNav(false);
        return;
      }
      const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName || "");
      if (typing) return;
      if (event.key === "/") {
        event.preventDefault();
        switchView("files");
        el.search.focus();
      } else if (event.key.toLowerCase() === "u" && state.info?.can_write) {
        event.preventDefault();
        el.filePicker.click();
      }
      // Roving row focus + focused-entry actions (W6). Only in the files
      // view and with no modal open.
      if (state.activeView !== "files" || el.modalRoot.firstChild) return;
      const nodes = entryNodes();
      if (!nodes.length) return;
      const current = nodes.indexOf(document.activeElement);
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const delta = event.key === "ArrowDown" ? 1 : -1;
        focusEntryAt(current < 0 ? (delta > 0 ? 0 : nodes.length - 1) : current + delta);
      } else if (event.key === "Home") {
        event.preventDefault();
        focusEntryAt(0);
      } else if (event.key === "End") {
        event.preventDefault();
        focusEntryAt(nodes.length - 1);
      } else if (event.key === "F2") {
        const entry = focusedEntry();
        if (entry && state.info?.can_write) { event.preventDefault(); openRename(entry.path); }
      } else if (event.key === "Delete") {
        const entry = focusedEntry();
        if (entry && state.info?.can_write) { event.preventDefault(); openDelete(entry.path); }
      }
    });
  }

  async function boot() {
    applyTheme();
    el.viewButtons.forEach((b) => b.classList.toggle("is-active", b.dataset.viewmode === state.view));
    bind();
    startMonitor();
    skeleton();
    try {
      const session = await api("/api/session");
      state.session = session;
      await loadInfo();
    } catch (err) {
      if (isNetworkError(err)) {
        // The monitor owns this: banner + backoff probes + auto-refresh on
        // reconnect. Just don't claim the vault is empty.
        showUnreachableEmpty();
        return;
      }
      toast(err.message, "error");
      el.emptyState.hidden = false;
      el.fileArea.hidden = true;
      el.emptyTitle.textContent = "Unable to reach the vault";
      el.emptyText.textContent = err.message;
      el.emptyUpload.hidden = true;
    }
  }

  boot();
})();
