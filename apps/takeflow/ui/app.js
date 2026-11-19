// Takeflow view layer.
//
// Rendering and formatting only: every scan, plan, rename and settings change
// goes through a Rust command that wraps `takeflow-core`.

const invoke = window.__TAURI__.core.invoke;
const openDialog = window.__TAURI__.dialog.open;

const DEFAULT_TEMPLATE = "{n} - {fps}fps";
const NOTE =
  "Takeflow only changes file names. Video contents are never edited, encoded, moved or deleted. Renames run through temporary names so nothing is overwritten.";

const state = {
  settings: null,
  probe: null,
  folder: null,
  recordings: [],
  skipped: 0,
  sessions: [],
  plan: null,
  planError: null,
  selected: new Set(),
  gap: 15,
  numbering: "global",
  template: DEFAULT_TEMPLATE,
  report: null,
  modal: null,
  busy: false,
  scanning: false,
  mcpOpen: false,
  mcpLoaded: false,
  toast: null,
};

let previewTimer = null;
let saveTimer = null;
let toastTimer = null;

const $ = (id) => document.getElementById(id);

/* ------------------------------ formatting ----------------------------- */

function escapeHtml(value) {
  return String(value).replace(/[&<>"']/g, (character) => {
    switch (character) {
      case "&":
        return "&amp;";
      case "<":
        return "&lt;";
      case ">":
        return "&gt;";
      case '"':
        return "&quot;";
      default:
        return "&#39;";
    }
  });
}

function formatBytes(bytes) {
  if (!bytes) return "0 MB";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = Number(bytes);
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const text = value >= 100 || unit === 0 ? value.toFixed(0) : value.toFixed(1);
  return `${text} ${units[unit]}`;
}

