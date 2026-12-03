// 🕹️ ADR-0050 E1: pure parts of the simple Arcade page (static/arcadecore.js).
// Run: node js_test/arcade.test.cjs
"use strict";
const fs = require("fs"), path = require("path"), vm = require("vm");
const mod = { exports: {} };
vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../web/arcadecore.js"), "utf8"), { module: mod });
const A = mod.exports;
let bad = 0;
const t = (n, ok, why) => { if (!ok) bad++; console.log(ok ? "ok  " : "FAIL", n, ok ? "" : why || ""); };
const pad = (id, mapping, axes, buttons) => ({ id, mapping: mapping || "", connected: true, axes: axes || [0, 0, 0, 0], buttons: (buttons || []).map((v) => ({ value: v, pressed: v > 0.5 })) });

// ── Input detection ────────────────────────────────────────────────────────────────
const G29 = pad("G29 Driving Force Racing Wheel (Vendor: 046d Product: c24f)");
const G923 = pad("Logitech G923 Racing Wheel for PlayStation and PC");
const DFGT = pad("Driving Force GT");
const XBOX = pad("Xbox 360 Controller (XInput STANDARD GAMEPAD)", "standard");
const F310 = pad("Logitech Gamepad F310 (STANDARD GAMEPAD Vendor: 046d Product: c216)", "standard");
const ODD = pad("Some USB Joystick", "");
t("0 pads → keyboard", A.detect([]).kind === "keyboard" && A.detect([]).pad === null);
t("null / missing list → keyboard", A.detect(null).kind === "keyboard" && A.detect([null, null]).kind === "keyboard");
t("disconnected pad is ignored", A.detect([Object.assign({}, G29, { connected: false })]).kind === "keyboard");
t("G29 → wheel", A.detect([G29]).kind === "wheel");
t("G923 → wheel", A.detect([G923]).kind === "wheel");
t("Driving Force → wheel", A.detect([DFGT]).kind === "wheel");
t("raw 046d without standard mapping → wheel", A.detect([pad("Vendor: 046d Product: c29b")]).kind === "wheel");
t("Logitech F310 (046d but standard mapping) → gamepad", A.detect([F310]).kind === "gamepad");
t("Xbox pad → gamepad", A.detect([XBOX]).kind === "gamepad");
t("unknown joystick → gamepad", A.detect([ODD]).kind === "gamepad");
t("wheel wins over a pad listed first", A.detect([XBOX, G29]).pad === G29);
t("isWheel ignores empty ids", !A.isWheel(null) && !A.isWheel({ id: "" }));

// ── Which input is in use ──────────────────────────────────────────────────────────
t("no pad → keyboard", A.activeKind("keyboard", 0, 0) === "keyboard");
t("pad, never touched, keys never used → pad", A.activeKind("wheel", 0, 0) === "wheel");
t("keys used after the pad → keyboard", A.activeKind("gamepad", 2000, 1000) === "keyboard");
t("pad used after the keys → pad", A.activeKind("wheel", 1000, 2000) === "wheel");
t("padMoved: same snapshot → false", !A.padMoved({ axes: [0, 1], buttons: [0] }, { axes: [0, 1], buttons: [0] }));
t("padMoved: small drift (0.04) → false", !A.padMoved({ axes: [0, 1], buttons: [0] }, { axes: [0.04, 1], buttons: [0] }));
t("padMoved: axis +0.2 → true", A.padMoved({ axes: [0, 1], buttons: [0] }, { axes: [0.2, 1], buttons: [0] }));
t("padMoved: button press → true", A.padMoved({ axes: [0], buttons: [0] }, { axes: [0], buttons: [1] }));
t("padMoved: no previous → false", !A.padMoved(null, { axes: [1], buttons: [] }));
t("snap copies axes + button values", JSON.stringify(A.snap(pad("x", "", [0.5, -1], [0, 1]))) === JSON.stringify({ id: "x", axes: [0.5, -1], buttons: [0, 1] }));

