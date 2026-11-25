// 考拉考卡 still frames page: one still per clip (XAVC S / HS and other ordinary video; X-OCN
// and other camera RAW cannot be decoded and are shown but not selectable).
//
// Shares the card list, the clip views and the sheets with app.js (loaded after this file; every
// app.js name is only used inside functions). The page draws into the same four regions as the
// copy page: source, destination ("存到": where the stills go), clip grid and dock.
"use strict";

const STILL_PREVIEW_JOBS = 2; // previews decoded at the same time

const T = {
  cardId: null, // card the picks and previews below belong to
  unchecked: new Set(), // clips left out (all supported clips are in by default)
  lastPick: null,
  at: 0, // seconds into each clip
  format: "jpg", // jpg | tiff
  luts: [], // paths of the LUTs the user added
  lut: null, // path of the chosen LUT, null for the camera's own look
  ready: null, // ffmpeg available (null until asked)
  out: null, // { path, auto } folder the stills go to; auto = the card's copy folder
  outPicked: null, // folder picked for this card only, overrides the setting
  phase: "idle", // idle | running | done
  items: new Map(), // id -> state while exporting
  progress: null, // { index, total }
  result: null,
  previews: new Map(), // id -> data URL of the frame at T.at
  previewGen: 0,
};

function stillsInit() {
  T.at = store.get("stills.at", 2);
  T.format = store.get("stills.format", "jpg");
  T.luts = store.get("stills.luts", []);
  T.lut = store.get("stills.lut", null);
  if (T.lut && !T.luts.includes(T.lut)) T.lut = null;
}

const stillsBusy = () => T.phase === "running";

// Clips shown on this page: videos only (photos have no frames to take)
function stillVideos() {
  const c = card();
  return c ? c.items.filter((i) => i.kind === "video") : [];
}
const stillPickable = (it) => it.stills !== false;
const stillSelected = () => stillVideos().filter((i) => stillPickable(i) && !T.unchecked.has(i.id));

// Card switched (or the page opened on another card): picks, previews and folder start over.
function stillsSyncCard() {
  const c = card();
  const id = c ? c.id : null;
  if (T.cardId === id) return false;
  T.cardId = id;
  T.unchecked = new Set();
  T.lastPick = null;
  T.outPicked = null;
  T.previews = new Map();
  T.previewGen++;
  if (T.phase !== "running") stillsResetRun();
  return true;
}

function stillsResetRun() {
  T.phase = "idle";
  T.items = new Map();
  T.progress = null;
  T.result = null;
}

// Where the stills go: a folder picked for this card, else the setting (the card's copy folder,
// or a fixed folder).
async function stillsRefreshOut() {
  const c = card();
  if (T.ready === null && typeof api.stillsReady === "function") T.ready = await api.stillsReady();
  if (!c) {
    T.out = null;
  } else if (T.outPicked) {
    T.out = { path: T.outPicked, auto: false };
  } else if (S.settings.stillsDir === "fixed") {
    T.out = S.settings.stillsFixed ? { path: S.settings.stillsFixed, auto: false } : null;
  } else {
    const p = await api.stillsDefaultDir(c.path, S.dest?.path || null);
    T.out = p ? { path: p, auto: true } : null;
  }
  if (S.mode === "stills") {
    renderStillsDest();
    renderStillsDock();
  }
}

// ------------------------------------------------------------------ render

function renderStills() {
  if (stillsSyncCard()) stillsRefreshOut();
  renderMode();
  renderSource();
  renderStillsDest();
  renderStillsClips();
  renderStillsDock();
}

