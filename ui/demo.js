// 考拉考卡 demo backend: fake cards, fake copy progress, fake results.
// Used when the page runs in a plain browser (no window.__TAURI__). It implements the same
// interface as the real backend so the interface can be reviewed without touching any disk.
"use strict";

const GB = 1e9;
const MB = 1e6;

// Deterministic pseudo-random numbers so the demo looks the same every time.
function seeded(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

// A landscape-ish gradient thumbnail as an SVG data URL.
function fakeThumb(hue, variant, w = 300, h = 200) {
  const sky1 = `hsl(${hue},45%,${62 + (variant % 3) * 6}%)`;
  const sky2 = `hsl(${(hue + 30) % 360},55%,82%)`;
  const g1 = `hsl(${(hue + 160) % 360},22%,${30 + (variant % 4) * 5}%)`;
  const g2 = `hsl(${(hue + 190) % 360},18%,${20 + (variant % 5) * 3}%)`;
  const y = 100 + (variant % 5) * 12;
  const sun = 40 + ((variant * 37) % 220);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}">
<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${sky1}"/><stop offset="1" stop-color="${sky2}"/></linearGradient>
<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${g1}"/><stop offset="1" stop-color="${g2}"/></linearGradient></defs>
<rect width="${w}" height="${h}" fill="url(#s)"/>
<circle cx="${sun}" cy="${y - 34}" r="16" fill="#fff" opacity=".55"/>
<path d="M0 ${y} Q ${w * 0.25} ${y - 26 - (variant % 3) * 8} ${w * 0.5} ${y - 6} T ${w} ${y - 14} V ${h} H 0Z" fill="url(#g)"/>
<path d="M0 ${y + 30} Q ${w * 0.4} ${y + 8} ${w} ${y + 36} V ${h} H 0Z" fill="${g2}" opacity=".7"/></svg>`;
  return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
}

const DEMO_T0 = Date.UTC(2026, 10, 22, 2, 0, 0) / 1000; // shooting times of the sample clips

function suffix(rand) {
  const a = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
  return a[Math.floor(rand() * 36)] + a[Math.floor(rand() * 36)];
}

function makeFx5Card(label, reel, count, seed) {
  const rand = seeded(seed);
  const items = [];
  for (let i = 1; i <= count; i++) {
    const name = `A${reel}C${String(i).padStart(3, "0")}_261122${suffix(rand)}`;
    const frames = Math.round(90 + rand() * 900);
    const seconds = frames / 29.97;
    items.push({
      id: `${label}/${name}`,
      name,
      kind: "video",
      ext: "MXF",
      stills: false,
      duration: seconds,
      res: "5K",
      fps: "29.97p",
      bytes: Math.round(seconds * 54.5 * MB),
      files: 2,
      time: DEMO_T0 + i * 240,
      thumb: fakeThumb(Math.round(rand() * 360), i),
    });
  }
  return {
    id: `card-${label}`,
    path: `/Volumes/${label}`,
    label,
    brand: "Sony",
    model: "FX5",
    format: "X-OCN C2\u20035K 3:2\u200329.97p",
    items,
    other: { files: 0, bytes: 0 },
  };
}

function makeMixedCard() {
  const rand = seeded(7);
  const items = [];
  for (let i = 1; i <= 4; i++) {
    const seconds = 6 + rand() * 40;
    items.push({
      id: `Untitled/C000${i}`,
      name: `C000${i}`,
      kind: "video",
      ext: "MP4",
      stills: true,
      duration: seconds,
      res: "4K",
      fps: "25p",
      bytes: Math.round(seconds * 18.75 * MB),
      files: 2,
      time: DEMO_T0 + i * 600,
      thumb: fakeThumb(180 + i * 25, i + 3),
    });
  }
  for (let i = 1; i <= 8; i++) {
    const raw = i <= 6;
    items.push({
      id: `Untitled/DSC0000${i}`,
      name: `DSC0000${i}`,
      kind: "photo",
      ext: raw ? "JPG + ARW" : "JPG",
      bytes: Math.round((raw ? 34 : 9) * MB + rand() * 4 * MB),
      files: raw ? 2 : 1,
      time: DEMO_T0 + i * 300 + 50,
      thumb: fakeThumb(20 + i * 18, i + 9),
    });
  }
  for (let i = 1; i <= 3; i++) {
    const seconds = 40 + rand() * 300;
    items.push({
      id: `Untitled/REC/ZOOM000${i}.WAV`,
      name: `ZOOM000${i}`,
      kind: "audio",
      ext: "WAV",
      duration: seconds,
      res: "",
      fps: "",
      bytes: Math.round(seconds * 0.288 * MB),
      files: 1,
      time: DEMO_T0 + i * 700 + 20,
      thumb: null,
    });
  }
  return {
    id: "card-Untitled",
    path: "/Volumes/Untitled",
    label: "Untitled",
    brand: "Sony",
    model: "α7 IV",
    format: "XAVC S 4K 25p\u2003JPG + RAW",
    items,
    other: { files: 1, bytes: 48 * MB },
  };
}

// FX5 card with X-OCN clips and XAVC clips side by side (as on a real FX5 card)
function makeFx5MixCard() {
  const c = makeFx5Card("A004CNH3", "004", 6, 31);
  const rand = seeded(41);
  for (let i = 1; i <= 10; i++) {
    const seconds = 4 + rand() * 30;
    c.items.push({
      id: `A004CNH3/M4ROOT/CLIP/C00${String(i).padStart(2, "0")}.MP4`,
      name: `C00${String(i).padStart(2, "0")}`,
      kind: "video",
      ext: "MP4",
      stills: true,
      duration: seconds,
      res: "4K",
      fps: "29.97p",
      bytes: Math.round(seconds * 75 * MB),
      files: 2,
      time: DEMO_T0 + 2000 + i * 180,
      thumb: fakeThumb(200 + i * 13, i + 20),
    });
  }
  c.format = "X-OCN C2 5K 3:2 XAVC HS 4K";
  return c;
}

// Everything on the card, camera bookkeeping included (what a whole-card backup copies)
function withTotal(cards) {
  for (const c of cards) c.total = c.items.reduce((a, i) => a + i.bytes, 0) + c.other.bytes + 3 * MB;
  return cards;
}

const DEMO_CARDS = {
  fx5: () => withTotal([makeFx5Card("A001C7KQ", "001", 30, 11)]),
  fx5mix: () => withTotal([makeFx5MixCard()]),
  mixed: () => withTotal([makeMixedCard()]),
  two: () => withTotal([makeFx5Card("A001C7KQ", "001", 30, 11), makeFx5Card("B002C3MX", "002", 12, 23)]),
  none: () => [],
};

const DEMO_DESTS = {
  ok: { path: "/Volumes/工作盘/2026 素材", name: "2026 素材", volume: "工作盘", free: 812 * GB, total: 2000 * GB },
  low: { path: "/Volumes/小移动盘/素材", name: "素材", volume: "小移动盘", free: 9.2 * GB, total: 500 * GB },
};

function demoBackend() {
  const opts = { cards: "fx5", dup: "auto", errors: "none", space: "ok", speed: 3 };
  const listeners = [];
  const cardListeners = [];
  const history = new Map(); // `${dest}|${card}` -> { folder, date, ids:Set }
  let running = null;
  let stillsCancel = false; // set by cancel() while stills are being exported

  const emit = (e) => listeners.forEach((cb) => cb(e));
  const cards = () => DEMO_CARDS[opts.cards]();

  function dupInfo(job, card) {
    const key = `${job.dest}|${card.id}`;
    const ids = job.items;
    if (opts.dup === "none") return null;
    if (opts.dup === "some" || opts.dup === "all") {
      const n = opts.dup === "all" ? ids.length : Math.ceil(ids.length / 3);
      return {
        folder: `2026-11-21_${card.label}`,
        date: "2026-11-21T18:40:00",
        dup: ids.slice(0, n),
        fresh: ids.slice(n),
      };
    }
    const h = history.get(key);
    if (!h) return null;
    const dup = ids.filter((id) => h.ids.has(id));
    if (!dup.length) return null;
    return { folder: h.folder, date: h.date, dup, fresh: ids.filter((id) => !h.ids.has(id)) };
  }

  function simulate({ card, items, verify, folder, skip, reverify }) {
    const failing = new Set();
    if (opts.errors === "two" && !reverify) {
      const vids = items.filter((it) => !skip.has(it.id));
      [7, 19].forEach((i) => vids[i % vids.length] && failing.add(vids[i % vids.length].id));
    }
    const todo = items.filter((it) => !skip.has(it.id));
    const passes = reverify ? 1 : verify === "full" ? 2 : 1;
    const totalBytes = todo.reduce((a, it) => a + it.bytes, 0);
    const work = totalBytes * passes;
    const copyRate = 820 * MB;
    const verifyRate = 1450 * MB;
    const t0 = performance.now();
    let done = 0;
    let idx = 0;
    let step = reverify ? "verify" : "copy";
    let inItem = 0;
    let copied = 0;
    const failed = [];
    const state = { cancelled: false };

    emit({ type: reverify ? "reverify_started" : "started", total_items: todo.length, total_bytes: totalBytes, folder });
    for (const it of items) if (skip.has(it.id)) emit({ type: "item", id: it.id, state: "skipped" });

    let last = performance.now();
    const timer = setInterval(() => {
      if (state.cancelled) return;
      const now = performance.now();
      let budget = ((now - last) / 1000) * opts.speed;
      last = now;
      while (budget > 0 && idx < todo.length) {
        const it = todo[idx];
        const rate = step === "copy" ? copyRate : verifyRate;
        const need = (it.bytes - inItem) / rate;
        const use = Math.min(need, budget);
        inItem += use * rate;
        done += use * rate;
        budget -= use;
        const st = step === "copy" ? "copying" : "verifying";
        emit({ type: "item", id: it.id, state: st, frac: Math.min(1, inItem / it.bytes) });
        if (inItem >= it.bytes - 1) {
          inItem = 0;
          if (step === "copy" && failing.has(it.id)) {
            failed.push(it.id);
            emit({ type: "item", id: it.id, state: "error" });
            idx++;
            done += passes === 2 ? it.bytes : 0;
          } else if (step === "copy" && passes === 2) {
            step = "verify";
          } else {
            emit({ type: "item", id: it.id, state: "done" });
            copied++;
            idx++;
            step = reverify ? "verify" : "copy";
          }
        }
      }
      const elapsed = (now - t0) / 1000;
      emit({
        type: "progress",
        done: Math.min(done, work),
        total: work,
        phase: step,
        index: Math.min(idx + 1, todo.length),
        count: todo.length,
        rate: step === "copy" ? copyRate : verifyRate, // the simulated drive speed, not the demo speed-up
        elapsed,
      });
      if (idx >= todo.length) {
        clearInterval(timer);
        running = null;
        const seconds = elapsed * opts.speed;
        if (reverify) {
          emit({ type: "reverify_finished", ok: true, checked: copied, bad: 0, folder, seconds });
          return;
        }
        if (!failed.length) {
          const key = `${DEMO_DESTS[opts.space].path}|${card.id}`;
          const h = history.get(key) || { folder, date: new Date().toISOString(), ids: new Set() };
          todo.forEach((it) => h.ids.add(it.id));
          history.set(key, h);
        }
        emit({
          type: "finished",
          status: failed.length ? "error" : "ok",
          copied,
          skipped: skip.size,
          failed: failed.length,
          failed_ids: failed,
          bytes: totalBytes,
          seconds,
          folder,
          level: verify,
        });
      }
    }, 80);
    running = { timer, state, todo, idx: () => idx };
  }

  const api = {
    demo: true,
    async listCards() { return cards(); },
    async pickSource() { return cards()[0] || makeFx5Card("A001C7KQ", "001", 30, 11); },
    async pickDest() { return DEMO_DESTS[opts.space]; },
    async defaultDest() { return DEMO_DESTS[opts.space]; },
    async checkDuplicates(job) {
      const card = cards().find((c) => c.id === job.card_id);
      return card ? dupInfo(job, card) : null;
    },
    async start(job) {
      const card = cards().find((c) => c.id === job.card_id);
      const byId = new Map(card.items.map((it) => [it.id, it]));
      const items = job.items.map((id) => byId.get(id));
      const skip = new Set(job.skip || []);
      const folder = job.append_to || job.folder_name;
      simulate({ card, items, verify: job.verify, folder, skip });
    },
    async reverify(job) {
      const card = cards().find((c) => c.id === job.card_id);
      const byId = new Map(card.items.map((it) => [it.id, it]));
      simulate({ card, items: job.items.map((id) => byId.get(id)), verify: "full", folder: job.folder, skip: new Set(), reverify: true });
    },
    async cancel() {
      stillsCancel = true;
      if (!running) return;
      running.state.cancelled = true;
      clearInterval(running.timer);
      const kept = running.idx();
      running = null;
      emit({ type: "finished", status: "cancelled", copied: kept, skipped: 0, failed: 0, failed_ids: [], bytes: 0, seconds: 0 });
    },
    async reveal(path) { toast(`在访达中显示：${path}`); },
    // ---- still frames (simulated: about 0.4 s per clip, the 3rd one fails when errors are on)
    async stillsReady() { return true; },
    async stillsDefaultDir(source, dest) {
      const c = cards().find((x) => x.path === source);
      return c && dest ? `${dest}/2026-11-23_${c.label}/静帧` : null;
    },
    async pickLut() { return "/Users/demo/LUT/SL3SG3CtoSignature_709.cube"; },
    async pickStillsDir() { return "/Users/demo/静帧"; },
    async startStills(job) {
      const card = cards().find((c) => c.path === job.source);
      const byId = new Map(card.items.map((it) => [it.id, it]));
      const results = [];
      const t0 = Date.now();
      stillsCancel = false;
      emit({ type: "stills_started", total: job.items.length, out_dir: job.out_dir });
      let i = 0;
      const step = () => {
        if (stillsCancel) {
          stillsCancel = false;
          return finish(true);
        }
        if (i >= job.items.length) return finish(false);
        const id = job.items[i];
        const it = byId.get(id);
        emit({ type: "still_item", index: i, id, name: it.name });
        setTimeout(() => {
          const ok = !(opts.errors === "two" && (i === 2 || i === 5));
          const at = Math.min(job.at_s, Math.max(0, it.duration - 0.04));
          const label = String(Math.round(at * 100) / 100);
          const ext = job.format === "tiff" ? "tif" : "jpg";
          const r = ok
            ? { id, name: it.name, ok, path: `${job.out_dir}/${it.name}_${label}s.${ext}`, at_s: at, error: null }
            : { id, name: it.name, ok, path: null, at_s: null, error: "Invalid data found when processing input" };
          results.push(r);
          emit({ type: "still_done", index: i, result: r });
          i++;
          step();
        }, 400 / opts.speed);
      };
      const finish = (cancelled) => {
        const done = results.filter((r) => r.ok).length;
        emit({ type: "stills_finished", summary: { out_dir: job.out_dir, total: job.items.length, done, failed: results.length - done, cancelled, seconds: (Date.now() - t0) / 1000, results } });
      };
      step();
    },
    async openLicense() { toast("打开 LICENSE"); },
    onEvent(cb) { listeners.push(cb); },
    onCardsChanged(cb) { cardListeners.push(cb); },
  };

  // Floating control panel to switch scenarios while reviewing the interface.
  function mountControls() {
    const box = document.createElement("div");
    box.className = "demo collapsed";
    const row = (key, label, choices) => {
      const l = document.createElement("label");
      l.append(label);
      const s = document.createElement("select");
      for (const [v, text] of choices) {
        const o = document.createElement("option");
        o.value = v;
        o.textContent = text;
        if (String(opts[key]) === v) o.selected = true;
        s.append(o);
      }
      s.onchange = () => {
        opts[key] = key === "speed" ? Number(s.value) : s.value;
        if (key === "cards" || key === "space") cardListeners.forEach((cb) => cb(key));
      };
      l.append(s);
      return l;
    };
    const head = document.createElement("div");
    head.className = "demo-head";
    head.innerHTML = "<span>演示控制</span>";
    const fold = document.createElement("button");
    fold.textContent = "展开";
    fold.onclick = () => {
      box.classList.toggle("collapsed");
      fold.textContent = box.classList.contains("collapsed") ? "展开" : "收起";
    };
    head.append(fold);
    box.append(
      head,
      row("cards", "插入的卡", [["fx5", "FX5 卡"], ["fx5mix", "FX5 卡（X-OCN + XAVC）"], ["mixed", "微单卡（照片 + 视频）"], ["two", "两张 FX5 卡"], ["none", "没有卡"]]),
      row("space", "目标硬盘", [["ok", "空间充足"], ["low", "空间不足"]]),
      row("dup", "重复素材", [["auto", "按实际（同卡拷第二次）"], ["none", "没有"], ["some", "部分重复"], ["all", "全部重复"]]),
      row("errors", "出错", [["none", "不出错"], ["two", "2 条出错"]]),
      row("speed", "演示速度", [["1", "实际速度"], ["3", "3 倍"], ["10", "10 倍"]]),
    );
    document.body.append(box);
  }
  document.addEventListener("DOMContentLoaded", mountControls);
  return api;
}

function toast(msg) {
  const el = document.createElement("div");
  el.className = "toast";
  el.textContent = msg;
  document.body.append(el);
  setTimeout(() => el.classList.add("out"), 2200);
  setTimeout(() => el.remove(), 2600);
}