function formatClock(seconds) {
  if (typeof seconds !== "number" || !isFinite(seconds) || seconds < 0) return "—";
  const total = Math.round(seconds);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

function formatRuntime(seconds) {
  if (!seconds || seconds <= 0) return "—";
  if (seconds < 60) return `${Math.round(seconds)}s`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  return `${(minutes / 60).toFixed(1)} h`;
}

function formatCreated(ms) {
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "—";
  const pad = (value) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(
    date.getHours(),
  )}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

function formatSessionDate(ms) {
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "—";
  return date.toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" });
}

function formatClockTime(ms) {
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "—";
  const pad = (value) => String(value).padStart(2, "0");
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function formatSessionRange(start, end) {
  const date = formatSessionDate(start);
  if (formatSessionDate(end) !== date) {
    return `${date} ${formatClockTime(start)} → ${formatSessionDate(end)} ${formatClockTime(end)}`;
  }
  return `${date} · ${formatClockTime(start)} – ${formatClockTime(end)}`;
}

function mediaSummary(recording) {
  const media = recording.media;
  if (!media) return recording.probeError ? "no metadata" : "probing…";
  const parts = [];
  if (media.width && media.height) parts.push(`${media.width}×${media.height}`);
  if (media.codec) parts.push(String(media.codec).toUpperCase());
  return parts.length ? parts.join(" · ") : "—";
}

function fpsLabel(recording) {
  const fps = recording.media && recording.media.fps;
  if (typeof fps !== "number" || !isFinite(fps) || fps <= 0) return "—";
  const rounded = Math.round(fps);
  if (Math.abs(fps - rounded) < 0.02) return `${rounded} fps`;
  return `${(Math.round(fps * 100) / 100).toFixed(2)} fps`;
}

function folderLabel(folder) {
  if (!folder) return "";
  const trimmed = String(folder).replace(/[\\/]+$/, "");
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || folder;
}

/* -------------------------------- render ------------------------------- */

function render() {
  renderTitlebar();
  renderSidebar();
  renderStats();
  renderToolbar();
  renderBanners();
  renderList();
  renderModal();
  renderToast();
}

function renderTitlebar() {
  const chip = $("path-chip");
  const text = state.folder || "No recording folder selected";
  chip.textContent = text;
  chip.title = text;
}

function renderSidebar() {
  const title = $("folder-title");
  const path = $("folder-path");
  if (state.folder) {
    title.textContent = folderLabel(state.folder);
    path.textContent = state.folder;
    path.title = state.folder;
  } else {
    title.textContent = "Choose folder";
    path.textContent = "Point Takeflow at your OBS recordings";
    path.title = "";
  }

  $("scan-count").textContent = state.scanning
    ? "scanning…"
    : state.folder
      ? `${state.recordings.length} videos`
      : "not scanned";
  $("rescan").disabled = !state.folder || state.scanning;

  for (const chip of document.querySelectorAll("#gap-chips .chip")) {
    chip.classList.toggle("active", Number(chip.dataset.gap) === state.gap);
  }
  $("gap-hint").textContent = `A new session starts when two takes are more than ${state.gap} minutes apart.`;

  const template = $("template-input");
  if (document.activeElement !== template && template.value !== state.template) {
    template.value = state.template;
  }
  $("template-warn").classList.toggle("hidden", state.template.includes("{n}"));

  for (const radio of document.querySelectorAll('input[name="numbering"]')) {
    radio.checked = radio.value === state.numbering;
  }

  const probe = state.probe || {};
  const status = $("probe-status");
  status.classList.remove("ok", "bad");
  if (probe.available) {
    status.textContent = "ready";
    status.classList.add("ok");
  } else if (probe.error) {
    status.textContent = "missing";
    status.classList.add("bad");
  } else {
    status.textContent = "checking";
  }
  const probePath = $("probe-path");
  const probeText = probe.path || probe.error || "Checking for ffprobe…";
  probePath.textContent = probeText;
  probePath.title = probeText;

  $("mcp-sign").textContent = state.mcpOpen ? "−" : "+";
  $("mcp-body").classList.toggle("hidden", !state.mcpOpen);
}

function renderStats() {
  let duration = 0;
  let size = 0;
  for (const recording of state.recordings) {
    duration += (recording.media && recording.media.durationSec) || 0;
    size += recording.sizeBytes || 0;
  }
  $("stat-size").textContent = size > 0 ? formatBytes(size) : "—";
  $("stat-runtime").textContent = formatRuntime(duration);
  $("stat-sessions").textContent = String(state.sessions.length);
  $("stat-recordings").textContent = String(state.recordings.length);

  $("subtitle").textContent = state.folder
    ? `${folderLabel(state.folder)} · sorted by date created`
    : "Choose a folder to see your takes grouped into sessions";
}

function renderToolbar() {
  const total = state.recordings.length;
  const chosen = state.selected.size;
  const all = total > 0 && chosen === total;
  const box = $("select-all");
  box.disabled = total === 0;
  box.checked = all;
  box.indeterminate = chosen > 0 && !all;

  $("select-label").textContent = chosen > 0 ? `${chosen} selected` : "Select all";
  $("clear-selection").classList.toggle("hidden", chosen === 0);

  const skipped = $("skipped");
  if (state.skipped > 0) {
    skipped.textContent = `${state.skipped} non-video file${state.skipped === 1 ? "" : "s"} ignored`;
  } else {
    skipped.textContent = "";
  }

  $("rename-all").disabled = total === 0 || state.scanning || state.busy;
  $("rename-selected").disabled = chosen === 0 || !state.plan || state.scanning || state.busy;
}

function bannerHtml(kind, title, detail) {
  return `<div class="banner ${kind}"><strong>${escapeHtml(title)}</strong><span>${escapeHtml(
    detail,
  )}</span></div>`;
}

function renderBanners() {
  const parts = [];
  if (state.previewError) {
    parts.push(bannerHtml("bad", "Preview unavailable", state.previewError));
  }
  if (state.report) {
    const report = state.report;
    const failed = report.failed.length;
    const title = `${report.renamed.length} renamed · ${failed} failed`;
    const detail = failed
      ? `Finished in ${report.durationMs} ms · ${report.failed[0].error}`
      : `Finished in ${report.durationMs} ms · original names are preserved for anything that failed.`;
    parts.push(bannerHtml(failed ? "warn" : "ok", title, detail));
  }
  $("banners").innerHTML = parts.join("");
}

function rowHtml(recording, entry) {
  const selected = state.selected.has(recording.path);
  const conflict =
    entry && entry.conflict !== "none" && entry.conflict !== "unchanged" ? true : false;
  const meta = recording.probeError
    ? `${formatBytes(recording.sizeBytes)} · metadata unavailable`
    : formatBytes(recording.sizeBytes);
  const target = entry ? entry.to : "—";
  const detail = conflict && entry.detail ? `<span class="cell new-detail" title="${escapeHtml(entry.detail)}">${escapeHtml(entry.detail)}</span>` : "";

  return `<div class="row${selected ? " selected" : ""}" data-path="${escapeHtml(recording.path)}">
    <input type="checkbox" data-row="${escapeHtml(recording.path)}" ${selected ? "checked" : ""} aria-label="Select ${escapeHtml(recording.fileName)}" />
    <div class="stack">
      <span class="cell name" title="${escapeHtml(recording.fileName)}">${escapeHtml(recording.fileName)}</span>
      <span class="cell sub" title="${escapeHtml(meta)}">${escapeHtml(meta)}</span>
    </div>
    <span class="cell date">${escapeHtml(formatCreated(recording.createdAtMs))}</span>
    <div class="stack">
      <span class="cell video">${escapeHtml(mediaSummary(recording))}</span>
      <span class="cell sub">${escapeHtml(fpsLabel(recording))}</span>
    </div>
    <span class="cell length">${escapeHtml(
      formatClock(recording.media && recording.media.durationSec),
    )}</span>
    <div class="stack">
      <span class="cell new-name${conflict ? " conflict" : ""}" title="${escapeHtml(target)}">${escapeHtml(target)}</span>
      ${detail}
    </div>
  </div>`;
}

function renderList() {
  const list = $("list");

  if (state.scanning && state.recordings.length === 0) {
    list.innerHTML = emptyHtml("Reading your folder…", "Scanning video files and reading metadata with ffprobe.");
    return;
  }

  if (state.recordings.length === 0) {
    const hasFolder = Boolean(state.folder);
    list.innerHTML = emptyHtml(
      hasFolder ? "No recordings here yet" : "Start with your OBS folder",
      hasFolder
        ? "Takeflow looks for .mp4, .mkv, .mov, .avi, .webm and .m4v files in this folder. Record a take, hit Rescan, and it will appear here grouped by session."
        : "Takeflow scans video files, reads their metadata with ffprobe and groups takes into sessions by the time between them. Your files stay exactly as they are.",
      hasFolder ? "Choose a different folder" : "Choose recording folder",
    );
    return;
  }

  const planByPath = new Map((state.plan ? state.plan.entries : []).map((entry) => [entry.path, entry]));
  list.innerHTML = state.sessions
    .map((session) => {
      const all = session.recordings.every((recording) => state.selected.has(recording.path));
      const duration = session.recordings.reduce(
        (total, recording) => total + ((recording.media && recording.media.durationSec) || 0),
        0,
      );
      const meta = `${session.recordings.length} ${
        session.recordings.length === 1 ? "take" : "takes"
      }${duration > 0 ? ` · ${formatClock(duration)}` : ""}`;
      return `<section class="glass session">
        <div class="session-head">
          <input type="checkbox" data-session="${session.index}" ${all ? "checked" : ""} aria-label="Select session ${session.index + 1}" />
          <span class="session-title">Session ${session.index + 1}</span>
          <span class="session-range" title="${escapeHtml(formatSessionRange(session.startMs, session.endMs))}">${escapeHtml(
            formatSessionRange(session.startMs, session.endMs),
          )}</span>
          <span class="session-meta">${escapeHtml(meta)}</span>
        </div>
        <div class="row-head">
          <span></span><span>Original file</span><span>Date created</span><span>Video</span><span>Length</span><span>New name</span>
        </div>
        ${session.recordings
          .map((recording) => rowHtml(recording, planByPath.get(recording.path)))
          .join("")}
      </section>`;
    })
    .join("");
}

function emptyHtml(title, body, action) {
  const actionHtml = action
    ? `<button class="btn primary" id="empty-choose" type="button">${escapeHtml(action)}</button>`
    : "";
  return `<div class="empty">
    <span class="badge" aria-hidden="true">
      <svg viewBox="0 0 12 12" width="16" height="16"><path d="M3 2.2 9.4 6 3 9.8Z" fill="#8fe1ff" /></svg>
    </span>
    <h2>${escapeHtml(title)}</h2>
    <p>${escapeHtml(body)}</p>
    <br />
    ${actionHtml}
    <p class="foot">Read-only scan · Session grouping · Safe two-step rename · MCP automation</p>
  </div>`;
}

/* --------------------------------- modal ------------------------------- */

function renderModal() {
  const backdrop = $("modal-backdrop");
  const modal = state.modal;
  if (!modal) {
    backdrop.classList.add("hidden");
    return;
  }
  backdrop.classList.remove("hidden");

  const title = $("modal-title");
  const sub = $("modal-sub");
  const banner = $("modal-banner");
  const entries = $("modal-entries");
  const note = $("modal-note");
  const cancel = $("modal-cancel");
  const confirm = $("modal-confirm");

  banner.className = "banner hidden";
  entries.innerHTML = "";
  cancel.classList.remove("hidden");
  note.classList.remove("hidden");
  note.textContent = NOTE;

  if (modal.kind === "plan") {
    const plan = modal.plan;
    const items = plan ? plan.entries : [];
    const conflicts = items.filter((entry) =>
      ["exists", "duplicate", "invalid"].includes(entry.conflict),
    ).length;
    const actionable = items.filter(
      (entry) => entry.conflict === "none" && entry.to !== entry.from,
    ).length;
    const blocked = conflicts > 0;
    const nothing = !blocked && items.length > 0 && actionable === 0;

    title.textContent = blocked
      ? `${conflicts} filename conflict${conflicts === 1 ? "" : "s"}`
      : nothing
        ? "Nothing to rename"
        : `Rename ${actionable} file${actionable === 1 ? "" : "s"}?`;
    sub.textContent = `Template ${state.template} · ${
      modal.scope === "selected" ? "selected takes" : "all takes"
    }`;

    if (modal.error) {
      banner.className = "banner bad";
      banner.innerHTML = `<strong>Could not build the rename plan</strong><span>${escapeHtml(
        modal.error,
      )}</span>`;
    } else if (blocked) {
      const first = items.find((entry) =>
        ["exists", "duplicate", "invalid"].includes(entry.conflict),
      );
      const detail = first && first.detail ? first.detail : "Two files would end up with the same name.";
      banner.className = "banner warn";
      banner.innerHTML = `<strong>Blocked until names are unique</strong><span>${escapeHtml(
        detail,
      )} Adjust the template or selection.</span>`;
    } else if (nothing) {
      banner.className = "banner";
      banner.innerHTML =
        "<strong>These files already match this template</strong><span>Change the name template or select different takes.</span>";
    }

    entries.innerHTML = items
      .slice(0, 5)
      .map(
        (entry) => `<li class="entry${entry.conflict !== "none" ? " conflict" : ""}">
          <span class="from" title="${escapeHtml(entry.from)}">${escapeHtml(entry.from)}</span>
          <span class="arrow">→</span>
          <span class="to" title="${escapeHtml(entry.to)}">${escapeHtml(entry.to)}</span>
        </li>`,
      )
      .join("");
    if (items.length > 5) {
      entries.innerHTML += `<li class="entry"><span class="from">and ${items.length - 5} more…</span></li>`;
    }

    confirm.textContent = state.busy
      ? "Renaming…"
      : `Rename ${actionable} file${actionable === 1 ? "" : "s"}`;
    confirm.disabled = state.busy || blocked || actionable === 0 || !plan;
    confirm.dataset.action = "rename";
    cancel.textContent = "Cancel";
    cancel.disabled = state.busy;
    return;
  }

  if (modal.kind === "result") {
    const report = modal.report;
    const failed = report.failed.length;
    title.textContent = `${report.renamed.length} renamed · ${failed} failed`;
    sub.textContent = `Finished in ${report.durationMs} ms · original names are preserved for anything that failed.`;
    if (failed > 0) {
      banner.className = "banner warn";
      banner.innerHTML = `<strong>Some files kept their original names</strong><span>${escapeHtml(
        report.failed[0].error,
      )}</span>`;
    } else {
      banner.className = "banner ok";
      banner.innerHTML = `<strong>Every planned file was renamed</strong><span>Video contents were never touched.</span>`;
    }
    entries.innerHTML = report.failed
      .map(
        (failure) => `<li class="entry failure">
          <span class="from" title="${escapeHtml(failure.fileName)}">${escapeHtml(failure.fileName)}</span>
          <span class="arrow">→</span>
          <span class="to" title="${escapeHtml(failure.error)}">${escapeHtml(failure.error)}</span>
        </li>`,
      )
      .join("");
    note.textContent =
      "Nothing was overwritten and no temporary files were left behind. Rescan to see the folder as it is now.";
    cancel.classList.add("hidden");
    confirm.textContent = "Done";
    confirm.disabled = false;
    confirm.dataset.action = "close";
    return;
  }

  // kind === "error"
  title.textContent = "Rename failed";
  sub.textContent = "No files were changed.";
  banner.className = "banner bad";
  banner.innerHTML = `<strong>Takeflow stopped before renaming</strong><span>${escapeHtml(
    modal.message,
  )}</span>`;
  note.textContent = "Rescan the folder and try again once the recordings are back in place.";
  cancel.classList.add("hidden");
  confirm.textContent = "Close";
  confirm.disabled = false;
  confirm.dataset.action = "close";
}

function closeModal() {
  if (state.busy) return;
  state.modal = null;
  render();
}

/* --------------------------------- toast ------------------------------- */

function toast(text, kind = "ok") {
  state.toast = { text, kind };
  renderToast();
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    state.toast = null;
    renderToast();
  }, 5200);
}

