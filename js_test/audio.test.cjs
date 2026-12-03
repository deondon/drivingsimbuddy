// Unit checks for server/web/static/audio.js (ADR-0010). Run: node js_test/audio.test.cjs
const assert = require("node:assert/strict");
const fs = require("node:fs"), path = require("node:path"), vm = require("node:vm");
const win = {};
vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../web/audio.js"), "utf8"), { window: win });
const A = win.DriveAudio;
const tests = [];
const test = (name, fn) => tests.push([name, fn]);
const range = (a, b, n) => Array.from({ length: n + 1 }, (_, i) => a + ((b - a) * i) / n);
const nonDecreasing = (xs, label) => xs.forEach((v, i) => i && assert.ok(v >= xs[i - 1] - 1e-9, `${label} drops at ${i}: ${xs[i - 1]} → ${v}`));
const bounded = (xs, lo, hi, label) => xs.forEach((v) => assert.ok(v >= lo && v <= hi, `${label} ${v} outside ${lo}..${hi}`));

const RPMS = range(0, 9000, 90), GASES = range(0, 1, 10);
const grid = (fn) => GASES.flatMap((g) => RPMS.map((r) => fn(g, r)));
// Harmonic magnitude k of a pulseCycle() result.
const mag = (w, k) => Math.hypot(w.real[k], w.imag[k]);

test("firing frequency: 4-stroke, cylinders/2 firings per revolution", () => {
  assert.equal(A.firingHz(3000), 100);           // 4 cyl default: 3000 rpm → 100 Hz
  assert.equal(A.firingHz(3000, 4), 100);
  assert.equal(A.firingHz(3000, 6), 150);
  assert.ok(Math.abs(A.firingHz(850) - 28.33) < 0.01, "idle ≈ 28 Hz");
  assert.equal(A.firingHz(0), 0);
  assert.equal(A.cycleHz(3000) * 4, A.firingHz(3000), "the cycle wave holds 4 firings");
  nonDecreasing(RPMS.map((r) => A.firingHz(r)), "firing vs rpm");
});

// Pure-JS render of the cycle wave exactly as OscillatorNode plays a PeriodicWave (Σ real·cos + imag·sin),
// then a Hann-windowed DFT: the strongest line must be the firing frequency of the formula.
function renderCycle(rpm, kind, sr, sec, voice) {
  const w = A.pulseCycle(4, kind, 0, voice), fc = A.cycleHz(rpm), len = Math.floor(sr * sec), x = new Float64Array(len);
  for (let k = 1; k < w.real.length && k * fc < sr / 2; k++) {
    const re = w.real[k], im = w.imag[k], dw = 2 * Math.PI * k * fc / sr;
    for (let i = 0; i < len; i++) x[i] += re * Math.cos(dw * i) + im * Math.sin(dw * i);
  }
  return x;
}
// Radix-2 FFT magnitude (Hann window) of a power-of-two-long signal.
function fftMag(x) {
  const n = x.length, re = Float64Array.from(x, (v, i) => v * (0.5 - 0.5 * Math.cos(2 * Math.PI * i / (n - 1)))), im = new Float64Array(n);
  for (let i = 1, j = 0; i < n; i++) { let b = n >> 1; for (; j & b; b >>= 1) j ^= b; j ^= b; if (i < j) { [re[i], re[j]] = [re[j], re[i]]; } }
  for (let len = 2; len <= n; len <<= 1) {
    const a = -2 * Math.PI / len;
    for (let i = 0; i < n; i += len) for (let k = 0; k < len / 2; k++) {
      const c = Math.cos(a * k), s = Math.sin(a * k), p = i + k, q = p + len / 2;
      const tr = re[q] * c - im[q] * s, ti = re[q] * s + im[q] * c;
      re[q] = re[p] - tr; im[q] = im[p] - ti; re[p] += tr; im[p] += ti;
    }
  }
  return Array.from({ length: n / 2 }, (_, k) => Math.hypot(re[k], im[k]));
}
test("pitch by FFT: strongest line = firing frequency (rpm/60 × cyl/2) within 5 %", () => {
  const sr = 4096, N = 8192; // 2 s → 0.5 Hz bins
  for (const kind of ["load", "coast"]) for (const rpm of [850, 1500, 3000, 4500, 6000]) {
    const mag = fftMag(renderCycle(rpm, kind, sr, N / sr)), hz = (k) => k * sr / N, fire = A.firingHz(rpm);
    let bk = 0; for (let k = Math.round(12 / hz(1)); k < N / 2; k++) if (mag[k] > mag[bk]) bk = k;
    assert.ok(Math.abs(hz(bk) - fire) / fire < 0.05, `${kind} @${rpm} rpm: peak ${hz(bk)} Hz, formula ${fire.toFixed(1)} Hz`);
    const ck = Math.round(fire / 2 / hz(1)), crank = Math.max(mag[ck - 1], mag[ck], mag[ck + 1]) / mag[bk]; // half order = rpm/60
    assert.ok(crank > 0.05, `${kind} @${rpm}: crank-order sub-harmonic present (${(20 * Math.log10(crank)).toFixed(1)} dB)`);
  }
  // The old voice used the same, correct formula: its main (m = 1) oscillator sits on the firing frequency.
  for (const rpm of [850, 3000, 6000]) assert.equal(A.CLASSIC.freqs(rpm)[1], A.firingHz(rpm));
});