function renderStillsDest() {
  const el = $("dest");
  const o = T.out;
  const head = `<div class="ep-head"><span class="ep-label">${t("stills_to")}</span><span class="spacer"></span>
    ${o ? `<button class="btn quiet small" id="pickOut"${stillsBusy() ? " disabled" : ""}>${t("change")}</button>` : ""}</div>`;
  if (!o) {
    const why = card() && S.settings.stillsDir !== "fixed" ? t("stills_no_copy") : t("no_dest");
    el.innerHTML = `${head}<div class="empty">${ICON.folder}<span>${why}</span>
      <button class="btn small" id="pickOut"${card() ? "" : " disabled"}>${t("pick_folder")}</button></div>`;
  } else {
    const parts = o.path.split("/").filter(Boolean);
    const title = o.auto && parts.length > 1 ? parts[parts.length - 2] : parts[parts.length - 1] || o.path;
    el.innerHTML = `${head}
      <div class="ep-title medium">${esc(title)}</div>
      <div class="ep-path"><span>${esc(o.path)}</span></div>`;
  }
  const b = $("pickOut");
  if (b) b.onclick = async () => {
    const p = await api.pickStillsDir(T.out?.path || null);
    if (!p) return;
    T.outPicked = p;
    stillsRefreshOut();
  };
}

function stillTileHTML(it) {
  const idle = T.phase === "idle";
  const ok = stillPickable(it);
  const st = T.items.get(it.id);
  const state = !ok ? "unsupported" : st ? st : idle ? "" : T.job?.has(it.id) ? "waiting" : "excluded";
  const badge = {
    unsupported: `<span class="badge skipped">${t("st_unsupported")}</span>`,
    exporting: `<span class="badge copying">${t("st_exporting")}</span>`,
    done: `<span class="badge done">${ICON.check}${t("st_done")}</span>`,
    error: `<span class="badge error">${ICON.cross}${t("st_error")}</span>`,
  }[state] || "";
  const preview = T.previews.get(it.id);
  const img = preview
    ? `<img src="${esc(preview)}" alt="" draggable="false">`
    : it.thumb
      ? `<img src="${esc(it.thumb)}" alt="" draggable="false">`
      : it.thumbRel
        ? `<img data-thumb="${esc(it.id)}" alt="" draggable="false">`
        : `<span class="noimg">${esc(it.ext)}</span>`;
  const off = idle && ok && T.unchecked.has(it.id);
  const pick = idle && ok ? `<span class="pick">${ICON.check}</span>` : "";
  return `<div class="tile ${state}${off ? " off" : ""}" data-id="${esc(it.id)}">
    <div class="thumb">${img}<span class="dur num">${fmtClock(it.duration)}</span><span class="ext">${esc(it.ext)}</span>${badge}${pick}</div>
    <div class="tile-name">${esc(it.name)}</div>
    <div class="tile-meta"><span>${esc(it.res)}${EM}${esc(it.fps)}</span><span class="num">${fmtBytes(it.bytes)}</span></div>
  </div>`;
}

function stillGroupPick(g) {
  const items = g.items.filter(stillPickable);
  if (!items.length) return "na";
  const n = items.filter((i) => !T.unchecked.has(i.id)).length;
  return n === items.length ? "" : n === 0 ? "off" : "some";
}

function stillGroupHeadHTML(g, ix) {
  const st = T.phase === "idle" ? stillGroupPick(g) : "na";
  const pick = st !== "na" ? `<span class="pick">${st === "some" ? ICON.dash : ICON.check}</span>` : "";
  return `<div class="group-head ${st}" data-group="${ix}">${pick}<span class="name">${esc(g.ext)}</span><span class="num">${t("n_items", { n: g.items.length })}${EM}${fmtBytes(g.items.reduce((a, i) => a + i.bytes, 0))}</span></div>`;
}