function renderToast() {
  const node = $("toast");
  if (!state.toast) {
    node.classList.add("hidden");
    return;
  }
  node.className = `toast ${state.toast.kind}`;
  node.textContent = state.toast.text;
}

/* -------------------------------- commands ----------------------------- */

function applyLibrary(result) {
  state.folder = result.folder;
  state.recordings = result.recordings || [];
  state.skipped = result.skippedFiles || 0;
  state.probe = result.probe || state.probe;
}

async function loadSessions() {
  if (!state.folder) {
    state.sessions = [];
    return;
  }
  state.sessions = await invoke("sessions", { gapMinutes: state.gap });
}

async function refreshPlan() {
  if (!state.folder || state.recordings.length === 0) {
    state.plan = null;
    state.planError = null;
    render();
    return;
  }
  try {
    state.plan = await invoke("preview", {
      template: state.template,
      numbering: state.numbering,
      gapMinutes: state.gap,
      onlyPaths: state.selected.size > 0 ? [...state.selected] : null,
    });
    state.planError = null;
  } catch (error) {
    state.plan = null;
    state.planError = String(error);
  }
  render();
}

function schedulePreview(delay = 180) {
  clearTimeout(previewTimer);
  previewTimer = setTimeout(refreshPlan, delay);
}

async function persistPatch(patch) {
  try {
    const view = await invoke("save_patch", { patch });
    state.settings = view.settings;
    state.probe = view.probe;
  } catch (error) {
    toast(String(error), "bad");
  }
}