test("cycle wave: firing order dominates, ½ order present (uneven cylinders), no buzz on top", () => {
  for (const kind of ["load", "coast"]) {
    const w = A.pulseCycle(4, kind);
    const fire = mag(w, 4), half = mag(w, 2), quarter = mag(w, 1);
    assert.ok(fire > 1.5 * half, `${kind}: firing order is the main note`);
    assert.ok(half > 0.03 * fire && quarter > 0.01 * fire, `${kind}: sub-orders give the lump`);
    // Above 10× the firing order the pulse has rolled off by > 20 dB: no thin, buzzy top.
    assert.ok(mag(w, 40) < 0.1 * fire, `${kind}: rolled off at the 10th firing harmonic`);
  }
  const L = A.pulseCycle(4, "load"), C = A.pulseCycle(4, "coast");
  assert.ok(mag(L, 16) / mag(L, 4) > mag(C, 16) / mag(C, 4), "on the gas the pulses are sharper (more low-mid grit)");
  assert.equal(L.real.length, 129);
});

test("engine filters stay below 3 kHz at every rpm and throttle", () => {
  for (const v of ["new", "deep", "smooth", "rough"]) bounded(grid((g, r) => A.engineFilter(g, r, v)), 150, 1500, `lowpass ${v} (≈ 1–1.5 kHz flat out at most)`);
  assert.ok(A.engineFilter(0.1, 3000) < 450, "light load is dark");
  for (const fs of grid((g, r) => A.engineFormants(g, r))) {
    assert.equal(fs.length, 3);
    bounded(fs.map((f) => f.f), 60, 3000, "formant");
    assert.ok(fs[0].f < 250 && fs[1].f < 400, "body formants are low");
    assert.ok(fs[2].f >= 500 && fs[2].f <= 1000, "exhaust formant 500–1000 Hz");
  }
  bounded(grid((g, r) => A.raspHz(r)), 150, 600, "rasp band (kept low)");
  bounded(grid((g, r) => A.intakeHz(r)), 1100, 1700, "intake band");
  assert.ok(A.ENGINE_CAP_HZ <= 3000);
});

test("filter opens with gas and with rpm", () => {
  nonDecreasing(range(0, 1, 20).map((g) => A.engineFilter(g, 2000)), "filter vs gas");
  nonDecreasing(range(0, 8000, 40).map((r) => A.engineFilter(0.5, r)), "filter vs rpm");
  assert.ok(A.engineFilter(1, 3000) > A.engineFilter(0, 3000) + 500, "load audibly opens the sound");
  assert.ok(A.engineFilter(0, 850) < 500, "idle is dark");
});

test("throttle: louder, grittier, rougher; idle quieter than load", () => {
  assert.equal(A.engineGain(3000, 1, false), 0);
  assert.equal(A.firingNoise(3000, 1, false), 0);
  assert.equal(A.intakeGain(1, 6000, false), 0);
  for (const r of [850, 2000, 3000, 5000, 6400]) {
    const gs = range(0, 1, 20);
    nonDecreasing(gs.map((g) => A.engineGain(r, g, true)), `engine vs gas @${r}`);
    nonDecreasing(gs.map((g) => A.firingNoise(g, r, true)), `rasp vs gas @${r}`);
    nonDecreasing(gs.map((g) => A.engineDrive(g, r)), `drive vs gas @${r}`);
    nonDecreasing(gs.map((g) => A.roughness(g, r)), `roughness vs gas @${r}`);
    nonDecreasing(gs.map((g) => A.loadMix(g, r)), `load wave vs gas @${r}`);
    nonDecreasing(gs.map((g) => A.intakeGain(g, r, true)), `intake vs gas @${r}`);
    nonDecreasing(gs.map((g) => A.engineFormants(g, r)[0].db), `body formant vs gas @${r}`);
  }
  nonDecreasing(range(0, 7000, 35).map((r) => A.engineGain(r, 0.3, true)), "engine vs rpm");
  bounded(grid((g, r) => A.engineGain(r, g, true)), 0, 1, "engine");
  assert.ok(A.engineGain(850, 0, true) < A.engineGain(3000, 0.5, true), "idle quieter than load");
  assert.ok(A.engineGain(850, 0, true) < A.engineGain(6000, 1, true));
  assert.ok(A.engineGain(3000, 0.2, true) / A.engineGain(3000, 1, true) < 0.75, "light throttle clearly quieter than full");
  assert.equal(A.loadMix(1, 4000), 1);
  assert.equal(A.loadMix(0, 4000), 0, "overrun = the round coast wave");
  assert.ok(A.loadMix(0, 850) > 0.3 && A.loadMix(0, 850) < 1, "idle mixes in sharp pulses: putt-putt, not hum");
});