// ── Presets (drive.js getSettings shape) ───────────────────────────────────────────
const W = A.settingsFor("wheel", null, G29);
t("wheel: steer axis 0, not flipped", W.steer_axis === 0 && W.steer_invert === false);
t("wheel: gas = right pedal (axis 2), brake = middle pedal (axis 5), both rest +1", W.throttle_axis === 2 && W.throttle_invert && W.brake_axis === 5 && W.brake_invert);
t("wheel: no clutch, no gear buttons", W.clutch_axis == null && W.h_gears.length === 0 && W.shift_up_btn === -1 && W.shift_down_btn === -1);
t("wheel: no analog-button pedals", W.gas_btn == null && W.brake_btn == null);
const P = A.settingsFor("gamepad", null, XBOX);
t("gamepad: left stick x steers", P.steer_axis === 0 && !P.steer_invert);
t("gamepad: RT (button 7) gas, LT (button 6) brake", P.gas_btn === 7 && P.brake_btn === 6);
t("gamepad: stick full right = full lock (lock_deg 1800)", P.lock_deg === 1800);
t("gamepad: bigger dead zone than the wheel", P.deadzone > W.deadzone);
t("keyboard: any settings object (no pad read)", A.settingsFor("keyboard").steer_axis === 0);
t("presets are copies (mutating one leaves the next intact)", (() => { const a = A.settingsFor("wheel"); a.h_gears.push(1); a.brake_axis = 9; const b = A.settingsFor("wheel"); return b.brake_axis === 5 && b.h_gears.length === 0; })());

// Saved controls (🎮 Fix controls)
const fixed = { id: G29.id, steer: { axis: 0, dir: -1 }, gas: { axis: 2, dir: -1 }, brake: { axis: 1, dir: -1 } };
const ctl = A.controlsFrom(G29.id, fixed);
t("controlsFrom: G29 left pedal brake (owner's setup)", ctl.ok && ctl.controls.brake.axis === 1);
const WF = A.settingsFor("wheel", ctl.controls, G29);
t("saved controls replace the preset for that pad", WF.brake_axis === 1 && WF.brake_invert && WF.throttle_axis === 2);
t("turning left made the axis go negative → not flipped", WF.steer_invert === false);
t("saved controls of another pad are ignored", A.settingsFor("wheel", ctl.controls, G923).brake_axis === 5);
const flip = A.controlsFrom("pad", { steer: { axis: 3, dir: 1 }, gas: { axis: 4, dir: 1 }, brake: { button: 6, dir: 1 } });
const F = A.settingsFor("gamepad", flip.controls, pad("pad"));
t("left turn → positive axis means flipped", F.steer_axis === 3 && F.steer_invert === true);
t("pedal that goes up when pressed (rest −1) is not inverted", F.throttle_axis === 4 && F.throttle_invert === false && F.gas_btn == null);
t("brake on an analog button", F.brake_btn === 6);
t("gas and brake on the same input are refused", !A.controlsFrom("p", { steer: { axis: 0, dir: -1 }, gas: { axis: 2, dir: -1 }, brake: { axis: 2, dir: -1 } }).ok);
t("steer on a button is refused", !A.controlsFrom("p", { steer: { button: 1, dir: 1 }, gas: { axis: 2, dir: -1 }, brake: { axis: 5, dir: -1 } }).ok);
t("a missing step is refused", !A.controlsFrom("p", { steer: { axis: 0, dir: -1 }, gas: { axis: 2, dir: -1 } }).ok);
t("axis out of range (16) is refused", !A.controlsFrom("p", { steer: { axis: 16, dir: -1 }, gas: { axis: 2, dir: -1 }, brake: { axis: 5, dir: -1 } }).ok);
t("axis 15 (max) is accepted", A.controlsFrom("p", { steer: { axis: 15, dir: -1 }, gas: { axis: 2, dir: -1 }, brake: { axis: 5, dir: -1 } }).ok);
t("button 31 (max) ok, 32 refused", A.controlsFrom("p", { steer: { axis: 0, dir: -1 }, gas: { button: 31, dir: 1 }, brake: { axis: 5, dir: -1 } }).ok &&
  !A.controlsFrom("p", { steer: { axis: 0, dir: -1 }, gas: { button: 32, dir: 1 }, brake: { axis: 5, dir: -1 } }).ok);
t("validControls rejects junk", !A.validControls(null) && !A.validControls({}) && !A.validControls("x") && A.validControls(ctl.controls));