function renderStillsHead() {
  const head = $("clipsHead");
  const c = card();
  if (!c) {
    head.innerHTML = `<span class="title">${t("clips")}</span>`;
    return;
  }
  const vids = stillVideos();
  const pickable = vids.filter(stillPickable);
  const sel = stillSelected();
  const idle = T.phase === "idle";
  const count = idle && sel.length < pickable.length ? t("n_selected", { n: sel.length, total: pickable.length }) : t("n_items", { n: sel.length });
  const all = idle && pickable.length
    ? `<button class="btn quiet small" id="pickAll">${sel.length === pickable.length ? t("select_none") : t("select_all")}</button>`
    : "";
  const view = `<div class="seg" id="viewSeg">${[["time", t("view_time")], ["format", t("view_format")]]
    .map(([v, label]) => `<button data-v="${v}" class="${S.view === v ? "on" : ""}">${label}</button>`)
    .join("")}</div>`;
  head.innerHTML = `<span class="title">${t("videos")} <span class="num">${vids.length}</span></span>
    <span class="spacer"></span>${all}<span class="sum num">${count}</span>${view}`;
  head.querySelectorAll("[data-v]").forEach((b) => (b.onclick = () => {
    if (S.view === b.dataset.v) return;
    S.view = b.dataset.v;
    store.set("view", S.view);
    renderStillsClips();
  }));
  const pa = $("pickAll");
  if (pa) pa.onclick = () => stillSetPicked(pickable.map((i) => i.id), sel.length !== pickable.length);
}

function renderStillsClips() {
  const grid = $("grid");
  renderStillsHead();
  grid.classList.toggle("picking", T.phase === "idle");
  grid.onclick = onStillsGridClick;
  if (!card()) {
    grid.innerHTML = "";
    return;
  }
  const vids = stillVideos();
  if (!vids.length) grid.innerHTML = `<div class="grid-empty">—</div>`;
  else if (S.view === "format") grid.innerHTML = byFormat(vids).map((g, ix) => stillGroupHeadHTML(g, ix) + g.items.map(stillTileHTML).join("")).join("");
  else grid.innerHTML = byTime(vids).map(stillTileHTML).join("");
  hydrateThumbs(grid);
  stillsLoadPreviews();
}

function stillSetPicked(ids, on) {
  for (const id of ids) on ? T.unchecked.delete(id) : T.unchecked.add(id);
  const grid = $("grid");
  grid.querySelectorAll(".tile[data-id]").forEach((el) => el.classList.toggle("off", T.unchecked.has(el.dataset.id)));
  if (S.view === "format") {
    const groups = byFormat(stillVideos());
    grid.querySelectorAll(".group-head[data-group]").forEach((el) => {
      const g = groups[+el.dataset.group];
      if (g) el.outerHTML = stillGroupHeadHTML(g, +el.dataset.group);
    });
  }
  renderStillsHead();
  renderStillsDock();
}

function onStillsGridClick(e) {
  if (T.phase !== "idle") return;
  const gh = e.target.closest(".group-head[data-group]");
  if (gh) {
    const g = byFormat(stillVideos())[+gh.dataset.group];
    const st = g ? stillGroupPick(g) : "na";
    if (st !== "na") stillSetPicked(g.items.filter(stillPickable).map((i) => i.id), st !== "");
    return;
  }
  const tile = e.target.closest(".tile[data-id]");
  if (!tile || tile.classList.contains("unsupported")) return;
  const id = tile.dataset.id;
  const on = T.unchecked.has(id);
  let ids = [id];
  if (e.shiftKey && T.lastPick && T.lastPick !== id) {
    const order = [...$("grid").querySelectorAll(".tile[data-id]:not(.unsupported)")].map((el) => el.dataset.id);
    const a = order.indexOf(T.lastPick);
    const b = order.indexOf(id);
    if (a >= 0 && b >= 0) ids = order.slice(Math.min(a, b), Math.max(a, b) + 1);
  }
  T.lastPick = id;
  stillSetPicked(ids, on);
}