test("intake hiss only at high load and high rpm", () => {
  assert.equal(A.intakeGain(1, 2000, true), 0);
  assert.equal(A.intakeGain(0, 6000, true), 0);
  assert.ok(A.intakeGain(0.3, 6000, true) < 0.1, "part throttle: barely");
  assert.ok(A.intakeGain(1, 6000, true) > 0.8);
});

test("burble: off the gas only; soft at idle, fuller on the overrun", () => {
  assert.equal(A.burbleGain(850, 0, false), 0);
  assert.equal(A.burbleGain(3000, 1, true), 0);
  assert.equal(A.burbleGain(850, 1, true), 0);
  const idle = A.burbleGain(850, 0, true), over = A.burbleGain(3000, 0, true);
  assert.ok(idle > 0.05 && over > idle, `idle ${idle} < overrun ${over}`);
  bounded(grid((g, r) => A.burbleGain(r, g, true)), 0, 0.4, "burble");
});

test("rev limiter bounces only at the redline", () => {
  for (const t of range(0, 1, 50)) assert.equal(A.limiter(6000, t), 1);
  const cuts = range(0, 1, 200).map((t) => A.limiter(6500, t));
  assert.ok(cuts.includes(1) && cuts.some((v) => v < 0.5), "on/off at the redline");
});

test("squeal: silent under 0.85 grip use, then grows, ≤ 1", () => {
  assert.equal(A.squealGain(0.5, 120), 0);
  assert.equal(A.squealGain(0.85, 120), 0);
  assert.equal(A.squealGain(2, 5), 0, "no squeal when nearly stopped");
  const g = range(0.85, 2, 46).map((u) => A.squealGain(u, 120));
  nonDecreasing(g, "squeal");
  bounded(g, 0, 1, "squeal");
  assert.ok(A.squealGain(1.1, 120) > 0.2);
  assert.ok(A.squealGain(0.9, 120) < 0.05, "eases in: a hint first");
  assert.ok(A.squealFreq(1.2) > A.squealFreq(0.9));
  bounded(range(0, 3, 30).map(A.squealFreq), 600, 1000, "squeal pitch (not shrill)");
});

test("scrub warns before the squeal", () => {
  assert.equal(A.scrubGain(0.6, 120), 0);
  assert.equal(A.scrubGain(1.0, 5), 0);
  assert.ok(A.scrubGain(0.85, 120) > 0.3 && A.squealGain(0.85, 120) === 0);
  nonDecreasing(range(0.5, 1.5, 20).map((u) => A.scrubGain(u, 100)), "scrub");
});

test("road and wind: silent at rest, rise with speed, wind faster than road", () => {
  assert.equal(A.roadGain(0), 0); assert.equal(A.windGain(0), 0); assert.equal(A.windGain(30), 0);
  const vs = range(0, 250, 25);
  nonDecreasing(vs.map(A.roadGain), "road"); nonDecreasing(vs.map(A.windGain), "wind");
  bounded(vs.map(A.roadGain), 0, 1, "road"); bounded(vs.map(A.windGain), 0, 1, "wind");
  assert.ok(A.roadGain(50) > A.windGain(50), "town speed: road noise first");
  assert.ok(A.windGain(200) / A.windGain(100) > A.roadGain(200) / A.roadGain(100), "wind grows faster");
  bounded(vs.map(A.roadHz), 300, 900, "road lowpass"); bounded(vs.map(A.windHz), 500, 1300, "wind band");
});