// ── Wizard learn step: biggest change from the start snapshot ───────────────────────
const base = { axes: [0, 1, 1, 0, 0, 1], buttons: [0, 0, 0, 0, 0, 0, 0, 0] };
t("nothing moved → null", A.learn(base, base) === null);
t("small change (0.3) → null", A.learn(base, { axes: [0.3, 1, 1, 0, 0, 1], buttons: base.buttons }) === null);
t("right pedal pressed → axis 2 going down", (() => { const r = A.learn(base, { axes: [0, 1, -1, 0, 0, 1], buttons: base.buttons }); return r && r.axis === 2 && r.dir === -1; })());
t("wheel turned left → axis 0 going down", (() => { const r = A.learn(base, { axes: [-0.6, 1, 1, 0, 0, 1], buttons: base.buttons }); return r && r.axis === 0 && r.dir === -1; })());
t("RT pressed → button 7", (() => { const r = A.learn(base, { axes: base.axes, buttons: [0, 0, 0, 0, 0, 0, 0, 1] }); return r && r.button === 7 && r.dir === 1; })());
t("two moved → the bigger one wins", (() => { const r = A.learn(base, { axes: [0, 1, 0.2, 0, 0, -1], buttons: base.buttons }); return r && r.axis === 5; })());
t("learn ignores the hat axis jump (hat 9)", A.learn({ axes: new Array(10).fill(0).map((_, i) => (i === 9 ? 3.29 : 0)), buttons: [] }, { axes: new Array(10).fill(0).map((_, i) => (i === 9 ? -1 : 0)), buttons: [] }) === null);
t("released: back near the start → true", A.released(base, { axes: [0, 1, 0.9, 0, 0, 1], buttons: base.buttons }, { axis: 2 }));
t("released: still pressed → false", !A.released(base, { axes: [0, 1, -0.5, 0, 0, 1], buttons: base.buttons }, { axis: 2 }));
t("WIZARD has 3 steps: gas, brake, left", A.WIZARD.map((s) => s.id).join() === "gas,brake,steer");
t("quarter turn of a 900° wheel (0.2) counts for the steer step only", (() => { const now = { axes: [-0.2, 1, 1, 0, 0, 1], buttons: base.buttons }; const r = A.learn(base, now, A.WIZARD[2].min); return r && r.axis === 0 && r.dir === -1 && A.learn(base, now, A.WIZARD[0].min) === null; })());

// ── Hint line ───────────────────────────────────────────────────────────────────────
t("hint keyboard", A.hint("keyboard") === "⌨️ ← → steer · ↑ gas · ↓ brake");
t("hint gamepad", A.hint("gamepad") === "🎮 left stick steer · RT gas · LT brake");
t("hint wheel", A.hint("wheel") === "🛞 wheel · right pedal gas · middle pedal brake");
t("hint with fixed controls", A.hint("wheel", true) === "🛞 wheel · your gas + brake" && A.hint("gamepad", true) === "🎮 your gas + brake");
t("hint unknown → keyboard", A.hint("??") === A.hint("keyboard"));

// ── Settings (⚙️: sound, camera, quality) ──────────────────────────────────────────
const D = A.cleanSettings(null);
t("defaults: sound on, chase camera, 3D", D.sound === true && D.camera === 0 && D.quality === "3d");
t("camera 0, 1, 2 kept; 3 and −1 → 0", A.cleanSettings({ camera: 2 }).camera === 2 && A.cleanSettings({ camera: 1 }).camera === 1 && A.cleanSettings({ camera: 3 }).camera === 0 && A.cleanSettings({ camera: -1 }).camera === 0);
t("camera 1.5 / '2' → 0 / 2", A.cleanSettings({ camera: 1.5 }).camera === 0 && A.cleanSettings({ camera: "2" }).camera === 2);
t("quality only 3d | classic", A.cleanSettings({ quality: "classic" }).quality === "classic" && A.cleanSettings({ quality: "ultra" }).quality === "3d");
t("sound only boolean false turns it off", A.cleanSettings({ sound: false }).sound === false && A.cleanSettings({ sound: "no" }).sound === true);
t("unknown keys dropped", Object.keys(A.cleanSettings({ sound: false, x: 1 })).sort().join() === "camera,quality,sound");
t("nextSetting cycles camera 0→1→2→0", A.nextSetting(A.cleanSettings({ camera: 2 }), "camera").camera === 0 && A.nextSetting(D, "camera").camera === 1);
t("nextSetting toggles sound and quality", A.nextSetting(D, "sound").sound === false && A.nextSetting(D, "quality").quality === "classic");
t("nextSetting does not change the input", D.camera === 0 && D.sound === true);
t("labels", A.settingLabel(D, "sound") === "🔊 Sound on" && A.settingLabel({ sound: false }, "sound") === "🔇 Sound off" &&
  A.settingLabel({ camera: 2 }, "camera") === "🎥 Cockpit" && A.settingLabel({ quality: "classic" }, "quality") === "🖥️ Classic");