async function scanFolder() {
  if (!state.folder || state.scanning) return;
  state.scanning = true;
  render();
  try {
    const result = await invoke("scan", { folder: null });
    applyLibrary(result);
    await loadSessions();
    await refreshPlan();
  } catch (error) {
    toast(String(error), "bad");
  } finally {
    state.scanning = false;
    render();
  }
}

async function pickFolder() {
  try {
    const picked = await openDialog({
      directory: true,
      multiple: false,
      title: "Choose your OBS recording folder",
    });
    if (!picked) return;
    const path = typeof picked === "string" ? picked : picked[0];
    state.scanning = true;
    state.report = null;
    state.selected.clear();
    render();
    const result = await invoke("use_folder", { path });
    applyLibrary(result);
    await loadSessions();
    await refreshPlan();
    toast(`Scanning ${result.recordings.length} recordings in ${folderLabel(result.folder)}.`);
  } catch (error) {
    toast(String(error), "bad");
  } finally {
    state.scanning = false;
    render();
  }
}

async function pickFfprobe() {
  try {
    const picked = await openDialog({
      directory: false,
      multiple: false,
      title: "Locate ffprobe.exe",
      filters: [{ name: "ffprobe", extensions: ["exe"] }],
    });
    if (!picked) return;
    const path = typeof picked === "string" ? picked : picked[0];
    const view = await invoke("use_ffprobe", { path });
    state.settings = view.settings;
    state.probe = view.probe;
    render();
    toast("ffprobe connected.", view.probe.available ? "ok" : "warn");
    if (state.folder) await scanFolder();
  } catch (error) {
    toast(String(error), "bad");
  }
}