test("brake hiss: pedal × wheel speed; silent stopped (even with full pedal) or with no pedal", () => {
  assert.equal(A.brakeHissGain(1, 0), 0, "full pedal at 0 km/h: silent");
  assert.equal(A.brakeHissGain(1, 0.3), 0);
  assert.equal(A.brakeHissGain(0, 100), 0, "no pedal: silent");
  for (const v of [5, 30, 80, 150]) nonDecreasing(range(0, 1, 20).map((b) => A.brakeHissGain(b, v)), `hiss vs pedal @${v}`);
  for (const b of [0.2, 0.6, 1]) nonDecreasing(range(0, 250, 25).map((v) => A.brakeHissGain(b, v)), `hiss vs speed @${b}`);
  bounded(range(0, 1, 10).flatMap((b) => range(0, 300, 30).map((v) => A.brakeHissGain(b, v))), 0, 1, "hiss");
  assert.ok(A.brakeHissGain(1, 100) > A.brakeHissGain(0.3, 100) * 2);
  bounded(range(0, 300, 30).map(A.brakeHissHz), 350, 650, "hiss band (low-mid)");
});

test("brake creak only in the last ~2 km/h, only with the pedal", () => {
  assert.equal(A.brakeCreakGain(1, 0), 0);
  assert.equal(A.brakeCreakGain(1, 10), 0);
  assert.equal(A.brakeCreakGain(0, 1), 0);
  assert.ok(A.brakeCreakGain(0.6, 1) > 0.5);
  bounded(range(0, 1, 10).flatMap((b) => range(0, 5, 50).map((v) => A.brakeCreakGain(b, v))), 0, 1, "creak");
});

test("braking tyre squeal only past the grip threshold (friction circle)", () => {
  // Straight-line braking: 6 m/s² is well inside the grip → no squeal; at the limit (≈ 9.5 m/s²) it scrubs and starts to sing.
  assert.equal(A.squealGain(A.tyreUse(0, -6, 0.6), 100), 0);
  assert.ok(A.tyreUse(0, -6, 0.6) < A.SQUEAL_AT);
  assert.ok(A.squealGain(A.tyreUse(0, -9.4, 1), 100) > 0 || A.scrubGain(A.tyreUse(0, -9.4, 1), 100) > 0.5);
  assert.ok(A.squealGain(A.tyreUse(0.7, -9, 1), 100) > 0, "braking while cornering crosses the limit");
  assert.equal(A.tyreUse(0.5, -9, 0), 0.5, "decel without the pedal (engine braking) is not tyre load here");
  assert.equal(A.tyreUse(0.2, 0, 0, 1.3), 1.3, "a slip signal (lock-up) wins when the sim gives one");
  assert.equal(A.squealGain(A.tyreUse(0, -9.5, 1), 0), 0, "stopped: no squeal");
  nonDecreasing(range(0, 12, 24).map((d) => A.tyreUse(0.3, -d, 1)), "use vs decel");
});

test("stop clunk: once per braked stop", () => {
  assert.equal(A.stopClunk(true, 1.2, 0.2, 0.5), true);
  assert.equal(A.stopClunk(false, 1.2, 0.2, 0.5), false, "not armed (never got going)");
  assert.equal(A.stopClunk(true, 1.2, 0.2, 0), false, "rolled to a stop without brakes");
  assert.equal(A.stopClunk(true, 0.3, 0.2, 0.5), false, "already stopped");
});

test("🅰️/🅱️ engine voice: new by default, old keeps the 2026-11-21 engine, the rest is shared", () => {
  const tele = { rpm: 3000, gas: 0.5, kmh: 80, x: 0, gear: 3, brake: 0.5, running: true, engine: true, mode: "arcade" };
  const nw = A.levels(tele, 0, { volume: 70 }, 0), old = A.levels(tele, 0, { volume: 70, engineVoice: "old" }, 0);
  assert.equal(nw.voice, "new"); assert.equal(old.voice, "old");
  assert.ok(nw.engine > 0 && nw.classic.engine === 0 && nw.classic.firing === 0 && nw.classic.burble === 0);
  assert.ok(old.engine === 0 && old.rasp === 0 && old.intake === 0 && old.burble === 0 && old.classic.engine > 0);
  for (const k of ["road", "wind", "brake", "scrub", "squeal"]) assert.equal(old[k], nw[k], `${k} shared`);
  const a = A.create();
  assert.equal(a.settings.engineVoice, "new"); assert.equal(a.voice, "new");
  assert.equal(a.setVoice("old"), "old"); assert.equal(a.setVoice("nonsense"), "new");
  assert.equal(A.create({ engineVoice: "old" }).voice, "old");
});

