// Shared drive client: wheel / gamepad / keyboard input -> Rust wasm sim + road -> canvas + HUD.
// Used by the Go/HTMX page and the offline single-file copy. Exposes window.DriveSim.
(function () {
  "use strict";
  // Where this script was loaded from: render3d.js sits next to it (works under any sub-path).
  const BASE = (typeof document !== "undefined" && document.currentScript && document.currentScript.src) || (typeof location !== "undefined" ? location.href : "");
  const W = 640, H = 360;
  const fmt = (s) => {
    if (s == null || s < 0) return "–";
    const ms = Math.round(s * 1000);
    return `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}.${String(ms % 1000).padStart(3, "0")}`;
  };
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
  const gearName = (g) => (g < 0 ? "R" : g === 0 ? "N" : String(g));
  const safeGet = (k) => { try { return localStorage.getItem(k); } catch (_) { return null; } };
  const safeSet = (k, v) => { try { localStorage.setItem(k, v); } catch (_) {} };

  // Corner debrief (ADR-0005). c = {meta:[{id,start,apex,end}], stats:[{lost, entry, idealEntry, apex,
  // idealApex, exit, idealExit, dev, offroad}]}. Returns short lines: worst corner + cause, best corner.
  function cornerLines(c) {
    if (!c || !c.stats || !c.stats.length) return [];
    const ok = c.stats.map((s, i) => [s, i + 1]).filter(([s]) => Number.isFinite(s.lost));
    if (!ok.length) return [];
    const [w, wid] = ok.reduce((a, b) => (b[0].lost > a[0].lost ? b : a));
    const [b, bid] = ok.reduce((a, x) => (x[0].lost < a[0].lost ? x : a));
    const out = [];
    if (w.lost < 0.1) out.push("✅ Every corner on pace");
    else {
      const r = (v) => Math.round(v);
      // Biggest cause, in km/h-equivalents: 1 s off the road ≈ 30 km/h.
      const causes = [
        ["🔴", `entry +${r(w.entry - w.idealEntry)} km/h`, w.entry - w.idealEntry],
        ["🔴", `off-road ${w.offroad.toFixed(1)} s`, w.offroad * 30],
        ["🐢", `apex ${r(w.idealApex - w.apex)} km/h slow`, w.idealApex - w.apex],
        ["🐢", `exit ${r(w.idealExit - w.exit)} km/h slow`, w.idealExit - w.exit],
      ];
      const [emo, why, size] = causes.reduce((a, x) => (x[2] > a[2] ? x : a));
      out.push(`${size >= 4 ? emo : "🟡"} Corner ${wid} cost ${w.lost.toFixed(1)} s${size >= 4 ? " · " + why : ""}`);
    }
    if (ok.length > 1 && bid !== wid) out.push(`✅ Best corner: ${bid}`);
    return out;
  }
  // Heat colour for a corner's time lost (s): green < 0.1, yellow < 0.4, red ≥ 0.4.
  const heat = (lost) => (!Number.isFinite(lost) ? null : lost < 0.1 ? "#4cc46a" : lost < 0.4 ? "#f5b400" : "#e5484d");

  function pickPad() {
    const pads = [...(navigator.getGamepads ? navigator.getGamepads() : [])].filter(Boolean);
    return pads.find((p) => /g29|wheel|046d|racing/i.test(p.id)) || pads[0] || null;
  }


  // Bird's-eye map: track drawn once per size into an offscreen canvas, dots on top each frame.
  function makeMap(canvas, pts, line, corners) {
    const n = pts.length / 3;
    const g = canvas.getContext("2d");
    let base = null, size = 0, withLine = false, heatStats = null;
    const STEP = 5;
    const at = (p) => {
      const f = ((p % 1) + 1) % 1 * (n - 1), i = Math.floor(f), t = f - i, j = Math.min(i + 1, n - 1);
      return [pts[i * 3] + (pts[j * 3] - pts[i * 3]) * t, pts[i * 3 + 1] + (pts[j * 3 + 1] - pts[i * 3 + 1]) * t];
    };
    function build() {
      size = canvas.width;
      base = document.createElement("canvas");
      base.width = base.height = size;
      const b = base.getContext("2d"), pad = size * 0.08, sc = size - 2 * pad;
      const X = (i) => pad + pts[i * 3] * sc, Y = (i) => pad + pts[i * 3 + 1] * sc;
      b.lineJoin = b.lineCap = "round";
      b.beginPath();
      for (let i = 0; i < n; i++) (i ? b.lineTo : b.moveTo).call(b, X(i), Y(i));
      // Neutral track (pale kerb outline, dark road) so the orange car is the only bright thing on the map.
      b.strokeStyle = "#0a0a0c"; b.lineWidth = size * 0.075; b.stroke();
      b.strokeStyle = "#8a8a92"; b.lineWidth = size * 0.058; b.stroke();
      // Road surface, lighter where the road is higher.
      b.lineWidth = size * 0.044;
      for (let i = 0; i < n - 1; i++) {
        const e = pts[i * 3 + 2], c = Math.round(34 + e * 40);
        b.strokeStyle = `rgb(${c},${c},${c + 8})`;
        b.beginPath(); b.moveTo(X(i), Y(i)); b.lineTo(X(i + 1), Y(i + 1)); b.stroke();
      }
      if (withLine && line) {
        // Optimal line, offset across the road by its lateral position and coloured by pedal.
        b.lineWidth = size * 0.009;
        for (let i = 0; i < n - 1; i++) {
          const seg = Math.min(i * STEP, line.length / 3 - 1), q = line[seg * 3 + 2], xo = line[seg * 3];
          const dx = X(i + 1) - X(i), dy = Y(i + 1) - Y(i), len = Math.hypot(dx, dy) || 1, o = xo * size * 0.014;
          const ox = -dy / len * o, oy = dx / len * o;
          b.strokeStyle = q < 0 ? "#e5484d" : q > 0 ? "#4cc46a" : "#f5b400";
          b.beginPath(); b.moveTo(X(i) + ox, Y(i) + oy); b.lineTo(X(i + 1) + ox, Y(i + 1) + oy); b.stroke();
        }
      }
      // Corners (ADR-0005): stretch coloured by last-lap time lost, number at the apex.
      (corners || []).forEach((c, k) => {
        const col = heatStats && heatStats[k] ? heat(heatStats[k].lost) : null;
        const a = Math.floor(c.start / STEP), z = Math.min(n - 1, Math.ceil(c.end / STEP));
        if (col) {
          b.strokeStyle = col; b.globalAlpha = 0.85; b.lineWidth = size * 0.02;
          b.beginPath();
          for (let i = a; i <= z; i++) (i > a ? b.lineTo : b.moveTo).call(b, X(i), Y(i));
          b.stroke(); b.globalAlpha = 1;
        }
        // Label on the outside of the bend: turn direction from the cross product round the apex.
        const i = Math.max(1, Math.min(n - 2, Math.round(c.apex / STEP))), h = Math.min(3, i, n - 1 - i);
        const dx = X(i + 1) - X(i), dy = Y(i + 1) - Y(i), len = Math.hypot(dx, dy) || 1;
        const cross = (X(i) - X(i - h)) * (Y(i + h) - Y(i)) - (Y(i) - Y(i - h)) * (X(i + h) - X(i));
        const o = size * 0.06 * (cross > 0 ? -1 : 1);
        const lx = X(i) - dy / len * o, ly = Y(i) + dx / len * o, r = size * 0.032;
        b.beginPath(); b.arc(lx, ly, r, 0, Math.PI * 2);
        b.fillStyle = col || "#1e1e1e"; b.fill();
        b.lineWidth = size * 0.006; b.strokeStyle = "#f2f2f2"; b.stroke();
        b.fillStyle = col ? "#121212" : "#f2f2f2"; b.font = `bold ${Math.round(r * 1.2)}px system-ui`;
        b.textAlign = "center"; b.textBaseline = "middle";
        b.fillText(String(c.id), lx, ly + r * 0.06);
      });
      const [sx, sy] = [X(0), Y(0)], [tx, ty] = [X(1) - sx, Y(1) - sy], l = Math.hypot(tx, ty) || 1;
      const nx = -ty / l * size * 0.04, ny = tx / l * size * 0.04;
      b.strokeStyle = "#f2f2f2"; b.lineWidth = size * 0.012;
      b.beginPath(); b.moveTo(sx - nx, sy - ny); b.lineTo(sx + nx, sy + ny); b.stroke();
    }
    return {
      setLine(on) { withLine = on; base = null; },
      setHeat(stats) { heatStats = stats || null; base = null; },
      draw(player, cars) {
        if (!base || size !== canvas.width) build();
        const pad = size * 0.08, sc = size - 2 * pad, P = ([x, y]) => [pad + x * sc, pad + y * sc];
        g.clearRect(0, 0, size, size);
        g.drawImage(base, 0, 0);
        cars.forEach((p) => {
          const [x, y] = P(at(p));
          g.beginPath(); g.arc(x, y, size * 0.02, 0, Math.PI * 2);
          g.fillStyle = "#6cb8ff"; g.fill(); g.lineWidth = size * 0.006; g.strokeStyle = "#0a0a0c"; g.stroke();
        });
        // You: a big arrow in a pulsing halo, drawn last so nothing covers it.
        const [x, y] = P(at(player)), [x2, y2] = P(at(player + 0.004));
        const ang = Math.atan2(y2 - y, x2 - x), r = size * 0.062;
        const pulse = 0.5 + 0.5 * Math.sin(performance.now() / 260);
        g.beginPath(); g.arc(x, y, r * (1.25 + 0.45 * pulse), 0, Math.PI * 2);
        g.fillStyle = `rgba(255,85,0,${0.35 - 0.2 * pulse})`; g.fill();
        g.beginPath(); g.arc(x, y, r * 1.1, 0, Math.PI * 2);
        g.lineWidth = size * 0.012; g.strokeStyle = "#ffffff"; g.stroke();
        g.save(); g.translate(x, y); g.rotate(ang);
        g.beginPath(); g.moveTo(r, 0); g.lineTo(-r * 0.75, r * 0.7); g.lineTo(-r * 0.35, 0); g.lineTo(-r * 0.75, -r * 0.7); g.closePath();
        g.fillStyle = "#ff5500"; g.fill(); g.lineJoin = "round"; g.lineWidth = size * 0.014; g.strokeStyle = "#ffffff"; g.stroke();
        g.restore();
      },
    };
  }

  async function mount(root, opts) {
    const $ = (k) => root.querySelector(`[data-d="${k}"]`);
    const canvas = $("canvas"), ctx = canvas.getContext("2d");
    const ui = {
      speed: $("speed"), gear: $("gear"), lap: $("lap"), best: $("best"),
      overlay: $("overlay"), msg: $("msg"), start: $("start"), status: $("status"), toast: $("toast"),
      steer: $("bar-steer"), gas: $("bar-gas"), brake: $("bar-brake"), mute: $("sound"), passed: $("passed"),
    };
    canvas.width = W; canvas.height = H;

    let ex, sim;
    try {
      const resp = await fetch(opts.wasmUrl);
      if (!resp.ok) throw new Error(`wasm ${resp.status}`);
      const { instance } = await WebAssembly.instantiate(await resp.arrayBuffer(), {});
      ex = instance.exports;
      sim = ex.sim_new(W, H);
      try { // practice options survive reloads (🧱 Barriers off, 🚗 Traffic on by default)
        ex.sim_set_barriers(sim, localStorage.getItem("ds.opt.barriers") === "1" ? 1 : 0);
        ex.sim_set_traffic(sim, localStorage.getItem("ds.opt.traffic") === "0" ? 0 : 1);
      } catch (_) {}
      ui.map = $("map");
    } catch (e) {
      ui.msg.textContent = "⚠️ Sim failed to load · " + e.message;
      throw e;
    }

    let mapPts = new Float32Array(ex.memory.buffer, ex.sim_map_ptr(sim), ex.sim_map_len(sim)).slice();
    let linePts = new Float32Array(ex.memory.buffer, ex.sim_line_ptr(sim), ex.sim_line_len(sim)).slice();
    // Corner layout + last-lap corner stats (ADR-0005): see sim_corner_meta / sim_last_corners.
    const C_MAX = 64, C_STATS = 9, cMetaBuf = ex.sim_alloc_f32(C_MAX * 3), cStatBuf = ex.sim_alloc_f32(C_MAX * C_STATS);
    function readCornerMeta() {
      const k = Math.min(C_MAX, ex.sim_corner_count(sim));
      ex.sim_corner_meta(sim, cMetaBuf);
      const a = new Float32Array(ex.memory.buffer, cMetaBuf, k * 3);
      return Array.from({ length: k }, (_, i) => ({ id: i + 1, start: a[i * 3], apex: a[i * 3 + 1], end: a[i * 3 + 2] }));
    }
    function readCorners() {
      const meta = readCornerMeta();
      if (ex.sim_corner_count(sim) > C_MAX || !ex.sim_last_corners(sim, cStatBuf)) return { meta, stats: [] };
      const a = new Float32Array(ex.memory.buffer, cStatBuf, meta.length * C_STATS);
      const k = ["lost", "entry", "idealEntry", "apex", "idealApex", "exit", "idealExit", "dev", "offroad"];
      return { meta, stats: meta.map((_, i) => Object.fromEntries(k.map((name, j) => [name, a[i * C_STATS + j]]))) };
    }
    let birdseye = ui.map ? makeMap(ui.map, mapPts, linePts, readCornerMeta()) : null;
    // Re-read map + racing line after the track changes (Dynamic Track swaps laps).
    function refreshTrack() {
      mapPts = new Float32Array(ex.memory.buffer, ex.sim_map_ptr(sim), ex.sim_map_len(sim)).slice();
      linePts = new Float32Array(ex.memory.buffer, ex.sim_line_ptr(sim), ex.sim_line_len(sim)).slice();
      if (ui.map) { birdseye = makeMap(ui.map, mapPts, linePts, readCornerMeta()); birdseye.setLine(lineOn); }
    }
    const statsBuf = ex.sim_alloc_f32(12);
    // Lap vectors (ADR-0001): 64 speed fractions + 64 lateral positions, see sim/src/lib.rs VEC_BINS.
    const VEC_N = 128, vecBuf = ex.sim_alloc_f32(VEC_N);
    const readVec = (fn) => { fn(sim, vecBuf); return Array.from(new Float32Array(ex.memory.buffer, vecBuf, VEC_N)); };
    let lastLap = null, jumped = false;
    // Practice options: laps with walls or an empty road never count for boards or ghosts.
    const practice = { car: false, barriers: ex.sim_set_barriers && localStorage.getItem("ds.opt.barriers") === "1", traffic: localStorage.getItem("ds.opt.traffic") !== "0" };
    let lineOn = safeGet("ds.line") === "1";
    const lineBtn = $("linebtn"), ideal = $("ideal");
    function setLine(on) {
      lineOn = on;
      safeSet("ds.line", on ? "1" : "0");
      ex.sim_set_line(sim, on ? 1 : 0);
      if (birdseye) birdseye.setLine(on);
      if (lineBtn) { lineBtn.textContent = on ? "🏁 Line on" : "🏁 Line"; lineBtn.setAttribute("aria-pressed", String(on)); }
      if (ideal) ideal.hidden = !on;
    }
    if (lineBtn) lineBtn.addEventListener("click", () => setLine(!lineOn));
    setLine(lineOn);
    // Camera presets (ADR-0012): chase, close chase, cockpit. Render-only (no physics change).
    const CAMS = ["🎥 Chase", "🎥 Close", "🎥 Cockpit"];
    // 🎨 3D view (ADR-0017): three.js over WebGPU (or WebGL2). The software (classic) frame stays for
    // browsers that cannot run it and when the driver switches 3D off (ds.render3d = "0").
    const r3dBtn = $("r3d");
    let r3d = null, use3d = safeGet("ds.render3d") !== "0", r3dShown = false, r3dLoading = false, carInfo = null;
    const show3dBtn = (note) => {
      if (!r3dBtn) return;
      r3dBtn.textContent = use3d ? "🎨 3D" + (r3d ? " · " + r3d.backend : r3dLoading ? " ⏳" : "") : "🎨 3D off";
      r3dBtn.setAttribute("aria-pressed", String(use3d));
      if (note) r3dBtn.title = note;
    };
    const show3d = (on) => {
      if (on === r3dShown) return;
      r3dShown = on;
      canvas.style.visibility = on ? "hidden" : "";
      root.classList.toggle("r3d", on); // CSS: in the 3D cockpit the road is mid-screen, so cues move up
      if (r3d) r3d.setVisible(on);
      if (ex.sim_set_render) ex.sim_set_render(sim, on ? 0 : 1);
    };
    async function start3d() {
      if (r3d || r3dLoading || !use3d || !BASE || !ex.sim_world) return;
      r3dLoading = true; show3dBtn();
      try {
        const m = await import(new URL("render3d.js", BASE).href);
        r3d = await m.create({ ex, sim, screen: canvas.parentElement, base: canvas, carInfo });
        r3d.setVisible(false);
      } catch (e) {
        console.warn("🎨 3D view unavailable:", e);
        use3d = false;
        show3dBtn("⚠️ 3D did not start in this browser: " + (e && e.message ? e.message : e));
        toast("⚠️ 3D not available here · classic view");
      }
      r3dLoading = false; show3dBtn();
    }
    if (r3dBtn) r3dBtn.addEventListener("click", () => {
      use3d = !use3d;
      try { localStorage.setItem("ds.render3d", use3d ? "1" : "0"); } catch (_) {}
      if (!use3d) show3d(false);
      show3dBtn(); start3d();
    });
    show3dBtn(); start3d();
    const camBtn = $("camera");
    let cam = Math.max(0, CAMS.indexOf(CAMS[+safeGet("ds.camera")] || CAMS[0]));
    function setCamera(c, quiet) {
      cam = ((c % CAMS.length) + CAMS.length) % CAMS.length;
      safeSet("ds.camera", String(cam));
      if (ex.sim_set_camera) ex.sim_set_camera(sim, cam);
      root.classList.toggle("cockpit", cam === 2);
      if (camBtn) { camBtn.textContent = CAMS[cam]; camBtn.hidden = !ex.sim_set_camera; }
      if (!quiet) toast(CAMS[cam]);
    }
    if (camBtn) camBtn.addEventListener("click", () => setCamera(cam + 1));
    setCamera(cam, true);
    // Weather and time of day (ADR-0008): 🌅 sunset, 🌙 night, 🌧️ rain (70% grip, longer
    // braking), 🌫️ fog. The env is part of every track key, so wet laps never race dry ghosts.
    // Dynamic Track can set a coach env for a lap (setCoachEnv); the 🌦️ pick returns after.
    const ENVS = ["🌅 Sunset", "🌙 Night", "🌧️ Rain", "🌫️ Fog"], ENV_IDS = ["sunset", "night", "rain", "fog"];
    const envBtn = $("env");
    let userEnv = Math.min(3, Math.max(0, Math.floor(+safeGet("ds.env") || 0))), coachEnv = null, env = -1;
    // 📏 Real tracks got their own road width + kerbs (ADR-0040): "~w1" keeps older ghosts and
    // laps readable without racing them.
    const keyTrack = () => track + (/^real-/.test(track) ? "~w1" : "") + (env > 0 ? "~" + ENV_IDS[env] : "");
    function applyEnv(quiet) {
      const e = ex.sim_set_env ? (coachEnv != null ? coachEnv : userEnv) : 0;
      if (envBtn) {
        envBtn.textContent = ENVS[userEnv];
        envBtn.hidden = !ex.sim_set_env;
        envBtn.title = "🌦️ Sunset · Night · Rain · Fog (K)" + (coachEnv != null ? " · coach set " + ENVS[coachEnv] : "");
      }
      if (e === env) return;
      env = e;
      if (ex.sim_set_env) ex.sim_set_env(sim, env);
      ENV_IDS.forEach((id, i) => root.classList.toggle("env-" + id, i === env));
      if (linePts) { refreshTrack(); loadGhost(); }
      if (!quiet) toast(ENVS[env] + (env === 2 ? " · brake earlier" : ""));
    }
    function setEnv(e) {
      userEnv = ((e % ENVS.length) + ENVS.length) % ENVS.length;
      safeSet("ds.env", String(userEnv));
      applyEnv();
    }
    if (envBtn) envBtn.addEventListener("click", () => setEnv(userEnv + 1));
    // Live coaching cues (ADR-0003): braking boards + HUD badge + optional voice.
    // The 🧑‍🏫 coach turns them off above 60% difficulty (setCues).
    const CUE_SHOW_M = 150, CUE_ICON = ["🛑 Brake", "↪️ Turn in", "🎯 Apex", "🟢 Gas"], CUE_SAY = ["Brake", "Turn in", "Apex", "Gas"];
    const cueEl = $("cue"), voiceBtn = $("voice"), cueBuf = ex.sim_next_cue ? ex.sim_alloc_f32(4) : 0;
    const canSpeak = typeof window.speechSynthesis !== "undefined" && typeof window.SpeechSynthesisUtterance === "function";
    let cueGate = true, voiceOn = canSpeak && safeGet("ds.voice") !== "0", spokenCorner = -1, cueText = "";
    const cuesOn = () => (mode === "arcade" || mode === "dynamic") && cueGate && !!cueBuf;
    function applyCues() {
      if (ex.sim_set_cues) ex.sim_set_cues(sim, cuesOn() ? 1 : 0);
      if (cueEl && !cuesOn()) { cueEl.hidden = true; cueText = ""; }
      spokenCorner = -1;
    }
    function showVoice() {
      if (!voiceBtn) return;
      voiceBtn.textContent = voiceOn ? "🗣️ Voice on" : "🗣️ Voice";
      voiceBtn.setAttribute("aria-pressed", String(voiceOn));
      voiceBtn.disabled = !canSpeak;
      if (!canSpeak) voiceBtn.title = "🗣️ Speech not available in this browser";
    }
    // 🗣️ Co-driver (static/codriver.js): step-by-step spoken coaching with its own volume.
    // Without codriver.js (an older offline copy) the voice falls back to one phrase per cue.
    const voiceVolNum = (v) => { const n = parseInt(v, 10); return Number.isFinite(n) ? Math.min(100, Math.max(0, n)) : 85; };
    let voiceVol = voiceVolNum(safeGet("ds.voiceVol"));
    // 💬 Subtitles: every co-driver call is also written on screen (works with the voice muted).
    const subEl = $("sub"), subsBtn = $("subs"), cdEl = $("countdown");
    const cdLabel = cdEl && cdEl.querySelector("b"), cdBar = cdEl && cdEl.querySelector("u");
    let subsOn = safeGet("ds.subs") !== "0", subTimer = 0;
    function showSub(text, prio) {
      if (!subEl || !subsOn) return;
      subEl.textContent = text;
      subEl.classList.toggle("urgent", prio >= 3);
      subEl.classList.add("on");
      clearTimeout(subTimer);
      const ms = Math.min(4500, Math.max(1500, 900 + text.split(/\s+/).length * 330));
      subTimer = setTimeout(() => subEl.classList.remove("on"), ms);
    }
    function showSubs() {
      if (!subsBtn) return;
      subsBtn.textContent = subsOn ? "💬 Subtitles on" : "💬 Subtitles";
      subsBtn.setAttribute("aria-pressed", String(subsOn));
    }
    if (subsBtn) subsBtn.addEventListener("click", () => {
      subsOn = !subsOn;
      safeSet("ds.subs", subsOn ? "1" : "0");
      showSubs();
      if (!subsOn && subEl) subEl.classList.remove("on");
      toast(subsOn ? "💬 Subtitles on" : "💬 Subtitles off");
    });
    showSubs();
    // 🧠 What the co-driver learned about your timing is kept in localStorage ds.codriverAdapt.
    let savedAdapt = null;
    try { savedAdapt = JSON.parse(safeGet("ds.codriverAdapt") || "null"); } catch (_) {}
    const codriver = window.CoDriver ? window.CoDriver.create({
      volume: voiceVol / 100, audio: (it) => voiceOn && canSpeak && (!it || !window.Comfort || window.Comfort.voiceOk(it.prio)), onShow: showSub, synth: canSpeak ? window.speechSynthesis : null,
      adapt: savedAdapt, saveAdapt: (a) => safeSet("ds.codriverAdapt", JSON.stringify(a)),
    }) : null;
    let lapEvent = null;
    function say(text, prio, key, gap) {
      if (codriver) { if (voiceOn || subsOn) codriver.say(text, prio || 2, key, gap); return; }
      if (!voiceOn || !canSpeak) return;
      try {
        const u = new SpeechSynthesisUtterance(text);
        u.rate = 1.25;
        u.volume = voiceVol / 100;
        window.speechSynthesis.cancel();
        window.speechSynthesis.speak(u);
      } catch (_) { /* speech blocked (e.g. artifact iframe): the badge still shows */ }
    }
    const voiceVolEl = $("voicevol");
    if (voiceVolEl) {
      voiceVolEl.value = voiceVol;
      voiceVolEl.addEventListener("input", () => {
        voiceVol = voiceVolNum(voiceVolEl.value);
        safeSet("ds.voiceVol", String(voiceVol));
        if (codriver) codriver.setVolume(voiceVol / 100);
      });
      voiceVolEl.addEventListener("change", () => say("Voice check.", 2, "volcheck", 800));
    }
    // Metres → racing-line lateral x that far ahead (line_flat: x, speed, pedal per segment).
    const M_PER_SEG = 200 / (12000 / (240 / 3.6));
    function lineXAhead(m) {
      if (!linePts || !linePts.length) return null;
      const n = linePts.length / 3, i = Math.floor((ex.sim_player_progress(sim) * n + m / M_PER_SEG) % n);
      return linePts[((i % n) + n) % n * 3];
    }
    if (voiceBtn) voiceBtn.addEventListener("click", () => {
      voiceOn = canSpeak && !voiceOn;
      safeSet("ds.voice", voiceOn ? "1" : "0");
      showVoice();
      toast(voiceOn ? "🗣️ Co-driver on" : "🗣️ Co-driver off");
      if (!voiceOn && codriver) codriver.reset();
      if (voiceOn) say("Co-driver on. I'll call every corner.", 2);
    });
    showVoice();
    function updateCue() {
      // The co-driver talks whenever the voice is on (even when the coach hides the visual cues).
      if (codriver && (voiceOn || subsOn) && running && (mode === "arcade" || mode === "dynamic") && cueBuf) {
        const has = ex.sim_next_cue(sim, cueBuf), a = new Float32Array(ex.memory.buffer, cueBuf, 4);
        codriver.update({
          cue: has ? { kind: a[0] | 0, corner: a[1] | 0, m: a[2], kmh: a[3] } : null,
          shape: (id) => (ex.sim_corner_shape ? ex.sim_corner_shape(sim, id) : 0),
          kmh: tele.kmh || 0, gas: tele.gas || 0, brake: tele.brake || 0, steer: tele.steer || 0, x: tele.x || 0,
          lineX: lineXAhead, offroad: !!ex.sim_offroad(sim), crash: !!(tele.events & 16), lap: lapEvent,
          cornerInfo: window.RealTracks && window.RealTracks.cornerInfo ? (id) => window.RealTracks.cornerInfo(api, id) : null,
        });
      }
      lapEvent = null;
      // ➡️ Next-turn chip: which turn is coming and how far ("↪️ T3 · Paddock Hill · 150 m").
      const ntEl = $("nextturn");
      if (ntEl && tick % 6 === 0) {
        let txt = "";
        if (running && (mode === "arcade" || mode === "dynamic") && cueBuf && ex.sim_next_cue(sim, cueBuf)) {
          const a = new Float32Array(ex.memory.buffer, cueBuf, 4);
          const id = a[1] | 0, m = a[2];
          const sh = ex.sim_corner_shape ? ex.sim_corner_shape(sim, id) : 0;
          const info = window.RealTracks && window.RealTracks.cornerInfo ? window.RealTracks.cornerInfo(api, id) : null;
          const name = info && info.label ? info.label : `T${id}`;
          if (m < 400) txt = `${sh > 0 ? "↪️" : sh < 0 ? "↩️" : "➡️"} ${name} · ${Math.max(0, Math.round(m / 10) * 10)} m`;
        }
        setT(ntEl, txt);
        ntEl.hidden = !txt;
      }
      // Live countdown subtitle (🛑 Brake in 1.4 s → 🛑 BRAKE NOW) with a shrinking bar.
      if (cdEl) {
        const cd = codriver && subsOn && running && (mode === "arcade" || mode === "dynamic") ? codriver.countdown() : null;
        cdEl.hidden = !cd;
        if (cd) {
          const now = cd.t < 0.35;
          setT(cdLabel, now ? cd.label.replace(/^(\S+) (.*)$/, (m, e, w) => `${e} ${w.toUpperCase()} NOW`) : `${cd.label} in ${cd.t.toFixed(1)} s`);
          setCss(cdBar, `width:${Math.round(Math.max(0, Math.min(1, cd.t / cd.of)) * 100)}%`);
          cdEl.classList.toggle("urgent", !!cd.urgent);
          cdEl.classList.toggle("now", now);
        }
      }
      if (!cueEl && !voiceOn) return;
      let text = "", kind = -1;
      if (cuesOn() && running && ex.sim_next_cue(sim, cueBuf)) {
        const a = new Float32Array(ex.memory.buffer, cueBuf, 4);
        const k = a[0] | 0, corner = a[1] | 0, m = a[2], kmh = a[3];
        if (m <= CUE_SHOW_M) {
          kind = k;
          const when = m < 5 ? "now" : `in ${Math.round(m / 5) * 5} m`;
          // Brake cue depends on your speed: no need if you're already slow enough;
          // urgent if you can't scrub the speed in the distance left (~1.4 g of braking).
          const v = (tele.kmh || 0) / 3.6, vt = kmh / 3.6;
          const needM = (v * v - vt * vt) / (2 * 14);
          const brakeState = k !== 0 ? "" : (tele.kmh || 0) <= kmh + 3 ? "ok" : needM > m + 5 ? "late" : "";
          text = brakeState === "ok" ? `✅ T${corner} OK at this speed · ≤${Math.round(kmh)} km/h`
            : brakeState === "late" ? `⚠️ BRAKE NOW · late · T${corner} → ${Math.round(kmh)} km/h`
            : k === 0 ? `${CUE_ICON[0]} ${when} → ${Math.round(kmh)} km/h · T${corner}`
            : k === 2 ? `${CUE_ICON[2]} ${when} · ${Math.round(kmh)} km/h · T${corner}`
            : `${CUE_ICON[k]} ${when} · T${corner}`;
          if (cueEl) cueEl.classList.toggle("late", brakeState === "late");
          // Voice: one phrase per corner, said ~0.4 s before the point (or at once if late).
          const lead = Math.max(3, (tele.kmh || 0) / 3.6 * 0.4);
          if (!codriver && corner !== spokenCorner && k !== 2 && brakeState !== "ok" && (m <= lead || brakeState === "late")) { spokenCorner = corner; say(brakeState === "late" ? "Brake now" : CUE_SAY[k]); }
        }
      }
      if (!cueEl || text === cueText) return;
      cueText = text;
      cueEl.textContent = text;
      cueEl.dataset.k = String(kind);
      cueEl.hidden = !text;
    }
    const toggleMap = () => { if (ui.map) ui.map.classList.toggle("big"); };
    if (ui.map) {
      ui.map.addEventListener("click", toggleMap);
      ui.map.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); toggleMap(); } });
    }
    const mapBtn = $("mapbtn");
    if (mapBtn) mapBtn.addEventListener("click", toggleMap);
    let frameNo = 0;
    const keys = new Set();
    let soundOn = safeGet("ds.engineMuted") !== "1";
    let running = false, audio = null, kbSteer = 0, last = performance.now();
    let learningBtn = null, firstSeen = null, touched = [], padId = "", prevBtns = [];
    // A button already held at connect (G29 reports one stuck) stays ignored until it is released once.
    let seenUp = [];
    let grade = 0, locked = false, mode = ""; // set by api.setMode()
    // Plug-and-play physics: automatic gears, no clutch to manage.
    function arcadeLike() {
      return mode === "arcade" || mode === "dynamic";
    }
    let usingWheel = false;
    // Arcade / coach: 2× the wheel setting (270° → full lock at ±67°). Full lock = the grip limit,
    // so fast bends need it; 1.5× (±90°) still felt like too much winding (playtest 2026-11-24).
    const ARCADE_STEER = 2.0;
    const listeners = [];
    const actionFns = {};
    const fire = (name) => (actionFns[name] || []).forEach((fn) => fn());
    const tele = {};
    let track = "default";
    const num = (v) => { const x = Math.fround(+v || 0); return x === 0 ? "0" : String(Number(x.toPrecision(9))); };

    // One ImageData over the wasm frame buffer, rebuilt only if wasm memory grows.
    let img = null, imgPtr = 0;
    const blit = () => {
      const ptr = ex.sim_frame(sim);
      if (!img || img.data.buffer !== ex.memory.buffer || ptr !== imgPtr) {
        imgPtr = ptr;
        img = new ImageData(new Uint8ClampedArray(ex.memory.buffer, ptr, W * H * 4), W, H);
      }
      ctx.putImageData(img, 0, 0);
    };
    // DOM writes only when the value changes (the HUD updates 60 times a second).
    const setT = (el, v) => { if (el && el._t !== v) { el._t = v; el.textContent = v; } };
    const setCss = (el, v) => { if (el && el._c !== v) { el._c = v; el.style.cssText = v; } };
    let tick = 0;
    const perf = { input: 0, sim: 0, blit: 0, hud: 0, frame: 0, interval: 16.7, gap: 0, slow: 0, frames: 0 };
    // ⏩ Short test laps for the Arcade coach (track_gen FOCUS_LADDER_SHORT = 11).
    let shortLaps = safeGet("ds.shortLaps") === "1";

    function toast(t, ms) {
      ui.toast.textContent = t;
      ui.toast.classList.add("on");
      clearTimeout(toast.h);
      toast.h = setTimeout(() => ui.toast.classList.remove("on"), ms || 2600);
    }

    // Sound (ADR-0010): static/audio.js builds the WebAudio graph; this file only feeds it telemetry.
    const volNum = (v) => { const n = parseInt(v, 10); return Number.isFinite(n) ? Math.min(100, Math.max(0, n)) : 70; };
    let volume = volNum(safeGet("ds.volume"));
    // 🔊 Engine voice picker (saved in ds.engineVoice).
    // Playtest kept three (2026-11-24): 🎺 deep (closest to a real car, default), 🅱️ growl, 🌊 smooth.
    // audio.js still has rough/old (its tests compare against them); they are not offered here.
    const KEEP = ["deep", "new", "smooth"];
    const VOICES = () => {
      const all = (window.DriveAudio && window.DriveAudio.VOICES) || [];
      const kept = KEEP.map((id) => all.find((v) => v.id === id)).filter(Boolean);
      return kept.length ? kept : [{ id: "new", label: "🅱️ new" }];
    };
    const engineVoice = () => { const v = safeGet("ds.engineVoice"); return VOICES().some((x) => x.id === v) ? v : VOICES()[0].id; };
    // Every choice is its own pill and the active one is lit (a single cycling button hid the choices).
    let voiceBox = $("enginevoice");
    if (voiceBox && voiceBox.tagName === "BUTTON") { // older markup (offline copy): swap the button for a group
      const span = document.createElement("span"); span.dataset.d = "enginevoice"; voiceBox.replaceWith(span); voiceBox = span;
    }
    const voiceLabel = (id) => (VOICES().find((x) => x.id === id) || VOICES()[0]).label;
    function showVoices() {
      if (!voiceBox) return;
      if (!voiceBox.querySelector("[data-voice]")) {
        voiceBox.className = "ds-voices"; voiceBox.setAttribute("role", "group"); voiceBox.setAttribute("aria-label", "Engine sound");
        const lab = document.createElement("span"); lab.className = "ds-voices-label"; lab.textContent = "🔊 Sound"; voiceBox.appendChild(lab);
        VOICES().forEach((x) => {
          const btn = document.createElement("button");
          btn.type = "button"; btn.className = "ds-pill"; btn.dataset.voice = x.id; btn.textContent = x.label; btn.title = "Engine sound: " + x.label;
          btn.addEventListener("click", () => pickVoice(x.id));
          voiceBox.appendChild(btn);
        });
      }
      const cur = engineVoice();
      voiceBox.querySelectorAll("[data-voice]").forEach((btn) => { const on = btn.dataset.voice === cur; btn.classList.toggle("on", on); btn.setAttribute("aria-pressed", String(on)); });
    }
    function pickVoice(v) {
      safeSet("ds.engineVoice", v);
      if (audio && audio.setVoice) audio.setVoice(v); else startAudio();
      showVoices();
      toast("🔊 Engine sound: " + voiceLabel(v));
    }
    showVoices();
    function startAudio() {
      if (!soundOn || !window.DriveAudio) return;
      if (!audio) {
        const ao = { muted: !soundOn, volume, engineVoice: engineVoice() };
        audio = window.DriveAudio.create(ao);
      }
      if (!audio.start()) audio = null;
    }

    function showMute() {
      if (!ui.mute) return;
      ui.mute.textContent = soundOn ? "🔊 Engine" : "🔇 Engine";
      ui.mute.setAttribute("aria-pressed", String(!soundOn));
      ui.mute.title = soundOn ? "Mute engine (M)" : "Unmute engine (M)";
    }
    function setSound(on) {
      soundOn = on;
      safeSet("ds.engineMuted", on ? "0" : "1");
      showMute();
      if (on) { startAudio(); if (audio) audio.setMuted(false); }
      else if (audio) audio.setMuted(true);
      toast(on ? "🔊 Engine on" : "🔇 Engine muted");
    }


    function readPad(s) {
      const pad = pickPad();
      if (!pad) { padId = ""; return null; }
      if (pad.id !== padId) {
        padId = pad.id; firstSeen = pad.axes.slice(); touched = pad.axes.map(() => false);
        seenUp = pad.buttons.map((b) => !b.pressed); prevBtns = pad.buttons.map(() => false);
      }
      pad.buttons.forEach((b, i) => { if (!b.pressed) seenUp[i] = true; });
      pad.axes.forEach((v, i) => { if (Math.abs(v - firstSeen[i]) > 0.02) touched[i] = true; });
      const ax = (i) => (i >= 0 && i < pad.axes.length ? pad.axes[i] : 0);
      const wheel = ax(s.steer_axis) * (s.steer_invert ? -1 : 1);
      let steer = wheel;
      steer = clamp(steer / (s.lock_deg / 900), -1, 1);
      if (Math.abs(steer) < s.deadzone) steer = 0;
      const pedal = (i, inv) => {
        if (!touched[i] && firstSeen[i] === 0) return 0;
        let n = (ax(i) + 1) / 2;
        if (inv) n = 1 - n;
        n = clamp(n, 0, 1);
        return n < s.deadzone ? 0 : n;
      };
      // 🕹️ ADR-0050: a gamepad's analog triggers can be the pedals (gas_btn / brake_btn, 0..1).
      const btnPedal = (i) => { const b = pad.buttons[i], n = b ? b.value || (b.pressed ? 1 : 0) : 0; return n < s.deadzone ? 0 : clamp(n, 0, 1); };
      const isBtn = (i) => Number.isInteger(i) && i >= 0;
      const now = pad.buttons.map((b, i) => b.pressed && !!seenUp[i]);
      const edge = (i) => i >= 0 && !!now[i] && !prevBtns[i];
      const shift = edge(s.shift_up_btn) ? 1 : edge(s.shift_down_btn) ? -1 : 0;
      let hGear = null;
      const actions = ["ignite", "reset", "retry", "next", "mute", "camera"].filter((a) => edge(s[a + "_btn"] ?? -1));
      const newBtn = now.findIndex((p, i) => p && !prevBtns[i]);
      prevBtns = now;
      return {
        pad, steer, wheel, shift, hGear, newBtn, actions,
        anyButton: now.some(Boolean),
        gas: isBtn(s.gas_btn) ? btnPedal(s.gas_btn) : pedal(s.throttle_axis, s.throttle_invert),
        brake: isBtn(s.brake_btn) ? btnPedal(s.brake_btn) : pedal(s.brake_axis, s.brake_invert),
      };
    }


    function begin() {
      running = true;
      ui.overlay.hidden = true;
      startAudio();
      canvas.focus();
    }
    ui.start.addEventListener("click", begin);
    $("reset").addEventListener("click", () => { api.setup(false, 0, grade); toast("🔁 Back to start"); });
    $("sound").addEventListener("click", () => setSound(!soundOn));
    const volEl = $("volume");
    if (volEl) {
      volEl.value = volume;
      volEl.addEventListener("input", () => {
        volume = volNum(volEl.value);
        safeSet("ds.volume", String(volume));
        if (audio) audio.setVolume(volume); else startAudio();
      });
    }
    showMute();
    const fsBtn = $("fullscreen");
    if (fsBtn) fsBtn.addEventListener("click", () => {
      const el = root.querySelector(".ds-screen");
      (document.fullscreenElement ? document.exitFullscreen() : el.requestFullscreen()).catch(() => toast("⛶ Not allowed here"));
    });

    addEventListener("keydown", (e) => {
      if (e.target.closest && e.target.closest("input,select,textarea")) return;
      const k = e.key.toLowerCase();
      if (!e.repeat && k === "m") setSound(!soundOn);
      if (!e.repeat && k === "b") toggleMap();
      if (!e.repeat && k === "l") setLine(!lineOn);
      if (!e.repeat && k === "v") setCamera(cam + 1);
      if (!e.repeat && k === "k") setEnv(userEnv + 1);
      if (!running) return;
      if (["arrowleft", "arrowright", "arrowup", "arrowdown", " "].includes(k)) e.preventDefault();
      keys.add(k);
    });
    addEventListener("keyup", (e) => keys.delete(e.key.toLowerCase()));
    addEventListener("gamepadconnected", (e) => toast("🎮 " + e.gamepad.id.slice(0, 40)));

    // Ghost car of your best lap (ADR-0002): record (t, progress, x, km/h) every 50 ms of lap time,
    // keep the fastest clean lap per track key, draw it in Rust and show a live 👻 ± delta.
    // Needs ghost.js (window.Ghost); without it (e.g. an older offline copy) this is a no-op.
    const G = window.Ghost && ex.sim_set_ghost ? window.Ghost : null;
    const ghostBtn = $("ghost"), deltaEl = $("delta");
    const ghostStore = G ? (opts.ghostStore || G.store(typeof fetch === "function" ? fetch.bind(window) : null, window.localStorage)) : null;
    const ghostRec = G ? G.recorder() : null;
    function ghostKey() {
      if (G && G.key) return G.key(mode, keyTrack(), practice.car && practice.carName);
      return keyTrack();
    }
    // 👻 The button / G switch the ghost of your best lap off and on ("0" / "1" in ds.ghost).
    const GM = ["0", "1"];
    let ghostMode = GM.includes(safeGet("ds.ghost")) ? safeGet("ds.ghost") : "1";
    let ghost = null, ghostU = 0, lastLapT = 0, deltaText = "";
    const bestOn = () => ghostMode === "1" || ghostMode === "b";
    const ghostOn = () => ghostMode !== "0";
    function showGhost() {
      if (ghostBtn) {
        const label = { 0: "👻 Ghost", 1: "👻 Ghost on" };
        ghostBtn.hidden = !G;
        ghostBtn.textContent = label[ghostMode];
        ghostBtn.setAttribute("aria-pressed", String(ghostOn()));
        let title = ghost ? `👻 Best lap ${fmt(ghost.lap_ms / 1000)}` : "👻 No best lap yet";
        ghostBtn.title = title + " · G";
      }
      let shown = bestOn() && !!ghost;
      if (deltaEl && !shown) { deltaEl.hidden = true; deltaText = ""; }
      if (G && !(bestOn() && ghost)) ex.sim_set_ghost(sim, 0, 0, 0);
    }
    function setGhost(m) {
      ghostMode = GM.includes(m) ? m : "0";
      safeSet("ds.ghost", ghostMode);
      showGhost();
      const t = { 0: "👻 Ghost off", 1: ghost ? "👻 Ghost on" : "👻 Ghost on · drive a clean lap first" };
      toast(t[ghostMode]);
    }
    const nextMode = () => GM[(GM.indexOf(ghostMode) + 1) % GM.length];
    function loadGhost() {
      if (!G) return;
      const k = ghostKey();
      ghost = null;
      ghostRec.reset();
      showGhost();
      ghostStore.load(k).then((g) => {
        if (k !== ghostKey() || !g || !Array.isArray(g.samples)) return;
        ghost = g;
        showGhost();
      });
    }
    if (ghostBtn) ghostBtn.addEventListener("click", () => setGhost(nextMode()));
    addEventListener("keydown", (e) => {
      if (e.repeat || (e.target.closest && e.target.closest("input,select,textarea"))) return;
      if (G && e.key.toLowerCase() === "g") setGhost(nextMode());
    });
    // Before sim_step (which renders): place the ghosts where they were at the lap time after this step.
    function drawGhost(dt) {
      if (!G) return;
      const t = ex.sim_lap_time(sim) + dt;
      if (bestOn() && ghost) {
        const pos = running ? G.at(ghost.samples, t) : null;
        ex.sim_set_ghost(sim, pos ? pos.p : 0, pos ? pos.x : 0, pos ? 1 : 0);
      }
    }
    // After the lap check: record this frame and update the delta badge.
    function recordGhost(lapSnap) {
      if (!G) return;
      if (lapSnap) {
        const samples = ghostRec.take(), k = ghostKey();
        const clean = (G.counts ? G.counts(lapSnap) : !lapSnap.tainted && lapSnap.lapMs >= 5000) && lapSnap.track === keyTrack() && samples.length >= 8;
        // Only a clean lap on this same track can become the ghost (Dynamic Track swaps laps in "lap").
        if (clean && (!ghost || lapSnap.lapMs < ghost.lap_ms)) {
          const had = !!ghost;
          ghost = { track: k, lap_ms: lapSnap.lapMs, samples };
          ghostStore.save(k, lapSnap.lapMs, samples);
          showGhost();
          if (had && bestOn()) toast("👻 New ghost · " + fmt(lapSnap.lapMs / 1000), 2500);
        }
      }
      const t = ex.sim_lap_time(sim);
      if (t < lastLapT - 0.25) { // 🔁 reset or setup restarted the lap
        ghostRec.reset();
      }
      lastLapT = t;
      if (!running) return;
      ghostU = ghostRec.push(t, ex.sim_player_progress(sim), tele.x || 0, tele.kmh || 0);
      if (!deltaEl || frameNo % 6) return;
      const d = bestOn() && ghost ? G.delta(ghost.samples, ghostU, t) : null;
      let dp = null, df = null;
      if (d == null && dp == null && df == null && !deltaText) return;
      const mk = (v) => (window.Comfort ? window.Comfort.mark(v) : ""); // 🎨 ▲ ahead / ▼ behind (ADR-0048)
      const parts = [d == null ? "" : mk(d) + G.fmtDelta(d)];
      const text = parts.filter(Boolean).join(" · ");
      if (text === deltaText) return;
      deltaText = text;
      deltaEl.textContent = text;
      deltaEl.hidden = !text;
      const dd = d != null ? d : dp != null ? dp : df;
      deltaEl.classList.toggle("ahead", dd != null && dd < 0);
      deltaEl.classList.toggle("behind", dd != null && dd >= 0);
    }

    // ⏸️ Held (another part of the page uses the wheel, e.g. 🎮 Fix controls): no input, no physics.
    let held = false, lastTele = null;
    let slowLap = false, calmSet = -1; // 👓 ADR-0048: a lap with 🐢 slow motion is tainted; 🤢 calm sent to the sim
    function frame(now) {
      // ⚡ ADR-0021: skip only true extra frames (120/144 Hz screens), never a 60 Hz frame with jitter.
      if (window.Pace ? window.Pace.skip(now - last) : now - last < 10) { requestAnimationFrame(frame); return; }
      if (held) { last = now; requestAnimationFrame(frame); return; }
      const dt = Math.min(0.05, (now - last) / 1000);
      perf.gap = now - last;
      last = now;
      tick++;
      const t0 = performance.now();
      const s = opts.getSettings();
      const p = readPad(s);
      const k = (a, b) => keys.has(a) || keys.has(b);
      const kl = k("arrowleft", "a"), kr = k("arrowright", "d");
      const kTarget = kr && !kl ? 1 : kl && !kr ? -1 : 0;
      kbSteer += (kTarget - kbSteer) * Math.min(1, dt * 8);
      let steer = kbSteer, gas = k("arrowup", "w") ? 1 : 0, brake = k("arrowdown", "s") ? 1 : 0, clutch = 0;
      if (p) {
        if (Math.abs(kTarget) < 0.01 && Math.abs(kbSteer) < 0.05) {
          steer = mode === "arcade" || mode === "dynamic" ? clamp(p.steer * ARCADE_STEER, -1, 1) : p.steer;
          usingWheel = true;
        } else usingWheel = false;
        gas = Math.max(gas, p.gas);
        brake = Math.max(brake, p.brake);
        if (!running && !ui.start.hidden && (p.anyButton || (arcadeLike() && (p.gas > 0.2 || p.brake > 0.2)))) begin();
        if (arcadeLike()) {
          clutch = 0;
          if (!learningBtn && running && !locked) p.actions.forEach((a) => {
            if (a === "mute") setSound(!soundOn);
            else if (a === "camera") setCamera(cam + 1);
            else if (a === "reset") { api.setup(false, 0, 0); toast("🔁 Back to start"); }
          });
        }
      }
      if (tick % 15 === 0 || !ui.status._t) {
        setT(ui.status, p ? "🎮 " + p.pad.id.replace(/\(.*?\)/g, "").trim().slice(0, 32) : "⌨️ Keys · 🎮 press a wheel button");
        ui.status.classList.toggle("live", !!p);
      }

      if (arcadeLike()) clutch = 0;
      // 👓 🐢 Slow motion (ADR-0048, comfort.js decides per mode): step dt × speed.
      const sdt = window.Comfort ? window.Comfort.dt(dt, mode) : dt;
      if (running && sdt !== dt) slowLap = true;
      if (ex.sim_set_calm && window.Comfort && (calmSet < 0 || tick % 30 === 0)) { const c = window.Comfort.calm() ? 1 : 0; if (c !== calmSet) { ex.sim_set_calm(sim, c); calmSet = c; } }
      const stepArgs = running ? [sdt, steer, gas, brake, clutch] : [0, 0, 0, 0, 0];
      drawGhost(stepArgs[0]);
      // Cockpit wheel graphic: the G29's real angle (axis ±1 = ±450° on a 900° wheel); keys turn it by the lock.
      if (ex.sim_set_wheel_angle) ex.sim_set_wheel_angle(sim, p && usingWheel ? p.wheel * (window.Steering ? window.Steering.range() / 2 : 450) : steer * (s.lock_deg || 270) / 2);
      // Behind the start overlay nothing moves: redraw 4 times a second, not 60.
      const idle = !running && tick % 15 !== 0;
      const t1 = performance.now();
      if (!idle) ex.sim_step(sim, ...stepArgs);
      const t2 = performance.now();
      if (!idle) {
        const ext3d = { brake: running ? brake : 0 };
        const drew = !!(r3d && use3d && r3d.draw(dt, ext3d));
        show3d(drew);
        if (!drew) blit();
      }
      const t3 = performance.now();

      Object.assign(tele, {
        dt, steer, gas, brake, clutch, running,
        rpm: ex.sim_rpm(sim), gear: ex.sim_gear(sim), kmh: ex.sim_speed_kmh(sim), v: ex.sim_velocity(sim),
        accel: ex.sim_accel(sim), engine: !!ex.sim_engine_on(sim),
        events: ex.sim_events(sim), grade,
        x: ex.sim_player_x(sim), curve: ex.sim_curve(sim), wheel: p ? p.wheel : null,
        mz: ex.sim_ffb_torque ? ex.sim_ffb_torque(sim) : null,
      });
      tele.mode = mode;
      if (tele.events & 16) toast("💥 Bump!", 900);
      if (ui.passed && mode === "arcade") setT(ui.passed, String(ex.sim_overtakes(sim)));
      if (ideal && lineOn) ideal.textContent = `🎯 ideal ${Math.round(ex.sim_line_target_kmh(sim))} km/h`;

      setT(ui.speed, String(Math.round(tele.kmh)));
      let gearTxt = (arcadeLike() ? "A" : "") + gearName(tele.gear);
      setT(ui.gear, gearTxt);
      let lapShown = !!ui.lap;
      if (lapShown) setT(ui.lap, fmt(ex.sim_lap_time(sim)));
      const pc = (v) => Math.round(v * 200) / 2;
      setCss(ui.steer, `left:${pc(0.5 + Math.min(0, steer) * 0.5)}%;width:${pc(Math.abs(steer) * 0.5)}%`);
      setCss(ui.gas, `width:${pc(gas)}%`);
      setCss(ui.brake, `width:${pc(brake)}%`);
      root.classList.toggle("offroad", !!ex.sim_offroad(sim));

      const lap = ex.sim_take_lap(sim);
      let lapSnap = null;
      if (lap >= 0) {
        // Snapshot before "lap" listeners run: Dynamic Track swaps the lap inside its listener.
        // A lap that included a debug jump is not a real lap: never save or rank it.
        // 🏁 Real tracks (ADR-0016): a lap that missed a sector line or broke track limits never ranks.
        const voided = track.startsWith("real-") && ex.sim_sectors ? !api.sectors().lastValid : false;
        lastLap = { mode, track: keyTrack(), env: ENV_IDS[env], voided, debug: jumped || shortLaps, tainted: voided || jumped || shortLaps || slowLap || practice.barriers || !practice.traffic || practice.car, slow: slowLap, lapMs: Math.round(lap * 1000), vector: readVec(ex.sim_last_vector), line: readVec(ex.sim_line_vector), corners: readCorners() };
        jumped = false;
        slowLap = false;
        lapSnap = lastLap;
        // Ghost first: Dynamic Track may swap the track inside a "lap" listener.
        recordGhost(lapSnap);
        if (mode === "dynamic") lapEvent = { sec: lap, best: false };
        fire("lap");
        // Heat map only while the lap that made it is still on screen (Dynamic Track swaps laps in "lap").
        if (birdseye && lastLap.track === keyTrack()) birdseye.setHeat(lastLap.corners.stats);
      }
      if (lap >= 0 && mode === "arcade" && !lastLap.tainted) {
        // The 🏆 board is the 🌅 Sunset (dry) lap; other envs keep their own ghost + lap library.
        if (env === 0) {
          const best = opts.getBest ? opts.getBest() : null;
          lapEvent = { sec: lap, best: best == null || lap * 1000 < best };
          // The 🏁 lap card (lapcard.js) shows the time; the toast is only for pages without it.
          if (!$("lapcard")) toast((best == null || lap * 1000 < best ? "🏆 New best " : "🏁 Lap ") + fmt(lap));
          opts.onLap && opts.onLap(Math.round(lap * 1000));
        } else if (!$("lapcard")) toast(ENVS[env] + " 🏁 Lap " + fmt(lap));
      }
      if (ui.best && opts.getBest) { const b = opts.getBest(); ui.best.textContent = b == null ? "–" : fmt(b / 1000); }

      if (audio) audio.update(tele, ex.sim_grip_use ? ex.sim_grip_use(sim) : 0);
      let mapShown = !!birdseye;
      if (mapShown && (++frameNo % 2 === 0)) {
        const cars = [];
        for (let i = 0, n = ex.sim_traffic_len(sim); i < n; i++) cars.push(ex.sim_traffic_progress(sim, i));
        birdseye.draw(ex.sim_player_progress(sim), cars);
      }
      if (!lapSnap) recordGhost(null);
      updateCue();
      lastTele = tele;
      listeners.forEach((fn) => fn(tele));
      // 🐞 Debug stats (static/debug.js reads api.perf): rolling averages, slow-frame count.
      const t4 = performance.now(), ka = 0.05;
      perf.input = perf.input * (1 - ka) + (t1 - t0) * ka;
      perf.sim = idle ? perf.sim : perf.sim * (1 - ka) + (t2 - t1) * ka;
      perf.blit = idle ? perf.blit : perf.blit * (1 - ka) + (t3 - t2) * ka;
      perf.hud = perf.hud * (1 - ka) + (t4 - t3) * ka;
      perf.frame = perf.frame * (1 - ka) + (t4 - t0) * ka;
      perf.interval = perf.interval * (1 - ka) + Math.min(100, perf.gap) * ka;
      if (running && perf.gap > 25) perf.slow++;
      perf.frames++;
      requestAnimationFrame(frame);
    }

    const api = {
      tele,
      toast,
      onFrame: (fn) => listeners.push(fn),
      onAction: (name, fn) => (actionFns[name] = actionFns[name] || []).push(fn),
      fire,
      root,
      soundOn: () => soundOn,
      perf,
      shortLaps: () => shortLaps,
      setShortLaps(on) { shortLaps = !!on; safeSet("ds.shortLaps", on ? "1" : "0"); },
      trackKey: () => track,
      ghostKey: () => ghostKey(),
      bestGhost: () => ghost,
      carName: () => (practice.car && practice.carName) || "",
      segments: () => ex.sim_line_len(sim) / 3,
      wasmMB: () => ex.memory.buffer.byteLength / 1048576,
      camera: () => cam,
      envName: () => ENV_IDS[Math.max(0, env)],
      lapTime: () => ex.sim_lap_time(sim),
      progress: () => ex.sim_player_progress(sim),
      // 🚦 Corner signs (static/cornersigns.js): which corner the car is in, tint a corner's signs.
      cornerAt: () => (ex.sim_corner_at ? ex.sim_corner_at(sim) : 0),
      cornerCount: () => ex.sim_corner_count(sim),
      setCornerTint: (id, rgb) => (ex.sim_set_corner_tint ? ex.sim_set_corner_tint(sim, id, rgb == null ? -1 : rgb) : 0),
      applyModeClasses() {
        root.classList.toggle("arcade", mode === "arcade" || mode === "dynamic");
        root.classList.toggle("dynamic", mode === "dynamic");
        // Automatic gearboxes hide the RPM read-outs (no clutch to manage).
        root.classList.toggle("auto", arcadeLike());
      },
      pickPad,
      lockInput: (on) => { locked = !!on; },
      setup(engineOn, gear, g) {
        ex.sim_reset(sim);
        startAudio();
      },
      // "arcade" = plug and play; "dynamic" = 🕹️ Arcade with the 🧑‍🏫 coach on: arcade physics on coach-built laps.
      // ⏸️ Hold the sim while another game uses the wheel: stop, show the start overlay, release
      // the wheel's force (one paused frame to the listeners → ffb.js sends neutral), mute.
      hold(on) {
        held = !!on;
        if (held) {
          running = false;
          ui.overlay.hidden = false;
          if (lastTele) listeners.forEach((fn) => fn(Object.assign({}, lastTele, { running: false })));
          if (audio) audio.setMuted(true);
        } else if (audio && soundOn) audio.setMuted(false);
      },
      setMode(m) {
        if (m === mode) return;
        const was = mode;
        mode = m === "dynamic" ? m : "arcade";
        if (was === "dynamic") { ex.sim_set_track(sim, 255, 0, 0); track = "default"; refreshTrack(); coachEnv = null; applyEnv(true); }
        let simMode = arcadeLike() ? 1 : 0;
        ex.sim_set_mode(sim, simMode);
        cueGate = true; applyCues();
        loadGhost();
        grade = 0;
        api.applyModeClasses();
        let msg = arcadeLike() ? "🕹️ Press the gas to go" : "🚗 Ready";
        ui.msg.textContent = msg;
        if (running && arcadeLike()) startAudio();
      },
      setTrack(focus, difficulty, seed) {
        ex.sim_set_track(sim, focus, difficulty, seed);
        track = focus === 255 ? "default" : `${focus},${num(difficulty)},${seed >>> 0}`;
        refreshTrack();
        loadGhost();
      },
      // 🏁 Real tracks (ADR-0016, static/tracks.js): load track i of real_tracks::TRACKS (255 = the
      // default lap). The car goes back to the start line. `key` (e.g. "real-ctmp-ddt") becomes the
      // track key for ghosts, laps and the lap library.
      setRealTrack(i, key) {
        if (!ex.sim_set_real) return false;
        ex.sim_set_real(sim, i);
        track = i === 255 ? "default" : key;
        jumped = false;
        refreshTrack();
        loadGhost();
        return true;
      },
      realTrack: () => (ex.sim_real ? ex.sim_real(sim) : 255),
      realCount: () => (ex.sim_real_count ? ex.sim_real_count() : 0),
      // [official m, our m, official turns, our turns, approximate, line lap s, elevation range m,
      //  📏 narrowest / widest road m (ADR-0040)]
      realInfo(i) {
        if (!ex.sim_real_info) return null;
        const buf = ex.sim_alloc_f32(9);
        if (!ex.sim_real_info(i, buf)) return null;
        const a = new Float32Array(ex.memory.buffer, buf, 9);
        return { officialM: a[0], m: a[1], officialTurns: a[2], turns: a[3], approximate: a[4] > 0.5, lineSec: a[5], eleM: a[6], widthMin: a[7], widthMax: a[8] };
      },
      // { key, name } of track i (built-in or local), or null.
      realLabel(i) {
        if (!ex.sim_real_label) return null;
        if (!api._lblBuf) api._lblBuf = ex.sim_alloc_u8(96);
        const n = ex.sim_real_label(i, api._lblBuf, 96);
        if (!n) return null;
        const [key, name] = new TextDecoder().decode(new Uint8Array(ex.memory.buffer, api._lblBuf, n)).split("\t");
        return { key, name };
      },
      // ⏱️ Sectors + lap validity (sim_sectors): see sim/src/lib.rs SECTORS_N.
      sectors() {
        if (!ex.sim_sectors) return null;
        if (!api._secBuf) api._secBuf = ex.sim_alloc_f32(11);
        ex.sim_sectors(sim, api._secBuf);
        const a = new Float32Array(ex.memory.buffer, api._secBuf, 11);
        return { passed: a[0], at: [a[1], a[2]], last: [a[3], a[4], a[5]], lastValid: a[6] > 0.5, lastInvalid: a[7], marks: [a[8], a[9]], offSec: a[10] };
      },
      // "Turn 3 · Paddock Hill" on a real track, "Turn 3" elsewhere ("" = no such corner).
      cornerLabel(id) {
        if (!ex.sim_corner_label) return id ? "Turn " + id : "";
        if (!api._lblBuf) api._lblBuf = ex.sim_alloc_u8(96);
        const n = ex.sim_corner_label(sim, id, api._lblBuf, 96);
        return new TextDecoder().decode(new Uint8Array(ex.memory.buffer, api._lblBuf, n));
      },
      // 🧑‍🏫 Arcade coach ladder: the level where element i joins (null on an older sim.wasm),
      // and the element bit mask of the current lap (−1 on an older sim.wasm).
      ladderUnlock: (i) => (ex.sim_ladder_unlock ? ex.sim_ladder_unlock(i) : null),
      trackElements: () => (ex.sim_track_elements ? ex.sim_track_elements(sim) : -1),
      lastStats() {
        ex.sim_last_stats(sim, statsBuf);
        const a = new Float32Array(ex.memory.buffer, statsBuf, 12);
        const k = ["time", "optimal", "offroad", "crashes", "overtakes", "dev", "steerRate", "ratio", "maxX", "overspeed", "shortfall", "exit"];
        return Object.fromEntries(k.map((name, i) => [name, a[i]]));
      },
      // Last finished lap as {mode, track, lapMs, vector[128], line[128], corners} (null before the first lap).
      lastLap: () => lastLap,
      // Corner debrief lines for the last lap (ADR-0005), e.g. ["🔴 Corner 4 cost 0.8 s · entry +18 km/h", "✅ Best corner: 2"].
      cornerLines: () => cornerLines(lastLap && lastLap.corners),
      setLine,
      isLineOn: () => lineOn,
      // Weather / time of day (ADR-0008): 0 sunset, 1 night, 2 rain, 3 fog.
      setEnv,
      // Dynamic Track: env for the coached lap (null = back to the 🌦️ pick).
      setCoachEnv(e) { coachEnv = e == null ? null : Math.min(3, Math.max(0, e | 0)); applyEnv(true); },
      env: () => ENV_IDS[Math.max(0, env)],
      // Ghost car (ADR-0002): toggle, and the stored best lap for this track ({track, lap_ms, samples} or null).
      setGhost,
      ghost: () => ghost,
      // Coaching cues gate (🧑‍🏫 coach: off above 60% difficulty).
      setCues(on) { cueGate = !!on; applyCues(); },
      cuesOn,
      // 🗣️ Co-driver: other page scripts speak through it (respects 🗣️ on/off and volume).
      say: (text, prio, key, gap) => say(text, prio, key, gap),
      voiceOn: () => voiceOn,
      coDriverAdapt: () => (codriver ? codriver.adapt() : null),
      resetCoDriver: () => codriver && codriver.resetAdapt(),
      // Testing hook: jump to a fraction of the lap (e.g. 0.995 to cross the line next).
      practice,
      // 👻 Load the ghost for the current key again (e.g. after a car change).
      reloadGhost: () => loadGhost(),
      setBarriers(on) { practice.barriers = !!on; ex.sim_set_barriers(sim, on ? 1 : 0); },
      setTraffic(on) { practice.traffic = !!on; ex.sim_set_traffic(sim, on ? 1 : 0); },
      carInfo: () => ({ gears: ex.sim_car_gears(sim), redline: ex.sim_car_redline(sim) }),
      // 🚘 Car look: style 0 sedan · 1 retro · 2 sport · 3 classic · 4 hatch; [r,g,b]; plate text.
      // 🎨 The 3D body follows the 🚘 Garage spec (name, body style, wheels).
      setCarInfo(spec) { carInfo = spec || null; if (r3d) r3d.setCarInfo(carInfo); },
      setLook(style, color, plate) {
        if (!ex.sim_set_look) return;
        const bytes = new TextEncoder().encode(String(plate || "").toUpperCase().slice(0, 8));
        const ptr = ex.sim_alloc_f32(4);
        new Uint8Array(ex.memory.buffer, ptr, bytes.length).set(bytes);
        ex.sim_set_look(sim, style | 0, color[0] | 0, color[1] | 0, color[2] | 0, ptr, bytes.length);
      },
      debugJump: (frac) => {
        jumped = true;
        ex.sim_debug_jump(sim, frac);
      },
      mode: () => mode,
      lineTime: () => ex.sim_line_time(sim),
      line: () => linePts,
      begin,
      isRunning: () => running,
    };

    applyEnv(true); // after the ghost store and recorder exist (both are used inside)
    loadGhost();
    blit();
    ui.msg.textContent = "🚗 Ready";
    ui.start.hidden = false;
    requestAnimationFrame(frame);
    return api;
  }

  window.DriveSim = { mount, fmt, gearName, cornerLines };
})();
