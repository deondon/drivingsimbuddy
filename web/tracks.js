// 🏁 Real tracks (ADR-0016): the track picker on the 🕹️ Arcade card and lap timing for set tracks.
// Geometry © OpenStreetMap contributors, ODbL. The list order matches sim/src/real_tracks.rs TRACKS
// (index = sim_set_real argument); lengths, turn counts and the "approximate" flag come from the
// wasm (sim_real_info), so they are always the ones the tests checked.
//
// Timing: the sim gives sector times and lap validity (sim_sectors). This file keeps, per track key,
// the best lap, the best sector times and the best lap's split every 1% of the lap, in
// localStorage "ds.real.<key>", and shows ⏱ current · last · best · Δ live to best.
//
// 🗣️ Co-driver hook: RealTracks.cornerInfo(drive, id) → { label: "Turn 3 · Paddock Hill",
// landmark: "🗼 water tower", boardsM: [300, 200, 100] } for the corner a cue belongs to.
(function () {
  const LIST = [
    { key: "real-ctmp-ddt", emoji: "🎓", name: "CTMP Driver Development Track", place: "Bowmanville ON · 75 km from Toronto", tip: "Built for driving school · learn your braking points here", easy: true },
    { key: "real-toronto", emoji: "🏙️", name: "Exhibition Place street circuit", place: "Toronto ON · Honda Indy streets", tip: "Street corners · brake early, the walls are close", toronto: true },
    { key: "real-shan-nelson", emoji: "🧩", name: "Shannonville Nelson", place: "Shannonville ON", tip: "Short club loop · tight infield" },
    { key: "real-brands-indy", emoji: "⬇️", name: "Brands Hatch Indy", place: "Kent UK", tip: "Paddock Hill drops away · brake before the crest" },
    { key: "real-lime-rock", emoji: "🌲", name: "Lime Rock Park", place: "Connecticut USA", tip: "7 flowing turns · find a rhythm" },
    { key: "real-tmp", emoji: "🏁", name: "Toronto Motorsports Park", place: "Cayuga ON", tip: "Club road course · 1 h from Toronto" },
    { key: "real-shan-pro", emoji: "🧩", name: "Shannonville outer loop", place: "Shannonville ON", tip: "Long straight · hard stop at the end" },
    { key: "real-ctmp-gp", emoji: "⚡", name: "CTMP Grand Prix", place: "Bowmanville ON", tip: "Fast and hilly · respect Turn 2 and Moss Corner" },
    { key: "real-calabogie", emoji: "📏", name: "Calabogie Motorsports Park", place: "Calabogie ON", tip: "Canada's longest · 5 km · pace yourself" },
  ];
  // A local track's card: same look, its own badge, no claim about the place.
  function localEntry(label) {
    if (!label || !/^real-[a-z0-9-]+$/.test(label.key || "")) return null;
    return { key: label.key, emoji: "🧳", name: label.name || label.key, place: "Local · from your game files", tip: "Your own copy · not shared", local: true };
  }
  const LANDMARKS = ["🏟️ grandstand", "🌉 bridge", "🗼 water tower", "🪧 billboard", "🚩 flags", "🦺 marshal tower"];
  const BOARDS_M = [300, 200, 100];
  // 📏 Road width (ADR-0040): "↔️ 9–14 m" (narrowest–widest, from sim_real_info), "↔️ 12 m" when
  // it barely changes, "" when unknown. Bests carry WIDTH_V so laps on the old fixed width never compete.
  const WIDTH_V = "~w1";
  function widthLabel(min, max) {
    if (!(min > 0) || !(max > 0)) return "";
    const a = Math.round(min), b = Math.round(max);
    return a === b ? `↔️ ${a} m` : `↔️ ${a}–${b} m`;
  }
  const BINS = 100;

  // ---- Pure timing logic (node-tested: js_test/tracks.test.cjs) ----
  const Timing = {
    empty: () => ({ bestMs: null, bins: null, bestSectors: [null, null, null], laps: 0, last: null }),
    // lap = { ms, valid, sectors: [ms, ms, ms], bins: [s at each 1%] }. Returns { store, best, pbSectors }.
    record(store, lap) {
      const s = Object.assign(Timing.empty(), store || {});
      s.bestSectors = (s.bestSectors || [null, null, null]).slice();
      s.laps = (s.laps || 0) + 1;
      s.last = { ms: lap.ms, valid: !!lap.valid, sectors: lap.sectors };
      let best = false;
      const pb = [false, false, false];
      if (lap.valid && lap.ms > 0) {
        if (s.bestMs == null || lap.ms < s.bestMs) {
          s.bestMs = lap.ms;
          s.bins = Array.isArray(lap.bins) && lap.bins.length === BINS ? lap.bins.slice() : null;
          best = true;
        }
        (lap.sectors || []).forEach((v, i) => {
          if (v > 0 && (s.bestSectors[i] == null || v < s.bestSectors[i])) { s.bestSectors[i] = v; pb[i] = true; }
        });
      }
      return { store: s, best, pbSectors: pb };
    },
    // Live delta (s) to the best lap at lap fraction `prog` and lap time `t`; null without a best.
    delta(store, prog, t) {
      if (!store || !store.bins || !(t > 0)) return null;
      const k = Math.min(BINS - 1, Math.max(0, Math.floor(prog * BINS)));
      const b = store.bins[k];
      return b == null ? null : t - b;
    },
    fmt(ms) {
      if (ms == null || !(ms >= 0)) return "–";
      const s = ms / 1000, m = Math.floor(s / 60);
      return (m ? m + ":" + (s - m * 60).toFixed(1).padStart(4, "0") : s.toFixed(1));
    },
    fmtDelta: (d) => (d == null ? "" : (d < 0 ? "−" : "+") + Math.abs(d).toFixed(2)),
  };

  const get = (k) => { try { return localStorage.getItem(k); } catch (_) { return null; } };
  const set = (k, v) => { try { localStorage.setItem(k, v); } catch (_) {} };
  const load = (key) => { try { return JSON.parse(get("ds.real." + key)) || Timing.empty(); } catch (_) { return Timing.empty(); } };
  const save = (key, st) => set("ds.real." + key, JSON.stringify(st));
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

  function cornerInfo(drive, id) {
    return { label: drive.cornerLabel(id), landmark: LANDMARKS[(id - 1) % LANDMARKS.length], boardsM: BOARDS_M.slice() };
  }

  // el: the picker host (next to the coach switch); timingEl: the timing panel.
  // opts.onPick(key|""): the driver picked a track (the page turns the coach off and routes).
  // opts.onChange(key|""): a track (or the default lap) is now loaded (refresh board, optimal time).
  function mount(el, timingEl, drive, opts) {
    opts = opts || {};
    // Built-in tracks come from LIST; any extra ones are 🧳 local tracks the sim was built with
    // (made on your own machine; the public build has none).
    const info = [];
    for (let i = 0; i < drive.realCount(); i++) {
      const t = i < LIST.length ? LIST[i] : localEntry(drive.realLabel ? drive.realLabel(i) : null);
      if (t) info.push(Object.assign({}, t, drive.realInfo(i) || {}, { index: i }));
    }
    let chosen = get("ds.realTrack") || "";
    if (chosen && !info.some((t) => t.key === chosen)) chosen = "";
    let open = false, active = false, coach = false;

    el.innerHTML = `<button type="button" class="ds-pill track-pick" data-r="pick" aria-expanded="false" title="🏁 Pick a set track (Dynamic track off)"></button>
      <div class="track-list" data-r="list" hidden></div>`;
    const btn = el.querySelector('[data-r="pick"]'), list = el.querySelector('[data-r="list"]');
    const short = (k) => { const t = info.find((x) => x.key === k); return t ? t.emoji + " " + t.name : "🌅 Classic lap"; };
    function showBtn() {
      btn.textContent = (coach ? "🏁 Set track: " : "🏁 Track: ") + short(chosen) + " ▾";
      btn.setAttribute("aria-expanded", String(open));
    }
    function card(t) {
      const best = load(envKey(t.key)).bestMs;
      const badges = [t.easy ? '<span class="tb easy">🟢 Easy · start here</span>' : "", t.toronto ? '<span class="tb city">📍 Toronto</span>' : "", t.local ? '<span class="tb local" title="Made from your own game files · stays on this machine">🧳 Local</span>' : "", t.approximate ? '<span class="tb approx" title="Our map does not match the official length or turn count closely">⚠️ approximate</span>' : ""].join("");
      return `<button type="button" class="track-card${t.key === chosen ? " on" : ""}" data-key="${esc(t.key)}" aria-pressed="${t.key === chosen}">
        <span class="tc-head">${badges}</span>
        <span class="tc-name">${t.emoji} ${esc(t.name)}</span>
        <span class="tc-facts">📍 ${esc(t.place)} · 📏 ${(t.m / 1000).toFixed(2)} km · 🔢 ${t.turns} turns${t.eleM >= 3 ? ` · ⛰️ ${Math.round(t.eleM)} m` : ""}${widthLabel(t.widthMin, t.widthMax) ? " · " + widthLabel(t.widthMin, t.widthMax) : ""}</span>
        <span class="tc-tip">💡 ${esc(t.tip)}</span>
        <span class="tc-best">🏆 ${best ? Timing.fmt(best) : "no lap yet"}</span>
      </button>`;
    }
    function renderList() {
      list.innerHTML = `<div class="tl-head">🏁 Real tracks <span class="k">· © OpenStreetMap contributors, ODbL</span></div>` +
        info.map(card).join("") +
        `<button type="button" class="track-card${chosen ? "" : " on"}" data-key="" aria-pressed="${!chosen}"><span class="tc-name">🌅 Classic lap</span><span class="tc-facts">The original Arcade lap · 🏆 board</span></button>`;
    }
    btn.addEventListener("click", () => { open = !open; list.hidden = !open; if (open) renderList(); showBtn(); });
    function pick(key) {
      chosen = key;
      set("ds.realTrack", chosen);
      open = false; list.hidden = true;
      showBtn();
      if (opts.onPick) opts.onPick(chosen);
    }
    list.addEventListener("click", (e) => {
      const c = e.target.closest(".track-card");
      if (c) pick(c.dataset.key);
    });

    // ⏱️ Timing panel. Bests are per track, road width version (📏 ADR-0040) and weather:
    // "real-ctmp-ddt~w1", "real-ctmp-ddt~w1~rain".
    let st = null, stKey = "", bins = new Array(BINS).fill(null), lastT = 0, lastShown = "";
    const envKey = (k) => k + WIDTH_V + (drive.envName && drive.envName() !== "sunset" ? "~" + drive.envName() : "");
    function apply() {
      const want = active && !coach ? chosen : "";
      const i = want ? info.findIndex((t) => t.key === want) : 255;
      const cur = drive.realTrack();
      if ((i === -1 ? 255 : i) !== cur) drive.setRealTrack(i === -1 ? 255 : i, want);
      stKey = want ? envKey(want) : "";
      st = want ? load(stKey) : null;
      bins = new Array(BINS).fill(null);
      timingEl.hidden = !want;
      lastShown = "";
      if (opts.onChange) opts.onChange(want);
    }
    // mode: "arcade" (set tracks on), "dynamic" (coach laps), anything else (no real track).
    function sync(mode) {
      active = mode === "arcade" || mode === "dynamic";
      coach = mode === "dynamic";
      showBtn();
      apply();
    }
    function paint() {
      if (!st || timingEl.hidden) return;
      const t = drive.lapTime(), prog = drive.progress();
      const d = Timing.delta(st, prog, t);
      const sec = drive.sectors() || { passed: 0, at: [0, 0] };
      const cur = [sec.passed >= 1 ? sec.at[0] : null, sec.passed >= 2 ? sec.at[1] - sec.at[0] : null, null];
      const best = st.bestSectors || [];
      const sc = (i) => {
        const v = cur[i] != null ? cur[i] * 1000 : st.last && st.last.sectors ? st.last.sectors[i] : null;
        const cls = cur[i] != null && best[i] != null && cur[i] * 1000 <= best[i] ? " pb" : "";
        return `<span class="sec${cls}">S${i + 1} ${v == null ? "–" : (v / 1000).toFixed(1)}</span>`;
      };
      const last = st.last ? (st.last.valid ? Timing.fmt(st.last.ms) : "⚠️ " + Timing.fmt(st.last.ms)) : "–";
      const html = `<div class="tm-row"><span class="tm-cur">⏱ ${Timing.fmt(t * 1000)}</span>` +
        `<span class="tm-delta ${d == null ? "" : d < 0 ? "ahead" : "behind"}">${d == null ? "Δ –" : "Δ " + Timing.fmtDelta(d)}</span></div>` +
        `<div class="tm-row k"><span>⏮ Last ${last}</span><span>🏆 Best ${Timing.fmt(st.bestMs)}</span></div>` +
        `<div class="tm-row secs">${sc(0)}${sc(1)}${sc(2)}</div>`;
      if (html !== lastShown) { timingEl.innerHTML = html; lastShown = html; }
    }
    drive.onFrame(() => {
      if (!st) return;
      const k0 = envKey(drive.trackKey());
      if (k0 !== stKey) { stKey = k0; st = load(stKey); lastShown = ""; } // 🌦️ weather changed
      const t = drive.lapTime(), prog = drive.progress();
      if (t < lastT - 0.25) bins = new Array(BINS).fill(null); // reset / new lap
      lastT = t;
      const k = Math.min(BINS - 1, Math.floor(prog * BINS));
      if (t > 0 && bins[k] == null) bins[k] = t;
      paint();
    });
    drive.onAction("lap", () => {
      if (!st) return;
      const snap = drive.lastLap();
      if (!snap || !snap.track.startsWith("real-") || snap.track !== stKey) return;
      const key = stKey;
      const sec = drive.sectors();
      // Fill bins the car jumped over (fast frames) from their neighbours.
      const full = bins.slice();
      for (let i = 1; i < BINS; i++) if (full[i] == null) full[i] = full[i - 1];
      // Your own best counts any lap that kept the track limits (traffic off and barriers too);
      // the server 🏆 board keeps its stricter rule (drive.js `tainted`). Debug jumps never count.
      const r = Timing.record(st, { ms: snap.lapMs, valid: !snap.voided && !snap.debug, sectors: sec ? sec.last.map((v) => Math.round(v * 1000)) : [], bins: full });
      st = r.store;
      save(key, st);
      bins = new Array(BINS).fill(null);
      lastT = 0;
      if (snap.voided) drive.toast(sec && sec.lastInvalid === 2 ? "⚠️ Lap not counted · track limits" : "⚠️ Lap not counted · missed a sector", 3000);
      else if (r.best) drive.toast("🏆 Best lap " + Timing.fmt(st.bestMs), 3000);
      lastShown = "";
      paint();
    });
    showBtn();
    return {
      sync,
      chosen: () => chosen,
      // 🤝 ADR-0046: a shared ghost picks its track ("" = 🌅 Classic lap). Unknown keys are ignored.
      pick: (key) => { if (key === "" || info.some((t) => t.key === key)) { pick(key); return true; } return false; },
      key: () => (active && !coach ? chosen : ""),
      store: () => st,
    };
  }

  const api = { LIST, localEntry, LANDMARKS, BOARDS_M, BINS, Timing, mount, cornerInfo, widthLabel, WIDTH_V };
  if (typeof window !== "undefined") window.RealTracks = api;
  if (typeof module !== "undefined") module.exports = api;
})();