async function openConfirm(scope) {
  if (scope === "selected" && state.selected.size === 0) return;
  const onlyPaths = scope === "selected" ? [...state.selected] : null;
  let plan = null;
  let error = null;
  try {
    plan = await invoke("preview", {
      template: state.template,
      numbering: state.numbering,
      gapMinutes: state.gap,
      onlyPaths,
    });
  } catch (caught) {
    error = String(caught);
  }
  state.modal = { kind: "plan", scope, plan, error };
  render();
}

async function performRename() {
  const modal = state.modal;
  if (!modal || modal.kind !== "plan" || state.busy) return;
  const onlyPaths = modal.scope === "selected" ? [...state.selected] : null;

  state.busy = true;
  render();
  try {
    const outcome = await invoke("rename_files", {
      template: state.template,
      numbering: state.numbering,
      gapMinutes: state.gap,
      onlyPaths,
    });
    if (outcome.error) {
      state.modal = { kind: "error", message: outcome.error };
      toast(`Rename blocked: ${outcome.error}`, "bad");
    } else {
      state.report = outcome.report;
      state.selected.clear();
      if (outcome.library) applyLibrary(outcome.library);
      await loadSessions();
      await refreshPlan();
      state.modal = { kind: "result", report: outcome.report };
      const failed = outcome.report.failed.length;
      toast(
        failed
          ? `Renamed ${outcome.report.renamed.length} file(s), ${failed} failed.`
          : `Renamed ${outcome.report.renamed.length} file(s).`,
        failed ? "warn" : "ok",
      );
    }
  } catch (error) {
    state.modal = { kind: "error", message: String(error) };
  } finally {
    state.busy = false;
    render();
  }
}

