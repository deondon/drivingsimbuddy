// 🕹️ ADR-0050 E1: the pure parts of the simple public Arcade page (arcade.html + arcade.js).
// No DOM, no network: input detection, the wheel / gamepad presets, the 🎮 Fix controls
// wizard steps, the hint line, the ⚙️ settings, the best lap per track and one small storage
// object (localStorage under "dsa.*"). Node-tested: js_test/arcade.test.cjs.
// Exposes window.ArcadeCore (browser) and module.exports (node).
(function () {
  "use strict";

  // ── Input detection ──────────────────────────────────────────────────────────────
  // A wheel: the name says so (G29, G920, G923, Driving Force, "wheel", "racing"), or a
  // Logitech vendor id (046d) without the browser's "standard" gamepad layout. A Logitech
  // gamepad (F310 / F710) also says 046d but has the standard layout, so it stays a gamepad.
  const WHEEL_NAME = /g29|g920|g923|driving\s*force|wheel|racing/i;
  function isWheel(p) {
    if (!p || !p.id) return false;
    return WHEEL_NAME.test(p.id) || (/046d/i.test(p.id) && p.mapping !== "standard");
  }
  // pads = navigator.getGamepads() (array-like, may hold nulls). A wheel wins over a gamepad.
  function detect(pads) {
    const list = Array.from(pads || []).filter((p) => p && p.connected !== false);
    const wheel = list.find(isWheel);
    if (wheel) return { kind: "wheel", pad: wheel };
    if (list.length) return { kind: "gamepad", pad: list[0] };
    return { kind: "keyboard", pad: null };
  }
  // The input the driver uses now: a key pressed after the last pad movement → keyboard.
  // keyAt / padAt = time (ms) of the last key press / pad movement (0 = never).
  const activeKind = (padKind, keyAt, padAt) => (padKind === "keyboard" || !padKind ? "keyboard" : keyAt > padAt ? "keyboard" : padKind);
  // A plain copy of a pad's axes and button values (Gamepad objects are live in some browsers).
  const snap = (p) => ({ id: p.id, axes: Array.from(p.axes || []), buttons: Array.from(p.buttons || []).map((b) => (typeof b === "number" ? b : b.value || (b.pressed ? 1 : 0))) });
  // Did the pad move since the last snapshot? (sticks drift a few %, so 0.1 is the floor)
  function padMoved(prev, now) {
    if (!prev || !now) return false;
    for (let i = 0; i < now.axes.length; i++) if (Math.abs(now.axes[i] - (prev.axes[i] || 0)) > 0.1) return true;
    for (let i = 0; i < now.buttons.length; i++) if (Math.abs(now.buttons[i] - (prev.buttons[i] || 0)) > 0.5) return true;
    return false;
  }

  // ── Presets: the drive.js getSettings() shape (server/store.go Settings + gas_btn / brake_btn) ──
  // Wheel = Logitech G29 / G923 default layout (measured on a G29, 2026-11-21): axis 0 = wheel,
  // pedals rest at +1 and read −1 when pressed; right pedal = axis 2 = gas, middle = axis 5 = brake,
  // left = axis 1 (a clutch; Arcade has none). lock_deg 270 → full lock at ±67° of wheel turn
  // (drive.js Arcade steering = 2 × wheel / (lock_deg / 900)). G923: ASSUMED to report the same axes.
  const WHEEL = {
    steer_axis: 0, steer_invert: false, lock_deg: 270,
    throttle_axis: 2, throttle_invert: true, brake_axis: 5, brake_invert: true, clutch_axis: null, clutch_invert: true,
    shift_up_btn: -1, shift_down_btn: -1, h_gears: [],
    ignite_btn: -1, reset_btn: -1, retry_btn: -1, next_btn: -1, mute_btn: -1, camera_btn: -1, deadzone: 0.02,
  };
  // Gamepad = the browser's "standard" layout: left stick x = axis 0; RT = button 7, LT = button 6
  // (analog values 0..1). lock_deg 1800 → stick full right = full lock. Bigger dead zone (sticks drift).
  const GAMEPAD = Object.assign({}, WHEEL, { lock_deg: 1800, throttle_axis: -1, brake_axis: -1, gas_btn: 7, brake_btn: 6, deadzone: 0.06 });
  const copy = (o) => Object.assign({}, o, { h_gears: o.h_gears.slice() });

  // saved = validated controls from 🎮 Fix controls ({ id, steer, gas, brake }); used only for the
  // same pad (by id: localStorage is per browser, and one browser names a pad the same way).
  function settingsFor(kind, saved, p) {
    const s = copy(kind === "gamepad" ? GAMEPAD : WHEEL);
    if (!saved || !validControls(saved) || !p || saved.id !== p.id) return s;
    s.steer_axis = saved.steer.axis;
    s.steer_invert = saved.steer.dir > 0; // turning LEFT should read negative
    const pedal = (name, step) => {
      const axKey = name === "gas" ? "throttle_axis" : "brake_axis", invKey = name === "gas" ? "throttle_invert" : "brake_invert", btnKey = name + "_btn";
      if (step.button != null) { s[btnKey] = step.button; s[axKey] = -1; }
      else { delete s[btnKey]; s[axKey] = step.axis; s[invKey] = step.dir < 0; } // pressed → axis goes down → inverted
    };
    pedal("gas", saved.gas);
    pedal("brake", saved.brake);
    return s;
  }

  // ── 🎮 Fix controls: three steps, each finds the input that moved the most ─────────────
  const WIZARD = [
    { id: "gas", label: "🟢 Press the gas", min: 0.5 },
    { id: "brake", label: "🔴 Press the brake", min: 0.5 },
    // A quarter turn of a 900° wheel moves its axis by 0.2, so steering needs less movement.
    { id: "steer", label: "⬅️ Turn left", min: 0.15 },
  ];
  // base / now = snap() objects. → { axis, dir } | { button, dir } | null (nothing moved > min,
  // default 0.5). Axes outside −1..1 (a D-pad hat reads 3.29 at rest) are skipped.
  function learn(base, now, min) {
    let best = null, size = min > 0 ? min : 0.5;
    now.axes.forEach((v, i) => {
      const b = base.axes[i] || 0;
      if (Math.abs(v) > 1.01 || Math.abs(b) > 1.01) return;
      const d = v - b;
      if (Math.abs(d) > size) { size = Math.abs(d); best = { axis: i, dir: d > 0 ? 1 : -1 }; }
    });
    now.buttons.forEach((v, i) => {
      const d = v - (base.buttons[i] || 0);
      if (d > size) { size = d; best = { button: i, dir: 1 }; }
    });
    return best;
  }
  // The learnt input is back near where it started (let go of the pedal / wheel).
  function released(base, now, step) {
    if (step.axis != null) return Math.abs((now.axes[step.axis] || 0) - (base.axes[step.axis] || 0)) < 0.2;
    return (now.buttons[step.button] || 0) < 0.2;
  }
  const okIndex = (v, max) => Number.isInteger(v) && v >= 0 && v <= max;
  const okStep = (st) => !!st && typeof st === "object" && (st.dir === 1 || st.dir === -1) &&
    (st.axis != null ? okIndex(st.axis, 15) && st.button == null : okIndex(st.button, 31));
  function validControls(c) {
    if (!c || typeof c !== "object" || typeof c.id !== "string") return false;
    if (!okStep(c.steer) || !okStep(c.gas) || !okStep(c.brake) || c.steer.axis == null) return false;
    const same = (a, b) => (a.axis != null ? a.axis === b.axis : a.button === b.button);
    return !same(c.gas, c.brake) && !same(c.gas, c.steer) && !same(c.brake, c.steer);
  }
  // Steps learnt by the wizard → { ok, controls } or { ok: false, why } (short, positive wording).
  function controlsFrom(id, steps) {
    const pick = (st) => (st ? (st.axis != null ? { axis: st.axis, dir: st.dir } : { button: st.button, dir: st.dir }) : null);
    const c = { id: String(id || ""), steer: pick(steps && steps.steer), gas: pick(steps && steps.gas), brake: pick(steps && steps.brake) };
    if (c.steer && c.steer.axis == null) return { ok: false, why: "🛞 Steer needs the wheel or a stick · try again" };
    if (!validControls(c)) return { ok: false, why: "🎮 Gas, brake and steer each need their own control · try again" };
    return { ok: true, controls: c };
  }

  // ── Hint line ──────────────────────────────────────────────────────────────────────
  const HINTS = {
    keyboard: "⌨️ ← → steer · ↑ gas · ↓ brake",
    gamepad: "🎮 left stick steer · RT gas · LT brake",
    wheel: "🛞 wheel · right pedal gas · middle pedal brake",
  };
  function hint(kind, fixed) {
    if (fixed && kind === "wheel") return "🛞 wheel · your gas + brake";
    if (fixed && kind === "gamepad") return "🎮 your gas + brake";
    return HINTS[kind] || HINTS.keyboard;
  }

  // ── ⚙️ Settings: 🔊 sound, 🎥 camera, 🖥️ quality (nothing else) ──────────────────────
  const CAMERAS = ["🎥 Chase", "🎥 Close", "🎥 Cockpit"];
  const DEFAULTS = { sound: true, camera: 0, quality: "3d" };
  function cleanSettings(o) {
    const s = o && typeof o === "object" ? o : {};
    const cam = Number(s.camera);
    return {
      sound: s.sound !== false,
      camera: Number.isInteger(cam) && cam >= 0 && cam < CAMERAS.length ? cam : DEFAULTS.camera,
      quality: s.quality === "classic" ? "classic" : "3d",
    };
  }
  function nextSetting(s, key) {
    const n = cleanSettings(s);
    if (key === "sound") n.sound = !n.sound;
    else if (key === "camera") n.camera = (n.camera + 1) % CAMERAS.length;
    else if (key === "quality") n.quality = n.quality === "3d" ? "classic" : "3d";
    return n;
  }
  function settingLabel(s, key) {
    const n = cleanSettings(s);
    if (key === "sound") return n.sound ? "🔊 Sound on" : "🔇 Sound off";
    if (key === "camera") return CAMERAS[n.camera];
    if (key === "quality") return n.quality === "3d" ? "🖥️ 3D" : "🖥️ Classic";
    return "";
  }

  // ── 🏆 Best lap per track (ms). Track key = drive.trackKey() ("default", "real-…"). ───────
  const MAX_LAP_MS = 3600000; // 1 h: anything longer is not a lap
  const okMs = (ms) => Number.isFinite(ms) && ms >= 1 && ms <= MAX_LAP_MS;
  function cleanBests(b) {
    const out = {};
    if (b && typeof b === "object") Object.keys(b).forEach((k) => { if (okMs(b[k])) out[k] = b[k]; });
    return out;
  }
  const bestFor = (bests, track) => (bests && okMs(bests[track || "default"]) ? bests[track || "default"] : null);
  function recordBest(bests, track, ms) {
    const k = track || "default", out = cleanBests(bests), prev = bestFor(out, k);
    if (!okMs(ms)) return { bests: out, best: false, prev };
    const best = prev == null || ms < prev;
    if (best) out[k] = Math.round(ms);
    return { bests: out, best, prev };
  }

  // ── Storage: one small object over localStorage (keys "dsa.<name>"). Never throws. ────────
  // getItem / setItem / removeItem pass full keys through (Ghost.store uses "ds.ghost.<track>").
  function memoryStorage() {
    const m = new Map();
    return { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => { m.set(k, String(v)); }, removeItem: (k) => { m.delete(k); } };
  }
  function makeStore(ls, prefix) {
    const raw = ls || memoryStorage(), P = prefix == null ? "dsa." : prefix;
    const getItem = (k) => { try { const v = raw.getItem(k); return v == null ? null : v; } catch (_) { return null; } };
    const setItem = (k, v) => { try { raw.setItem(k, String(v)); return true; } catch (_) { return false; } };
    const removeItem = (k) => { try { raw.removeItem(k); } catch (_) {} };
    return {
      getItem, setItem, removeItem,
      get: (k) => getItem(P + k),
      set: (k, v) => setItem(P + k, v),
      remove: (k) => removeItem(P + k),
      json(k, fallback) { const v = getItem(P + k); if (v == null) return fallback; try { return JSON.parse(v); } catch (_) { return fallback; } },
      setJSON: (k, v) => setItem(P + k, JSON.stringify(v)),
    };
  }

  const api = {
    isWheel, detect, activeKind, snap, padMoved,
    WHEEL, GAMEPAD, settingsFor,
    WIZARD, learn, released, validControls, controlsFrom,
    HINTS, hint,
    CAMERAS, DEFAULTS, cleanSettings, nextSetting, settingLabel,
    MAX_LAP_MS, cleanBests, bestFor, recordBest,
    memoryStorage, makeStore,
  };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  if (typeof window !== "undefined") window.ArcadeCore = api;
})();
