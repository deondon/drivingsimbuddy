// 🏁 Lap card: every time you cross the line, the lap time and how it compares with every
// earlier lap on the same track (rank, vs best, vs last lap, vs average, a bar per lap).
// Every mode with laps, every lap (also laps the 🏆 board refuses; they are marked).
// History: the Go server (POST /api/laptimes answers with the earlier laps, then saves this
// one). Without a server (the offline copy) → localStorage ds.laptimes.<track> (last 200).
// Track groups: the 🧑‍🏫 coach "coach" (a new layout every lap, so its laps compare as one
// group), otherwise drive.trackKey().
(function () {
  "use strict";
  const KEEP_LOCAL = 200, BARS = 40;

  const fmt = (ms) => {
    const m = Math.floor(ms / 60000), s = (ms % 60000) / 1000;
    return `${m}:${s.toFixed(3).padStart(6, "0")}`;
  };
  // Signed seconds, 3 decimals: "−0.412" (faster) / "+0.230" (slower) / "±0.000".
  const delta = (d) => (d === 0 ? "±0.000" : (d < 0 ? "−" : "+") + (Math.abs(d) / 1000).toFixed(3));

  function groupKey(snap) {
    if (!snap) return "";
    if (snap.mode === "dynamic") return "coach";
    return snap.track;
  }

  // ms = this lap; before = earlier laps on this track, oldest first ([{ms, flag}]).
  function compare(ms, before) {
    const prev = (before || []).filter((l) => l && Number.isFinite(l.ms) && l.ms > 0);
    const n = prev.length;
    const out = { ms, n, total: n + 1, rank: 1, first: n === 0, best: false, dBest: null, dPrev: null, dAvg: null, bestMs: null, avgMs: null };
    if (!n) { out.best = true; return out; }
    let min = Infinity, sum = 0;
    for (const l of prev) { if (l.ms < min) min = l.ms; sum += l.ms; if (l.ms < ms) out.rank++; }
    out.bestMs = min;
    out.avgMs = Math.round(sum / n);
    out.best = ms < min;
    out.dBest = ms - min;
    out.dPrev = ms - prev[n - 1].ms;
    out.dAvg = ms - out.avgMs;
    return out;
  }

  // Bars for the last BARS laps + this one: taller = faster. Returns [{h 0..1, kind}].
  function bars(ms, before, max) {
    const all = (before || []).slice(-((max || BARS) - 1)).map((l) => ({ ms: l.ms, flag: l.flag || "" }));
    all.push({ ms, flag: "", self: true });
    let lo = Infinity, hi = -Infinity, bestI = -1;
    all.forEach((l, i) => { if (l.ms < lo) { lo = l.ms; bestI = i; } if (l.ms > hi) hi = l.ms; });
    return all.map((l, i) => ({
      h: hi === lo ? 1 : 0.2 + 0.8 * (hi - l.ms) / (hi - lo),
      kind: l.self ? "self" : i === bestI ? "best" : l.flag ? "flag" : "lap",
    }));
  }

  // Text lines for the card (pure, tested).
  function lines(c) {
    const head = c.first ? "🆕 First lap here" : c.best ? `🏆 New best · #1 of ${c.total}` : `${c.rank === 2 ? "🥈" : c.rank === 3 ? "🥉" : "📊"} #${c.rank} of ${c.total}`;
    const facts = c.first ? [] : [
      `🏆 ${c.best ? "was " + fmt(c.bestMs) : "best " + fmt(c.bestMs)} ${delta(c.dBest)}`,
      `⏪ last ${delta(c.dPrev)}`,
      `📊 avg ${delta(c.dAvg)}`,
    ];
    return { time: "🏁 " + fmt(c.ms), head, facts };
  }

  function svg(bs) {
    const W = 300, H = 40, gap = 2, w = Math.max(3, Math.min(18, (W - gap * (bs.length - 1)) / bs.length));
    const total = bs.length * w + (bs.length - 1) * gap, x0 = W - total;
    const fill = { self: "#ff5500", best: "#4cc46a", flag: "#555555", lap: "#999999" };
    return `<svg viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" role="img" aria-label="Earlier laps, newest on the right, taller is faster">` +
      bs.map((b, i) => { const h = Math.max(3, b.h * H); return `<rect x="${(x0 + i * (w + gap)).toFixed(1)}" y="${(H - h).toFixed(1)}" width="${w.toFixed(1)}" height="${h.toFixed(1)}" rx="1.5" fill="${fill[b.kind]}"${b.kind === "flag" ? ' fill-opacity=".6"' : ""}/>`; }).join("") +
      "</svg>";
  }

  const safeGet = (k) => { try { return localStorage.getItem(k); } catch (_) { return null; } };
  const safeSet = (k, v) => { try { localStorage.setItem(k, v); } catch (_) {} };

  // Earlier laps from the server (which then saves this one), or from this browser.
  function history(key, rec, online) {
    const local = () => {
      let list = [];
      try { list = JSON.parse(safeGet("ds.laptimes." + key) || "[]"); } catch (_) {}
      if (!Array.isArray(list)) list = [];
      const before = list.map((ms) => ({ ms }));
      list.push(rec.ms);
      safeSet("ds.laptimes." + key, JSON.stringify(list.slice(-KEEP_LOCAL)));
      return before;
    };
    if (!online) return Promise.resolve(local());
    return fetch("/api/laptimes", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(Object.assign({ track: key }, rec)) })
      .then((r) => (r.ok ? r.json() : Promise.reject(new Error("laptimes " + r.status))))
      .then((res) => res.before || [])
      .catch(() => local());
  }

  function mount(root, drive, opts) {
    const el = root && root.querySelector('[data-d="lapcard"]');
    const badge = root && root.querySelector('[data-d="lastlap"]');
    if (!el || !drive) return null;
    const online = !!(opts && opts.online);
    let hideT = 0;
    function show(c, snap, bs) {
      const L = lines(c);
      const note = snap.voided ? "⚠️ not counted · track limits" : snap.tainted ? "🧪 practice lap · not on 🏆" : "";
      el.innerHTML =
        `<div class="lc-top"><b class="lc-time">${L.time}</b><span class="lc-head${c.best ? " best" : ""}">${L.head}</span></div>` +
        (L.facts.length ? `<div class="lc-facts">${L.facts.map((f) => `<span>${f}</span>`).join("")}</div>` : "") +
        (c.n ? `<div class="lc-bars">${svg(bs)}<small>◀ older · ${c.n} earlier lap${c.n === 1 ? "" : "s"} · 🟠 this · 🟢 best</small></div>` : "") +
        (note ? `<div class="lc-note">${note}</div>` : "");
      el.hidden = false;
      el.classList.add("on");
      clearTimeout(hideT);
      hideT = setTimeout(() => el.classList.remove("on"), (opts && opts.ms) || 9000);
      if (badge) { badge.hidden = false; badge.textContent = `🏁 ${fmt(c.ms)} · ${c.first ? "🆕" : c.best ? "🏆" : "#" + c.rank + "/" + c.total}`; }
    }
    drive.onAction("lap", () => {
      const snap = drive.lastLap();
      if (!snap || snap.debug || !(snap.lapMs > 0)) return; // a 🐞 debug jump is not a lap
      const key = groupKey(snap);
      const rec = { mode: snap.mode, ms: snap.lapMs, flag: snap.voided ? "voided" : snap.tainted ? "tainted" : "" };
      history(key, rec, online).then((before) => show(compare(rec.ms, before), snap, bars(rec.ms, before)));
    });
    el.addEventListener("click", () => el.classList.remove("on"));
    return { show };
  }

  const api = { fmt, delta, groupKey, compare, bars, lines, mount };
  if (typeof module !== "undefined") module.exports = api;
  if (typeof window !== "undefined") window.LapCard = api;
})();
