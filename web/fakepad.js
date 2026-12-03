// 🎮 Fake G29 for end-to-end tests (ADR-0049). TEST ONLY: the page loads it only when the URL has
// ?fakepad or #fakepad (index.html guard), or a test injects it before the page scripts run.
// It replaces navigator.getGamepads with ONE pad that looks like the owner's G29 + 3 pedals +
// Driving Force H-shifter, with the measured raw values (probe 2026-11-21/27):
//   axis 0 = wheel (−1 left … +1 right over 900°), pedals rest at +1 and read −1 when pressed
//   (left = axis 1, right/gas = axis 2, middle = axis 5), H-shifter 1st–6th = buttons 12–17,
//   R = 18, paddles ➡️ 4 ⬅️ 5, ✕ 0 □ 1 ○ 2 △ 3, R2/L2 6/7, R3/L3 10/11, dial/enter 22/23, PS 24.
// When the owner re-measures the wheel, change the constants here (one place).
// API (browser): window.__fakepad = { set, release, state, raw, pad, play, hideTab, showTab, probe }.
// Pure parts (toRaw, makePad, play, check) are unit-tested in js_test/fakepad.test.cjs.
(function () {
  "use strict";
  const G29_ID = "G29 Driving Force Racing Wheel (Vendor: 046d Product: c24f)";
  const N_AXES = 10, N_BUTTONS = 25;
  const AXIS = { wheel: 0, left: 1, right: 2, middle: 5, dpad: 9 };
  // D-pad hat at rest: Chrome's neutral hat value. ESTIMATE (not measured on the owner's G29).
  const HAT_REST = 3.2857142857142856;
  const BUTTON = {
    cross: 0, square: 1, circle: 2, triangle: 3, paddleRight: 4, paddleLeft: 5,
    r2: 6, l2: 7, r3: 10, l3: 11, dial: 22, enter: 23, ps: 24,
  };
  const H_GEARS = [12, 13, 14, 15, 16, 17, 18]; // 1st–6th, R
  const RANGE_DEG = 900; // lock to lock: axis ±1 = ±450°
  // Which physical pedal does which job: the owner's setup since 2026-11-27 (brake LEFT, clutch MIDDLE).
  const OWNER_PEDALS = { brake: "left", clutch: "middle", gas: "right" };
  // The same setup as saved wheel settings (server/data/settings.json fields); e2e runs start from it.
  const OWNER_SETTINGS = { steer_axis: 0, steer_invert: false, throttle_axis: 2, throttle_invert: true, brake_axis: 1, brake_invert: true, clutch_axis: 5, clutch_invert: true, shift_up_btn: 4, shift_down_btn: 5, h_gears: H_GEARS.slice() };

  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
  const num = (v, d) => (Number.isFinite(+v) ? +v : d);
  // Pedal pressed fraction 0..1 → raw axis: 0 % = +1 (rest), 50 % = 0, 100 % = −1.
  const pedalRaw = (frac) => 1 - 2 * clamp(num(frac, 0), 0, 1);
  // Wheel degrees (right = +) → raw axis −1..1.
  const wheelRaw = (deg) => clamp(num(deg, 0) / (RANGE_DEG / 2), -1, 1);
  // Gear → H-shifter button index (null = neutral): 1..6, "R" / -1.
  function gearButton(g) {
    if (g === "R" || g === "r" || g === -1) return H_GEARS[6];
    const n = parseInt(g, 10);
    return n >= 1 && n <= 6 ? H_GEARS[n - 1] : null;
  }
  const buttonIndex = (b) => (typeof b === "number" ? b : BUTTON[b] ?? -1);

  // Physical state (what the driver's hands and feet do) — the single source of truth.
  function restState() {
    return { wheelDeg: 0, left: 0, middle: 0, right: 0, gear: null, buttons: [], pedals: Object.assign({}, OWNER_PEDALS) };
  }
  // Merge a partial input ({ wheelDeg, gas, brake, clutch, left, middle, right, gear, buttons, pedals })
  // onto a state. gas / brake / clutch go to whichever physical pedal state.pedals names.
  function merge(state, input) {
    const s = Object.assign({}, state, { buttons: state.buttons.slice(), pedals: Object.assign({}, state.pedals) });
    if (!input) return s;
    if (input.pedals) Object.assign(s.pedals, input.pedals);
    if ("wheelDeg" in input) s.wheelDeg = num(input.wheelDeg, 0);
    ["left", "middle", "right"].forEach((k) => { if (k in input) s[k] = clamp(num(input[k], 0), 0, 1); });
    ["gas", "brake", "clutch"].forEach((role) => {
      if (role in input) s[s.pedals[role]] = clamp(num(input[role], 0), 0, 1);
    });
    if ("gear" in input) s.gear = input.gear === "N" || input.gear === 0 ? null : input.gear;
    if ("buttons" in input) s.buttons = (input.buttons || []).map(buttonIndex).filter((i) => i >= 0 && i < N_BUTTONS);
    return s;
  }
  // State → raw Gamepad axes and pressed buttons (what Chrome would report).
  function toRaw(state) {
    const axes = new Array(N_AXES).fill(0);
    axes[AXIS.wheel] = wheelRaw(state.wheelDeg);
    axes[AXIS.left] = pedalRaw(state.left);
    axes[AXIS.middle] = pedalRaw(state.middle);
    axes[AXIS.right] = pedalRaw(state.right);
    axes[AXIS.dpad] = HAT_REST;
    const pressed = new Array(N_BUTTONS).fill(false);
    state.buttons.forEach((i) => { pressed[i] = true; });
    const g = gearButton(state.gear);
    if (g != null) pressed[g] = true;
    return { axes, pressed };
  }
  // A Gamepad-shaped object (read-only snapshot, like Chrome's).
  function makePad(state, timestamp, index) {
    const { axes, pressed } = toRaw(state);
    return {
      id: G29_ID, index: index || 0, connected: true, mapping: "", timestamp: timestamp || 0,
      axes: Object.freeze(axes),
      buttons: Object.freeze(pressed.map((p) => Object.freeze({ pressed: p, touched: p, value: p ? 1 : 0 }))),
      vibrationActuator: null,
    };
  }

  // ✅ One expectation: actual vs "want". want = number/string (equal), or a string with an
  // operator: ">0.5", "<0.05", ">=1", "<=3", "!=0", "~regex"; an array = every item must pass.
  function check(actual, want) {
    if (Array.isArray(want)) return want.length > 0 && want.every((w) => check(actual, w));
    if (typeof want === "string") {
      const m = /^(>=|<=|!=|>|<|~)\s*(.*)$/.exec(want);
      if (m) {
        const [, op, rest] = m;
        if (op === "~") return actual != null && new RegExp(rest).test(String(actual));
        if (op === "!=") return String(actual) !== rest;
        if (actual == null || actual === "") return false;
        const a = +actual, b = +rest;
        if (!Number.isFinite(a) || !Number.isFinite(b)) return false;
        return op === ">" ? a > b : op === "<" ? a < b : op === ">=" ? a >= b : a <= b;
      }
      return String(actual) === want;
    }
    if (typeof want === "boolean") return actual === want;
    return +actual === +want;
  }
  const INPUT_KEYS = ["wheelDeg", "gas", "brake", "clutch", "left", "middle", "right", "gear", "buttons", "pedals"];
  const inputOf = (step) => {
    const o = {};
    let any = false;
    INPUT_KEYS.forEach((k) => { if (k in step) { o[k] = step[k]; any = true; } });
    return any ? o : null;
  };

  // ▶️ Play a scripted drive. script = { name, steps: [{ at: s, ...inputs, tap?, click?, hash?, tab?,
  // expect?: { path: want }, within?: s, note? }] }. env = { now() ms, sleep(ms), set(input),
  // probe(path), click?(sel), hash?("#daily"), tab?("hide"|"show"), frames?() page frame count }. Inputs hold until a later step changes them.
  // An expect polls every 50 ms until every path passes or `within` (default 2 s) runs out.
  // Resolves { ok, name, results: [{ at, note, ok, got }] } — never throws on a failed check.
  async function play(script, env) {
    const steps = (script.steps || []).slice().sort((a, b) => num(a.at, 0) - num(b.at, 0));
    // Let the page read the pad at rest first (≥ 2 frames): drive.js ignores a button that is
    // already down when it first sees the pad (a real "held at connect" case).
    if (env.frames) { const f0 = env.frames(), s0 = env.now(); while (env.frames() - f0 < 2 && env.now() - s0 < 5000) await env.sleep(20); }
    const t0 = env.now();
    const results = [];
    for (const step of steps) {
      const wait = t0 + num(step.at, 0) * 1000 - env.now();
      if (wait > 0) await env.sleep(wait);
      const input = inputOf(step);
      if (input) env.set(input);
      if (step.tap != null) {
        // Hold the press for ≥ 150 ms AND ≥ 2 page frames, then the release the same, so a slow
        // (software-rendered, loaded) page still sees one clean press edge.
        const btns = [].concat(step.tap).map(buttonIndex);
        const hold = async () => {
          const f0 = env.frames ? env.frames() : 0, s0 = env.now();
          do await env.sleep(env.frames ? 20 : 150);
          while (env.frames && (env.frames() - f0 < 2 || env.now() - s0 < 150) && env.now() - s0 < 3000);
        };
        env.set({ press: btns });
        await hold();
        env.set({ unpress: btns });
        await hold();
      }
      // ⌨️ Keys (ADR-0050 arcade page): "keydown": "ArrowUp" holds a key until "keyup": "ArrowUp".
      if (step.keydown && env.key) env.key("keydown", step.keydown);
      if (step.keyup && env.key) env.key("keyup", step.keyup);
      if (step.hash && env.hash) env.hash(step.hash);
      if (step.click && env.click) await env.click(step.click);
      if (step.tab && env.tab) env.tab(step.tab);
      if (step.expect) {
        const within = num(step.within, 2) * 1000, start = env.now();
        let got = {}, ok = false;
        for (;;) {
          got = {};
          ok = Object.entries(step.expect).every(([path, want]) => {
            const v = env.probe(path);
            got[path] = v;
            return check(v, want);
          });
          if (ok || env.now() - start >= within) break;
          await env.sleep(50);
        }
        results.push({ at: num(step.at, 0), note: step.note || "", ok, want: step.expect, got });
      }
    }
    return { name: script.name || "", ok: results.every((r) => r.ok), results };
  }

  const api = {
    G29_ID, N_AXES, N_BUTTONS, AXIS, BUTTON, H_GEARS, RANGE_DEG, HAT_REST, OWNER_PEDALS, OWNER_SETTINGS,
    pedalRaw, wheelRaw, gearButton, buttonIndex, restState, merge, toRaw, makePad, check, play,
  };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  if (typeof window === "undefined" || typeof navigator === "undefined") return;

  // ── Browser install ─────────────────────────────────────────────────────────────────────
  let state = restState(), stamp = 0, connected = false, lastTele = null, hooked = false, hidden = false, frameN = 0;
  const now = () => (window.performance ? performance.now() : Date.now());
  const pads = () => [connected ? makePad(state, stamp, 0) : null, null, null, null];
  try {
    Object.defineProperty(navigator, "getGamepads", { configurable: true, writable: true, value: pads });
  } catch (_) { navigator.getGamepads = pads; }
  function connect() {
    if (connected) return;
    connected = true;
    try {
      const ev = new Event("gamepadconnected");
      Object.defineProperty(ev, "gamepad", { value: makePad(state, stamp, 0) });
      window.dispatchEvent(ev);
    } catch (_) {}
  }
  function set(input) {
    if (input && input.press) state = merge(state, { buttons: state.buttons.concat(input.press) });
    else if (input && input.unpress) state = merge(state, { buttons: state.buttons.filter((b) => !input.unpress.includes(b)) });
    else state = merge(state, input);
    stamp = now();
    connect();
    return state;
  }
  function hook() {
    if (hooked || !window.__drive || !window.__drive.onFrame) return;
    hooked = true;
    window.__drive.onFrame((t) => { lastTele = t; frameN++; });
  }
  // probe("tele.brake") → last frame's telemetry; "hud.gear" → text of [data-d="gear"];
  // "dom:<css>" → text of that element (or null); "pad.axes.1" → raw value the page reads;
  // "visibility" → document.visibilityState; "frames" → page frames seen so far.
  function probe(path) {
    hook();
    const dig = (o, keys) => keys.reduce((v, k) => (v == null ? v : v[k]), o);
    if (path.startsWith("tele.")) return dig(lastTele, path.slice(5).split("."));
    if (path.startsWith("hud.")) { const el = document.querySelector(`[data-d="${path.slice(4)}"]`); return el ? el.textContent.trim() : null; }
    if (path.startsWith("dom:")) { const el = document.querySelector(path.slice(4)); return el ? el.textContent.trim() : null; }
    if (path.startsWith("pad.")) return dig(pads()[0], path.slice(4).split("."));
    if (path === "visibility") return document.visibilityState;
    if (path === "frames") return frameN;
    return undefined;
  }
  // 🙈 Hide / show the tab: the page sees document.hidden + visibilitychange like a real tab switch.
  function tab(what) {
    hidden = what === "hide";
    try {
      Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
      Object.defineProperty(document, "visibilityState", { configurable: true, get: () => (hidden ? "hidden" : "visible") });
    } catch (_) {}
    document.dispatchEvent(new Event("visibilitychange"));
    window.dispatchEvent(new Event(hidden ? "blur" : "focus"));
  }
  async function click(sel) {
    const el = document.querySelector(sel);
    if (!el) throw new Error("fakepad: no element " + sel);
    el.click();
  }
  const env = {
    now, sleep: (ms) => new Promise((r) => setTimeout(r, ms)), set, probe, click, tab,
    hash: (h) => { location.hash = h; },
    key: (type, k) => window.dispatchEvent(new KeyboardEvent(type, { key: k, bubbles: true })),
    frames: () => frameN,
  };
  window.__fakepad = Object.assign({}, api, {
    set, release: () => { state = restState(); stamp = now(); return state; },
    state: () => JSON.parse(JSON.stringify(state)), raw: () => toRaw(state), pad: () => pads()[0],
    probe, hideTab: () => tab("hide"), showTab: () => tab("show"),
    play: (script) => { hook(); connect(); return play(script, env); },
  });
})();