const VOICE_IDS = ["new", "deep", "smooth", "rough"];
test("voices: list for the page button; setVoice accepts any id, unknown → new", () => {
  assert.equal(A.VOICES.map((v) => v.id).join(","), "new,deep,smooth,rough,old");
  assert.ok(A.VOICES.every((v) => typeof v.label === "string" && v.label.length > 2));
  const a = A.create();
  for (const v of A.VOICES) assert.equal(a.setVoice(v.id), v.id);
  assert.equal(a.setVoice("bogus"), "new");
  for (const id of VOICE_IDS) assert.equal(A.levels({ rpm: 3000, gas: 0.5, running: true, engine: true }, 0, { engineVoice: id }, 0).voice, id);
});

test("voice signatures at 3000 rpm / 50 % load: smooth < growl < rough (HF), deep darkest, all far below old", () => {
  const sig = Object.fromEntries(["old", ...VOICE_IDS].map((v) => [v, A.engineSignature(v, 3000, 0.5)]));
  for (const [v, x] of Object.entries(sig)) console.log(`      ${v.padEnd(6)} centroid ${x.centroid.toFixed(0)} Hz · ½-order ${x.halfOrderDb.toFixed(1)} dB · >2 kHz ${x.hfShare.toExponential(1)}`);
  assert.ok(sig.smooth.hfShare < sig.new.hfShare && sig.new.hfShare < sig.rough.hfShare, "HF share: smooth < growl < rough");
  for (const v of ["new", "smooth", "rough"]) assert.ok(sig.deep.centroid < sig[v].centroid, `deep darker than ${v}`);
  for (const v of VOICE_IDS) assert.ok(sig[v].centroid < 0.5 * sig.old.centroid, `${v} centroid well below the old voice`);
  assert.ok(sig.deep.halfOrderDb > sig.new.halfOrderDb + 6, "deep: clearly more ½-order (crank) line");
  for (const v of VOICE_IDS) assert.ok(sig[v].halfOrderDb > -25, `${v}: the crank line is audible`);
});

test("revving: the heard rpm slews (inertia), never jumps", () => {
  let r = 850; const seq = [];
  for (let i = 0; i < 60; i++) { r = A.slewRpm(r, 6000, 1 / 60); seq.push(r); }
  nonDecreasing(seq, "rev up");
  seq.forEach((v, i) => i && assert.ok(v - seq[i - 1] <= 12000 / 60 + 1e-9, "≤ 12 000 rpm/s up"));
  assert.ok(seq[5] < 2500, "no instant jump to 6000");
  assert.ok(Math.abs(seq[59] - 6000) < 50, "arrives within a second");
  const down = A.slewRpm(6000, 4000, 1 / 60); // an upshift drops the rpm
  assert.ok(6000 - down <= 7000 / 60 + 1e-9 && down < 6000, "≤ 7 000 rpm/s down: an audible dip, not a cut");
  assert.equal(A.slewRpm(3000, 3000, 1 / 60), 3000);
});

test("revving: load shapes timbre; upshift cuts the load; decel differs from accel", () => {
  assert.ok(A.timbreLoad(0.8, 1, 0) < 0.2, "shift: load drops while the clutch is in");
  assert.equal(A.timbreLoad(0.8, 0, 0), 0.8);
  assert.ok(A.timbreLoad(0.8, 0, 4000) > A.timbreLoad(0.8, 0, -4000), "revving up under gas barks a little more");
  assert.ok(A.engineFilter(0.9, 3000) - A.engineFilter(0.1, 3000) > A.engineFilter(0.5, 6000) - A.engineFilter(0.5, 2000), "timbre opens more with load than with rpm");
  assert.equal(A.shiftKind(2, 3), "up"); assert.equal(A.shiftKind(3, 2), "down"); assert.equal(A.shiftKind(0, 1), null); assert.equal(A.shiftKind(3, 3), null);
  assert.ok(A.liftOff(0.8, 0.05, 4000) && !A.liftOff(0.8, 0.05, 1500) && !A.liftOff(0.3, 0, 4000), "lift-off pops only off a working throttle at speed");
  assert.ok(A.burbleGain(3500, 0, true, -4000) > A.burbleGain(3500, 0, true, 0), "falling rpm off the gas: fuller burble");
  assert.equal(A.burbleGain(3500, 0.8, true, -4000), 0, "never on the gas");
  for (const v of VOICE_IDS) bounded(grid((g, r) => A.subGain(g, r, true, v)), 0, 1.5, `sub ${v}`);
  assert.equal(A.exhaustNoise(1, 6000, true, "new"), 0, "exhaust noise is the 🔥 rough voice's");
  assert.ok(A.exhaustNoise(1, 6000, true, "rough") > 0.5);
});