// ── Best lap per track ─────────────────────────────────────────────────────────────
let r = A.recordBest({}, "default", 61000);
t("first lap on a track is the best", r.best && r.bests.default === 61000 && r.prev === null);
r = A.recordBest(r.bests, "default", 62000);
t("slower lap keeps the best", !r.best && r.bests.default === 61000 && r.prev === 61000);
r = A.recordBest(r.bests, "default", 60000);
t("faster lap is the new best", r.best && r.bests.default === 60000);
r = A.recordBest(r.bests, "real-lime-rock", 70000);
t("bests are per track", r.bests.default === 60000 && r.bests["real-lime-rock"] === 70000);
t("a tie is not a new best", !A.recordBest({ default: 60000 }, "default", 60000).best);
t("0 ms / negative / NaN / > 1 h are ignored", [0, -5, NaN, 3600001].every((ms) => !A.recordBest({}, "default", ms).best && Object.keys(A.recordBest({}, "default", ms).bests).length === 0));
t("1 ms and exactly 1 h count", A.recordBest({}, "d", 1).best && A.recordBest({}, "d", 3600000).best);
t("empty track key → default", A.recordBest({}, "", 50000).bests.default === 50000);
t("recordBest does not change the input", (() => { const b = { default: 60000 }; A.recordBest(b, "default", 1000); return b.default === 60000; })());
t("bestFor: unknown → null, known → ms", A.bestFor({}, "x") === null && A.bestFor({ x: 5 }, "x") === 5 && A.bestFor(null, "x") === null);
t("cleanBests drops junk", JSON.stringify(A.cleanBests({ a: 5000, b: -1, c: "x", d: 1e9 })) === JSON.stringify({ a: 5000 }) && JSON.stringify(A.cleanBests("junk")) === "{}");

// ── Store (one injected object; E2 reuses it) ──────────────────────────────────────
const mem = A.memoryStorage();
const S = A.makeStore(mem);
t("store: missing key → fallback", S.json("best", { a: 1 }).a === 1 && S.get("nope") === null);
S.setJSON("best", { default: 1 });
t("store: JSON round trip under dsa.", S.json("best", null).default === 1 && mem.getItem("dsa.best") === '{"default":1}');
mem.setItem("dsa.bad", "{not json");
t("store: broken JSON → fallback", S.json("bad", 7) === 7);
S.set("x", "1"); S.remove("x");
t("store: remove", S.get("x") === null);
t("store: raw getItem/setItem (for Ghost.store) use the full key", (() => { S.setItem("ds.ghost.default", "g"); return mem.getItem("ds.ghost.default") === "g" && S.getItem("ds.ghost.default") === "g"; })());
const throwing = { getItem() { throw new Error("denied"); }, setItem() { throw new Error("full"); }, removeItem() { throw new Error("x"); } };
const T = A.makeStore(throwing);
t("store: a throwing localStorage never throws", (() => { try { T.set("a", "1"); T.setJSON("b", {}); T.remove("a"); return T.get("a") === null && T.json("b", 3) === 3 && T.getItem("z") === null; } catch (_) { return false; } })());
t("store: no storage at all → memory", (() => { const N = A.makeStore(null); N.set("k", "v"); return N.get("k") === "v"; })());

console.log(bad ? `${bad} FAILED` : "all arcade core checks passed");
process.exit(bad ? 1 : 0);
