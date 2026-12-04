// 考拉考卡 interface logic. Talks to a backend object with the same shape in the Tauri app
// and in the browser demo (demo.js).
"use strict";

const $ = (id) => document.getElementById(id);
const VERSION = "0.1.0";
const EM = "\u2003"; // separator between data items (no "·")

const api = window.__TAURI__ && typeof tauriBackend === "function" ? tauriBackend() : demoBackend();

// ------------------------------------------------------------------ helpers

function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

function fmtBytes(b) {
  const u = t("units");
  let v = b;
  let i = 0;
  while (v >= 1000 && i < u.length - 1) { v /= 1000; i++; }
  const d = i === 0 ? 0 : v >= 100 ? 0 : 1;
  return `${v.toFixed(d)} ${u[i]}`;
}

function fmtClock(sec) {
  sec = Math.max(0, Math.round(sec));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = String(sec % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

function fmtDate(iso) {
  const d = new Date(iso);
  const hm = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  return `${t("months", { m: d.getMonth() + 1, d: d.getDate() })} ${hm}`;
}

const store = {
  get(k, dflt) {
    try {
      const v = localStorage.getItem("kaola." + k);
      return v === null ? dflt : JSON.parse(v);
    } catch { return dflt; }
  },
  set(k, v) {
    try { localStorage.setItem("kaola." + k, JSON.stringify(v)); } catch { /* storage unavailable */ }
  },
};

const ICON = {
  dash: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 8h8"/></svg>',
  check: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5l3 3 6-7"/></svg>',
  cross: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/></svg>',
  alert: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M8 4.5v4.2M8 11.3v.2"/><circle cx="8" cy="8" r="6.5"/></svg>',
  folder: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"><path d="M1.8 4.2c0-.7.5-1.2 1.2-1.2h3l1.5 1.6H13c.7 0 1.2.5 1.2 1.2v6c0 .7-.5 1.2-1.2 1.2H3c-.7 0-1.2-.5-1.2-1.2z"/></svg>',
  card: '<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"><path d="M5 2.5h7.5L16 6v11.5H5z"/><path d="M8 2.5v3M10.5 2.5v3M13 3.5v2"/></svg>',
  wave: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M3 10v4M7 6v12M11 9v6M15 4v16M19 8v8"/></svg>',
  disk: '<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="2.5" y="5" width="15" height="10" rx="2"/><path d="M5.5 12h3"/><circle cx="14" cy="12" r=".8" fill="currentColor"/></svg>',
};

// ------------------------------------------------------------------ state

const NAME_TEMPLATE = "{日期}_{项目}_{卡名}";
const DEFAULT_SETTINGS = { copy: "footage", dup: "ask", verify: "fast", split: true, naming: NAME_TEMPLATE, stillsDir: "copy", stillsFixed: null };

const S = {
  mode: store.get("mode", "copy"), // copy | stills (stills.js)
  cards: [],
  cardId: null,
  filter: "all",
  unchecked: new Set(), // clips left out of the copy (all are in by default)
  lastPick: null, // last clicked clip, for shift-click ranges
  view: store.get("view", "time"), // clip list: "time" (by shooting time) or "format" (grouped by file type)
  dest: null,
  project: store.get("project", ""),
  settings: { ...DEFAULT_SETTINGS, ...store.get("settings", {}) },
  verify: null,
  phase: "idle", // idle | running | done | reverifying
  items: new Map(), // id -> { state, frac }
  progress: null,
  result: null,
  job: null,
};
S.verify = S.settings.verify;

const card = () => S.cards.find((c) => c.id === S.cardId) || null;

const KINDS = ["video", "photo", "audio"];

function kinds(c) {
  const v = c.items.filter((i) => i.kind === "video");
  const p = c.items.filter((i) => i.kind === "photo");
  const a = c.items.filter((i) => i.kind === "audio");
  return { v, p, a, mixed: [v, p, a].filter((l) => l.length).length > 1 };
}

// Whole-card backup: everything on the card is copied, clips cannot be left out
const wholeCard = () => S.settings.copy === "card";
// Clips can be ticked and unticked
const picking = () => S.phase === "idle" && !wholeCard();

// Clips shown by the video/photo/audio filter
function visibleItems() {
  const c = card();
  if (!c) return [];
  if (!wholeCard() && KINDS.includes(S.filter)) return c.items.filter((i) => i.kind === S.filter);
  return c.items;
}

// Clips that will be copied: shown and ticked
function selectedItems() {
  if (wholeCard()) return visibleItems();
  return visibleItems().filter((i) => !S.unchecked.has(i.id));
}

// Some shown clips are left out: copy exactly the ticked ones (and not the card's "other" files)
function isPartial() {
  return !wholeCard() && visibleItems().some((i) => S.unchecked.has(i.id));
}

function resetPicks() {
  S.unchecked = new Set();
  S.lastPick = null;
}

// Clips in shooting order; clips without a time keep their card order, after the others.
function byTime(items) {
  return items
    .map((it, i) => [it, i])
    .sort(([a, i], [b, j]) => (a.time || Infinity) - (b.time || Infinity) || i - j)
    .map(([it]) => it);
}

// Groups by file type: videos first, then photos, the larger group first.
function byFormat(items) {
  const groups = new Map();
  for (const it of byTime(items)) {
    const key = `${it.kind}\u0000${it.ext}`;
    if (!groups.has(key)) groups.set(key, { kind: it.kind, ext: it.ext, items: [] });
    groups.get(key).items.push(it);
  }
  return [...groups.values()].sort((a, b) =>
    KINDS.indexOf(a.kind) - KINDS.indexOf(b.kind) || b.items.length - a.items.length || a.ext.localeCompare(b.ext));
}

function neededBytes() {
  const c = card();
  if (!c) return 0;
  if (wholeCard()) return c.total;
  const base = selectedItems().reduce((a, i) => a + i.bytes, 0);
  return base + (S.settings.copy === "extras" && S.filter === "all" && !isPartial() ? c.other.bytes : 0);
}

// ------------------------------------------------------------------ folder name template
// Same rules as core/src/naming.rs (the engine names the folder; this is the preview).

const NAME_FIELDS = [
  ["日期", "date"],
  ["短日期", "shortdate"],
  ["时间", "time"],
  ["项目", "project"],
  ["卡名", "card"],
  ["卷号", "reel"],
  ["机型", "camera"],
];
const NAME_SEPARATORS = "_- .";

const cleanValue = (s) => String(s || "").trim().replace(/[^\p{L}\p{N}_-]/gu, "_").replace(/^_+|_+$/g, "");
const cleanLiteral = (s) => s.replace(/[\u0000-\u001f\u007f/\\:*?"<>|]/g, "_");
const reelOf = (label) => (/^[A-Za-z][0-9]{3}/.test(label) ? label.slice(0, 4).toUpperCase() : "");

function nameField(name, f) {
  const p2 = (n) => String(n).padStart(2, "0");
  const d = f.at;
  switch (name.trim()) {
    case "日期": case "date": return `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}`;
    case "短日期": case "shortdate": return `${p2(d.getFullYear() % 100)}${p2(d.getMonth() + 1)}${p2(d.getDate())}`;
    case "时间": case "time": return `${p2(d.getHours())}${p2(d.getMinutes())}`;
    case "项目": case "project": return cleanValue(f.project);
    case "卡名": case "card": return cleanValue(f.card);
    case "卷号": case "reel": return reelOf(cleanValue(f.card));
    case "机型": case "camera": return cleanValue(f.camera);
    default: return null;
  }
}

function renderName(template, f) {
  const tpl = template && template.trim() ? template : NAME_TEMPLATE;
  const pieces = [];
  let last = 0;
  for (const m of tpl.matchAll(/\{([^}]*)\}/g)) {
    if (m.index > last) pieces.push({ text: tpl.slice(last, m.index) });
    const v = nameField(m[1], f);
    pieces.push(v === null ? { text: m[0] } : { field: v });
    last = m.index + m[0].length;
  }
  if (last < tpl.length) pieces.push({ text: tpl.slice(last) });
  const isSep = (p) => p.keep && p.text !== undefined && p.text.length > 0 && [...p.text].every((c) => NAME_SEPARATORS.includes(c));
  pieces.forEach((p) => (p.keep = true));
  pieces.forEach((p, i) => {
    if (p.field !== "") return;
    p.keep = false;
    if (pieces[i + 1] && isSep(pieces[i + 1])) pieces[i + 1].keep = false;
    else if (pieces[i - 1] && isSep(pieces[i - 1])) pieces[i - 1].keep = false;
  });
  let name = pieces
    .filter((p) => p.keep)
    .map((p) => (p.text !== undefined ? cleanLiteral(p.text) : p.field))
    .join("");
  const edge = /^[_\-\s.]+|[_\-\s.]+$/g;
  name = name.replace(edge, "");
  const enc = new TextEncoder();
  while (enc.encode(name).length > 160) name = [...name].slice(0, -1).join("").replace(edge, "");
  return name || cleanValue(f.card) || "kaola";
}

function folderName(template = S.settings.naming) {
  const c = card();
  return renderName(template, { project: S.project, card: c?.label || "A003C9X2", camera: c ? c.model : "FX5", at: new Date() });
}

const busy = () => S.phase === "running" || S.phase === "reverifying" || stillsBusy();

// ------------------------------------------------------------------ source panel

function renderSource() {
  const el = $("source");
  const c = card();
  const pills = S.cards.length > 1
    ? `<div class="card-pills">${S.cards.map((x) => `<button class="card-pill${x.id === S.cardId ? " on" : ""}" data-card="${esc(x.id)}"${busy() ? " disabled" : ""}>${esc(x.label)}</button>`).join("")}</div>`
    : "";
  const head = `<div class="ep-head"><span class="ep-label">${t("source")}</span>${pills}<span class="spacer"></span>
    ${c ? `<button class="btn quiet small" id="pickSource"${busy() ? " disabled" : ""}>${t("pick_folder")}</button>` : ""}</div>`;
  if (!c) {
    el.innerHTML = `${head}<div class="empty">${ICON.card}<span>${t("no_card")}</span>
      <button class="btn small" id="pickSource">${t("pick_folder")}</button></div>`;
  } else {
    const k = kinds(c);
    const total = c.items.reduce((a, i) => a + i.bytes, 0) + c.other.bytes;
    const stats = [
      k.v.length ? `<span>${t("videos")} <b class="num">${k.v.length}</b></span>` : "",
      k.p.length ? `<span>${t("photos")} <b class="num">${k.p.length}</b></span>` : "",
      k.a.length ? `<span>${t("audios")} <b class="num">${k.a.length}</b></span>` : "",
      c.other.files ? `<span>${t("others")} <b class="num">${c.other.files}</b></span>` : "",
      `<span><b class="num">${fmtBytes(total)}</b></span>`,
    ].join("");
    el.innerHTML = `${head}
      <div class="ep-title">${esc(c.label)}</div>
      <div class="ep-meta"><span>${esc(c.brand)} ${esc(c.model)}</span><span>${esc(c.format)}</span></div>
      <div class="ep-bottom"><div class="ep-meta">${stats}</div></div>`;
  }
  el.querySelectorAll("[data-card]").forEach((b) => (b.onclick = () => selectCard(b.dataset.card)));
  const pick = $("pickSource");
  if (pick) pick.onclick = pickSource;
}

async function pickSource() {
  const c = await api.pickSource();
  if (!c) return;
  if (!S.cards.some((x) => x.id === c.id)) S.cards.push(c);
  selectCard(c.id);
}

function selectCard(id) {
  if (busy()) return;
  S.cardId = id;
  S.filter = "all";
  resetPicks();
  resetRun();
  renderAll();
}

// ------------------------------------------------------------------ destination panel

function renderDest() {
  const el = $("dest");
  const d = S.dest;
  const head = `<div class="ep-head"><span class="ep-label">${t("dest")}</span><span class="spacer"></span>
    ${d ? `<button class="btn quiet small" id="pickDest"${busy() ? " disabled" : ""}>${t("change")}</button>` : ""}</div>`;
  if (!d) {
    el.innerHTML = `${head}<div class="empty">${ICON.disk}<span>${t("no_dest")}</span>
      <button class="btn small" id="pickDest">${t("pick_dest")}</button></div>`;
  } else {
    const need = card() && S.phase === "idle" ? neededBytes() : 0;
    const short = need > d.free;
    const usedPct = ((d.total - d.free) / d.total) * 100;
    const needPct = Math.min((need / d.total) * 100, 100 - usedPct);
    el.innerHTML = `${head}
      <div class="ep-title medium">${esc(d.volume)}</div>
      <div class="ep-path"><span>${esc(d.path)}</span></div>
      <div class="ep-bottom">
        <div class="space">
          <div class="space-row${short ? " short" : ""}">
            <span>${short ? t("short", { gap: fmtBytes(need - d.free) }) : need ? t("need", { need: fmtBytes(need) }) : ""}</span>
            <span>${t("free", { free: `<b class="num">${fmtBytes(d.free)}</b>` })}</span>
          </div>
          <div class="meter"><i class="used"></i><i class="need${short ? " short" : ""}"></i></div>
        </div>
      </div>
      ${card() ? `<div><span class="folder-chip">${ICON.folder}<span class="mono" id="folderName"></span></span></div>` : ""}`;
    el.querySelector(".meter .used").style.width = `${usedPct}%`;
    el.querySelector(".meter .need").style.width = `${needPct}%`;
    updateFolderName();
  }
  $("pickDest").onclick = async () => {
    const nd = await api.pickDest();
    if (nd) {
      S.dest = nd;
      renderDest();
      renderDock();
    }
  };
}

function updateFolderName() {
  const el = $("folderName");
  if (!el) return;
  el.textContent = S.result?.folder || S.progress?.folder || (card() ? folderName() : "");
}

// ------------------------------------------------------------------ clip grid

function tileHTML(it) {
  const st = S.items.get(it.id);
  const idle = S.phase === "idle";
  const state = st ? st.state : idle ? "" : inJob(it.id) ? "waiting" : "excluded";
  const badge = {
    copying: `<span class="badge copying">${t("st_copying")}</span>`,
    verifying: `<span class="badge verifying">${t("st_verifying")}</span>`,
    done: `<span class="badge done">${ICON.check}${t("st_done")}</span>`,
    error: `<span class="badge error">${ICON.cross}${t("st_error")}</span>`,
    skipped: `<span class="badge skipped">${t("st_skipped")}</span>`,
  }[state] || "";
  const bar = state === "copying" || state === "verifying" ? '<span class="bar"><i></i></span>' : "";
  const over = it.kind === "video" || it.kind === "audio"
    ? `${it.duration ? `<span class="dur num">${fmtClock(it.duration)}</span>` : ""}<span class="ext">${esc(it.ext)}</span>`
    : "";
  const meta = it.kind === "video" ? `${esc(it.res)}${EM}${esc(it.fps)}` : esc(it.ext);
  // thumbnails come as data: URLs (demo) or are read from the card when the tile scrolls into view
  const img = it.thumb
    ? `<img src="${esc(it.thumb)}" alt="" draggable="false">`
    : it.thumbRel
      ? `<img data-thumb="${esc(it.id)}" alt="" draggable="false">`
      : it.kind === "audio"
        ? `<span class="noimg wave">${ICON.wave}</span>`
        : `<span class="noimg">${esc(it.ext)}</span>`;
  const off = picking() && S.unchecked.has(it.id);
  const pick = picking() ? `<span class="pick">${ICON.check}</span>` : "";
  return `<div class="tile ${state}${off ? " off" : ""}" data-id="${esc(it.id)}">
    <div class="thumb">${img}${over}${badge}${bar}${pick}</div>
    <div class="tile-name">${esc(it.name)}</div>
    <div class="tile-meta"><span>${meta}</span><span class="num">${fmtBytes(it.bytes)}</span></div>
  </div>`;
}

// Clips of the running or finished copy (all of them before a copy starts)
let jobIds = [null, null];
function inJob(id) {
  if (!S.job) return true;
  if (jobIds[0] !== S.job.items) jobIds = [S.job.items, new Set(S.job.items)];
  return jobIds[1].has(id);
}

// Groups as shown in the format view (same order as on screen)
function shownGroups() {
  return byFormat(visibleItems());
}

function groupPick(g) {
  const n = g.items.filter((i) => !S.unchecked.has(i.id)).length;
  return n === g.items.length ? "" : n === 0 ? "off" : "some";
}

function groupHeadHTML(g, ix) {
  const st = picking() ? groupPick(g) : "";
  const pick = picking() ? `<span class="pick">${st === "some" ? ICON.dash : ICON.check}</span>` : "";
  return `<div class="group-head ${st}" data-group="${ix}">${pick}<span class="name">${esc(g.ext)}</span><span class="num">${t("n_items", { n: g.items.length })}${EM}${fmtBytes(g.items.reduce((a, i) => a + i.bytes, 0))}</span></div>`;
}

function renderClipsHead() {
  const c = card();
  const head = $("clipsHead");
  if (!c) {
    head.innerHTML = `<span class="title">${t("clips")}</span>`;
    return;
  }
  const k = kinds(c);
  const shown = visibleItems();
  const sel = selectedItems();
  const bytes = sel.reduce((a, i) => a + i.bytes, 0);
  const fb = (f, label, n) =>
    `<button data-f="${f}" class="${S.filter === f ? "on" : ""}"${busy() ? " disabled" : ""}>${label}<span class="count num">${n}</span></button>`;
  const title = k.mixed && !wholeCard()
    ? `<div class="seg" id="filter">${fb("all", t("all"), c.items.length)}${k.v.length ? fb("video", t("only_video"), k.v.length) : ""}${
        k.p.length ? fb("photo", t("only_photo"), k.p.length) : ""}${k.a.length ? fb("audio", t("only_audio"), k.a.length) : ""}</div>`
    : `<span class="title">${k.mixed ? t("all") : k.p.length ? t("photos") : k.a.length ? t("audios") : t("videos")} <span class="num">${c.items.length}</span></span>`;
  const view = `<div class="seg" id="viewSeg">${[["time", t("view_time")], ["format", t("view_format")]]
    .map(([v, label]) => `<button data-v="${v}" class="${S.view === v ? "on" : ""}">${label}</button>`)
    .join("")}</div>`;
  const idle = picking();
  const count = idle && sel.length < shown.length ? t("n_selected", { n: sel.length, total: shown.length }) : t("n_items", { n: sel.length });
  const all = idle && shown.length
    ? `<button class="btn quiet small" id="pickAll">${sel.length === shown.length ? t("select_none") : t("select_all")}</button>`
    : "";
  head.innerHTML = `${title}<span class="spacer"></span>${all}<span class="sum num">${count}${EM}${fmtBytes(bytes)}</span>${view}`;
  head.querySelectorAll("[data-f]").forEach((b) => (b.onclick = () => {
    S.filter = b.dataset.f;
    S.lastPick = null;
    renderClips();
    renderDest();
    renderDock();
  }));
  head.querySelectorAll("[data-v]").forEach((b) => (b.onclick = () => {
    if (S.view === b.dataset.v) return;
    S.view = b.dataset.v;
    store.set("view", S.view);
    renderClips();
  }));
  const pa = $("pickAll");
  if (pa) pa.onclick = () => {
    const none = selectedItems().length === visibleItems().length;
    setPicked(visibleItems().map((i) => i.id), !none);
  };
}

function renderClips() {
  const c = card();
  const grid = $("grid");
  renderClipsHead();
  grid.classList.toggle("picking", picking());
  grid.onclick = onGridClick;
  if (!c) {
    grid.innerHTML = "";
    return;
  }
  const shown = visibleItems();
  if (!shown.length) grid.innerHTML = `<div class="grid-empty">—</div>`;
  else if (S.view === "format") grid.innerHTML = shownGroups().map((g, ix) => groupHeadHTML(g, ix) + g.items.map(tileHTML).join("")).join("");
  else grid.innerHTML = byTime(shown).map(tileHTML).join("");
  hydrateThumbs(grid);
}

// Tick or untick clips, then refresh what depends on the selection (without redrawing thumbnails).
function setPicked(ids, on) {
  for (const id of ids) on ? S.unchecked.delete(id) : S.unchecked.add(id);
  const grid = $("grid");
  grid.querySelectorAll(".tile[data-id]").forEach((el) => el.classList.toggle("off", S.unchecked.has(el.dataset.id)));
  if (S.view === "format") {
    const groups = shownGroups();
    grid.querySelectorAll(".group-head[data-group]").forEach((el) => {
      const g = groups[+el.dataset.group];
      if (g) el.outerHTML = groupHeadHTML(g, +el.dataset.group);
    });
  }
  renderClipsHead();
  renderDest();
  renderDock();
}

function onGridClick(e) {
  if (!picking()) return;
  const gh = e.target.closest(".group-head[data-group]");
  if (gh) {
    const g = shownGroups()[+gh.dataset.group];
    if (g) setPicked(g.items.map((i) => i.id), groupPick(g) !== "");
    return;
  }
  const tile = e.target.closest(".tile[data-id]");
  if (!tile) return;
  const id = tile.dataset.id;
  const on = S.unchecked.has(id);
  let ids = [id];
  if (e.shiftKey && S.lastPick && S.lastPick !== id) {
    // range in the order shown on screen
    const order = [...$("grid").querySelectorAll(".tile[data-id]")].map((el) => el.dataset.id);
    const a = order.indexOf(S.lastPick);
    const b = order.indexOf(id);
    if (a >= 0 && b >= 0) ids = order.slice(Math.min(a, b), Math.max(a, b) + 1);
  }
  S.lastPick = id;
  setPicked(ids, on);
}

const thumbObserver = "IntersectionObserver" in window
  ? new IntersectionObserver((entries) => {
      for (const en of entries) {
        if (en.isIntersecting) {
          thumbObserver.unobserve(en.target);
          loadThumb(en.target);
        }
      }
    }, { root: $("grid"), rootMargin: "300px" })
  : null;

function hydrateThumbs(scope) {
  scope.querySelectorAll("img[data-thumb]:not([src])").forEach((img) => (thumbObserver ? thumbObserver.observe(img) : loadThumb(img)));
}

async function loadThumb(img) {
  const c = card();
  const it = c?.items.find((x) => x.id === img.dataset.thumb);
  if (!it || !it.thumbRel || typeof api.thumb !== "function") return;
  it.thumbLoading ??= api.thumb(c.id, it.thumbRel).then((url) => {
    if (url) it.thumb = url;
    else it.thumbRel = null; // no preview: show the file type instead
    return url;
  });
  const url = await it.thumbLoading;
  if (!img.isConnected || img.dataset.preview) return;
  if (url) img.src = url;
  else img.outerHTML = `<span class="noimg">${esc(it.ext)}</span>`;
}

function updateTile(id) {
  const c = card();
  const it = c && c.items.find((x) => x.id === id);
  const old = it && document.querySelector(`.tile[data-id="${CSS.escape(id)}"]`);
  if (!old) return;
  const st = S.items.get(id);
  const sameState = old.classList.contains(st.state);
  if (sameState && (st.state === "copying" || st.state === "verifying")) {
    const bar = old.querySelector(".bar i");
    if (bar) bar.style.width = `${Math.round((st.frac || 0) * 100)}%`;
    return;
  }
  old.outerHTML = tileHTML(it);
  const fresh = document.querySelector(`.tile[data-id="${CSS.escape(id)}"]`);
  if (fresh) hydrateThumbs(fresh);
  if (st.state === "copying") fresh?.scrollIntoView({ block: "nearest" });
}

// ------------------------------------------------------------------ dock

function renderDock() {
  const el = $("dock");
  const c = card();

  if (S.phase === "idle") {
    const sel = selectedItems();
    const need = neededBytes();
    const short = S.dest && need > S.dest.free;
    const ready = c && S.dest && sel.length && !short;
    el.innerHTML = `
      <input class="field" id="project" placeholder="${t("project_ph")}" value="${esc(S.project)}" spellcheck="false">
      <div class="group"><span class="dock-label">${t("verify")}</span>
        <div class="seg" id="verifySeg">
          <button data-v="fast" class="${S.verify === "fast" ? "on" : ""}">${t("fast")}</button>
          <button data-v="full" class="${S.verify === "full" ? "on" : ""}">${t("full")}</button>
        </div></div>
      <span class="spacer"></span>
      ${c ? `<span class="stat num"><b>${t("n_items", { n: sel.length })}</b>${EM}${fmtBytes(need)}</span>` : ""}
      <button class="btn primary" id="go"${ready ? "" : " disabled"}>${t("start")}</button>`;
    const p = $("project");
    p.oninput = () => {
      S.project = p.value;
      store.set("project", S.project);
      updateFolderName();
    };
    el.querySelectorAll("[data-v]").forEach((b) => (b.onclick = () => {
      S.verify = b.dataset.v;
      renderDock();
    }));
    $("go").onclick = start;
    return;
  }

  if (busy()) {
    const verify = S.phase === "reverifying";
    el.innerHTML = `
      <div class="progress" id="bar"><i></i></div>
      <span class="phase" id="phaseLbl"><span class="dot"></span><span id="phaseTxt"></span></span>
      <span class="details num"><span id="pCount"></span><span id="pRate"></span><span id="pLeft"></span></span>
      <span class="spacer"></span>
      <button class="btn" id="cancel">${t("cancel")}</button>`;
    $("cancel").onclick = confirmCancel;
    if (verify) $("bar").classList.add("verify");
    updateProgress();
    return;
  }

  // done
  const r = S.result;
  let head;
  let buttons;
  if (r.kind === "reverify") {
    head = r.ok
      ? `<span class="result ok">${ICON.check}${t("reverify_ok")}</span>`
      : `<span class="result bad">${ICON.alert}${t("reverify_err", { n: r.bad })}</span>`;
    buttons = `<button class="btn" id="reveal">${t("reveal")}</button>
      <button class="btn primary" id="next">${t("next_card")}</button>`;
  } else if (r.status === "cancelled") {
    head = `<span class="result warn">${t("done_cancel")}</span>`;
    buttons = `<button class="btn primary" id="next">${t("next_card")}</button>`;
  } else if (r.status === "error") {
    head = `<span class="result bad">${ICON.alert}${t("done_err", { n: r.failed })}</span>`;
    // clips that failed can be copied again; other problems (missing clip, card changed) need a look
    buttons = r.failed_ids?.length
      ? `<button class="btn" id="reveal">${t("reveal")}</button>
      <button class="btn primary" id="retry">${t("retry_failed")}</button>`
      : `<button class="btn" id="reveal">${t("reveal")}</button>
      <button class="btn primary" id="next">${t("next_card")}</button>`;
  } else {
    head = `<span class="result ok">${ICON.check}${t("done_ok")}</span>`;
    buttons = `<button class="btn" id="reveal">${t("reveal")}</button>
      ${r.level === "fast" && r.copied ? `<button class="btn" id="reverify">${t("reverify")}</button>` : ""}
      <button class="btn primary" id="next">${t("next_card")}</button>`;
  }
  const parts = [];
  if (r.kind === "reverify") parts.push(t("n_items", { n: r.checked }));
  else {
    parts.push(t("copied_n", { n: `<b>${r.copied}</b>` }));
    if (r.skipped) parts.push(t("skipped_n", { n: `<b>${r.skipped}</b>` }));
    if (r.bytes) parts.push(fmtBytes(r.bytes));
  }
  if (r.seconds) parts.push(t("elapsed", { t: fmtClock(r.seconds) }));
  if (r.kind !== "reverify" && r.status === "ok") parts.push(r.level === "full" ? t("level_full") : t("level_fast"));
  if (r.kind === "reverify" && r.ok) parts.push(t("level_full"));
  el.innerHTML = `${head}<span class="details num">${parts.map((p) => `<span>${p}</span>`).join("")}</span>
    <span class="spacer"></span>${buttons}`;
  const on = (id, fn) => { const b = $(id); if (b) b.onclick = fn; };
  on("reveal", () => api.reveal(`${S.dest.path}/${r.folder}`));
  on("next", nextCard);
  on("retry", retryFailed);
  on("reverify", reverify);
}

function updateProgress() {
  const p = S.progress;
  if (!p || !busy()) return;
  const bar = document.querySelector("#bar i");
  if (bar) bar.style.width = `${p.total ? (p.done / p.total) * 100 : 0}%`;
  const verifying = p.phase === "verify";
  $("bar")?.classList.toggle("verify", verifying);
  $("phaseLbl")?.classList.toggle("verify", verifying);
  const txt = S.phase === "reverifying" ? t("reverifying") : verifying ? t("verifying") : t("copying");
  const set = (id, v) => { const e = $(id); if (e) e.textContent = v; };
  set("phaseTxt", txt);
  set("pCount", p.count ? t("count", { n: p.index || 0, total: p.count }) : t("preparing"));
  set("pRate", p.rate ? t("speed", { v: fmtBytes(p.rate) }) : "");
  const left = p.rate && p.total > p.done ? (p.total - p.done) / p.rate : 0;
  set("pLeft", left > 0.5 ? t("left", { t: fmtClock(left) }) : "");
}

// ------------------------------------------------------------------ flows

function resetRun() {
  S.phase = "idle";
  S.items = new Map();
  S.progress = null;
  S.result = null;
  S.job = null;
}

async function nextCard() {
  resetRun();
  resetPicks();
  S.verify = S.settings.verify;
  if (S.cardsDirty) await reloadCards();
  else renderAll();
}

async function reloadCards() {
  S.cardsDirty = false;
  S.cards = await api.listCards();
  if (!S.cards.some((c) => c.id === S.cardId)) {
    S.cardId = S.cards[0]?.id ?? null;
    resetPicks();
  }
  S.filter = "all";
  resetRun();
  renderAll();
}

async function start() {
  const c = card();
  if (!c || !S.dest) return;
  const job = {
    card_id: c.id,
    items: selectedItems().map((i) => i.id),
    partial: isPartial(),
    filter: S.filter,
    dest: S.dest.path,
    project: S.project,
    folder_name: folderName(),
    folder_template: S.settings.naming,
    verify: S.verify,
    split: S.settings.split,
    layout: wholeCard() ? "mirror" : "flat",
    extras: S.settings.copy === "extras",
    skip: [],
    append_to: null,
  };
  // a whole-card backup always makes a new folder of its own
  const dup = wholeCard() ? null : await api.checkDuplicates(job);
  if (dup && dup.dup.length) {
    if (S.settings.dup === "skip") {
      job.skip = dup.dup;
      job.append_to = dup.folder;
    } else {
      const choice = await askDuplicate(dup);
      if (choice === "cancel") return;
      if (choice === "skip") {
        job.skip = dup.dup;
        job.append_to = dup.folder;
      }
    }
  }
  run(job);
}

function run(job, { keepItems = false } = {}) {
  S.job = job;
  S.phase = "running";
  if (!keepItems) S.items = new Map();
  S.progress = { done: 0, total: 0, folder: job.append_to || job.folder_name };
  S.result = null;
  renderAll();
  api.start(job);
}

function retryFailed() {
  const r = S.result;
  // Retry only the failed clips, into the same folder; clips that already finished keep their state.
  for (const id of r.failed_ids) S.items.delete(id);
  const all = S.job.items;
  const job = { ...S.job, items: r.failed_ids, skip: [], append_to: r.folder, retry: true };
  run(job, { keepItems: true });
  S.job = { ...job, items: all, retry: false }; // later actions (补校验) cover the whole card, not only the retried clips
}

function reverify() {
  const r = S.result;
  const ids = S.job.items.filter((id) => S.items.get(id)?.state === "done");
  S.phase = "reverifying";
  S.items = new Map();
  S.progress = { done: 0, total: 0, folder: r.folder };
  S.reverifyOf = r;
  renderAll();
  api.reverify({ card_id: S.job.card_id, dest: S.job.dest, folder: r.folder, items: ids });
}

api.onEvent((e) => {
  if (e.type.startsWith("still")) return onStillEvent(e);
  if (e.type === "fatal" && stillsBusy()) return stillsFatal(e.message);
  switch (e.type) {
    case "started":
    case "reverify_started":
      S.progress = { ...S.progress, total_bytes: e.total_bytes, count: e.total_items, folder: e.folder, done: 0, total: 0 };
      updateFolderName();
      break;
    case "item": {
      const prev = S.items.get(e.id);
      S.items.set(e.id, { state: e.state, frac: e.frac ?? prev?.frac ?? 0 });
      updateTile(e.id);
      const kept = $("cancelDone"); // live count while the cancel dialog is open
      if (kept && e.state === "done") {
        kept.textContent = t("n_items", { n: [...S.items.values()].filter((s) => s.state === "done").length });
      }
      break;
    }
    case "progress":
      S.progress = {
        ...S.progress,
        done: e.done,
        total: e.total,
        phase: e.phase,
        index: e.index,
        count: e.count,
        rate: e.rate,
      };
      updateProgress();
      break;
    case "finished":
      S.phase = "done";
      S.result = { kind: "copy", ...e, folder: e.folder || S.progress?.folder };
      // A cancelled run keeps the tiles that finished; the rest go back to plain.
      if (e.status === "cancelled") {
        for (const [id, st] of S.items) if (st.state === "copying" || st.state === "verifying") S.items.delete(id);
      }
      renderAll();
      break;
    case "reverify_finished":
      S.phase = "done";
      S.result = { kind: "reverify", ...e, level: "full" };
      refreshDest();
      renderAll();
      break;
    case "fatal": {
      // the task stopped before or while running: back to where the user was
      const wasReverify = S.phase === "reverifying" && S.reverifyOf;
      if (wasReverify) {
        S.phase = "done";
        S.result = S.reverifyOf;
      } else {
        resetRun();
      }
      renderAll();
      showError(e.message);
      break;
    }
  }
  if (e.type === "finished") refreshDest();
});

async function refreshDest() {
  if (S.dest && typeof api.refreshDest === "function") {
    S.dest = (await api.refreshDest(S.dest.path)) || S.dest;
    renderDest();
  }
}

api.onCardsChanged(async (what) => {
  if (what === "space") {
    S.dest = await api.defaultDest();
    renderDest();
    renderDock();
    return;
  }
  // never pull the results away while they are on screen: refresh on "拷下一张"
  if (busy() || S.phase === "done" || T.phase === "done") {
    S.cardsDirty = true;
    return;
  }
  await reloadCards();
});

// ------------------------------------------------------------------ sheets

function sheet(html, { wide = false, onClose } = {}) {
  const layer = $("layer");
  layer.innerHTML = `<div class="scrim"><div class="sheet${wide ? " wide" : ""}" role="dialog" aria-modal="true">${html}</div></div>`;
  const close = (v) => {
    layer.innerHTML = "";
    document.removeEventListener("keydown", key);
    onClose?.(v);
  };
  const key = (ev) => {
    if (ev.key === "Escape") close("cancel");
  };
  document.addEventListener("keydown", key);
  layer.querySelector(".scrim").addEventListener("mousedown", (ev) => {
    if (ev.target.classList.contains("scrim")) close("cancel");
  });
  return { root: layer.querySelector(".sheet"), close };
}

function askDuplicate(dup) {
  return new Promise((resolve) => {
    const none = dup.fresh.length === 0;
    const { root, close } = sheet(`
      <h2>${t("dup_title")}</h2>
      <div class="rows">
        <div class="row"><span class="k">${t("dup_when")}</span><span class="v num">${esc(fmtDate(dup.date))}</span></div>
        <div class="row"><span class="k">${t("dup_where")}</span><span class="v mono">${esc(dup.folder)}</span></div>
        <div class="row"><span class="k">${t("dup_exist")}</span><span class="v num">${t("n_items", { n: dup.dup.length })}</span></div>
        <div class="row"><span class="k">${t("dup_new")}</span><span class="v num accent">${none ? t("dup_none_new") : t("n_items", { n: dup.fresh.length })}</span></div>
      </div>
      <div class="actions">
        <button class="btn quiet left" data-a="cancel">${t("cancel")}</button>
        <button class="btn${none ? " primary" : ""}" data-a="all">${t("dup_all")}</button>
        ${none ? "" : `<button class="btn primary" data-a="skip">${t("dup_skip")}</button>`}
      </div>`, { wide: true, onClose: resolve });
    root.querySelectorAll("[data-a]").forEach((b) => (b.onclick = () => close(b.dataset.a)));
    root.querySelector(".btn.primary")?.focus();
  });
}

function showError(message) {
  const { root, close } = sheet(`
    <h2>${t("fatal_title")}</h2>
    <div class="rows"><div class="row"><span class="k wrap">${esc(message)}</span></div></div>
    <div class="actions"><button class="btn primary" data-a="ok">${t("got_it")}</button></div>`);
  root.querySelector('[data-a="ok"]').onclick = () => close();
  root.querySelector('[data-a="ok"]').focus();
}

function confirmCancel() {
  const done = [...S.items.values()].filter((s) => s.state === "done").length;
  const { root, close } = sheet(`
    <h2>${t("cancel_title")}</h2>
    <div class="rows"><div class="row"><span class="k">${t("cancel_kept")}</span><span class="v num" id="cancelDone">${t("n_items", { n: done })}</span></div></div>
    <div class="actions">
      <button class="btn" data-a="keep">${t("keep_going")}</button>
      <button class="btn danger" data-a="stop">${t("stop")}</button>
    </div>`);
  root.querySelector('[data-a="keep"]').onclick = () => close("keep");
  root.querySelector('[data-a="stop"]').onclick = () => {
    close("stop");
    api.cancel();
  };
  root.querySelector('[data-a="keep"]').focus();
}

function openSettings() {
  const seg = (key, choices) => `<div class="seg" data-key="${key}">${choices
    .map(([v, label]) => `<button data-v="${v}" class="${String(S.settings[key]) === v ? "on" : ""}">${label}</button>`)
    .join("")}</div>`;
  const { root, close } = sheet(`
    <h2>${t("settings")}</h2>
    <div class="rows">
      <div class="row"><span class="k">${t("set_copy")}</span>${seg("copy", [["footage", t("set_copy_footage")], ["extras", t("set_copy_extras")], ["card", t("set_copy_card")]])}</div>
      <div class="row"><span class="k">${t("set_dup")}</span>${seg("dup", [["ask", t("set_dup_ask")], ["skip", t("set_dup_skip")]])}</div>
      <div class="row"><span class="k">${t("set_verify")}</span>${seg("verify", [["fast", t("fast")], ["full", t("full")]])}</div>
      <div class="row"><span class="k">${t("set_split")}</span>${seg("split", [["true", t("set_split_on")], ["false", t("set_split_off")]])}</div>
    </div>
    <div class="section-label">${t("set_naming")}</div>
    <div class="rows naming">
      <input class="field mono" id="tpl" value="${esc(S.settings.naming)}" spellcheck="false" autocomplete="off">
      <div class="tokens">${NAME_FIELDS.map(([zh]) => `<button class="token" data-tok="${zh}">${zh}</button>`).join("")}</div>
      <div class="row"><span class="k">${t("set_naming_preview")}</span><span class="v mono grow" id="tplPreview"></span>
        <button class="btn quiet small" data-a="tplReset">${t("set_naming_reset")}</button></div>
    </div>
    ${stillsSettingsHTML()}
    <div class="section-label">${t("about")}</div>
    <div class="rows">
      <div class="row"><span class="k">${t("app")}</span><span class="v num">${t("version", { v: VERSION })}</span></div>
      <div class="row"><span class="k">Bandua</span><span class="v">Domingo Olmo Martin${EM}MIT</span></div>
      <div class="row"><span class="k">FFmpeg</span><span class="v">7.1.2${EM}LGPL 2.1</span></div>
    </div>
    <div class="actions">
      <button class="btn quiet left" data-a="license">${t("license")}</button>
      <button class="btn primary" data-a="close">${t("close")}</button>
    </div>`, { wide: true });
  root.querySelectorAll(".seg[data-key]").forEach((g) => {
    g.querySelectorAll("button").forEach((b) => (b.onclick = () => {
      const key = g.dataset.key;
      const raw = b.dataset.v;
      S.settings[key] = key === "split" ? raw === "true" : raw;
      store.set("settings", S.settings);
      g.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b));
      if (key === "verify" && S.phase === "idle") {
        S.verify = raw;
        renderDock();
      }
      if (key === "copy" && S.phase === "idle" && S.mode !== "stills") {
        S.filter = "all";
        renderClips();
        renderDest();
        renderDock();
      }
    }));
  });
  const tpl = root.querySelector("#tpl");
  const preview = root.querySelector("#tplPreview");
  const saveTpl = () => {
    S.settings.naming = tpl.value;
    store.set("settings", S.settings);
    preview.textContent = folderName();
    preview.title = preview.textContent;
    updateFolderName();
  };
  tpl.oninput = saveTpl;
  root.querySelectorAll(".token").forEach((b) => (b.onclick = () => {
    const ins = `{${b.dataset.tok}}`;
    const a = tpl.selectionStart ?? tpl.value.length;
    const z = tpl.selectionEnd ?? a;
    tpl.value = tpl.value.slice(0, a) + ins + tpl.value.slice(z);
    tpl.focus();
    tpl.setSelectionRange(a + ins.length, a + ins.length);
    saveTpl();
  }));
  root.querySelector('[data-a="tplReset"]').onclick = () => {
    tpl.value = NAME_TEMPLATE;
    saveTpl();
  };
  saveTpl();
  bindStillsSettings(root, () => {
    close();
    openSettings();
  });
  root.querySelector('[data-a="license"]').onclick = () => api.openLicense();
  root.querySelector('[data-a="close"]').onclick = () => close();
}

// ------------------------------------------------------------------ boot

function renderMode() {
  const el = $("modeSeg");
  if (!el) return;
  el.innerHTML = [["copy", t("mode_copy")], ["stills", t("mode_stills")]]
    .map(([m, label]) => `<button data-m="${m}" class="${S.mode === m ? "on" : ""}"${busy() && S.mode !== m ? " disabled" : ""}>${label}</button>`)
    .join("");
  el.querySelectorAll("[data-m]").forEach((b) => (b.onclick = () => {
    if (S.mode === b.dataset.m || busy()) return;
    S.mode = b.dataset.m;
    store.set("mode", S.mode);
    if (S.mode === "stills") stillsRefreshOut();
    renderAll();
  }));
}

function renderAll() {
  renderMode();
  if (S.mode === "stills") {
    renderStills();
    return;
  }
  renderSource();
  renderDest();
  renderClips();
  renderDock();
}

async function init() {
  if (!api.demo) document.body.classList.add("in-app");
  $("settingsBtn").onclick = openSettings;
  stillsInit();
  S.cards = await api.listCards();
  S.cardId = S.cards[0]?.id ?? null;
  S.dest = await api.defaultDest();
  if (S.mode === "stills") stillsRefreshOut();
  renderAll();
}

init();