// ---- Coach checks for the 3 faults (buzz, rumble, fake revving) -----------------------------------------
const lineDb = (sp, f, ref) => { const at = (x) => sp.lines.filter((l) => Math.abs(l.f - x) < 0.01 * x).reduce((m, l) => m + l.p, 0); return 10 * Math.log10(at(f) / at(ref)); };

test("buzz: centroid at 3000 rpm < 500 Hz for every voice and load", () => {
  for (const v of VOICE_IDS) for (const g of [0, 0.5, 1]) {
    const c = A.engineSignature(v, 3000, g).centroid;
    assert.ok(c < 500, `${v} @3000/${g}: ${c.toFixed(0)} Hz`);
  }
});

test("buzz: no aliasing — band-limited pulses + soft tanh render the same at 1× and 2× sample rate", () => {
  // Wave (harmonics above Nyquist dropped, as the browser does) → drive → tanh, with NO oversampling (stricter than the page).
  const core = (rpm, gas, v, sr, N) => {
    const mix = A.loadMix(gas, rpm), d = A.engineDrive(gas, rpm, v), L = renderCycle(rpm, "load", sr, N / sr, v), C = renderCycle(rpm, "coast", sr, N / sr, v);
    return Float64Array.from(L, (x, i) => Math.tanh(1.2 * d * (mix * x + (1 - mix) * C[i])) / Math.tanh(1.2));
  };
  for (const v of ["new", "rough"]) {
    const rpm = 6000, gas = 1, fc = A.cycleHz(rpm);
    const a = fftMag(core(rpm, gas, v, 8192, 16384)), b = fftMag(core(rpm, gas, v, 16384, 32768)); // both 0.5 Hz bins
    const inharm = (m) => { let h = 0, t = 0; m.forEach((x, k) => { const f = k * 0.5, p = x * x; t += p; if (Math.abs(f / fc - Math.round(f / fc)) * fc > 1.5) h += p; }); return h / t; };
    assert.ok(inharm(a) < 1e-4, `${v}: inharmonic (aliased) energy ${inharm(a).toExponential(1)} at 8 kHz rate`);
    const ref = 2 * A.firingHz(rpm); // bin of the firing line (0.5 Hz bins)
    for (let k = 1; k * fc < 1800; k++) { // every line below 1.8 kHz agrees between the two rates
      const i = 2 * k * fc, da = 20 * Math.log10(a[i] / a[ref]), db = 20 * Math.log10(b[i] / b[ref]);
      if (a[i] > 1e-3 * a[ref]) assert.ok(Math.abs(da - db) < 0.5, `${v} line ${k * fc} Hz: ${da.toFixed(2)} vs ${db.toFixed(2)} dB`);
    }
  }
  // The pulse itself is band-limited and soft: its harmonics fall ≥ 6 dB per octave above 4× firing.
  for (const v of VOICE_IDS) for (const kind of ["load", "coast"]) {
    const w = A.pulseCycle(4, kind, 0, v), band = (a, b) => { let p = 0; for (let k = a; k < b; k++) p += w.real[k] ** 2 + w.imag[k] ** 2; return p; };
    for (const [a, b] of [[16, 32], [32, 64], [64, 128]]) {
      const drop = 10 * Math.log10(band(a, b) / band(2 * a, Math.min(2 * b, w.real.length)));
      if (2 * a < w.real.length) assert.ok(drop >= 6, `${v}/${kind}: ${drop.toFixed(1)} dB/oct at ${a / 4}–${b / 4}× firing`);
    }
  }
});

test("rumble: the 0.5× and 1× firing-order lines are ≥ the 3× and 4× lines (2000–6000 rpm, any load)", () => {
  for (const v of VOICE_IDS) for (const r of [2000, 3000, 4500, 6000]) for (const g of [0, 0.5, 1]) {
    const sp = A.engineSpectrum(v, r, g, 0, { linesOnly: true }), f = A.firingHz(r);
    const half = lineDb(sp, f / 2, f), top = Math.max(lineDb(sp, 3 * f, f), lineDb(sp, 4 * f, f));
    assert.ok(half >= top && 0 >= top, `${v} @${r}/${g}: ½× ${half.toFixed(1)}, 1× 0, 3–4× ${top.toFixed(1)} dB`);
  }
  for (const v of VOICE_IDS) bounded(range(0, 7000, 70).map((r) => A.bodyHz(r, "new")), 80, 150, "exhaust body 80–150 Hz");
  assert.ok(A.bodyGain(1, 3000, true) > A.bodyGain(0, 3000, true) && A.bodyGain(1, 3000, false) === 0);
});