// The frame each clip would give at T.at, decoded small, a couple at a time, in screen order.
function stillsLoadPreviews() {
  if (typeof api.stillPreview !== "function" || !T.ready) return;
  const c = card();
  if (!c) return;
  const gen = T.previewGen;
  const at = T.at;
  const todo = [...$("grid").querySelectorAll(".tile[data-id]:not(.unsupported)")]
    .map((el) => el.dataset.id)
    .filter((id) => !T.previews.has(id));
  let next = 0;
  const worker = async () => {
    while (next < todo.length && gen === T.previewGen && card()?.id === c.id) {
      const id = todo[next++];
      const url = await api.stillPreview(c.id, id, at).catch(() => null);
      if (gen !== T.previewGen || !url) continue;
      T.previews.set(id, url);
      const img = document.querySelector(`.tile[data-id="${CSS.escape(id)}"] .thumb img, .tile[data-id="${CSS.escape(id)}"] .thumb .noimg`);
      if (!img) continue;
      if (img.tagName === "IMG") {
        img.dataset.preview = "1"; // the camera's own thumbnail must not replace it
        img.src = url;
      } else img.outerHTML = `<img src="${esc(url)}" alt="" draggable="false">`;
    }
  };
  for (let i = 0; i < STILL_PREVIEW_JOBS; i++) worker();
}

let previewTimer = null;
function stillsSetAt(v) {
  const n = Number(v);
  if (!Number.isFinite(n) || n < 0) return;
  T.at = Math.round(n * 100) / 100;
  store.set("stills.at", T.at);
  clearTimeout(previewTimer);
  previewTimer = setTimeout(() => {
    T.previews = new Map();
    T.previewGen++;
    stillsLoadPreviews();
  }, 500);
}

const lutName = (p) => (p ? p.split("/").pop().replace(/\.cube$/i, "") : t("color_none"));

function renderStillsDock() {
  const el = $("dock");
  const c = card();
  if (T.phase === "idle") {
    const sel = stillSelected();
    const ready = c && T.out && sel.length && T.ready !== false;
    el.innerHTML = `
      <div class="group"><span class="dock-label">${t("at_before")}</span>
        <input class="field num at-field" id="stillAt" type="number" min="0" step="0.5" value="${T.at}">
        <span class="dock-label">${t("at_after")}</span></div>
      <div class="group"><span class="dock-label">${t("still_format")}</span>
        <div class="seg" id="fmtSeg">
          <button data-f="jpg" class="${T.format === "jpg" ? "on" : ""}">JPG</button>
          <button data-f="tiff" class="${T.format === "tiff" ? "on" : ""}">TIFF 16 位</button>
        </div></div>
      <div class="group"><span class="dock-label">${t("color")}</span>
        <button class="btn small lut-btn" id="lutBtn" title="${esc(T.lut || "")}">${esc(lutName(T.lut))}</button></div>
      <span class="spacer"></span>
      ${T.ready === false ? `<span class="warning">${t("no_ffmpeg")}</span>` : c ? `<span class="stat num"><b>${t("n_items", { n: sel.length })}</b></span>` : ""}
      <button class="btn primary" id="goStills"${ready ? "" : " disabled"}>${t("export_start")}</button>`;
    const at = $("stillAt");
    at.oninput = () => stillsSetAt(at.value);
    at.onchange = () => { at.value = T.at; };
    el.querySelectorAll("[data-f]").forEach((b) => (b.onclick = () => {
      T.format = b.dataset.f;
      store.set("stills.format", T.format);
      renderStillsDock();
    }));
    $("lutBtn").onclick = openLutSheet;
    $("goStills").onclick = startStills;
    return;
  }
  if (T.phase === "running") {
    const p = T.progress || { index: 0, total: 0 };
    el.innerHTML = `
      <div class="progress" id="bar"><i></i></div>
      <span class="phase"><span class="dot"></span><span>${t("exporting")}</span></span>
      <span class="details num"><span>${p.total ? t("count", { n: Math.min(p.index + 1, p.total), total: p.total }) : t("preparing")}</span></span>
      <span class="spacer"></span>
      <button class="btn" id="cancelStills">${t("cancel")}</button>`;
    // set from script: the app's content policy blocks style="" in markup
    el.querySelector("#bar i").style.width = `${p.total ? (p.index / p.total) * 100 : 0}%`;
    $("cancelStills").onclick = () => api.cancel();
    return;
  }
  const r = T.result;
  const head = r.cancelled
    ? `<span class="result warn">${t("stills_cancelled")}</span>`
    : r.failed
      ? `<span class="result bad">${ICON.alert}${t("stills_done_err", { n: r.failed })}</span>`
      : `<span class="result ok">${ICON.check}${t("stills_done")}</span>`;
  const parts = [t("exported_n", { n: `<b>${r.done}</b>` })];
  if (r.seconds) parts.push(t("elapsed", { t: fmtClock(r.seconds) }));
  el.innerHTML = `${head}<span class="details num">${parts.map((x) => `<span>${x}</span>`).join("")}</span>
    <span class="spacer"></span>
    ${r.failed ? `<button class="btn" id="showFailed">${t("show_failed")}</button>` : ""}
    ${r.done ? `<button class="btn" id="revealStills">${t("reveal")}</button>` : ""}
    <button class="btn primary" id="stillsFinish">${t("finish")}</button>`;
  const on = (id, fn) => { const b = $(id); if (b) b.onclick = fn; };
  on("showFailed", showStillFailures);
  on("revealStills", () => api.reveal(r.results.find((x) => x.ok)?.path || r.out_dir));
  on("stillsFinish", async () => {
    stillsResetRun();
    if (S.cardsDirty) await reloadCards();
    else renderAll();
  });
}

