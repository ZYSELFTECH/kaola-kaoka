// Development aid: stands in for the app's Rust side in a plain browser, replaying engine
// output recorded with the command-line tool, so ui/tauri.js and ui/app.js can be checked with
// real data. Record first (see CLAUDE.md):
//   kaola-cli --scan <card> > ui/dev/recordings/scan.json
//   kaola-cli <card> <dest> --events > ui/dev/recordings/copy.jsonl
//   kaola-cli --check-dups <card> <dest> > ui/dev/recordings/dups.json
//   kaola-cli --reverify <copy folder> --events > ui/dev/recordings/reverify.jsonl
"use strict";

(function () {
  const cache = {};
  const load = (name, lines) =>
    (cache[name] ??= fetch(`recordings/${name}${lines ? ".jsonl" : ".json"}`)
      .then((r) => r.text())
      .then((t) => (lines ? t.trim().split("\n").map((l) => JSON.parse(l)) : JSON.parse(t))));
  const listeners = {};
  const calls = (window.__replayCalls = []);
  let copied = false;
  const DEST = "/Volumes/工作盘/2026 素材";
  try {
    localStorage.setItem("kaola.dest", JSON.stringify(DEST));
  } catch { /* storage unavailable */ }

  async function replay(name) {
    const events = await load(name, true);
    for (const e of events) {
      await new Promise((r) => setTimeout(r, e.type === "progress" ? 12 : 2));
      (listeners.kaola || []).forEach((cb) => cb({ payload: e }));
    }
  }

  window.__TAURI__ = {
    core: {
      async invoke(cmd, args) {
        calls.push([cmd, args]);
        switch (cmd) {
          case "list_volumes":
            return [{ path: "/Volumes/A001TEST", name: "A001TEST" }];
          case "scan_card":
            return load("scan");
          case "thumb":
            return null;
          case "disk_info":
            return { path: args.path, name: "2026 素材", volume: "工作盘", free: 812e9, total: 2e12 };
          case "pick_folder":
            return DEST;
          case "duplicates":
            return copied ? load("dups") : null;
          case "start_copy":
            copied = true;
            replay("copy");
            return null;
          case "start_reverify":
            replay("reverify");
            return null;
          default:
            return null;
        }
      },
    },
    event: {
      async listen(name, cb) {
        (listeners[name] ??= []).push(cb);
        return () => {};
      },
    },
  };
})();