test("revving: a 1000 → 5000 rpm step reaches 90 % in ≥ 0.15 s (flywheel), and well within a second", () => {
  let r = 1000, t = 0; const dt = 1 / 60;
  while (r < 1000 + 0.9 * 4000 && t < 5) { r = A.slewRpm(r, 5000, dt); t += dt; }
  assert.ok(t >= 0.15 && t <= 0.6, `90 % after ${t.toFixed(3)} s`);
  r = 5000; t = 0; while (r > 5000 - 0.9 * 4000 && t < 5) { r = A.slewRpm(r, 1000, dt); t += dt; }
  assert.ok(t >= 0.15 && t <= 0.8, `falls 90 % in ${t.toFixed(3)} s (slower than it rises)`);
});

test("revving: same rpm, throttle 0 vs 1 → different sound (brighter, more 2nd-order, louder, intake)", () => {
  for (const v of VOICE_IDS) {
    const off = A.engineSignature(v, 3000, 0), on = A.engineSignature(v, 3000, 1);
    assert.ok(on.centroid > 1.2 * off.centroid, `${v}: centroid ${off.centroid.toFixed(0)} → ${on.centroid.toFixed(0)} Hz`);
    const f = A.firingHz(3000), s0 = A.engineSpectrum(v, 3000, 0, 0, { linesOnly: true }), s1 = A.engineSpectrum(v, 3000, 1, 0, { linesOnly: true });
    assert.ok(lineDb(s1, 2 * f, f) > lineDb(s0, 2 * f, f) + 3, `${v}: on load more 4th crank order (2× firing)`);
  }
  assert.ok(A.engineGain(3000, 1, true) > A.engineGain(3000, 0, true) * 1.4);
  assert.ok(A.intakeGain(1, 5000, true) > 0.5 && A.intakeGain(0, 5000, true) === 0);
  assert.equal(A.overrunPopRate(0.5, 4000, -2000, "new"), 0, "no pops on the gas");
  assert.equal(A.overrunPopRate(0, 4000, 500, "new"), 0, "no pops while revving up");
  assert.ok(A.overrunPopRate(0, 4000, -2000, "new") > 0.3 && A.overrunPopRate(0, 4000, -2000, "rough") > A.overrunPopRate(0, 4000, -2000, "smooth"));
});

test("reverse whine only in reverse, rolling, engine on", () => {
  assert.equal(A.whineGain(1, 20, true), 0);
  assert.equal(A.whineGain(-1, 20, false), 0);
  assert.equal(A.whineGain(-1, 0, true), 0);
  assert.ok(A.whineGain(-1, 10, true) > 0.5);
  bounded(range(0, 60, 12).map(A.whineHz), 120, 1100, "whine pitch");
});

test("kerb rumble only on the kerb, louder with speed", () => {
  assert.equal(A.rumbleGain(0.5, 100), 0);
  assert.equal(A.rumbleGain(1.3, 100), 0);
  assert.equal(A.rumbleGain(1.0, 3), 0);
  assert.equal(A.rumbleGain(-1.0, 100), A.rumbleGain(1.0, 100), "both sides");
  nonDecreasing(range(10, 200, 19).map((v) => A.rumbleGain(1.0, v)), "rumble vs speed");
  bounded(range(0, 300, 30).map((v) => A.rumbleGain(1.0, v)), 0, 1, "rumble");
  nonDecreasing(range(0, 200, 20).map(A.rumbleRate), "stripe rate");
});

test("gravel only off the road", () => {
  assert.equal(A.gravelGain(1.0, 80), 0);
  assert.ok(A.gravelGain(1.5, 80) > 0);
  assert.equal(A.gravelGain(1.5, 0), 0);
  bounded(range(0, 300, 30).map((v) => A.gravelGain(2, v)), 0, 1, "gravel");
});


test("master: volume curve 0..1, muted is silent, default 70", () => {
  assert.equal(A.masterGain(70, true), 0);
  assert.equal(A.masterGain(0, false), 0);
  assert.equal(A.masterGain(100, false), 1);
  nonDecreasing(range(0, 100, 20).map((v) => A.masterGain(v, false)), "master");
  assert.equal(A.create().settings.volume, 70);
});