// ------------------------------------------------------------------ LUT, failures

function openLutSheet() {
  const row = (p) => `<div class="row pickrow${(T.lut || null) === p ? " on" : ""}" data-lut="${esc(p || "")}">
      <span class="k${p ? "" : " plain"}" title="${esc(p || "")}">${esc(lutName(p))}</span>
      <span class="v">${(T.lut || null) === p ? ICON.check : ""}</span>
      ${p ? `<button class="btn quiet small" data-remove="${esc(p)}">${t("lut_remove")}</button>` : ""}
    </div>`;
  const { root, close } = sheet(`
    <h2>${t("color")}</h2>
    <div class="rows lut-list">${[null, ...T.luts].map(row).join("")}</div>
    <div class="actions">
      <button class="btn quiet left" data-a="add">${t("lut_add")}</button>
      <button class="btn primary" data-a="close">${t("close")}</button>
    </div>`);
  root.querySelectorAll("[data-lut]").forEach((r) => (r.onclick = (ev) => {
    if (ev.target.closest("[data-remove]")) return;
    T.lut = r.dataset.lut || null;
    store.set("stills.lut", T.lut);
    close();
    renderStillsDock();
  }));
  root.querySelectorAll("[data-remove]").forEach((b) => (b.onclick = () => {
    const p = b.dataset.remove;
    T.luts = T.luts.filter((x) => x !== p);
    if (T.lut === p) T.lut = null;
    store.set("stills.luts", T.luts);
    store.set("stills.lut", T.lut);
    close();
    renderStillsDock();
    openLutSheet();
  }));
  root.querySelector('[data-a="add"]').onclick = async () => {
    const p = await api.pickLut();
    if (!p) return;
    if (!T.luts.includes(p)) T.luts.push(p);
    T.lut = p;
    store.set("stills.luts", T.luts);
    store.set("stills.lut", T.lut);
    close();
    renderStillsDock();
  };
  root.querySelector('[data-a="close"]').onclick = () => close();
}

function showStillFailures() {
  const bad = T.result.results.filter((r) => !r.ok);
  const { root, close } = sheet(`
    <h2>${t("failed_title")}</h2>
    <div class="rows">${bad.map((r) => `<div class="row"><span class="k wrap"><b>${esc(r.name)}</b>${EM}${esc(r.error || "")}</span></div>`).join("")}</div>
    <div class="actions"><button class="btn primary" data-a="ok">${t("got_it")}</button></div>`, { wide: true });
  root.querySelector('[data-a="ok"]').onclick = () => close();
}

