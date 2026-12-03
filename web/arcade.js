// 🕹️ ADR-0050 E1: the simple public Arcade page (arcade.html). One screen: the road, ▶ Drive and
// the 🏁 track picker. Input is found by itself (keyboard, gamepad or wheel) and one hint line says
// which controls are in use. ⚙️ holds three settings (🔊 sound, 🎥 camera, 🖥️ quality).
// No server: settings, bests and ghosts live in this browser through ONE store object
// (window.ArcadeStore if a page sets it before this script, else localStorage under "dsa.*").
// Pure parts: arcadecore.js (node-tested, js_test/arcade.test.cjs).
(function () {
  "use strict";
  const A = window.ArcadeCore;
  const store = window.ArcadeStore || A.makeStore((() => { try { return window.localStorage; } catch (_) { return null; } })());
  const $ = (sel) => document.querySelector(sel);
  const gameEl = $("#game");
  const BASE = (document.currentScript && document.currentScript.src) || location.href;
  const here = (f) => new URL(f, BASE).href;

  // ⚙️ Settings first: drive.js reads its own keys at mount, so hand it ours before it starts.
  let settings = A.cleanSettings(store.json("settings", null));
  store.setItem("ds.engineMuted", settings.sound ? "0" : "1");
  store.setItem("ds.camera", String(settings.camera));
  store.setItem("ds.render3d", settings.quality === "3d" ? "1" : "0");
  const saveSettings = () => store.setJSON("settings", settings);

  // 🎮 Input: detect every ~0.5 s and on (dis)connect; the settings object drive.js reads per frame.
  let controls = store.json("controls", null);
  if (!A.validControls(controls)) controls = null;
  let det = { kind: "keyboard", pad: null }, cur = A.settingsFor("keyboard"), keyAt = 0, padAt = 0, prevSnap = null, hintText = "";
  const pads = () => { try { return navigator.getGamepads ? navigator.getGamepads() : []; } catch (_) { return []; } };
  const hintEl = $('[data-a="hint"]'), fixBtn = $('[data-a="fix"]'), unfixBtn = $('[data-a="unfix"]');
  function redetect() {
    det = A.detect(pads());
    cur = A.settingsFor(det.kind, controls, det.pad);
    const kind = A.activeKind(det.kind, keyAt, padAt);
    const fixed = !!(controls && det.pad && controls.id === det.pad.id);
    const text = A.hint(kind, fixed && kind !== "keyboard");
    if (text !== hintText) { hintText = text; hintEl.textContent = text; }
    fixBtn.hidden = !det.pad;
    unfixBtn.hidden = !fixed;
  }
  addEventListener("gamepadconnected", redetect);
  addEventListener("gamepaddisconnected", redetect);
  addEventListener("keydown", (e) => {
    if (e.target.closest && e.target.closest("input,select,textarea")) return;
    if (/^Arrow|^[wasd]$/i.test(e.key)) { const was = keyAt > padAt; keyAt = performance.now(); if (!was) redetect(); }
    // ⌨️ The keyboard can start too: ↑ / Enter / Space while ▶ Drive shows.
    if (drive && !drive.isRunning() && wizard.hidden && (e.key === "ArrowUp" || e.key === "Enter" || e.key === " ")) {
      if (e.key !== "ArrowUp") e.preventDefault();
      drive.begin();
    }
  }, true);
  redetect();

  // 🏆 Best lap per track (ms) for the HUD; only clean Arcade laps (drive.js calls onLap for those).
  let bests = A.cleanBests(store.json("best", {}));
  let drive = null;

  // 🎮 Fix controls: press gas → press brake → turn left. Only when the driver asks.
  const wizard = $('[data-a="wizard"]'), wStep = wizard.querySelector('[data-w="step"]'), wNote = wizard.querySelector('[data-w="note"]');
  const wAgain = wizard.querySelector('[data-w="again"]'), wDots = wizard.querySelectorAll("[data-w]");
  let wz = null;
  function wizardPad() {
    if (!wz) return null;
    const list = Array.from(pads());
    return list.find((p) => p && p.id === wz.id) || null;
  }
  function wizardShow() {
    wDots.forEach((li) => {
      if (li.tagName !== "LI") return;
      const i = +li.dataset.w;
      li.classList.toggle("done", i < wz.i);
      li.classList.toggle("on", i === wz.i);
    });
  }
  function wizardStart() {
    redetect();
    if (!det.pad) { drive && drive.toast("🎮 Plug in a wheel or pad · press any button", 3000); return; }
    wz = { id: det.pad.id, i: 0, steps: {}, phase: "wait", base: A.snap(det.pad), got: null, t0: performance.now() };
    if (drive) drive.hold(true);
    wizard.hidden = false;
    wAgain.hidden = true;
    wStep.textContent = A.WIZARD[0].label;
    wNote.textContent = "Then let go";
    wizardShow();
    requestAnimationFrame(wizardTick);
  }
  function wizardEnd(msg) {
    wz = null;
    wizard.hidden = true;
    if (drive) { drive.hold(false); if (msg) drive.toast(msg, 3000); }
    redetect();
  }
  function wizardTick() {
    if (!wz || wizard.hidden) return;
    const p = wizardPad();
    if (!p) { wNote.textContent = "🎮 Pad not found · plug it back in"; requestAnimationFrame(wizardTick); return; }
    const now = A.snap(p), step = A.WIZARD[wz.i];
    if (wz.phase === "wait") {
      const got = A.learn(wz.base, now, step.min);
      if (got) { wz.got = got; wz.phase = "release"; wNote.textContent = "✅ Got it · let go"; }
      else if (performance.now() - wz.t0 > 12000) wNote.textContent = "⏳ Press it all the way";
    } else if (A.released(wz.base, now, wz.got)) {
      wz.steps[step.id] = wz.got;
      wz.i++;
      wizardShow();
      if (wz.i >= A.WIZARD.length) {
        const res = A.controlsFrom(wz.id, wz.steps);
        if (!res.ok) { wStep.textContent = res.why; wNote.textContent = ""; wAgain.hidden = false; return; }
        controls = res.controls;
        store.setJSON("controls", controls);
        wizardEnd("✅ Controls saved");
        return;
      }
      wz.phase = "wait"; wz.base = now; wz.t0 = performance.now();
      wStep.textContent = A.WIZARD[wz.i].label;
      wNote.textContent = "Then let go";
    }
    requestAnimationFrame(wizardTick);
  }
  fixBtn.addEventListener("click", wizardStart);
  wAgain.addEventListener("click", () => { wizard.hidden = true; wizardStart(); });
  wizard.querySelector('[data-w="close"]').addEventListener("click", () => wizardEnd(""));
  unfixBtn.addEventListener("click", () => {
    controls = null;
    store.remove("controls");
    redetect();
    if (drive) drive.toast("↺ Preset controls", 2000);
  });

  // ⚙️ Panel: three buttons; each clicks drive.js's own control, then saves "dsa.settings".
  const gearBtn = $('[data-a="gear"]'), panel = $('[data-a="settings"]');
  gearBtn.addEventListener("click", () => {
    panel.hidden = !panel.hidden;
    gearBtn.setAttribute("aria-expanded", String(!panel.hidden));
  });
  const showSettings = () => panel.querySelectorAll("[data-s]").forEach((b) => {
    b.textContent = A.settingLabel(settings, b.dataset.s);
    b.setAttribute("aria-pressed", String(b.dataset.s === "sound" ? settings.sound : b.dataset.s === "quality" ? settings.quality === "3d" : true));
  });
  const HIDDEN = { sound: '[data-d="sound"]', camera: '[data-d="camera"]', quality: '[data-d="r3d"]' };
  panel.addEventListener("click", (e) => {
    const b = e.target.closest("[data-s]");
    if (!b || !drive) return;
    gameEl.querySelector(HIDDEN[b.dataset.s]).click();
    settings = A.nextSetting(settings, b.dataset.s);
    if (b.dataset.s === "quality") drive.toast(A.settingLabel(settings, "quality"), 1500);
    saveSettings();
    showSettings();
  });
  showSettings();

  (async function () {
    // 🕹️ The Arcade-only build; sim.wasm if it is missing.
    const wasm = await fetch(here("sim-arcade.wasm"), { method: "HEAD" }).then((r) => (r.ok ? "sim-arcade.wasm" : "sim.wasm")).catch(() => "sim.wasm");
    gameEl.dataset.wasm = wasm;
    drive = await DriveSim.mount(gameEl, {
      wasmUrl: here(wasm),
      getSettings: () => cur,
      getBest: () => A.bestFor(bests, drive ? drive.trackKey() : "default"),
      onLap: (ms) => {
        const r = A.recordBest(bests, drive.trackKey(), ms);
        bests = r.bests;
        if (r.best) store.setJSON("best", bests);
      },
      ghostStore: window.Ghost ? Ghost.store(null, store) : undefined,
    });
    drive.setMode("arcade"); // 🧑‍🏫 coach off: the picked track (or the classic lap) every lap
    // No 🧱 / 🚫 switches on this page: traffic on, no walls, so every lap can count.
    drive.setTraffic(true);
    drive.setBarriers(false);
    // 🏁 Track picker (coach off): the pick loads at once; the timing panel stays off this page.
    const tracks = window.RealTracks ? RealTracks.mount($("#track-picker"), document.createElement("div"), drive, {
      onPick: () => { tracks.sync("arcade"); },
    }) : null;
    if (tracks) tracks.sync("arcade");
    if (window.LapCard) LapCard.mount(gameEl, drive, { online: false });
    const msg = gameEl.querySelector('[data-d="msg"]');
    msg.textContent = "🕹️ Ready · press ▶ Drive or the gas";
    // Keep the hint and ⚙️ labels true to what the driver does (M mutes, V changes the camera).
    let n = 0;
    drive.onFrame(() => {
      n++;
      if (n % 6 === 0 && det.pad) {
        const p = Array.from(pads()).find((x) => x && x.id === det.pad.id);
        const s = p ? A.snap(p) : null;
        if (s && A.padMoved(prevSnap, s)) { const was = padAt >= keyAt; padAt = performance.now(); if (!was) redetect(); }
        prevSnap = s;
      }
      if (n % 30 === 0) {
        redetect();
        const snd = drive.soundOn(), cam = drive.camera();
        if (snd !== settings.sound || cam !== settings.camera) {
          settings = A.cleanSettings(Object.assign({}, settings, { sound: snd, camera: cam }));
          saveSettings();
          showSettings();
        }
      }
    });
    window.__drive = drive; // console / e2e access
  })();
})();