test("levels: engine off or sim stopped → car layers silent; muted → master 0", () => {
  const base = { rpm: 3000, gas: 0.6, kmh: 120, x: 1.0, gear: 3, slipping: true, mode: "trainer", running: true, engine: true };
  const on = A.levels(base, 1.3, { muted: false, volume: 70, biteTone: true }, 0);
  const braking = A.levels({ ...base, brake: 1 }, 0, { volume: 70 }, 0), parked = A.levels({ ...base, brake: 1, kmh: 0 }, 0, { volume: 70 }, 0);
  assert.ok(braking.brake > 0 && parked.brake === 0 && parked.creak === 0 && parked.squeal === 0, "brakes: silent at 0 km/h with full pedal");
  assert.ok(on.engine > 0 && on.squeal > 0 && on.rumble > 0 && on.master > 0 && on.road > 0 && on.wind > 0);
  assert.equal(on.firing, 100); assert.equal(on.cycle, 25);
  const off = A.levels({ ...base, engine: false }, 1.3, { muted: false, volume: 70, biteTone: true }, 0);
  const offKeys = ["engine", "rasp", "intake", "burble", "whine"];
  for (const k of offKeys) assert.equal(off[k], 0, k);
  assert.ok(off.road > 0, "coasting with the engine off still has road noise");
  const stopped = A.levels({ ...base, running: false }, 1.3, { muted: false, volume: 70, biteTone: true }, 0);
  const stopKeys = ["engine", "rasp", "intake", "burble", "scrub", "squeal", "road", "wind", "whine", "rumble", "gravel", "brake", "creak"];
  for (const k of stopKeys) assert.equal(stopped[k], 0, k);
  for (const g of [0, 0.5, 1]) for (const r of [850, 3000, 6000]) {
    const L = A.levels({ ...base, rpm: r, gas: g }, 0, { volume: 70 }, 0);
    assert.ok(L.filter < 3000 && L.formants.every((f) => f.f < 3000), `≤ 3 kHz @${r}/${g}`);
  }
  assert.equal(A.levels(base, 1.3, { muted: true, volume: 70 }, 0).master, 0);
});

test("create() without WebAudio is a safe stub", () => {
  const a = A.create({ volume: 40 });
  assert.equal(a.start(), false);
  assert.equal(a.update({ rpm: 1000 }, 0), null);
  a.setMuted(true); a.setVolume(500); assert.equal(a.settings.volume, 100);
  a.setCylinders(6); assert.equal(a.settings.cylinders, 6);
  assert.equal(A.create().settings.cylinders, 4, "default car: 4 cylinders");
});

test("update() only ramps parameters: no nodes are made per frame", () => {
  // A tiny fake AudioContext that counts node creation.
  let made = 0;
  const param = () => ({ value: 0, setTargetAtTime() {}, setValueAtTime() {}, exponentialRampToValueAtTime() {} });
  const node = (extra) => { made++; return Object.assign({ connect() {}, start() {}, stop() {}, gain: param(), frequency: param(), Q: param(), detune: param(), playbackRate: param(), delayTime: param(), threshold: param(), knee: param(), ratio: param(), attack: param(), release: param(), setPeriodicWave() {} }, extra); };
  function FakeAC() {
    return { sampleRate: 8000, currentTime: 0, state: "running", destination: {}, resume() {}, suspend() {},
      createBuffer: (c, len) => ({ getChannelData: () => new Float32Array(len) }), createGain: node, createBiquadFilter: node, createOscillator: node,
      createBufferSource: node, createDynamicsCompressor: node, createConvolver: node, createWaveShaper: node, createDelay: node,
      createPeriodicWave: () => ({}) };
  }
  const w = { AudioContext: FakeAC };
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../web/audio.js"), "utf8"), { window: w });
  const a = w.DriveAudio.create({ volume: 70 });
  assert.equal(a.start(), true);
  const built = made;
  const tele = { rpm: 3000, gas: 0.5, kmh: 80, x: 0, gear: 3, running: true, engine: true, events: 0, mode: "arcade", dt: 1 / 60 };
  for (let i = 0; i < 120; i++) a.update({ ...tele, rpm: 2000 + i * 30, brake: i > 60 ? 0.7 : 0 }, 0.9);
  for (const v of A.VOICES) { a.setVoice(v.id); for (let i = 0; i < 10; i++) a.update(tele, 0.9); }
  a.setVoice("new");
  assert.equal(made, built, "steady driving creates no nodes");
  a.update({ ...tele, gear: 4 }, 0); // a shift is a one-shot: a few short-lived nodes are fine
  assert.ok(made > built && made - built < 20);
  assert.ok(built < 170, `graph is small (${built} nodes)`);
});

let fail = 0;
for (const [name, fn] of tests) {
  const t0 = Date.now(); try { fn(); console.log("ok  ", name, Date.now() - t0 > 500 ? `(${Date.now() - t0} ms)` : ""); } catch (e) { fail++; console.log("FAIL", name, "\n     ", e.message); }
}
console.log(`audio.test: ${tests.length - fail}/${tests.length} passed`);
process.exit(fail ? 1 : 0);