async function toggleMcp() {
  state.mcpOpen = !state.mcpOpen;
  render();
  if (state.mcpOpen && !state.mcpLoaded) {
    try {
      $("mcp-snippet").textContent = await invoke("mcp_snippet");
      state.mcpLoaded = true;
    } catch (error) {
      $("mcp-snippet").textContent = String(error);
    }
  }
}

/* -------------------------------- events ------------------------------- */

function bind() {
  $("win-min").addEventListener("click", () => invoke("window_action", { action: "minimize" }));
  $("win-max").addEventListener("click", () => invoke("window_action", { action: "maximize" }));
  $("win-close").addEventListener("click", () => invoke("window_action", { action: "close" }));

  const titlebar = $("titlebar");
  titlebar.addEventListener("mousedown", (event) => {
    if (event.button !== 0) return;
    if (event.target.closest("button")) return;
    invoke("window_action", { action: "drag" });
  });
  titlebar.addEventListener("dblclick", (event) => {
    if (event.target.closest("button")) return;
    invoke("window_action", { action: "maximize" });
  });

  $("folder-block").addEventListener("click", pickFolder);
  $("rescan").addEventListener("click", scanFolder);
  $("locate-ffprobe").addEventListener("click", pickFfprobe);

  $("gap-chips").addEventListener("click", async (event) => {
    const chip = event.target.closest("[data-gap]");
    if (!chip) return;
    const gap = Number(chip.dataset.gap);
    if (gap === state.gap) return;
    state.gap = gap;
    render();
    await persistPatch({ gapMinutes: gap });
    await loadSessions();
    await refreshPlan();
  });

  $("token-chips").addEventListener("click", (event) => {
    const chip = event.target.closest("[data-token]");
    if (!chip) return;
    state.template += chip.dataset.token;
    $("template-input").value = state.template;
    $("template-warn").classList.toggle("hidden", state.template.includes("{n}"));
    schedulePreview(200);
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => persistPatch({ nameTemplate: state.template }), 500);
  });

  $("template-input").addEventListener("input", (event) => {
    state.template = event.target.value;
    $("template-warn").classList.toggle("hidden", state.template.includes("{n}"));
    schedulePreview(250);
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      if (state.template.includes("{n}")) {
        persistPatch({ nameTemplate: state.template });
      }
    }, 600);
  });

  for (const radio of document.querySelectorAll('input[name="numbering"]')) {
    radio.addEventListener("change", async () => {
      state.numbering = radio.value;
      await persistPatch({ numbering: state.numbering });
      schedulePreview(120);
    });
  }

  $("select-all").addEventListener("change", (event) => {
    if (event.target.checked) {
      state.selected = new Set(state.recordings.map((recording) => recording.path));
    } else {
      state.selected.clear();
    }
    schedulePreview(120);
  });

  $("clear-selection").addEventListener("click", () => {
    state.selected.clear();
    schedulePreview(120);
  });

  $("list").addEventListener("click", (event) => {
    const emptyChoose = event.target.closest("#empty-choose");
    if (emptyChoose) {
      pickFolder();
      return;
    }
    const sessionBox = event.target.closest("input[data-session]");
    if (sessionBox) {
      const session = state.sessions.find((item) => item.index === Number(sessionBox.dataset.session));
      if (session) {
        for (const recording of session.recordings) {
          if (sessionBox.checked) state.selected.add(recording.path);
          else state.selected.delete(recording.path);
        }
      }
      schedulePreview(120);
      return;
    }
    const rowBox = event.target.closest("input[data-row]");
    if (rowBox) {
      const path = rowBox.dataset.row;
      if (rowBox.checked) state.selected.add(path);
      else state.selected.delete(path);
      schedulePreview(120);
      return;
    }
    const row = event.target.closest(".row");
    if (row) {
      const path = row.dataset.path;
      if (state.selected.has(path)) state.selected.delete(path);
      else state.selected.add(path);
      schedulePreview(120);
    }
  });

  $("rename-all").addEventListener("click", () => openConfirm("all"));
  $("rename-selected").addEventListener("click", () => openConfirm("selected"));

  $("modal-cancel").addEventListener("click", closeModal);
  $("modal-confirm").addEventListener("click", () => {
    if ($("modal-confirm").dataset.action === "rename") performRename();
    else closeModal();
  });

  $("mcp-toggle").addEventListener("click", toggleMcp);
  $("mcp-copy").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText($("mcp-snippet").textContent);
      toast("MCP config copied.");
    } catch (error) {
      toast(`Could not copy: ${error}`, "bad");
    }
  });
  $("open-data").addEventListener("click", () => invoke("open_data_folder"));

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") closeModal();
  });
}

/* --------------------------------- boot -------------------------------- */

async function boot() {
  bind();
  render();
  try {
    const info = await invoke("bootstrap");
    state.settings = info.settings;
    state.probe = info.probe;
    state.folder = info.folder;
    state.gap = info.settings.gapMinutes;
    state.numbering = info.settings.numbering;
    state.template = info.settings.nameTemplate;
    $("template-input").value = state.template;
    render();
    if (state.folder) await scanFolder();
  } catch (error) {
    toast(String(error), "bad");
  }
}

boot();
