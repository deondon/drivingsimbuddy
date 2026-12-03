// Drive Sim sound (ADR-0010). Synthesised WebAudio only: no samples, no libraries.
// The pure parameter functions at the top turn telemetry into numbers (unit-tested in
// js_test/audio.test.cjs). create() builds the graph ONCE; update() only ramps parameters.
//
// Engine voice (2026-11-24 rebuild: a low growl, not a whine; research in docs/research/engine-sound.md):
//
//   load wave  ┐  (PeriodicWave = one 4-stroke cycle: one exhaust pulse per cylinder,
//   coast wave ┘   uneven between cylinders → ½-order "lump"; plays at rpm/120 Hz)
//        │  ◀── detune jitter (smooth noise, cents)   = cycle-to-cycle timing scatter
//        ▼
//   drive ─▶ soft tanh ─▶ hp 25 Hz ─▶ lowpass (150–1500 Hz, opens with LOAD) ─▶ exhaust pipe (delay comb) ─▶ 3 formants ─▶ 2× lowpass 2.6 kHz ─▶ rough AM ─▶ engine ─┐
//   combustion rasp: noise × load wave ──▲      sub sine (rpm/60) + 🔥 exhaust noise ──▲                                                                              │
//   v3: heard rpm = slewRpm(sim rpm) (inertia) · timbreLoad (shift cut, rev bark) · 5 voices in VOICES (setVoice)                                                │
//   intake hiss (high load only, band 1.1–1.7 kHz) ────────────────────────────────────────────────────────────────────────────────┤
//   burble (off-throttle / idle): low noise × coast wave ───────────────────────────────────────────────────────────────────────────┤
//   road (lowpassed noise, ∝ speed) · wind (band noise, ∝ speed², gusts) ──────────────────────────────────────────────────────────┤
//   tyre scrub → squeal (2 soft voices ≤ 1.1 kHz, wobble) · reverse-gear whine ────────────────────────────────────────────────────┼─▶ master ─▶ comp ─▶ out
//   brakes: pad hiss (∝ pedal × wheel speed) · creak (last 2 km/h) · stop settle clunk ─────────────────────────────────────────────┤
//   🅰️ old engine voice (2026-11-21 harmonic stack), silent unless engineVoice "old" ──────────────────────────────────────────────┤
//   kerb rumble · gravel crunch ───────────────────────────────────────────────────────────────────────────────────────────────────┤
//   one-shots: shift clunk · crash ────────────────────────────────────────────────────────────────────────────────────────────────┘
(function (root) {
  "use strict";
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
  const REDLINE = 6400, IDLE = 850, SQUEAL_AT = 0.85, SCRUB_AT = 0.72, CYL = 4;
  /** Hard ceiling for every engine filter: nothing above this is "engine". */
  const ENGINE_CAP_HZ = 2600;
  const rpmOf = (rpm) => clamp(rpm || 0, 0, 9000);
  const g01 = (gas) => clamp(gas || 0, 0, 1);
  const smooth = (a, b, x) => { const t = clamp((x - a) / (b - a), 0, 1); return t * t * (3 - 2 * t); };
  /** 1 at idle, 0 from 2000 rpm. */
  const idleness = (rpm) => 1 - smooth(900, 2000, rpmOf(rpm));

  /** Firing frequency (Hz): 4-stroke = each cylinder fires once per 2 revolutions. 4 cyl at 3000 rpm → 100 Hz. */
  const firingHz = (rpm, cyl) => rpmOf(rpm) / 60 * (cyl || CYL) / 2;
  /** One full 4-stroke cycle (2 revolutions) in Hz: the pitch the cycle wave plays at. 850 rpm → 7.1 Hz. */
  const cycleHz = (rpm) => rpmOf(rpm) / 120;

  // Cylinder-to-cylinder unevenness (pattern repeats for > 8 cylinders). Real engines never fire evenly:
  // this is what puts energy at the half orders and makes a growl instead of a buzz.
  const UNEVEN_AMP = [0, 0.6, 0.25, 0.85, 0.4, 0.7, 0.15, 0.5];
  const UNEVEN_T = [0, 0.5, -0.4, 0.8, -0.2, 0.3, -0.6, 0.1];
  const WAVE_HARMONICS = 128, WAVE_RMS = 0.3;

  /**
   * Engine voices (v3, 2026-11-24). Each candidate is one clear step on ONE axis from "new" (🅱️ growl):
   *   deep   — formants and lowpass lower, more ½-order (crank) line and sub
   *   smooth — rounder pulses (fewer upper harmonics), lower lowpass, little rasp
   *   rough  — more firing jitter, roughness, rasp and an exhaust-noise layer
   * Pulse: width = pulse length as a share of the firing interval; amp/t = unevenness depth (level/timing).
   * `level` matches loudness at 3000 rpm / 50 % so an A/B compares sound, not volume.
   * The multipliers scale the shared mapping functions below. "old" = the 2026-11-21 harmonic stack (CLASSIC).
   */
  const VOICE_SET = {
    new: { label: "🅱️ growl", load: { width: 0.11, amp: 0.45, t: 0.04 }, coast: { width: 0.17, amp: 0.5, t: 0.06 }, lp: 1, form: 1, sub: 1, rasp: 1, jitter: 1, rough: 1, drive: 1, exhaust: 0, pops: 1, level: 1 },
    deep: { label: "🎺 deep", load: { width: 0.16, amp: 0.65, t: 0.05 }, coast: { width: 0.22, amp: 0.7, t: 0.07 }, lp: 0.5, form: 0.65, sub: 2.2, rasp: 0.8, jitter: 1, rough: 1, drive: 1, exhaust: 0, pops: 1, level: 1.75 },
    smooth: { label: "🌊 smooth", load: { width: 0.17, amp: 0.4, t: 0.03 }, coast: { width: 0.23, amp: 0.45, t: 0.04 }, lp: 0.75, form: 1, sub: 1, rasp: 0.25, jitter: 0.6, rough: 0.6, drive: 0.4, exhaust: 0, pops: 0.5, level: 1.22 },
    rough: { label: "🔥 rough", load: { width: 0.09, amp: 0.5, t: 0.08 }, coast: { width: 0.15, amp: 0.55, t: 0.1 }, lp: 1.12, form: 1, sub: 1, rasp: 2.6, jitter: 2.3, rough: 1.8, drive: 1.5, exhaust: 1, pops: 1.8, level: 0.91 },
  };
  /** The voice list for the page's 🔊 button (cycles in this order). */
  const VOICES = [
    { id: "new", label: "🅱️ growl" }, { id: "deep", label: "🎺 deep" }, { id: "smooth", label: "🌊 smooth" },
    { id: "rough", label: "🔥 rough" }, { id: "old", label: "🅰️ old" },
  ];
  const voiceOf = (v) => (VOICES.some((x) => x.id === v) ? v : "new");
  const vp = (v) => VOICE_SET[v] || VOICE_SET.new;
  /** Kept for callers of v2: the growl voice's two pulse shapes. */
  const WAVES = { load: VOICE_SET.new.load, coast: VOICE_SET.new.coast };

  /**
   * One 4-stroke cycle as Fourier coefficients for createPeriodicWave (index = multiple of cycleHz).
   * Each cylinder adds an exhaust blowdown pulse p(τ) = (τ/w)·e^(1−τ/w): a soft rise and a soft decay
   * (spectrum falls ~12 dB/octave above the pulse corner, so there is no buzz on top). Pure.
   */
  const pulseMemo = {};
  function pulseCycle(cyl, kind, harmonics, voice) {
    const c = Math.max(1, cyl | 0 || CYL), sh = vp(voice)[kind] || vp(voice).load, N = harmonics || WAVE_HARMONICS;
    const key = [c, kind, N, VOICE_SET[voice] ? voice : "new"].join(":");
    if (pulseMemo[key]) return { real: pulseMemo[key].real.slice(), imag: pulseMemo[key].imag.slice() }; // pure: same input, same wave
    const M = 1024, x = new Float64Array(M);
    for (let i = 0; i < c; i++) {
      const amp = 1 - sh.amp * UNEVEN_AMP[i % 8];
      const t0 = (i + sh.t * UNEVEN_T[i % 8]) / c; // firing time as a share of the cycle
      const w = sh.width / c;
      for (let m = 0; m < M; m++) {
        let tau = m / M - t0; if (tau < 0) tau += 1;
        const u = tau / w;
        if (u < 14) x[m] += amp * u * Math.exp(1 - u);
      }
    }
    let mean = 0; for (let m = 0; m < M; m++) mean += x[m]; mean /= M;
    let rms = 0; for (let m = 0; m < M; m++) { x[m] -= mean; rms += x[m] * x[m]; } rms = Math.sqrt(rms / M) || 1;
    const real = new Array(N + 1).fill(0), imag = new Array(N + 1).fill(0);
    for (let k = 1; k <= N; k++) {
      let re = 0, im = 0;
      for (let m = 0; m < M; m++) { const a = 2 * Math.PI * k * m / M; re += x[m] * Math.cos(a); im += x[m] * Math.sin(a); }
      real[k] = (2 / M) * re * WAVE_RMS / rms; imag[k] = (2 / M) * im * WAVE_RMS / rms;
    }
    pulseMemo[key] = { real: real.slice(), imag: imag.slice() };
    return { real, imag };
  }

  // ---- Revving: engine inertia, load and shifts (v3) ------------------------------------------------
  /** The rpm the sound follows: a 60 ms lag plus a slew limit (≤ 12 000 rpm/s up, ≤ 7 000 rpm/s down). No pitch jumps. */
  const slewRpm = (prev, target, dt) => {
    const d = clamp(dt || 0.016, 0, 0.1), p = +prev || 0, tg = rpmOf(target);
    const step = (tg - p) * (1 - Math.exp(-d / 0.06)), max = (tg > p ? 12000 : 7000) * d;
    return p + clamp(step, -max, max);
  };
  /** −1 (rpm falling fast) .. +1 (rpm rising fast) from the rpm rate (rpm/s). */
  const revBias = (dRpm) => clamp((dRpm || 0) / 5000, -1, 1);
  /** Load that shapes the timbre: the pedal, cut during a shift, a little more bark while revving up under gas. */
  const timbreLoad = (gas, cut, dRpm) => clamp(g01(gas) * (1 - 0.85 * clamp(cut || 0, 0, 1)) * (1 + 0.15 * Math.max(0, revBias(dRpm))), 0, 1);
  /** Gear change kind: "up" (into a higher forward gear), "down", or null. */
  const shiftKind = (prevGear, gear) => (prevGear == null || gear === prevGear ? null : gear > prevGear && prevGear > 0 ? "up" : gear < prevGear && gear > 0 ? "down" : null);
  /** Lift-off: the foot leaves a working throttle at speed → a few soft overrun pops. */
  const liftOff = (prevGas, gas, rpm) => (prevGas || 0) > 0.45 && (gas || 0) < 0.15 && rpmOf(rpm) > 2500;

  /** Main engine lowpass (Hz): dark at light load, opens with LOAD far more than with rpm. 150..1500. */
  const engineFilter = (gas, rpm, voice) => clamp((200 + rpmOf(rpm) * 0.035 + g01(gas) * (300 + rpmOf(rpm) * 0.12)) * vp(voice).lp, 150, 1500);
  /** The 3 resonances (Hz, Q, dB): body rumble (≈ 60–150 Hz), a low-mid body (≈ 180–300 Hz), exhaust (≈ 500–900 Hz). */
  const engineFormants = (gas, rpm, voice) => {
    const g = g01(gas), r = clamp(rpmOf(rpm) / 7000, 0, 1), k = vp(voice).form;
    return [
      { f: (70 + 30 * g + 35 * r) * k, q: 0.8, db: 9 + 3 * g + 2 * idleness(rpm) },
      { f: (180 + 40 * g + 60 * r) * k, q: 1.2, db: 2 + 6 * g + 5 * idleness(rpm) }, // load: 2nd–4th crank orders bark; idle: the 150–250 Hz lump
      { f: (520 + 200 * g + 150 * r) * k, q: 1.5, db: 0.5 + 3.5 * g },
    ];
  };
  /** Gentle pre-saturation drive (no hard clipping): more load → a little more low-mid grit. 1..~2. */
  const engineDrive = (gas, rpm, voice) => 1 + (0.5 * g01(gas) + 0.2 * idleness(rpm)) * vp(voice).drive;
  /** Crossfade 0 (coast wave) .. 1 (load wave). Idle keeps some sharper pulses: a "putt-putt", not a hum. */
  const loadMix = (gas, rpm) => clamp(smooth(0, 0.6, g01(gas)) + 0.6 * (1 - smooth(1100, 2000, rpmOf(rpm))), 0, 1);
  /** Amplitude roughness (combustion scatter), 0..0.6: on the gas, and a little at idle (lumpy). */
  const roughness = (gas, rpm, voice) => clamp((0.08 + 0.18 * g01(gas) + 0.08 * (1 - clamp(rpmOf(rpm) / 2500, 0, 1))) * vp(voice).rough, 0, 0.6);
  /** Timing jitter depth in cents, 2..40. */
  const jitterCents = (gas, rpm, voice) => clamp((5 + 8 * g01(gas) + 4 * (1 - clamp(rpmOf(rpm) / 2500, 0, 1))) * vp(voice).jitter, 2, 40);
  /** Engine loudness 0..1 (before master). 0 when off. Light throttle is clearly quieter than full; idle is the quietest. */
  const engineGain = (rpm, gas, on) => on ? clamp(0.36 + g01(gas) * 0.24 + clamp(rpmOf(rpm), 0, 7000) / 7000 * 0.08, 0, 1) : 0;
  /** Pulse-synchronous combustion rasp share 0..0.6: more under load (scaled per voice by MIX.rasp × rasp). */
  const firingNoise = (gas, rpm, on) => on ? clamp(0.06 + g01(gas) * 0.34 + clamp(rpmOf(rpm), 0, 7000) / 7000 * 0.12, 0, 0.6) : 0;
  /** Rasp band centre (Hz): follows the firing frequency, kept low: 150..600. */
  const raspHz = (rpm) => clamp(firingHz(rpm) * 2.5, 150, 600);
  /** Gentle sub: a sine on the crank line (rpm/60 = the ½ firing order of a 4-cyl), 0..~1.3 per voice. */
  const subGain = (gas, rpm, on, voice) => on ? (0.35 + 0.3 * g01(gas)) * (1 - 0.4 * smooth(4500, 6500, rpmOf(rpm))) * vp(voice).sub : 0;
  /** Resonant exhaust body (band-pass, Q 3) fed by the firing pulses: centre 80–150 Hz (× the voice's formant scale). */
  const bodyHz = (rpm, voice) => clamp(80 + rpmOf(rpm) * 0.012, 80, 150) * vp(voice).form;
  /** Exhaust-body level 0.6..0.75: always there when running, a little more on load. */
  const bodyGain = (gas, rpm, on) => on ? 0.6 + 0.15 * g01(gas) : 0;
  /** Occasional overrun pops per second: off the gas, rpm falling above 2500. 0 on the gas. */
  const overrunPopRate = (gas, rpm, dRpm, voice) => (g01(gas) < 0.05 && rpmOf(rpm) > 2500 && (dRpm || 0) < -300 ? 0.8 * vp(voice).pops * smooth(2500, 4000, rpmOf(rpm)) : 0);
  /** Exhaust noise (🔥 rough only): broadband blow-by under load, 0..1. */
  const exhaustNoise = (gas, rpm, on, voice) => on ? vp(voice).exhaust * (0.2 + 0.8 * g01(gas)) * (0.6 + 0.4 * clamp(rpmOf(rpm) / 6000, 0, 1)) : 0;
  /** Intake hiss 0..1: only at high load AND high rpm (gas² · rpm above 2500). */
  const intakeGain = (gas, rpm, on) => on ? clamp(g01(gas) * g01(gas) * clamp((rpmOf(rpm) - 2500) / 3500, 0, 1), 0, 1) : 0;
  /** Intake band centre (Hz), 1100..1700. */
  const intakeHz = (rpm) => clamp(1100 + rpmOf(rpm) * 0.09, 1100, 1700);
  /** Burble 0..0.7: off the gas only. Soft at idle, strongest on the overrun (1500–4500 rpm), fuller while rpm falls. */
  const burbleGain = (rpm, gas, on, dRpm) => {
    if (!on) return 0;
    const r = rpmOf(rpm), off = 1 - clamp(g01(gas) * 4, 0, 1);
    const band = smooth(1200, 2200, r) * (1 - smooth(4500, 6500, r));
    return clamp(off * (0.25 + 0.75 * band) * 0.4 * (1 + 0.8 * Math.max(0, -revBias(dRpm))), 0, 0.7);
  };
  /** Rev limiter: the fuel is cut ~14 times a second at the redline. Returns a gain factor 0.15..1. */
  const limiter = (rpm, t) => (rpm || 0) >= REDLINE && ((t || 0) * 14) % 1 < 0.45 ? 0.15 : 1;
  /** Tyre scrub 0..1: a soft broadband warning just before the limit (0.72 → 0.95 grip use). */
  const scrubGain = (gripUse, kmh) => (Math.abs(kmh || 0) < 12 ? 0 : smooth(SCRUB_AT, 0.95, gripUse || 0));
  /** Tyre squeal 0..1 from grip use (load/grip). Silent below 0.85 or when nearly stopped. Eases in. */
  const squealGain = (gripUse, kmh) => (Math.abs(kmh || 0) < 15 ? 0 : Math.pow(clamp(((gripUse || 0) - SQUEAL_AT) / 0.45, 0, 1), 1.5));
  /** Squeal pitch (Hz): rises a little as the tyre slides more. 620..830, never shrill. */
  const squealFreq = (gripUse) => 620 + clamp((gripUse || 0) - SQUEAL_AT, 0, 0.6) * 350;
  /** Road (tyre rolling) noise 0..1: grows with speed (≈ 30–40·log v in dB). */
  const roadGain = (kmh) => clamp(Math.pow(Math.abs(kmh || 0) / 160, 1.4), 0, 1);
  /** Road noise lowpass (Hz): brighter when faster, 300..900. */
  const roadHz = (kmh) => clamp(300 + Math.abs(kmh || 0) * 3, 300, 900);
  /** Wind 0..1: nothing below 30 km/h, then ∝ speed² (aero noise grows much faster than road noise). */
  const windGain = (kmh) => Math.pow(clamp((Math.abs(kmh || 0) - 30) / 170, 0, 1), 2);
  /** Wind band centre (Hz), 500..1300. */
  const windHz = (kmh) => clamp(500 + Math.abs(kmh || 0) * 3, 500, 1300);
  /** Reverse-gear whine 0..1 (straight-cut reverse gears sing): only in reverse, rolling, engine on. */
  const whineGain = (gear, kmh, on) => (on && (gear | 0) < 0 ? clamp(Math.abs(kmh || 0) / 12, 0, 1) : 0);
  /** Whine pitch (Hz) ∝ wheel speed, 120..1100. */
  const whineHz = (kmh) => clamp(120 + Math.abs(kmh || 0) * 40, 120, 1100);
  /** Kerb rumble 0..1: on the kerb (0.9 < |x| < 1.15) and moving. */
  const rumbleGain = (x, kmh) => {
    const ax = Math.abs(x || 0), v = Math.abs(kmh || 0);
    return ax > 0.9 && ax < 1.15 && v > 8 ? clamp(v / 70, 0, 1) : 0;
  };
  /** Kerb stripes pass at speed / 1.5 m: the chop rate (Hz) of the rumble, 2..22. */
  const rumbleRate = (kmh) => clamp(Math.abs(kmh || 0) / 3.6 / 1.5, 2, 22);
  /** Gravel / grass 0..1: off the road (|x| ≥ 1.15) and moving. */
  const gravelGain = (x, kmh) => (Math.abs(x || 0) >= 1.15 && Math.abs(kmh || 0) > 3 ? clamp(Math.abs(kmh) / 55, 0, 1) : 0);
  // ---- Brakes (driven by sim state: wheel speed, decel and grip use, not the pedal alone) ----
  /** Pad/disc friction hiss 0..1 ∝ pedal × wheel speed. Silent when stopped, whatever the pedal. */
  const brakeHissGain = (brake, kmh) => {
    const b = clamp(brake || 0, 0, 1), v = Math.abs(kmh || 0);
    return b < 0.02 || v < 0.5 ? 0 : clamp(Math.pow(b, 1.2) * Math.pow(clamp(v / 90, 0, 1), 0.7) * smooth(0.5, 3, v), 0, 1);
  };
  /** Hiss band centre (Hz): low-mid, a little brighter when fast. 350..650. */
  const brakeHissHz = (kmh) => clamp(350 + Math.abs(kmh || 0) * 3, 350, 650);
  /** Soft creak 0..1 in the last ~2 km/h before the car stops (pads stick-slip on the disc). */
  const brakeCreakGain = (brake, kmh) => {
    const b = clamp(brake || 0, 0, 1), v = Math.abs(kmh || 0);
    return b < 0.1 ? 0 : clamp(smooth(0.2, 0.7, v) * (1 - smooth(1.2, 2.2, v)) * Math.min(1, b * 2), 0, 1);
  };
  /** Tyre use for scrub/squeal: lateral grip use + braking decel on a friction circle (≈ 9.5 m/s² = limit).
   *  `slip` (wheel lock / spin, 0..1+) wins when the sim provides it. */
  const tyreUse = (gripUse, accel, brake, slip) => {
    const lat = Math.max(0, gripUse || 0), lon = (brake || 0) > 0.05 ? Math.abs(accel || 0) / 9.5 : 0;
    return Math.max(+slip || 0, Math.hypot(lat, lon));
  };
  /** Stop "settle" clunk: once, when a braked car comes to rest after a real stop (armed above 5 km/h). */
  const stopClunk = (armed, prevKmh, kmh, brake) => !!armed && Math.abs(prevKmh || 0) >= 0.8 && Math.abs(kmh || 0) < 0.8 && (brake || 0) > 0.15;

  /** Master gain 0..1 from the volume slider (0..100). Muted = 0. A gentle curve so 50 sounds like half. */
  const masterGain = (volume, muted) => (muted ? 0 : Math.pow(clamp(+volume || 0, 0, 100) / 100, 1.6));

  // ---- 🅰️/🅱️ The old (2026-11-21) engine voice, kept for comparison (`engineVoice: "old"`). ----
  const CLASSIC = {
    HARMONICS: [
      { m: 0.5, g: 0.35, type: "triangle" }, { m: 1, g: 1.0, type: "sawtooth" }, { m: 2, g: 0.45, type: "sawtooth" },
      { m: 3, g: 0.22, type: "square" }, { m: 4, g: 0.12, type: "sawtooth" },
    ],
    MIX: { engine: 0.22, firing: 0.5, burble: 0.16 },
    /** Old pitch: rpm/60 × 2 (4 cyl) × harmonic. The same, correct firing formula as the new voice. */
    freqs: (rpm) => CLASSIC.HARMONICS.map((h) => clamp(firingHz(rpm) * h.m, 10, 2000)),
    filter: (gas, rpm) => clamp(250 + clamp(rpm || 0, 0, 8000) * 0.28 + g01(gas) * 2200, 250, 6000),
    gain: (rpm, gas, on) => on ? clamp(0.32 + g01(gas) * 0.38 + clamp(rpm || 0, 0, 7000) / 7000 * 0.3, 0, 1) : 0,
    firing: (gas, rpm, on) => on ? clamp(0.12 + g01(gas) * 0.35 + clamp(rpm || 0, 0, 7000) / 7000 * 0.13, 0, 0.6) : 0,
    burble: (rpm, gas, on) => !on ? 0 : clamp((1 - clamp(((rpm || 0) - IDLE) / 1400, 0, 1)) * (1 - clamp((gas || 0) * 3, 0, 1)) * 0.35, 0, 0.35),
  };

  /**
   * Every continuous target level for one frame. Pure. `s` = { muted, volume, biteTone, engineVoice }.
   * `st` (optional, from create()): { rpm: slewed rpm, dRpm: its rate (rpm/s), cut: shift load cut 0..1 }.
   * When the sim is not running, the car-driven layers are silent.
   */
  function levels(tele, gripUse, s, t, st) {
    const on = !!(tele.engine && tele.running);
    const live = !!tele.running;
    const v = voiceOf(s.engineVoice), old = v === "old";
    const heard = st && st.rpm != null ? st.rpm : tele.rpm, dRpm = st ? st.dRpm || 0 : 0, cut = st ? st.cut || 0 : 0;
    const rpm = on ? rpmOf(heard) : 0, pedal = g01(tele.gas), gas = timbreLoad(pedal, cut, dRpm);
    const use = tyreUse(gripUse, tele.accel, tele.brake, tele.slip);
    const eng = engineGain(rpm, gas, on) * limiter(on ? tele.rpm : 0, t);
    const rpmRaw = on ? rpmOf(tele.rpm) : 0;
    return {
      voice: v,
      classic: {
        freqs: CLASSIC.freqs(rpmRaw), filter: CLASSIC.filter(pedal, rpmRaw),
        engine: old ? CLASSIC.gain(rpmRaw, pedal, on) * limiter(rpmRaw, t) : 0,
        firing: old ? CLASSIC.firing(pedal, rpmRaw, on) : 0, burble: old ? CLASSIC.burble(rpmRaw, pedal, on) : 0,
      },
      master: masterGain(s.volume, s.muted),
      cycle: cycleHz(live ? heard : 0), // follows the (slewed) rpm even while a stalled engine dies away
      crank: rpmOf(live ? heard : 0) / 60,
      firing: firingHz(rpm, tele.cylinders),
      timbre: gas,
      filter: engineFilter(gas, rpm, v),
      formants: engineFormants(gas, rpm, v),
      drive: engineDrive(gas, rpm, v),
      load: loadMix(gas, rpm),
      rough: roughness(gas, rpm, v),
      jitter: jitterCents(gas, rpm, v),
      engine: old ? 0 : eng * vp(v).level,
      sub: old ? 0 : subGain(gas, rpm, on, v),
      body: old ? 0 : bodyGain(gas, rpm, on),
      bodyHz: bodyHz(rpm, v),
      popRate: old ? 0 : overrunPopRate(pedal, rpm, dRpm, v),
      rasp: old ? 0 : firingNoise(gas, rpm, on) * vp(v).rasp,
      raspHz: raspHz(rpm),
      exhaust: old ? 0 : exhaustNoise(gas, rpm, on, v),
      intake: old ? 0 : intakeGain(gas, rpm, on),
      intakeHz: intakeHz(rpm),
      burble: old ? 0 : burbleGain(rpm, pedal, on, dRpm),
      tyre: use,
      scrub: live ? scrubGain(use, tele.kmh) : 0,
      squeal: live ? squealGain(use, tele.kmh) : 0,
      squealHz: squealFreq(use),
      brake: live ? brakeHissGain(tele.brake, tele.kmh) : 0,
      brakeHz: brakeHissHz(tele.kmh),
      creak: live ? brakeCreakGain(tele.brake, tele.kmh) : 0,
      road: live ? roadGain(tele.kmh) : 0,
      roadHz: roadHz(tele.kmh),
      wind: live ? windGain(tele.kmh) : 0,
      windHz: windHz(tele.kmh),
      whine: live ? whineGain(tele.gear, tele.kmh, on) : 0,
      whineHz: whineHz(tele.kmh),
      rumble: live ? rumbleGain(tele.x, tele.kmh) : 0,
      rumbleHz: rumbleRate(tele.kmh),
      gravel: live ? gravelGain(tele.x, tele.kmh) : 0,
    };
  }

  // ---- Offline signature: the engine bus spectrum, computed from the SAME mapping functions -----------
  // (biquad responses per the Web Audio spec: lowpass/highpass Q in dB, bandpass/peaking Q linear).
  /** Complex response {re, im} of one BiquadFilterNode at f (Hz). */
  function biquadH(type, f0, Q, dB, f, sr) {
    const w0 = 2 * Math.PI * f0 / sr, cw = Math.cos(w0), sw = Math.sin(w0);
    let b0, b1, b2, a0, a1, a2;
    if (type === "lowpass" || type === "highpass") {
      const al = sw / (2 * Math.pow(10, Q / 20));
      if (type === "lowpass") { b0 = (1 - cw) / 2; b1 = 1 - cw; b2 = b0; } else { b0 = (1 + cw) / 2; b1 = -(1 + cw); b2 = b0; }
      a0 = 1 + al; a1 = -2 * cw; a2 = 1 - al;
    } else if (type === "bandpass") {
      const al = sw / (2 * Q); b0 = al; b1 = 0; b2 = -al; a0 = 1 + al; a1 = -2 * cw; a2 = 1 - al;
    } else { // peaking
      const A = Math.pow(10, dB / 40), al = sw / (2 * Q);
      b0 = 1 + al * A; b1 = -2 * cw; b2 = 1 - al * A; a0 = 1 + al / A; a1 = -2 * cw; a2 = 1 - al / A;
    }
    const w = 2 * Math.PI * f / sr, c1 = Math.cos(w), s1 = Math.sin(w), c2 = Math.cos(2 * w), s2 = Math.sin(2 * w);
    const nr = b0 + b1 * c1 + b2 * c2, ni = -(b1 * s1 + b2 * s2), dr = a0 + a1 * c1 + a2 * c2, di = -(a1 * s1 + a2 * s2);
    const d = dr * dr + di * di;
    return { re: (nr * dr + ni * di) / d, im: (ni * dr - nr * di) / d };
  }
  const habs = (h) => Math.hypot(h.re, h.im);
  /** A-weighting (linear amplitude factor): how loud a frequency sounds (IEC 61672). */
  const aWeight = (f) => { const f2 = f * f; return (12194 ** 2 * f2 * f2) / ((f2 + 20.6 ** 2) * Math.sqrt((f2 + 107.7 ** 2) * (f2 + 737.9 ** 2)) * (f2 + 12194 ** 2)) / 0.7943; };

  /**
   * Engine-bus power spectrum (steady state) for a voice at rpm/gas: discrete lines (cycle wave + sub, or the old
   * oscillator stack) plus the engine-bus noise layers (rasp, exhaust; old: firing noise) in 10 Hz bins.
   * Separate layers that are the same for every voice (intake, burble, road…) are left out.
   * opts.linesOnly skips the noise layers (fast, for line-level checks). Pure; for tests and tuning.
   * Returns { lines: [{f, p}], noise: [{f, p}] } in linear power (pre-master).
   */
  function engineSpectrum(voice, rpm, gas, sr, opts) {
    const linesOnly = !!(opts && opts.linesOnly);
    const SR = sr || 48000, v = voiceOf(voice), r = rpmOf(rpm), g = g01(gas), lines = [], noise = [];
    const nd = (1 / 3) / (SR / 2); // uniform ±1 noise: power 1/3 spread over 0..Nyquist
    const STEP = 10, grid = []; if (!linesOnly) for (let f = 20; f <= 8000; f += STEP) grid.push(f);
    if (v === "old") {
      const C = CLASSIC, lp = C.filter(g, r), gain = C.gain(r, g, true) * C.MIX.engine;
      const chain = (f) => habs(biquadH("lowpass", lp, 1.2, 0, f, SR)) * habs(biquadH("peaking", 170, 1.1, 8, f, SR)) * habs(biquadH("peaking", 520, 1.4, 5, f, SR));
      C.HARMONICS.forEach((h) => {
        const f0 = firingHz(r) * h.m;
        for (let k = 1; k * f0 < 8000; k++) {
          let a = 0;
          if (h.type === "sawtooth") a = 2 / (Math.PI * k);
          else if (h.type === "square") a = k % 2 ? 4 / (Math.PI * k) : 0;
          else a = k % 2 ? 8 / (Math.PI * Math.PI * k * k) : 0;
          if (a) lines.push({ f: k * f0, p: Math.pow(a * h.g * 0.25 * chain(k * f0) * gain, 2) / 2 });
        }
      });
      const subA = 0.3 * C.gain(r, g, true) * (0.6 + 0.4 * g);
      lines.push({ f: firingHz(r) * 0.5, p: subA * subA / 2 });
      const fl = C.firing(g, r, true) * C.MIX.firing, fbp = clamp(firingHz(r) * 3, 60, 4000);
      for (const f of grid) noise.push({ f, p: Math.pow(fl * habs(biquadH("bandpass", fbp, 1.5, 0, f, SR)) * chain(f) * gain, 2) * nd * STEP });
      return { lines, noise };
    }
    const P = vp(v), lpf = engineFilter(g, r, v), fm = engineFormants(g, r, v), eg = engineGain(r, g, true) * MIX.engine;
    const comb = (f) => { // 1 / (1 − g·LP900·e^(−jωD))
      const h = biquadH("lowpass", 900, 0.7, 0, f, SR), w = 2 * Math.PI * f * 0.0146, c = Math.cos(w), sn = Math.sin(w);
      const re = 1 + 0.32 * (h.re * c + h.im * sn), im = 0.32 * (h.im * c - h.re * sn);
      return 1 / Math.hypot(re, im);
    };
    const post = (f) => comb(f) * fm.reduce((m, x) => m * habs(biquadH("peaking", x.f, x.q, x.db, f, SR)), 1) * Math.pow(habs(biquadH("lowpass", ENGINE_CAP_HZ, 0.7, 0, f, SR)), 2) * eg;
    const bh = bodyHz(r, v), bg = bodyGain(g, r, true) * MIX.body;
    const pre = (f) => { // hp → (lowpass + resonant body band-pass, in parallel)
      const a = biquadH("lowpass", lpf, 0.8, 0, f, SR), b = biquadH("bandpass", bh, 3, 0, f, SR);
      return habs(biquadH("highpass", 25, 0.7, 0, f, SR)) * Math.hypot(a.re + bg * b.re, a.im + bg * b.im);
    };
    const L = pulseCycle(CYL, "load", 0, v), Cw = pulseCycle(CYL, "coast", 0, v), mix = loadMix(g, r), drv = engineDrive(g, r, v), fc = cycleHz(r);
    for (let k = 1; k <= WAVE_HARMONICS && k * fc < 8000; k++) {
      const re = mix * L.real[k] + (1 - mix) * Cw.real[k], im = mix * L.imag[k] + (1 - mix) * Cw.imag[k];
      const a = Math.hypot(re, im) * drv * pre(k * fc) * post(k * fc);
      lines.push({ f: k * fc, p: a * a / 2 });
    }
    const sa = subGain(g, r, true, v) * MIX.sub * habs(biquadH("lowpass", 140, 0.7, 0, r / 60, SR)) * post(r / 60);
    lines.push({ f: r / 60, p: sa * sa / 2 });
    const rl = firingNoise(g, r, true) * P.rasp * MIX.rasp * WAVE_RMS, rh = raspHz(r);
    const el = exhaustNoise(g, r, true, v) * MIX.exhaust * WAVE_RMS;
    for (const f of grid) {
      const pr = Math.pow(rl * habs(biquadH("bandpass", rh, 0.9, 0, f, SR)) * habs(biquadH("lowpass", lpf, 0.8, 0, f, SR)), 2);
      const pe = Math.pow(el * habs(biquadH("bandpass", 900, 0.6, 0, f, SR)), 2);
      noise.push({ f, p: (pr + pe) * Math.pow(post(f), 2) * nd * STEP });
    }
    return { lines, noise };
  }
  /**
   * The measurable signature of a voice: { centroid (Hz, A-weighted power = perceived brightness),
   * halfOrderDb (crank line rpm/60 vs the firing line, dB), hfShare (power share above 2 kHz) }.
   */
  function engineSignature(voice, rpm, gas) {
    const sp = engineSpectrum(voice, rpm == null ? 3000 : rpm, gas == null ? 0.5 : gas), all = sp.lines.concat(sp.noise);
    let pw = 0, fw = 0, tot = 0, hf = 0;
    for (const x of all) { const a = aWeight(x.f), q = x.p * a * a; pw += q; fw += q * x.f; tot += x.p; if (x.f > 2000) hf += x.p; }
    const r = rpmOf(rpm == null ? 3000 : rpm), at = (f) => sp.lines.filter((x) => Math.abs(x.f - f) < 0.01 * f).reduce((m, x) => m + x.p, 0);
    return { centroid: fw / (pw || 1), halfOrderDb: 10 * Math.log10((at(r / 60) || 1e-30) / (at(firingHz(r)) || 1e-30)), hfShare: hf / (tot || 1) };
  }

  // Mix weights: how loud each layer is at level 1 (engine in the middle, cues and ambience under it).
  const MIX = { engine: 0.17, rasp: 0.16, sub: 0.7, body: 1.0, exhaust: 0.22, intake: 0.035, burble: 0.22, scrub: 0.05, squeal: 0.05, brake: 0.06, creak: 0.018, road: 0.07, wind: 0.05, whine: 0.012, rumble: 0.2, gravel: 0.12,
  };

  function noiseBuffer(ac, seconds) {
    const len = Math.floor(ac.sampleRate * seconds), buf = ac.createBuffer(1, len, ac.sampleRate), d = buf.getChannelData(0);
    for (let i = 0; i < len; i++) d[i] = Math.random() * 2 - 1;
    return buf;
  }
  /** Smooth random ±1: a new random target every `step` seconds, cosine-interpolated (a slow, wandering control signal). */
  function smoothNoiseBuffer(ac, seconds, step) {
    const len = Math.floor(ac.sampleRate * seconds), buf = ac.createBuffer(1, len, ac.sampleRate), d = buf.getChannelData(0);
    const per = Math.max(1, Math.floor(ac.sampleRate * step)), pts = Math.ceil(len / per) + 1;
    const v = Array.from({ length: pts }, () => Math.random() * 2 - 1);
    v[pts - 1] = v[0]; // loops without a click
    for (let i = 0; i < len; i++) { const k = Math.floor(i / per), f = (i % per) / per, w = (1 - Math.cos(Math.PI * f)) / 2; d[i] = v[k] * (1 - w) + v[Math.min(k + 1, pts - 1)] * w; }
    return buf;
  }

  /** Build the audio graph. Call start() from a user gesture. Missing WebAudio → a silent stub. */
  function create(settings) {
    const s = Object.assign({ muted: false, volume: 70, biteTone: false, cylinders: CYL, engineVoice: "new" }, settings || {});
    s.engineVoice = voiceOf(s.engineVoice);
    let ac = null, n = null, prevGear = null, dip = 0, waveCyl = 0, waveKey = "", prevKmh = 0, stopArmed = false;
    let rpmS = 0, prevGas = 0, cut = 0; const waveCache = {};
    const AC = root.AudioContext || root.webkitAudioContext;

    function build() {
      ac = new AC();
      const noise = noiseBuffer(ac, 2);
      const src = (buf, loop, offset) => { const b = ac.createBufferSource(); b.buffer = buf; b.loop = loop !== false; b.start(0, offset || 0); return b; };
      const gain = (v, to) => { const g = ac.createGain(); g.gain.value = v; if (to) g.connect(to); return g; };
      const filter = (type, f, q, to) => { const b = ac.createBiquadFilter(); b.type = type; b.frequency.value = f; b.Q.value = q || 0.7; if (to) b.connect(to); return b; };
      const osc = (type, f) => { const o = ac.createOscillator(); o.type = type; o.frequency.value = f; o.start(); return o; };
      // Master bus: gentle compressor glues the mix and stops loud layers from clipping.
      const comp = ac.createDynamicsCompressor();
      comp.threshold.value = -18; comp.knee.value = 12; comp.ratio.value = 3.5; comp.attack.value = 0.006; comp.release.value = 0.2;
      comp.connect(ac.destination);
      const master = gain(0, comp);
      // Short dark room: a decaying-noise impulse behind a lowpass gives depth without hiss.
      const verb = ac.createConvolver();
      { const len = Math.floor(ac.sampleRate * 0.3), ib = ac.createBuffer(2, len, ac.sampleRate);
        for (let c = 0; c < 2; c++) { const d = ib.getChannelData(c); for (let i = 0; i < len; i++) d[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / len, 3); }
        verb.buffer = ib; }
      verb.connect(comp);
      master.connect(filter("lowpass", 2500, 0.7, gain(0.12, verb)));
      const curve = (k) => { const c = new Float32Array(2048); for (let i = 0; i < c.length; i++) { const x = i / 1024 - 1; c[i] = Math.tanh(x * k) / Math.tanh(k); } return c; };

      // ---- Engine voice --------------------------------------------------------------------------
      const engine = gain(0, master);
      const rough = gain(1, engine);                       // amplitude roughness (base 1 ± depth)
      const cap2 = filter("lowpass", ENGINE_CAP_HZ, 0.7, rough);
      const cap1 = filter("lowpass", ENGINE_CAP_HZ, 0.7, cap2); // 2 poles: −24 dB/oct above the cap
      const form = [0, 1, 2].map(() => { const f = filter("peaking", 200, 1, null); return f; });
      form[2].connect(cap1); form[1].connect(form[2]); form[0].connect(form[1]);
      // Exhaust pipe: a damped comb (≈ 2.5 m pipe → 14.6 ms round trip; open end reflects inverted).
      const pipe = gain(1, form[0]);
      const pDelay = ac.createDelay(0.05); pDelay.delayTime.value = 0.0146;
      pipe.connect(pDelay); pDelay.connect(filter("lowpass", 900, 0.7, gain(-0.32, pipe)));
      const lp = filter("lowpass", 400, 0.8, pipe);
      const hp = filter("highpass", 25, 0.7, lp); // keeps the 28 Hz idle line, drops sub-audio DC drift
      // Resonant exhaust body: a Q 3 band-pass (80–150 Hz) fed by the same pulses, in parallel with the lowpass.
      const bodyBp = filter("bandpass", 110, 3, null); hp.connect(bodyBp);
      const bodyAm = gain(1, null), bodyG = gain(0, pipe); bodyBp.connect(bodyAm); bodyAm.connect(bodyG);
      const shaper = ac.createWaveShaper(); shaper.curve = curve(1.2); shaper.oversample = "2x"; shaper.connect(hp); // soft tanh: no hard clipping
      const drive = gain(1, shaper);
      const gLoad = gain(0, drive), gCoast = gain(1, drive);
      const oLoad = osc("sine", 7), oCoast = osc("sine", 7);
      oLoad.connect(gLoad); oCoast.connect(gCoast);
      // Cycle-to-cycle timing jitter: smooth noise → detune (cents) of both waves.
      const jitBuf = smoothNoiseBuffer(ac, 3, 0.012);
      const jit = src(jitBuf, true, 0); const jitG = gain(8, null); jit.connect(jitG); jitG.connect(oLoad.detune); jitG.connect(oCoast.detune);
      const rgh = src(jitBuf, true, 1.3); const rghG = gain(0.1, rough.gain); rgh.connect(rghG);
      rgh.connect(gain(0.25, bodyAm.gain)); // the body breathes a little with the same slow noise
      // Combustion rasp: band noise whose level follows the load wave (it only sounds on each firing).
      const rasp = gain(0, null); const raspAm = gain(0, lp); rasp.connect(raspAm.gain);
      oLoad.connect(rasp);
      const raspBp = filter("bandpass", 400, 0.9, raspAm); src(noise, true, 0.1).connect(raspBp);
      // Gentle sub: a sine on the crank line (rpm/60) under 140 Hz, into the pipe and body formants.
      const subO = osc("sine", 14), subG = gain(0, pipe); subO.connect(filter("lowpass", 140, 0.7, subG));
      // Exhaust noise (🔥 rough): band noise gated by each firing, past the main lowpass (the caps still hold it).
      const exh = gain(0, null); const exhAm = gain(0, pipe); exh.connect(exhAm.gain); oLoad.connect(exh);
      src(noise, true, 0.35).connect(filter("bandpass", 900, 0.6, exhAm));
      // Intake hiss (only high load): band noise with its own hard cap.
      const intake = gain(0, master);
      const intakeBp = filter("bandpass", 1200, 0.8, filter("lowpass", 2800, 0.7, intake)); src(noise, true, 0.2).connect(intakeBp);
      // Burble: low noise × the coast wave → soft "blub-blub" off the gas.
      const burble = gain(0, master); const burbleAm = gain(0, filter("lowpass", 260, 0.8, burble));
      const burbleMod = gain(1.6, burbleAm.gain); oCoast.connect(burbleMod);
      src(noise, true, 0.5).connect(filter("lowpass", 420, 0.7, burbleAm));

      // ---- Road and wind -------------------------------------------------------------------------
      const road = gain(0, master);
      const roadLp = filter("lowpass", 400, 0.6, filter("lowpass", 1000, 0.6, road)); const roadCav = filter("peaking", 210, 2, roadLp); roadCav.gain.value = 5;
      src(noise, true, 0.7).connect(roadCav);
      const wind = gain(0, master); const gust = gain(1, wind);
      const windBp = filter("bandpass", 700, 0.6, filter("lowpass", 1500, 0.6, gust)); src(noise, true, 0.9).connect(windBp);
      const gustSrc = src(smoothNoiseBuffer(ac, 6, 0.7), true, 0); gustSrc.connect(gain(0.35, gust.gain));

      // ---- Tyres ---------------------------------------------------------------------------------
      const scrub = gain(0, master); const scrubBp = filter("bandpass", 500, 0.9, scrub); src(noise, true, 1.1).connect(scrubBp);
      const squeal = gain(0, filter("lowpass", 1600, 0.7, master));
      const sqWob = gain(1, squeal); // level wobble (1 ± 0.35): a real slide never holds one level
      const sqBp1 = filter("bandpass", 700, 7, sqWob), sqBp2 = filter("bandpass", 930, 9, gain(0.5, sqWob));
      src(noise, true, 1.0).connect(sqBp1); src(noise, true, 1.4).connect(sqBp2);
      const sqLfo = osc("sine", 6.5); const sqD = gain(25, null); sqLfo.connect(sqD); sqD.connect(sqBp1.detune); sqD.connect(sqBp2.detune);
      const sqGrain = src(jitBuf, true, 2.1); sqGrain.playbackRate.value = 0.5; sqGrain.connect(gain(0.35, sqWob.gain));
      // Reverse whine: a soft triangle under a lowpass.
      const whine = gain(0, master); const whO = osc("triangle", 300); whO.connect(filter("lowpass", 1400, 0.7, whine));

      // ---- Brakes --------------------------------------------------------------------------------
      // Pad/disc hiss: low-mid band noise (never above ~1.2 kHz). Creak: a 38 Hz stick-slip buzz through a narrow 480 Hz band.
      const brake = gain(0, master); const brakeBp = filter("bandpass", 450, 0.8, filter("lowpass", 1200, 0.7, brake));
      src(noise, true, 0.3).connect(brakeBp);
      const creak = gain(0, master); const crO = osc("square", 38); crO.connect(filter("bandpass", 480, 6, creak));
      const crW = src(jitBuf, true, 0.6); crW.playbackRate.value = 0.3; crW.connect(gain(0.5 * 3, crO.detune)); // the creak wanders

      // ---- 🅰️ old engine voice (only heard with engineVoice "old") -------------------------------
      const cEngine = gain(0, master);
      const cBody2 = filter("peaking", 520, 1.4, cEngine); cBody2.gain.value = 5;
      const cBody1 = filter("peaking", 170, 1.1, cBody2); cBody1.gain.value = 8;
      const cSat = ac.createWaveShaper(); cSat.curve = curve(2.4); cSat.oversample = "2x"; cSat.connect(cBody1);
      const cFilt = filter("lowpass", 600, 1.2, cSat);
      const cWob = gain(7, null); osc("sine", 5.3).connect(cWob); osc("sine", 9.1).connect(gain(4, cWob));
      const cOscs = CLASSIC.HARMONICS.map((h) => { const o = osc(h.type, 30); cWob.connect(o.detune); o.connect(gain(h.g * 0.25, cFilt)); return o; });
      const cSub = osc("sine", 30), cSubG = gain(0, master); cSub.connect(cSubG);
      const cIntake = gain(0, master); src(noise, true, 0.25).connect(filter("bandpass", 700, 0.7, cIntake));
      const cFiring = gain(0, cFilt); const cFiringBp = filter("bandpass", 200, 1.5, cFiring); src(noise, true, 0.15).connect(cFiringBp);
      const cBurble = gain(0, master); src(noise, true, 0.55).connect(filter("lowpass", 140, 1, cBurble));

      // ---- Surfaces ------------------------------------------------------------------------------
      // Kerb: 32 Hz triangle + low noise → lowpass → chopper at the stripe rate.
      const rumble = gain(0, master); const chop = gain(0.5, rumble); const rLp = filter("lowpass", 150, 0.8, chop);
      osc("triangle", 32).connect(rLp); src(noise, true, 1.6).connect(gain(0.4, rLp));
      const lfo = osc("square", 8); lfo.connect(gain(0.5, chop.gain));
      // Gravel: grainy crunch = band noise × fast smooth noise, plus a low rumble.
      const gravel = gain(0, master); const grain = gain(0.6, filter("lowpass", 2600, 0.7, gravel));
      src(noise, true, 1.5).connect(filter("bandpass", 900, 0.7, grain));
      const grainMod = src(smoothNoiseBuffer(ac, 2, 0.006), true, 0); grainMod.connect(gain(0.6, grain.gain));
      src(noise, true, 1.8).connect(filter("lowpass", 120, 0.7, gain(0.8, gravel)));

      n = { noise, master, engine, rough, rghG, rgh, jit, jitG, form, lp, drive, gLoad, gCoast, oLoad, oCoast, rasp, raspBp,
        intake, intakeBp, burble, road, roadLp, wind, windBp, scrub, squeal, sqBp1, sqBp2, whine, whO, rumble, lfo, gravel, grainMod,
        brake, brakeBp, creak, subO, subG, exh, bodyBp, bodyG,
        classic: { engine: cEngine, filt: cFilt, oscs: cOscs, sub: cSub, subG: cSubG, intake: cIntake, firing: cFiring, firingBp: cFiringBp, burble: cBurble } };
      setWaves(s.cylinders, s.engineVoice);
    }

    function setWaves(cyl, voice) {
      const c = Math.max(1, Math.min(16, cyl | 0 || CYL));
      const v = VOICE_SET[voice] ? voice : "new", key = c + ":" + v;
      if (!n || key === waveKey) return;
      waveCyl = c; waveKey = key;
      const mk = (kind) => { const w = pulseCycle(c, kind, 0, v); return ac.createPeriodicWave(new Float32Array(w.real), new Float32Array(w.imag), { disableNormalization: true }); };
      if (!waveCache[key]) waveCache[key] = { load: mk("load"), coast: mk("coast") }; // ≤ 4 voices × car: built once each
      n.oLoad.setPeriodicWave(waveCache[key].load); n.oCoast.setPeriodicWave(waveCache[key].coast);
    }

    // One-shot: a noise burst through a filter with a fast envelope.
    function burst(type, freq, q, peak, dur, delay) {
      if (!n) return;
      const t = ac.currentTime + (delay || 0);
      const b = ac.createBufferSource(); b.buffer = n.noise;
      const f = ac.createBiquadFilter(); f.type = type; f.frequency.value = freq; f.Q.value = q;
      const g = ac.createGain(); g.gain.setValueAtTime(0.0001, t);
      g.gain.exponentialRampToValueAtTime(peak, t + 0.008);
      g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
      b.connect(f); f.connect(g); g.connect(n.master);
      b.start(t, Math.random()); b.stop(t + dur + 0.05);
    }
    // One-shot: a falling sine (a thump).
    function thump(f0, f1, peak, dur, delay) {
      if (!n) return;
      const t = ac.currentTime + (delay || 0), o = ac.createOscillator(), g = ac.createGain();
      o.type = "sine"; o.frequency.setValueAtTime(f0, t); o.frequency.exponentialRampToValueAtTime(f1, t + dur);
      g.gain.setValueAtTime(0.0001, t); g.gain.exponentialRampToValueAtTime(peak, t + 0.01); g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
      o.connect(g); g.connect(n.master); o.start(t); o.stop(t + dur + 0.05);
    }

    const api = {
      settings: s,
      get ctx() { return ac; },
      /** Build (once) and resume. Call from a click / key / pad gesture. */
      start() {
        if (!AC) return false;
        try { if (!ac) build(); if (!s.muted && ac.state === "suspended") ac.resume(); return true; } catch (_) { ac = null; n = null; return false; }
      },
      setMuted(m) {
        s.muted = !!m;
        if (!ac) return;
        n.master.gain.setValueAtTime(m ? 0 : masterGain(s.volume, false), ac.currentTime);
        if (m) ac.suspend(); else ac.resume();
      },
      setVolume(v) { s.volume = clamp(+v || 0, 0, 100); },
      /** Cylinder count of the current car (default 4): rebuilds the two cycle waves only if it changed. */
      setCylinders(c) { s.cylinders = c; setWaves(c, s.engineVoice); },
      /** Engine voice id from VOICES ("new" growl default, "deep", "smooth", "rough", "old"); unknown → "new". Everything else stays the same. */
      setVoice(v) { s.engineVoice = voiceOf(v); setWaves(s.cylinders, s.engineVoice); return s.engineVoice; },
      get voice() { return s.engineVoice; },
      /** Apply one frame of telemetry. gripUse = load/grip (sim_grip_use). Parameter ramps only. */
      update(tele, gripUse) {
        if (!ac || !n) return null;
        if (tele.cylinders && tele.cylinders !== waveCyl) setWaves(tele.cylinders, s.engineVoice);
        const dt = clamp(tele.dt || 0.016, 0.001, 0.1);
        // Engine inertia: the sound's rpm slews (no pitch jumps); its rate tells accel from decel.
        const target = tele.running ? rpmOf(tele.rpm) : 0, before = rpmS;
        rpmS = slewRpm(rpmS, target, dt);
        const dRpm = (rpmS - before) / dt;
        const t = ac.currentTime, L = levels(tele, gripUse, s, t, { rpm: rpmS, dRpm, cut });
        // Events (bitmask, see sim_events): one-shots.
        const ev = tele.events | 0, live = !!tele.running, kind = live ? shiftKind(prevGear, tele.gear) : null;
        if (kind) cut = kind === "up" ? 1 : 0.6; // upshift: the load drops while the clutch is in, then comes back
        cut = Math.max(0, cut - dt / 0.28);
        if (live && L.voice !== "old" && liftOff(prevGas, tele.gas, rpmS)) { // overrun: a few soft, uneven blubs
          const pk = vp(L.voice).pops, count = Math.round(2 + 2 * pk);
          for (let i = 0; i < count; i++) burst("lowpass", 230 + Math.random() * 120, 2, 0.07 * pk * (1 - i / (count + 1)), 0.07, 0.06 + i * (0.09 + Math.random() * 0.08));
        }
        if (live && L.popRate > 0 && Math.random() < L.popRate * dt) burst("lowpass", 220 + Math.random() * 140, 2, 0.06 * vp(L.voice).pops, 0.07); // occasional overrun pop
        prevGas = g01(tele.gas);
        if (live && prevGear !== null && tele.gear !== prevGear) {
          let soft = 0.6;
          burst("bandpass", 1150, 3, 0.09 * soft, 0.03);                 // lever leaves the gate
          burst("lowpass", 260, 1.2, 0.35 * soft, 0.12, 0.035);          // driveline takes up: clunk
          thump(110, 55, 0.22 * soft, 0.1, 0.035);
          burst("bandpass", 800, 2, 0.06 * soft, 0.05, 0.06);            // lever seats in the new gate
          dip = 1;
        }
        prevGear = tele.gear;
        if (ev & 16) {
          thump(75, 28, 0.8, 0.5); burst("lowpass", 420, 0.7, 0.55, 0.4); // body hit
          burst("bandpass", 1100, 1.5, 0.28, 0.22, 0.01);                // metal crunch
          burst("bandpass", 1700, 6, 0.05, 0.09, 0.12); burst("bandpass", 2300, 6, 0.04, 0.08, 0.2); // light debris
        }
        // Brakes: the car settles on its springs once after a braked stop.
        const v = Math.abs(tele.kmh || 0);
        if (live && stopClunk(stopArmed, prevKmh, v, tele.brake)) { thump(62, 36, 0.16, 0.2); burst("lowpass", 180, 1, 0.12, 0.16, 0.02); stopArmed = false; }
        if (v > 5) stopArmed = true;
        prevKmh = v;
        dip = Math.max(0, dip - (tele.dt || 0.016) * 8);
        const k = 0.03, on = L.engine > 0;
        n.master.gain.setTargetAtTime(L.master, t, 0.05);
        // rpmS is already slewed in JS: a short ramp just joins the frames smoothly.
        n.oLoad.frequency.setTargetAtTime(Math.max(L.cycle, 1), t, 0.012);
        n.oCoast.frequency.setTargetAtTime(Math.max(L.cycle, 1), t, 0.012);
        n.subO.frequency.setTargetAtTime(Math.max(L.crank, 1), t, 0.012);
        n.subG.gain.setTargetAtTime(L.sub * MIX.sub, t, 0.06);
        n.exh.gain.setTargetAtTime(L.exhaust * MIX.exhaust, t, 0.06);
        n.gLoad.gain.setTargetAtTime(L.load, t, 0.06);
        n.gCoast.gain.setTargetAtTime(1 - L.load, t, 0.06);
        n.drive.gain.setTargetAtTime(L.drive, t, 0.06);
        n.lp.frequency.setTargetAtTime(L.filter, t, 0.05);
        n.bodyBp.frequency.setTargetAtTime(L.bodyHz, t, 0.08);
        n.bodyG.gain.setTargetAtTime(L.body * MIX.body, t, 0.06);
        L.formants.forEach((f, i) => { const b = n.form[i]; b.frequency.setTargetAtTime(f.f, t, 0.08); b.Q.setTargetAtTime(f.q, t, 0.08); b.gain.setTargetAtTime(f.db, t, 0.08); });
        const pr = clamp(L.cycle / 25, 0.4, 3); // texture speeds up with the engine
        n.jit.playbackRate.setTargetAtTime(pr, t, 0.1); n.rgh.playbackRate.setTargetAtTime(pr, t, 0.1);
        n.jitG.gain.setTargetAtTime(L.jitter, t, 0.1);
        n.rghG.gain.setTargetAtTime(L.rough, t, 0.1);
        n.rasp.gain.setTargetAtTime(L.rasp * MIX.rasp, t, 0.05);
        n.raspBp.frequency.setTargetAtTime(L.raspHz, t, 0.05);
        // Limiter cuts are 14 Hz: a fast time constant makes them audible as bounce. Engine off: 0.12 s die-away.
        n.engine.gain.setTargetAtTime(L.engine * MIX.engine * (1 - 0.3 * dip), t, (tele.rpm || 0) >= REDLINE ? 0.008 : on ? 0.05 : 0.12);
        n.intake.gain.setTargetAtTime(L.intake * MIX.intake, t, 0.08);
        n.intakeBp.frequency.setTargetAtTime(L.intakeHz, t, 0.1);
        n.burble.gain.setTargetAtTime(L.burble * MIX.burble, t, 0.08);
        n.road.gain.setTargetAtTime(L.road * MIX.road, t, 0.15);
        n.roadLp.frequency.setTargetAtTime(L.roadHz, t, 0.2);
        n.wind.gain.setTargetAtTime(L.wind * MIX.wind, t, 0.2);
        n.windBp.frequency.setTargetAtTime(L.windHz, t, 0.2);
        n.scrub.gain.setTargetAtTime(L.scrub * MIX.scrub, t, 0.08);
        n.squeal.gain.setTargetAtTime(L.squeal * MIX.squeal, t, 0.08);
        n.sqBp1.frequency.setTargetAtTime(L.squealHz, t, 0.1);
        n.sqBp2.frequency.setTargetAtTime(L.squealHz * 1.33, t, 0.1);
        n.whine.gain.setTargetAtTime(L.whine * MIX.whine, t, 0.1);
        n.whO.frequency.setTargetAtTime(L.whineHz, t, 0.05);
        n.rumble.gain.setTargetAtTime(L.rumble * MIX.rumble, t, 0.03);
        n.lfo.frequency.setTargetAtTime(L.rumbleHz, t, 0.05);
        n.gravel.gain.setTargetAtTime(L.gravel * MIX.gravel, t, 0.05);
        n.grainMod.playbackRate.setTargetAtTime(clamp(Math.abs(tele.kmh || 0) / 40, 0.3, 2.5), t, 0.1);
        n.brake.gain.setTargetAtTime(L.brake * MIX.brake, t, 0.06);
        n.brakeBp.frequency.setTargetAtTime(L.brakeHz, t, 0.1);
        n.creak.gain.setTargetAtTime(L.creak * MIX.creak, t, 0.05);
        // 🅰️ old engine voice: silent unless engineVoice is "old".
        const c = n.classic, C = L.classic;
        C.freqs.forEach((f, i) => c.oscs[i].frequency.setTargetAtTime(f, t, k));
        c.filt.frequency.setTargetAtTime(C.filter, t, 0.05);
        c.sub.frequency.setTargetAtTime(clamp(firingHz(tele.rpm) * 0.5, 14, 90), t, k);
        c.subG.gain.setTargetAtTime(C.engine > 0 ? 0.30 * C.engine * (0.6 + 0.4 * g01(tele.gas)) : 0, t, 0.05);
        c.intake.gain.setTargetAtTime(C.engine > 0 ? g01(tele.gas) * clamp((tele.rpm || 0) / 6000, 0, 1) * 0.10 : 0, t, 0.06);
        c.firingBp.frequency.setTargetAtTime(clamp(firingHz(tele.rpm) * 3, 60, 4000), t, k);
        c.engine.gain.setTargetAtTime(C.engine * CLASSIC.MIX.engine * (1 - 0.3 * dip), t, (tele.rpm || 0) >= REDLINE ? 0.008 : 0.05);
        c.firing.gain.setTargetAtTime(C.firing * CLASSIC.MIX.firing, t, 0.05);
        c.burble.gain.setTargetAtTime(C.burble * CLASSIC.MIX.burble, t, 0.04);
        return L;
      },
    };
    return api;
  }

  const DriveAudio = {
    bodyHz, bodyGain, overrunPopRate,
    VOICES, VOICE_SET, engineSpectrum, engineSignature, aWeight, biquadH, slewRpm, revBias, timbreLoad, shiftKind, liftOff, subGain, exhaustNoise,
    REDLINE, IDLE, SQUEAL_AT, idleness, SCRUB_AT, CYL, ENGINE_CAP_HZ, WAVES, MIX,
    firingHz, cycleHz, pulseCycle, engineFilter, engineFormants, engineDrive, loadMix, roughness, jitterCents,
    engineGain, firingNoise, raspHz, intakeGain, intakeHz, burbleGain, limiter,
    scrubGain, squealGain, squealFreq, roadGain, roadHz, windGain, windHz, whineGain, whineHz,
    rumbleGain, rumbleRate, gravelGain, masterGain, levels, create,
    brakeHissGain, brakeHissHz, brakeCreakGain, tyreUse, stopClunk, CLASSIC,
  };
  if (typeof module !== "undefined" && module.exports) module.exports = DriveAudio;
  else root.DriveAudio = DriveAudio;
})(typeof window !== "undefined" ? window : this);
