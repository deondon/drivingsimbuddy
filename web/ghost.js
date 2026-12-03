// Ghost car of your best lap (ADR-0002). Pure helpers (unit-checked by drivesim/js_test/ghost.test.cjs)
// plus a best-lap store: server GET/POST /api/ghosts, localStorage when there is no server (offline copy).
// Samples are a flat array [t, u, x, kmh, t, u, x, kmh, ...] every 50 ms of lap time:
// t = lap time (s), u = lap progress 0..1 unwrapped (may dip just below 0 or past 1), x = lateral position.
(function (root) {
  const STEP = 0.05, N = 4, MAX = 20000;

  // Unwrap progress p (0..1) so it stays continuous with the previous value across the line.
  function unwrap(prevU, p) {
    if (prevU == null) return p > 0.5 ? p - 1 : p;
    return p + Math.round(prevU - p);
  }

  function recorder() {
    let s = [], next = 0, u = null;
    return {
      // Feed every frame; keeps one sample per 50 ms. Returns the unwrapped progress now.
      push(t, p, x, kmh) {
        u = unwrap(u, p);
        if (t >= next - 1e-3 && s.length < MAX * N) {
          s.push(+t.toFixed(3), +u.toFixed(5), +x.toFixed(4), +kmh.toFixed(1));
          next = (Math.round(t / STEP) + 1) * STEP;
        }
        return u;
      },
      reset() { s = []; next = 0; u = null; },
      // Hand over the finished lap's samples and start a new lap.
      take() { const out = s; s = []; next = 0; u = null; return out; },
      lastT: () => (s.length ? s[s.length - N] : -1),
      count: () => s.length / N,
    };
  }

  // First index i with samples[i*N+k] > v (k = 0 time, 1 progress); samples sorted on k.
  function upper(s, k, v) {
    let lo = 0, hi = s.length / N;
    while (lo < hi) { const m = (lo + hi) >> 1; if (s[m * N + k] > v) hi = m; else lo = m + 1; }
    return lo;
  }

  // Ghost position at lap time t: {p: progress 0..1, x} or null when outside the recorded lap.
  function at(s, t) {
    const n = s.length / N;
    if (n < 2 || t < s[0] || t > s[(n - 1) * N]) return null;
    const i = Math.min(n - 1, Math.max(1, upper(s, 0, t)));
    const a = (i - 1) * N, b = i * N, dt = s[b] - s[a];
    const f = dt > 0 ? (t - s[a]) / dt : 0;
    const u = s[a + 1] + (s[b + 1] - s[a + 1]) * f;
    return { p: ((u % 1) + 1) % 1, x: s[a + 2] + (s[b + 2] - s[a + 2]) * f };
  }

  // Lap time at which the ghost reached unwrapped progress u, or null outside its lap.
  function timeAt(s, u) {
    const n = s.length / N;
    if (n < 2 || u < s[1] || u > s[(n - 1) * N + 1]) return null;
    const i = Math.min(n - 1, Math.max(1, upper(s, 1, u)));
    const a = (i - 1) * N, b = i * N, du = s[b + 1] - s[a + 1];
    const f = du > 0 ? (u - s[a + 1]) / du : 0;
    return s[a] + (s[b] - s[a]) * f;
  }

  // Seconds behind (+) or ahead (−) of the ghost at the same point of the lap; null if unknown.
  function delta(s, u, t) {
    const g = timeAt(s, u);
    return g == null ? null : t - g;
  }

  const fmtDelta = (d) => `👻 ${d < 0 ? "−" : "+"}${Math.abs(d).toFixed(2)} s`;

  // Best-lap store. load(track) → Promise<{track, lap_ms, samples} | null>; save(...) → Promise<bool>.
  function store(fetchFn, ls) {
    const lsKey = (track) => "ds.ghost." + track;
    const local = {
      load(track) { try { return JSON.parse(ls.getItem(lsKey(track))) || null; } catch (_) { return null; } },
      save(g) {
        const old = local.load(g.track);
        if (old && old.lap_ms <= g.lap_ms) return false;
        try { ls.setItem(lsKey(g.track), JSON.stringify(g)); return true; } catch (_) { return false; }
      },
    };
    return {
      load(track) {
        if (!fetchFn) return Promise.resolve(local.load(track));
        return fetchFn("/api/ghosts?track=" + encodeURIComponent(track))
          .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
          .catch(() => local.load(track));
      },
      save(track, lapMs, samples) {
        const g = { track, lap_ms: lapMs, samples };
        if (!fetchFn) return Promise.resolve(local.save(g));
        return fetchFn("/api/ghosts", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(g) })
          .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
          .then((j) => !!j.saved)
          .catch(() => local.save(g));
      },
    };
  }

  // Which laps can become your ghost: your own best on this track, so any real lap counts
  // (another 🚘 Garage car, 🧱 barriers or 🚫 traffic off too). Only a lap that broke the 🏁
  // track limits or used a debug jump / ⏩ short lap does not. (The 🏆 board keeps its stricter
  // `tainted` rule.) Until 2026-11-27 any Garage car made every lap tainted, so no ghost was ever
  // saved once a car was imported.
  const counts = (snap) => !!snap && !snap.voided && !snap.debug && snap.lapMs >= 5000;

  // Garage car → short key part: "Qlourie Astral R" → "qlourie-astral-r" (max 16 chars).
  const carSlug = (name) => String(name || "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 16).replace(/-+$/, "");

  // Ghost track key: the track (Arcade physics ignore the car).
  const key = (mode, track, car) => {
    return track;
  };

  const Ghost = { STEP, MAX, unwrap, recorder, at, timeAt, delta, fmtDelta, store, counts, carSlug, key };
  if (typeof module !== "undefined" && module.exports) module.exports = Ghost;
  else root.Ghost = Ghost;
})(typeof window !== "undefined" ? window : globalThis);
