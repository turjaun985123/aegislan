/* AegisLAN — embedded web client. Same-origin only, no third-party code. */
(() => {
  "use strict";

  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

  const state = {
    info: null,
    session: null,
    path: "/",
    entries: [],
    view: localStorage.getItem("aegislan.view") === "grid" ? "grid" : "list",
    theme: localStorage.getItem("aegislan.theme") || "dark",
    searching: false,
    query: "",
    logTimer: null,
    activeView: "files",
    uploading: 0,
    connection: "checking",
  };

  const el = {
    shell: $("#shell"),
    sidebar: $("#sidebar"),
    scrim: $("#scrim"),
    menuBtn: $("#menuBtn"),
    brandHome: $("#brandHome"),
    vaultName: $("#vaultName"),
    vaultMeta: $("#vaultMeta"),
    vaultMeter: $("#vaultMeter"),
    statFiles: $("#statFiles"),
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

  function renderConnection() {
    const conn = state.connection;
    const label = conn === "online" ? "Connected"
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
    if (meta) meta.setAttribute("content", state.theme === "dark" ? "#070b14" : "#f2f5fb");
    const use = el.themeToggle.querySelector("use");
    if (use) use.setAttribute("href", state.theme === "dark" ? "#i-sun" : "#i-moon");
  }

  function setView(view) {
    state.view = view;
    localStorage.setItem("aegislan.view", view);
    el.viewButtons.forEach((b) => b.classList.toggle("is-active", b.dataset.viewmode === view));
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
    el.statBytes.textContent = summary.bytes != null ? formatBytes(summary.bytes) : "—";
    const pct = summary.truncated ? 100 : Math.min(100, Math.max(4, Math.log10((summary.bytes || 0) + 10) * 12));
    el.vaultMeter.value = pct;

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

  function entryRow(entry, index) {
    const kind = entry.kind || "file";
    const meta = entry.is_dir
      ? `<span>Folder</span><span class="dot">·</span><span>${relativeTime(entry.modified_ms)}</span>`
      : `<span class="file-size">${formatBytes(entry.size)}</span><span class="dot">·</span><span>${relativeTime(entry.modified_ms)}</span>${state.searching ? `<span class="dot">·</span><span>${esc(parentPath(entry.path))}</span>` : ""}`;
    const actions = state.info?.can_write ? `
        ${entry.is_dir ? "" : `<button class="icon-btn" type="button" data-act="download" data-path="${esc(entry.path)}" title="Download" aria-label="Download ${esc(entry.name)}">${icon("i-download", "icon-sm")}</button>`}
        <button class="icon-btn" type="button" data-act="rename" data-path="${esc(entry.path)}" title="Rename" aria-label="Rename ${esc(entry.name)}">${icon("i-edit", "icon-sm")}</button>
        <button class="icon-btn danger" type="button" data-act="delete" data-path="${esc(entry.path)}" title="Delete" aria-label="Delete ${esc(entry.name)}">${icon("i-trash", "icon-sm")}</button>` : "";
    return `<div class="file-row" role="button" tabindex="0" data-path="${esc(entry.path)}" data-dir="${entry.is_dir}" data-kind="${esc(kind)}">
      <span class="file-icon kind-${esc(kind)}">${icon(icons[kind] || "i-file")}</span>
      <span class="file-main">
        <span class="file-name" title="${esc(entry.name)}">${esc(entry.name)}</span>
        <span class="file-meta">${meta}</span>
      </span>
      ${entry.is_dir ? `<span class="file-size"></span>` : `<span class="file-size">${formatBytes(entry.size)}</span>`}
      <div class="row-actions">${actions}</div>
      <span class="row-chevron">${entry.is_dir ? icon("i-chevron-right", "icon-sm") : ""}</span>
    </div>`;
  }

  function entryCard(entry, index) {
    const kind = entry.kind || "file";
    const thumb = kind === "image"
      ? `<img loading="lazy" src="/api/file?path=${encodeURIComponent(entry.path)}" alt="" decoding="async">`
      : `<span class="file-icon kind-${esc(kind)}">${icon(icons[kind] || "i-file")}</span>`;
    const actions = state.info?.can_write ? `
      <div class="card-actions">
        ${entry.is_dir ? "" : `<button class="icon-btn" type="button" data-act="download" data-path="${esc(entry.path)}" title="Download" aria-label="Download">${icon("i-download", "icon-sm")}</button>`}
        <button class="icon-btn" type="button" data-act="rename" data-path="${esc(entry.path)}" title="Rename" aria-label="Rename">${icon("i-edit", "icon-sm")}</button>
        <button class="icon-btn danger" type="button" data-act="delete" data-path="${esc(entry.path)}" title="Delete" aria-label="Delete">${icon("i-trash", "icon-sm")}</button>
      </div>` : "";
    return `<div class="file-card" role="button" tabindex="0" data-path="${esc(entry.path)}" data-dir="${entry.is_dir}" data-kind="${esc(kind)}">
      <span class="thumb">${thumb}</span>
      ${actions}
      <span class="card-body">
        <span class="file-name" title="${esc(entry.name)}">${esc(entry.name)}</span>
        <span class="file-meta"><span>${entry.is_dir ? "Folder" : formatBytes(entry.size)}</span><span class="dot">·</span><span>${relativeTime(entry.modified_ms)}</span></span>
      </span>
    </div>`;
  }

  function renderEntries() {
    const entries = state.entries;
    const showEmpty = entries.length === 0;
    el.fileArea.classList.toggle("is-grid", state.view === "grid");
    el.fileArea.innerHTML = entries.map((e, i) => state.view === "grid" ? entryCard(e, i) : entryRow(e, i)).join("");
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
    $$("[data-path]", el.fileArea).forEach((node) => {
      node.addEventListener("click", (event) => {
        if (event.target.closest("[data-act]")) return;
        openEntry(node.dataset.path, node.dataset.dir === "true");
      });
      node.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          openEntry(node.dataset.path, node.dataset.dir === "true");
        }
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
    state.path = path || "/";
    state.searching = false;
    state.query = "";
    el.search.value = "";
    el.pageTitle.textContent = "Files";
    crumbsFor(state.path, false);
    skeleton();
    try {
      const data = await api(`/api/list?path=${encodeURIComponent(state.path)}`);
      state.entries = data.entries || [];
      renderEntries();
    } catch (err) {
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
  }

  async function search(query) {
    state.query = query;
    state.searching = true;
    state.path = "/";
    el.pageTitle.textContent = "Search";
    crumbsFor("/", true);
    skeleton();
    try {
      const data = await api(`/api/search?q=${encodeURIComponent(query)}`);
      state.entries = data.results || [];
      renderEntries();
      el.folderName.textContent = "Search results";
      el.folderCount.textContent = `${data.count || 0} matches${data.truncated ? " (truncated)" : ""}`;
    } catch (err) {
      if (isNetworkError(err)) {
        if (state.entries.length) renderEntries();
        else showUnreachableEmpty();
        updateStaleUI();
        return;
      }
      if (err.status !== 401) toast(err.message, "error");
    }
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

  function modal({ title, subtitle = "", body = "", actions = "", wide = false, preview = false, onMount }) {
    closeModal();
    const backdrop = document.createElement("div");
    backdrop.className = "modal-backdrop";
    backdrop.innerHTML = `<div class="modal${wide ? " is-wide" : ""}${preview ? " is-preview" : ""}" role="dialog" aria-modal="true" aria-label="${esc(title)}">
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
    $$("[data-close]", backdrop).forEach((b) => b.addEventListener("click", closeModal));
    if (onMount) onMount(backdrop);
    const focusable = backdrop.querySelector("input, button:not([data-close]), textarea");
    if (focusable) focusable.focus();
    return backdrop;
  }

  function closeModal() {
    el.modalRoot.innerHTML = "";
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
      actions: `${entry.previewable ? `<button class="btn" type="button" id="previewTextToggle" hidden>Show source</button>` : ""}
        <button class="btn" type="button" data-close>Close</button>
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
          <p class="qr-note">The QR contains the server's primary LAN address. If it does not open, use one of the addresses shown in the server terminal.</p>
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
          if (state.searching) navigate(state.path);
          return;
        }
        search(q);
      }, 260);
    });
    el.search.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        el.search.value = "";
        el.search.blur();
        if (state.searching) navigate(state.path);
      }
    });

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
