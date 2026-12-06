// 考拉考卡 backend for the desktop app: talks to the Rust engine (src-tauri) and turns its
// per-file events into the per-clip events the interface uses. Same interface as demo.js.
"use strict";

function tauriBackend() {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const listeners = [];
  const cardListeners = [];
  const emit = (e) => listeners.forEach((cb) => cb(e));
  const cards = new Map(); // card path -> { card (interface shape), inv (engine inventory) }
  const manual = new Set(); // folders picked by hand (not auto-detected volumes)
  let volumesKey = "";
  let lastDup = null;
  let lastSummary = null;
  let run = null;

  const remember = {
    get(k) {
      try { return JSON.parse(localStorage.getItem("kaola." + k)); } catch { return null; }
    },
    set(k, v) {
      try { localStorage.setItem("kaola." + k, JSON.stringify(v)); } catch { /* storage unavailable */ }
    },
  };

  function toCard(path, inv) {
    const other = inv.files.filter((f) => f.kind === "other");
    return {
      id: path,
      path,
      label: inv.card.label,
      brand: inv.brand || "",
      model: inv.card.model || "",
      format: inv.card.format || "",
      items: inv.items.map((it) => ({
        id: it.id,
        name: it.name,
        kind: it.kind,
        ext: it.ext,
        duration: it.duration_s ?? 0,
        res: it.res,
        fps: it.fps,
        bytes: it.bytes,
        files: it.files.length,
        time: it.time || 0,
        stills: it.stills !== false,
        thumb: null,
        thumbRel: it.thumb,
      })),
      other: { files: other.length, bytes: other.reduce((a, f) => a + f.size, 0) },
      total: inv.files.reduce((a, f) => a + f.size, 0),
    };
  }

  async function scanCard(path) {
    const inv = await invoke("scan_card", { path });
    const card = toCard(path, inv);
    cards.set(path, { card, inv });
    return card;
  }

  async function volumes() {
    return invoke("list_volumes");
  }

  async function listCards() {
    const vols = await volumes();
    volumesKey = vols.map((v) => v.path).join("|");
    const out = [];
    for (const v of vols) {
      try {
        out.push(cards.get(v.path)?.card || (await scanCard(v.path)));
      } catch { /* unreadable volume: skip */ }
    }
    for (const p of manual) {
      if (!vols.some((v) => v.path === p) && cards.has(p)) out.push(cards.get(p).card);
    }
    // forget cards that were ejected
    for (const p of [...cards.keys()]) {
      if (!vols.some((v) => v.path === p) && !manual.has(p)) cards.delete(p);
    }
    return out;
  }

  // Inserted or ejected cards: compare the list of volumes every 2 s (cheap, no scan).
  setInterval(async () => {
    try {
      const key = (await volumes()).map((v) => v.path).join("|");
      if (key !== volumesKey) {
        volumesKey = key;
        cardListeners.forEach((cb) => cb("cards"));
      }
    } catch { /* ignore */ }
  }, 2000);

  async function disk(path) {
    return path ? invoke("disk_info", { path }) : null;
  }

  // The engine job, from the interface's job.
  function engineJob(job) {
    const retry = !!job.retry;
    return {
      source: job.card_id,
      destinations: [job.dest],
      project: job.project || "",
      lang: "zh",
      verify: job.verify,
      filter: job.filter || "all",
      split: job.split !== false,
      layout: job.layout || "flat",
      extras: !!job.extras,
      skip_items: job.skip || [],
      skip_files: job.append_to && lastDup && lastDup.folder === job.append_to ? lastDup.other_files : [],
      only_items: retry || job.partial ? job.items : null,
      append_to: job.append_to || null,
      folder_template: job.folder_template || undefined,
    };
  }

  // ---------------------------------------------------------------- engine events -> clip events

  function startTracking(kind, job, itemIds) {
    const entry = cards.get(job.card_id);
    const inv = entry?.inv;
    const perItem = new Map();
    const skip = new Set(job.skip || []);
    if (inv) {
      for (const id of itemIds) {
        if (skip.has(id)) continue;
        const it = inv.items.find((x) => x.id === id);
        if (it) perItem.set(id, { total: it.files.length, done: 0, failed: false, bytes: it.bytes, doneBytes: 0 });
      }
    }
    run = {
      kind,
      inv,
      skip,
      perItem,
      fileItem: new Map(), // engine file index -> item id
      destItem: new Map(), // path in the copy -> item id (re-verification)
      finishedItems: 0,
      count: 0, // clips (copy) or files (re-verification) for the 'n / total' counter
      processed: 0,
      current: null,
      fileStart: 0,
      fileSize: 0,
      passes: 1,
      samples: [],
    };
  }

  function rate(done) {
    const now = performance.now();
    const s = run.samples;
    s.push([now, done]);
    while (s.length > 2 && now - s[0][0] > 3000) s.shift();
    const [t0, d0] = s[0];
    return now - t0 > 300 ? ((done - d0) / (now - t0)) * 1000 : 0;
  }

  function itemFinished(id, ok) {
    const st = run.perItem.get(id);
    if (!st) return;
    if (!ok) st.failed = true;
    st.done++;
    if (st.done >= st.total && !st.finished) {
      st.finished = true;
      run.finishedItems++;
      emit({ type: "item", id, state: st.failed ? "error" : "done" });
    }
  }

  listen("kaola", ({ payload: e }) => {
    // still frames: the engine's events are already per clip
    if (e.type.startsWith("still")) return emit(e);
    if (!run && e.type !== "fatal") return;
    switch (e.type) {
      case "started": {
        run.passes = e.total_bytes ? Math.max(1, Math.round(e.work_bytes / e.total_bytes)) : 1;
        // count clips when files can be matched to clips (always while copying), files otherwise
        run.byItem = run.kind === "copy" || run.destItem.size > 0;
        run.count = run.byItem ? run.perItem.size : e.total_files;
        // the files this copy takes of each clip (footage only leaves the sidecars out)
        for (const p of e.items || []) {
          const st = run.perItem.get(p.id);
          if (st) Object.assign(st, { total: p.files, bytes: p.bytes });
        }
        const count = run.count;
        emit({
          type: run.kind === "reverify" ? "reverify_started" : "started",
          total_items: count,
          total_bytes: e.total_bytes,
          folder: e.folder_name,
        });
        for (const id of run.skip) emit({ type: "item", id, state: "skipped" });
        break;
      }
      case "file": {
        const id = run.kind === "reverify" ? run.destItem.get(e.rel) : e.item;
        if (id) run.fileItem.set(e.index, id);
        run.current = id || null;
        run.fileSize = e.size;
        break;
      }
      case "progress": {
        const id = run.current;
        if (id && run.perItem.has(id)) {
          const st = run.perItem.get(id);
          const within = run.fileSize ? Math.min(1, (e.done - run.fileStart) / (run.fileSize * run.passes)) : 0;
          const frac = st.bytes ? Math.min(1, (st.doneBytes + within * run.fileSize) / st.bytes) : 0;
          const state = run.kind === "reverify" || e.phase === "verify" ? "verifying" : "copying";
          emit({ type: "item", id, state, frac });
        }
        emit({
          type: "progress",
          done: e.done,
          total: e.total,
          phase: run.kind === "reverify" ? "verify" : e.phase === "verify" ? "verify" : "copy",
          index: Math.min((run.byItem ? run.finishedItems : run.processed) + 1, run.count || 1),
          count: run.count,
          rate: rate(e.done),
        });
        break;
      }
      case "file_result": {
        const id = run.fileItem.get(e.index);
        run.processed++;
        run.fileStart = e.result.size * run.passes + run.fileStart;
        if (id && run.perItem.has(id)) {
          run.perItem.get(id).doneBytes += e.result.size;
          itemFinished(id, e.result.ok);
        }
        break;
      }
      case "finished": {
        const s = e.summary;
        lastSummary = s;
        // the engine's own verdict for every clip, so none is left showing "copying"
        for (const it of s.items) {
          const st = run.perItem.get(it.id);
          if (!st || st.finished || !it.copied) continue;
          st.finished = true;
          emit({ type: "item", id: it.id, state: it.ok ? "done" : "error" });
        }
        const failedIds = s.items.filter((i) => !i.ok && !i.skipped).map((i) => i.id);
        const problems = failedIds.length + s.missing.length + s.source_changes.length;
        const status = s.cancelled ? "cancelled" : s.ok ? "ok" : "error";
        run = null;
        emit({
          type: "finished",
          status,
          copied: s.items.filter((i) => i.copied && i.ok).length,
          skipped: s.items.filter((i) => i.skipped).length,
          failed: problems,
          failed_ids: failedIds,
          bytes: s.files.filter((f) => f.ok).reduce((a, f) => a + f.size, 0),
          seconds: s.duration_s,
          folder: s.folder_name,
          level: s.level,
        });
        break;
      }
      case "reverify_finished": {
        const r = e.report;
        // count clips, like the rest of the interface, when the files could be matched to clips
        const checked = run.perItem.size ? run.finishedItems : r.checked;
        run = null;
        emit({ type: "reverify_finished", ok: r.ok, checked, bad: r.errors.length, folder: r.folder, seconds: r.duration_s });
        break;
      }
      case "fatal":
        run = null;
        emit({ type: "fatal", message: e.message });
        break;
    }
  });

  return {
    demo: false,
    listCards,
    async pickSource() {
      const path = await invoke("pick_folder", { start: remember.get("source") });
      if (!path) return null;
      remember.set("source", path);
      manual.add(path);
      return scanCard(path);
    },
    async pickDest() {
      const path = await invoke("pick_folder", { start: remember.get("dest") });
      if (!path) return null;
      remember.set("dest", path);
      return disk(path);
    },
    async defaultDest() {
      return disk(remember.get("dest"));
    },
    async refreshDest(path) {
      return disk(path);
    },
    async checkDuplicates(job) {
      const d = await invoke("duplicates", { job: engineJob(job) });
      lastDup = d ? { folder: d.folder_name, other_files: d.other_files } : null;
      return d ? { folder: d.folder_name, date: d.date, dup: d.items, fresh: d.fresh_items, other_files: d.other_files } : null;
    },
    async start(job) {
      startTracking("copy", job, job.items);
      try {
        await invoke("start_copy", { job: engineJob(job) });
      } catch (err) {
        run = null;
        emit({ type: "fatal", message: String(err) });
      }
    },
    async reverify(job) {
      startTracking("reverify", { card_id: job.card_id, skip: [] }, job.items);
      // map the copy's paths back to clips, from the last summary
      if (lastSummary) {
        const ids = new Map(lastSummary.items.map((i) => [i.id, i]));
        for (const f of lastSummary.files) {
          const it = f.item != null && run.inv ? run.inv.items[f.item] : null;
          if (it && ids.has(it.id)) run.destItem.set(f.dest, it.id);
        }
      }
      try {
        await invoke("start_reverify", { folder: `${job.dest}/${job.folder}` });
      } catch (err) {
        run = null;
        emit({ type: "fatal", message: String(err) });
      }
    },
    async cancel() {
      await invoke("cancel_task");
    },
    async reveal(path) {
      await invoke("reveal_path", { path });
    },
    async openLicense() {
      await invoke("open_license");
    },
    async thumb(cardId, rel) {
      return invoke("thumb", { card: cardId, rel });
    },
    // ---- still frames
    async stillsReady() {
      return invoke("stills_ready");
    },
    async stillsDefaultDir(source, dest) {
      return invoke("stills_default_dir", { source, dest });
    },
    async stillPreview(cardId, rel, at) {
      return invoke("still_preview", { card: cardId, rel, at });
    },
    async pickLut() {
      return invoke("pick_lut");
    },
    async pickStillsDir(start) {
      const path = await invoke("pick_folder", { start: start || remember.get("stills") });
      if (path) remember.set("stills", path);
      return path;
    },
    async startStills(job) {
      try {
        await invoke("start_stills", { job });
      } catch (err) {
        emit({ type: "fatal", message: String(err) });
      }
    },
    onEvent(cb) { listeners.push(cb); },
    onCardsChanged(cb) { cardListeners.push(cb); },
  };
}