// ------------------------------------------------------------------ run

function startStills() {
  const c = card();
  const ids = stillSelected().map((i) => i.id);
  if (!c || !T.out || !ids.length) return;
  T.phase = "running";
  T.job = new Set(ids);
  T.items = new Map();
  T.progress = { index: 0, total: ids.length };
  T.result = null;
  renderStills();
  api.startStills({ source: c.path, items: ids, at_s: T.at, format: T.format, lut: T.lut, out_dir: T.out.path });
}

function onStillEvent(e) {
  switch (e.type) {
    case "stills_started":
      T.progress = { index: 0, total: e.total };
      break;
    case "still_item":
      T.items.set(e.id, "exporting");
      T.progress = { ...T.progress, index: e.index };
      break;
    case "still_done":
      T.items.set(e.result.id, e.result.ok ? "done" : "error");
      T.progress = { ...T.progress, index: e.index + 1 };
      break;
    case "stills_finished":
      T.phase = "done";
      T.result = e.summary;
      // clips that were waiting when the export stopped go back to plain
      for (const id of T.job || []) if (T.items.get(id) === "exporting") T.items.delete(id);
      break;
  }
  if (S.mode !== "stills") return;
  if (e.type === "still_item" || e.type === "still_done") {
    const id = e.type === "still_item" ? e.id : e.result.id;
    const it = card()?.items.find((x) => x.id === id);
    const old = it && document.querySelector(`.tile[data-id="${CSS.escape(id)}"]`);
    if (old) {
      old.outerHTML = stillTileHTML(it);
      const fresh = document.querySelector(`.tile[data-id="${CSS.escape(id)}"]`);
      if (fresh) {
        hydrateThumbs(fresh);
        if (e.type === "still_item") fresh.scrollIntoView({ block: "nearest" });
      }
    }
    renderStillsDock();
  } else {
    renderStills();
  }
}

// A task that stopped before or while running: back to where the user was.
function stillsFatal(message) {
  stillsResetRun();
  if (S.mode === "stills") renderStills();
  showError(message);
}

// ------------------------------------------------------------------ settings rows

function stillsSettingsHTML() {
  const fixed = S.settings.stillsDir === "fixed";
  return `
    <div class="section-label">${t("set_stills")}</div>
    <div class="rows">
      <div class="row"><span class="k">${t("set_stills_dir")}</span>
        <div class="seg" id="stillsDirSeg">
          <button data-v="copy" class="${fixed ? "" : "on"}">${t("set_stills_copy")}</button>
          <button data-v="fixed" class="${fixed ? "on" : ""}">${t("set_stills_fixed")}</button>
        </div></div>
      ${fixed ? `<div class="row"><span class="v mono grow" title="${esc(S.settings.stillsFixed || "")}">${esc(S.settings.stillsFixed || t("set_stills_none"))}</span>
        <button class="btn quiet small" id="stillsFixedPick">${t("set_stills_pick")}</button></div>` : ""}
    </div>`;
}

function bindStillsSettings(root, reopen) {
  root.querySelectorAll("#stillsDirSeg [data-v]").forEach((b) => (b.onclick = () => {
    if (S.settings.stillsDir === b.dataset.v || (!S.settings.stillsDir && b.dataset.v === "copy")) return;
    S.settings.stillsDir = b.dataset.v;
    store.set("settings", S.settings);
    T.outPicked = null;
    stillsRefreshOut();
    reopen();
  }));
  const pick = root.querySelector("#stillsFixedPick");
  if (pick) pick.onclick = async () => {
    const p = await api.pickStillsDir(S.settings.stillsFixed || null);
    if (!p) return;
    S.settings.stillsFixed = p;
    store.set("settings", S.settings);
    T.outPicked = null;
    stillsRefreshOut();
    reopen();
  };
}
