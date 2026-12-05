// 🎨 World3D (ADR-0017): pure maths for the 3D view, no three.js and no DOM, so Node can test it.
// Reads the sim's `sim_world` buffer (12 floats per segment: x, y, z in metres, heading, then 4 props
// as offset + code) and answers "where is this point of the road, and which way does it face".
(function () {
  "use strict";
  const STRIDE = 12;
  const POSE_LEN = 22;
  const TRAFFIC_STRIDE = 5;

  // Prop codes from sim/src/world3d.rs `prop_code`.
  function propKind(code) {
    code = Math.round(code);
    if (code <= 0) return null;
    if (code === 1) return { kind: "pine", n: 0 };
    if (code === 2) return { kind: "post", n: 0 };
    if (code === 3) return { kind: "palm", n: 0 };
    if (code === 4) return { kind: "lamp", n: 0 };
    if (code === 5) return { kind: "billboard", n: 0 };
    if (code >= 2000) return { kind: "sector", n: code - 2000 };
    if (code >= 1000) return { kind: "landmark", n: code - 1000 };
    if (code >= 100) return { kind: "turn", n: code - 100 };
    if (code >= 10) return { kind: "board", n: code - 10 };
    return null;
  }

  // World from a flat buffer of `n` segments. Directions come from the neighbouring points (the
  // loop-closing correction bends the integrated heading slightly), so the road has no kinks.
  function parseWorld(buf, n) {
    const px = new Float32Array(n), py = new Float32Array(n), pz = new Float32Array(n);
    const fx = new Float32Array(n), fz = new Float32Array(n), dist = new Float32Array(n + 1);
    const props = [];
    for (let i = 0; i < n; i++) {
      const o = i * STRIDE;
      px[i] = buf[o]; py[i] = buf[o + 1]; pz[i] = buf[o + 2];
      for (let k = 0; k < 4; k++) {
        const off = buf[o + 4 + k * 2], code = buf[o + 5 + k * 2];
        const pk = off !== 0 ? propKind(code) : null;
        if (pk) props.push({ i, off, kind: pk.kind, n: pk.n, slot: k });
      }
    }
    for (let i = 0; i < n; i++) {
      const a = (i - 1 + n) % n, b = (i + 1) % n;
      let dx = px[b] - px[a], dz = pz[b] - pz[a];
      const l = Math.hypot(dx, dz) || 1;
      fx[i] = dx / l; fz[i] = dz / l;
    }
    for (let i = 0; i < n; i++) {
      const b = (i + 1) % n;
      dist[i + 1] = dist[i] + Math.hypot(px[b] - px[i], py[b] - py[i], pz[b] - pz[i]);
    }
    return { n, px, py, pz, fx, fz, dist, props, length: dist[n] };
  }

  // A point on the road: `s` = position in segments (float, wraps), `x` = lateral offset in metres
  // (+ = right of the centre line when driving forwards). Returns position, forward and right
  // vectors (y up), and the yaw for three.js objects whose nose points at −z (rotation.y = yaw).
  function at(w, s, x) {
    const n = w.n;
    s = ((s % n) + n) % n;
    const i = Math.floor(s), j = (i + 1) % n, t = s - i;
    let fx = w.fx[i] + (w.fx[j] - w.fx[i]) * t, fz = w.fz[i] + (w.fz[j] - w.fz[i]) * t;
    const l = Math.hypot(fx, fz) || 1;
    fx /= l; fz /= l;
    const rx = -fz, rz = fx; // right of forward, seen from above with y up
    const cx = w.px[i] + (w.px[j] - w.px[i]) * t, cz = w.pz[i] + (w.pz[j] - w.pz[i]) * t;
    const y = w.py[i] + (w.py[j] - w.py[i]) * t;
    return { x: cx + rx * x, y, z: cz + rz * x, fx, fz, rx, rz, yaw: Math.atan2(-fx, -fz), dist: w.dist[i] + (w.dist[i + 1] - w.dist[i]) * t };
  }

  // 📏 Road width (ADR-0040) from `sim_road_w` (2 floats per segment: half-width m, kerb bits)
  // onto the world: w.hw (m) and w.kerb. Without the export every segment gets `fallback`.
  const KERB_L = 1, KERB_R = 2, KERB_KNOWN = 128;
  function setRoadW(w, buf, fallback) {
    w.hw = new Float32Array(w.n); w.kerb = new Uint8Array(w.n);
    for (let i = 0; i < w.n; i++) {
      const h = buf ? buf[i * 2] : 0;
      w.hw[i] = h > 0.5 && h < 20 ? h : fallback;
      w.kerb[i] = buf ? buf[i * 2 + 1] & 255 : 0;
    }
    w.hwMax = w.hw.reduce((a, b) => Math.max(a, b), 0);
    return w;
  }
  // Half-width (m) at `s` (float segments), interpolated; `fallback` if the world has none.
  function hwAt(w, s, fallback) {
    if (!w || !w.hw) return fallback;
    const n = w.n; s = ((s % n) + n) % n;
    const i = Math.floor(s), j = (i + 1) % n, t = s - i;
    return w.hw[i] + (w.hw[j] - w.hw[i]) * t;
  }
  // Kerb on side -1 (left) / +1 (right) of segment i: always on the old fixed-width lap (no
  // KERB_KNOWN), else only where the track has one.
  function kerbAt(w, i, side) {
    const k = w && w.kerb ? w.kerb[i] : 0;
    return !(k & KERB_KNOWN) || !!(k & (side < 0 ? KERB_L : KERB_R));
  }

  // Grade (rise per metre) at `s`, for pitching the car on hills.
  function grade(w, s) {
    const n = w.n;
    s = ((s % n) + n) % n;
    const i = Math.floor(s), j = (i + 1) % n;
    const d = Math.hypot(w.px[j] - w.px[i], w.pz[j] - w.pz[i]) || 1;
    return (w.py[j] - w.py[i]) / d;
  }

  // Ground under and around the road: a height grid (row-major, nx × nz, `cell` metres) whose height
  // follows the nearest road point and stays `under` metres below the road within `clear` metres of
  // the centre line, so the road always shows and nearby sections at other heights never cover it.
  function terrain(w, opts = {}) {
    const pad = opts.pad || 260, under = opts.under || 0.2, clear = opts.clear || 14, maxVerts = opts.maxVerts || 90000;
    let x0 = Infinity, x1 = -Infinity, z0 = Infinity, z1 = -Infinity, ySum = 0;
    for (let i = 0; i < w.n; i++) { x0 = Math.min(x0, w.px[i]); x1 = Math.max(x1, w.px[i]); z0 = Math.min(z0, w.pz[i]); z1 = Math.max(z1, w.pz[i]); ySum += w.py[i]; }
    x0 -= pad; x1 += pad; z0 -= pad; z1 += pad;
    let cell = opts.cell || 5;
    while (((x1 - x0) / cell + 1) * ((z1 - z0) / cell + 1) > maxVerts) cell *= 1.25;
    const nx = Math.ceil((x1 - x0) / cell) + 1, nz = Math.ceil((z1 - z0) / cell) + 1;
    const mean = ySum / Math.max(1, w.n);
    // Road samples every ~3 m, bucketed on a 40 m grid.
    const B = 40, buckets = new Map(), key = (bx, bz) => bx * 73856093 ^ bz * 19349663;
    const step = Math.max(1, Math.round(3 / Math.max(0.1, w.length / w.n)));
    for (let i = 0; i < w.n; i += step) {
      const k = key(Math.floor(w.px[i] / B), Math.floor(w.pz[i] / B));
      if (!buckets.has(k)) buckets.set(k, []);
      buckets.get(k).push(i);
    }
    const h = new Float32Array(nx * nz), d = new Float32Array(nx * nz), ny = new Float32Array(nx * nz), lo = new Float32Array(nx * nz).fill(Infinity);
    // A vertex's triangles cover ground up to one cell diagonal (cell·√2) away. The road is flat
    // across and linear between samples, so clamp each vertex under the LOWEST road sample whose strip
    // (± half-width + kerb across, ± half the sample gap along) its triangles reach. The nearest sample
    // alone is not enough: on a hill it can sit higher than the road a triangle covers, and the grass
    // shows through. Measuring to the strip (not the centre line) keeps the ground close to the road.
    const diag = cell * Math.SQRT2 + 0.25, gap = (w.length / w.n) * step * 0.5 + 0.25;
    const reach = (w.hwMax || 6.1) + 1.3 + diag + gap, rings = Math.ceil(reach / B);
    const hwOf = (p) => (w.hw ? w.hw[p] : 6.1) + 1.3;
    for (let j = 0; j < nz; j++) for (let i = 0; i < nx; i++) {
      const x = x0 + i * cell, z = z0 + j * cell, bx = Math.floor(x / B), bz = Math.floor(z / B);
      let best = Infinity, by = mean;
      for (let r = 0; r <= 3 && best > r * B; r++) for (let a = -r; a <= r; a++) for (let b = -r; b <= r; b++) {
        if (Math.max(Math.abs(a), Math.abs(b)) !== r) continue;
        const list = buckets.get(key(bx + a, bz + b));
        if (list) for (const p of list) { const dd = (w.px[p] - x) ** 2 + (w.pz[p] - z) ** 2; if (dd < best) { best = dd; by = w.py[p]; } }
      }
      const k = j * nx + i;
      for (let a = -rings; a <= rings; a++) for (let b = -rings; b <= rings; b++) {
        const list = buckets.get(key(bx + a, bz + b));
        if (list) for (const p of list) {
          if (w.py[p] >= lo[k]) continue;
          const dx = x - w.px[p], dz = z - w.pz[p], al = Math.abs(dx * w.fx[p] + dz * w.fz[p]), ac = Math.abs(dz * w.fx[p] - dx * w.fz[p]);
          if (Math.hypot(Math.max(0, al - gap), Math.max(0, ac - hwOf(p))) <= diag) lo[k] = w.py[p];
        }
      }
      best = Math.sqrt(best);
      d[k] = best; ny[k] = by;
      // Far from any road the ground eases to the lap's mean height.
      const far = Math.min(1, Math.max(0, (best - 60) / 200));
      h[k] = by + (mean - by) * far;
    }
    for (let pass = 0; pass < 3; pass++) {
      const src = h.slice();
      for (let j = 1; j < nz - 1; j++) for (let i = 1; i < nx - 1; i++) {
        const k = j * nx + i;
        h[k] = (src[k] * 4 + src[k - 1] + src[k + 1] + src[k - nx] + src[k + nx]) / 8;
      }
    }
    for (let k = 0; k < h.length; k++) {
      if (d[k] >= clear) h[k] -= Math.min(1.2, (d[k] - clear) * 0.03); // gentle verge falling away from the track
      else h[k] = Math.min(h[k], ny[k] - under);
      if (lo[k] < Infinity) h[k] = Math.min(h[k], lo[k] - under); // never above any road it can reach
    }
    return { x0, z0, nx, nz, cell, h, mean };
  }

  // 🚗 Car body as lofted cross-sections (rounded superellipses along the length), like a clay model:
  // smooth shoulders, a rounded nose and tail, and wheel arches cut by lifting the body's lower edge
  // over each wheel. Nose at −z, ground at y = 0. Returns flat arrays for three.js BufferGeometry.
  const CAR_STYLES = [ // sedan, retro, sport, classic, hatch
    { L: 4.55, W: 1.78, belt: 0.93, roof: 1.43, c0: 0.31, c1: 0.76, nose: 0.66, tail: 0.86, rakeF: 0.13, rakeR: 0.12, wf: 0.175, wr: 0.79 },
    { L: 4.20, W: 1.72, belt: 0.95, roof: 1.48, c0: 0.30, c1: 0.80, nose: 0.74, tail: 0.88, rakeF: 0.09, rakeR: 0.07, wf: 0.17, wr: 0.80 },
    { L: 4.45, W: 1.86, belt: 0.80, roof: 1.20, c0: 0.36, c1: 0.74, nose: 0.55, tail: 0.80, rakeF: 0.17, rakeR: 0.16, wf: 0.18, wr: 0.79 },
    { L: 4.40, W: 1.76, belt: 0.88, roof: 1.36, c0: 0.33, c1: 0.76, nose: 0.62, tail: 0.84, rakeF: 0.13, rakeR: 0.11, wf: 0.175, wr: 0.80 },
    { L: 4.05, W: 1.76, belt: 0.92, roof: 1.47, c0: 0.30, c1: 0.93, nose: 0.66, tail: 0.98, rakeF: 0.13, rakeR: 0.04, wf: 0.18, wr: 0.81 },
  ];
  const WHEEL_R = 0.33;
  const smooth = (a, b, x) => { const t = Math.max(0, Math.min(1, (x - a) / (b - a))); return t * t * (3 - 2 * t); };
  const spow = (v, e) => Math.sign(v) * Math.pow(Math.abs(v), e);

  function loft(S, R, sectionAt) {
    const pos = new Float32Array(S * R * 3), idx = [];
    for (let k = 0; k < S; k++) {
      const sec = sectionAt(k / (S - 1));
      for (let j = 0; j < R; j++) {
        const th = (j / R) * Math.PI * 2, c = Math.cos(th), sn = Math.sin(th);
        const yy = sec.mid + sec.hh * spow(sn, 2 / sec.n);
        const taper = sec.tumble ? 1 - sec.tumble * Math.max(0, (yy - sec.mid) / Math.max(1e-6, sec.hh)) : 1;
        const o = (k * R + j) * 3;
        pos[o] = sec.hw * taper * spow(c, 2 / sec.n); pos[o + 1] = yy; pos[o + 2] = sec.z;
      }
    }
    for (let k = 0; k < S - 1; k++) for (let j = 0; j < R; j++) {
      const a = k * R + j, b = k * R + ((j + 1) % R), c = a + R, d = b + R;
      idx.push(a, b, c, b, d, c); // outward: ring runs +x → +y, stations run +z
    }
    return { pos, idx };
  }

  // 👀 How a car from the 🚘 Garage looks: known cars by name (real proportions, approximate public
  // figures), otherwise from the spec's body style / tags / mass. Wheel and rim size come from the spec.
  const KNOWN_CARS = [
    // 2002 Toyota Corolla (E120 saloon): 4.53 × 1.70 × 1.47 m, wheelbase 2.60 m.
    { re: /corolla/i, label: "Toyota Corolla E120 saloon", L: 4.53, W: 1.70, roof: 1.47, wb: 2.60, fo: 0.88, belt: 0.93, nose: 0.68, tail: 0.88, c0: 0.31, c1: 0.76, rakeF: 0.14, rakeR: 0.11, lights: "swept", grille: "strip", chrome: false, wing: false },
    // 1995 Mitsuoka Viewt (Nissan March K11 base, Jaguar Mk2 styling): ≈ 4.07 × 1.59 × 1.45 m, wheelbase 2.36 m.
    { re: /viewt|mitsuoka/i, label: "Mitsuoka Viewt retro saloon", L: 4.07, W: 1.59, roof: 1.45, wb: 2.36, fo: 0.72, belt: 0.86, nose: 0.74, tail: 0.78, c0: 0.33, c1: 0.72, rakeF: 0.12, rakeR: 0.16, lights: "round2", grille: "oval", chrome: true, wing: false },
    // Qlourie Astral R (a fictional compact rally hatch).
    { re: /astral|qlourie/i, label: "Astral R rally hatch", L: 4.08, W: 1.82, roof: 1.42, wb: 2.56, fo: 0.80, belt: 0.90, nose: 0.64, tail: 0.98, c0: 0.30, c1: 0.93, rakeF: 0.14, rakeR: 0.04, lights: "slim", grille: "mesh", chrome: false, wing: true },
    { re: /classic trainer|^classic/i, label: "Classic trainer coupé", L: 4.40, W: 1.76, roof: 1.36, wb: 2.55, fo: 0.88, belt: 0.88, nose: 0.62, tail: 0.84, c0: 0.33, c1: 0.76, rakeF: 0.13, rakeR: 0.11, lights: "swept", grille: "mesh", chrome: false, wing: false },
  ];
  const BODY_FAMILIES = {
    sedan: { belt: 0.93, roofK: 1.0, nose: 0.66, tail: 0.86, c0: 0.31, c1: 0.76, rakeF: 0.14, rakeR: 0.11, lights: "swept", grille: "strip" },
    hatch: { belt: 0.92, roofK: 1.0, nose: 0.66, tail: 0.98, c0: 0.30, c1: 0.93, rakeF: 0.14, rakeR: 0.04, lights: "swept", grille: "mesh" },
    wagon: { belt: 0.92, roofK: 1.0, nose: 0.66, tail: 0.96, c0: 0.30, c1: 0.96, rakeF: 0.14, rakeR: 0.03, lights: "swept", grille: "strip" },
    coupe: { belt: 0.82, roofK: 0.86, nose: 0.56, tail: 0.80, c0: 0.36, c1: 0.74, rakeF: 0.17, rakeR: 0.16, lights: "slim", grille: "mesh" },
  };
  function carLook(info) {
    info = info || {};
    const name = String(info.name || ""), body = info.body || {};
    const words = [name, body.bodyStyle, body.cls, ...(Array.isArray(body.tags) ? body.tags : [])].join(" ");
    const wheelR = Math.max(0.24, Math.min(0.45, +info.wheelR || 0.31));
    const known = KNOWN_CARS.find((k) => k.re.test(name));
    let s;
    if (known) s = { ...known };
    else {
      const fam = /hatch/i.test(words) ? "hatch" : /wagon|estate|touring/i.test(words) ? "wagon" : /coup|sport|gt|race|rally|track/i.test(words) ? "coupe" : "sedan";
      const f = BODY_FAMILIES[fam], m = Math.max(600, Math.min(2200, +info.mass || 1200));
      const L = Math.max(3.5, Math.min(5.0, 3.55 + (m - 700) * 0.0009 + (fam === "hatch" ? -0.25 : 0)));
      s = { label: fam, L, W: Math.max(1.55, Math.min(1.95, 1.55 + (m - 700) * 0.00022)), roof: 1.45 * f.roofK, wb: L * 0.59, fo: L * 0.2, ...f, chrome: false, wing: /rally|wing/i.test(words) };
    }
    s.wheelR = wheelR;
    s.rimR = Math.max(0.12, Math.min(wheelR - 0.06, +body.rimR || wheelR * 0.6));
    s.tyreW = Math.max(0.14, Math.min(0.34, +body.tyreW || 0.2));
    s.wf = s.fo / s.L; s.wr = (s.fo + s.wb) / s.L;
    s.key = [s.label, s.L, s.W, s.wheelR, s.rimR].join("|");
    return s;
  }

  function carLoft(styleIx, opts = {}) {
    const s = typeof styleIx === "object" && styleIx ? styleIx : CAR_STYLES[styleIx] || CAR_STYLES[3];
    const WR = s.wheelR || WHEEL_R;
    const S = opts.stations || 56, R = opts.ring || 32;
    const L = s.L, W = s.W, zAt = (t) => -L / 2 + t * L;
    const ends = (t) => Math.pow(Math.max(0, 1 - Math.pow(Math.abs(2 * t - 1), 9)), 0.22);
    const wheels = [s.wf, s.wr];
    const body = loft(S, R, (t) => {
      const e = ends(t);
      let top = t < s.c0 ? s.nose + (s.belt - s.nose) * smooth(0, s.c0, t) : t > s.c1 ? s.belt + (s.tail - s.belt) * smooth(s.c1, 1, t) : s.belt;
      let bottom = 0.2 + 0.12 * (1 - e);
      for (const tw of wheels) { // arch: the lower edge follows a circle a little larger than the tyre
        const d = Math.abs(t - tw) * L, R2 = WR + 0.09;
        if (d < R2) bottom = Math.max(bottom, WR + Math.sqrt(R2 * R2 - d * d) - 0.02);
      }
      top = Math.max(top, bottom + 0.12);
      const mid = (top + bottom) / 2, hh = ((top - bottom) / 2) * (0.35 + 0.65 * e);
      return { z: zAt(t), mid, hh, hw: Math.max(0.03, (W / 2) * e), n: 5, tumble: 0.06 };
    });
    const gT = (t) => s.c0 + t * (s.c1 - s.c0);
    const roofAt = (u) => s.belt + (s.roof - s.belt) * smooth(0, s.rakeF / (s.c1 - s.c0), u) * (1 - smooth(1 - s.rakeR / (s.c1 - s.c0), 1, u));
    const glass = loft(Math.round(S * 0.6), R, (u) => {
      const top = Math.max(roofAt(u), s.belt + 0.03), bottom = s.belt - 0.03;
      return { z: zAt(gT(u)), mid: (top + bottom) / 2, hh: (top - bottom) / 2, hw: (W / 2) * 0.9, n: 6, tumble: 0.2 };
    });
    const r0 = s.rakeF / (s.c1 - s.c0) + 0.02, r1 = 1 - s.rakeR / (s.c1 - s.c0) - 0.02;
    const roof = loft(Math.round(S * 0.4), R, (u) => {
      const uu = r0 + u * (r1 - r0);
      return { z: zAt(gT(uu)), mid: s.roof - 0.015, hh: 0.035, hw: (W / 2) * 0.9 * 0.8 + 0.02, n: 8, tumble: 0 };
    });
    return {
      style: s, body, glass, roof,
      wheels: [{ z: zAt(s.wf), front: true }, { z: zAt(s.wr), front: false }].map((w) => ({ ...w, x: W / 2 - (s.tyreW || 0.2) / 2 - 0.03, y: WR, r: WR })),
      head: { z: zAt(0.018), y: s.nose - 0.1, x: W * 0.3 },
      tail: { z: zAt(0.985), y: s.tail - 0.1, x: W * 0.32 },
      chmsl: { z: zAt(s.c1) - 0.06, y: (s.roof || 1.4) - 0.06 },
    };
  }

  // Signed volume of a closed-ish mesh: > 0 when the faces point outwards.
  function meshVolume(pos, idx) {
    let v = 0;
    for (let i = 0; i < idx.length; i += 3) {
      const a = idx[i] * 3, b = idx[i + 1] * 3, c = idx[i + 2] * 3;
      v += pos[a] * (pos[b + 1] * pos[c + 2] - pos[b + 2] * pos[c + 1]) - pos[a + 1] * (pos[b] * pos[c + 2] - pos[b + 2] * pos[c]) + pos[a + 2] * (pos[b] * pos[c + 1] - pos[b + 1] * pos[c]);
    }
    return v / 6;
  }


  // Cheap fingerprint of a world buffer: rebuild the scene only when the road really changed.
  function fingerprint(buf, n) {
    let h = n | 0;
    const step = Math.max(1, Math.floor((n * STRIDE) / 512));
    for (let k = 0; k < n * STRIDE; k += step) h = (Math.imul(h, 31) + Math.round(buf[k] * 100)) | 0;
    return h;
  }

  // Look of each weather / time preset (env::ENV_*: 0 sunset, 1 night, 2 rain, 3 fog).
  const ENVS = [
    { name: "sunset", top: "#24306a", mid: "#c9714a", horizon: "#ffb36b", ground: "#26301d", sun: [0.35, 0.22, -1], sunColor: "#ffd2a6", sunI: 3.0, hemiSky: "#b9c6e0", hemiGround: "#2e2a22", hemiI: 0.8, fog: "#b98a78", fogNear: 180, fogFar: 1100, exposure: 1.0, wet: false, night: false, bloom: 0.35 },
    { name: "night", top: "#03050c", mid: "#0b1230", horizon: "#1d2750", ground: "#07090c", sun: [-0.3, 0.6, -0.6], sunColor: "#9db4ff", sunI: 0.35, hemiSky: "#2a3a70", hemiGround: "#05060a", hemiI: 0.35, fog: "#0b1024", fogNear: 60, fogFar: 600, exposure: 1.25, wet: false, night: true, bloom: 0.4 },
    { name: "rain", top: "#3c434d", mid: "#69717c", horizon: "#8b939c", ground: "#262b26", sun: [0.2, 0.7, -0.4], sunColor: "#c9d3dd", sunI: 1.1, hemiSky: "#a9b2bd", hemiGround: "#2a2e2a", hemiI: 1.0, fog: "#7c848d", fogNear: 40, fogFar: 380, exposure: 1.05, wet: true, night: false, bloom: 0.25 },
    { name: "fog", top: "#8d949b", mid: "#b5babf", horizon: "#cfd3d6", ground: "#4b5248", sun: [0.1, 0.8, -0.3], sunColor: "#eef2f5", sunI: 1.0, hemiSky: "#dfe3e6", hemiGround: "#4b5248", hemiI: 1.1, fog: "#c3c8cc", fogNear: 10, fogFar: 170, exposure: 1.0, wet: false, night: false, bloom: 0.2 },
  ];
  const env = (i) => ENVS[Math.max(0, Math.min(ENVS.length - 1, i | 0))];

  // Camera presets (ADR-0012), in metres: behind, up, look-ahead, field of view.
  const CAMS = [
    { behind: 6.2, up: 2.2, ahead: 9, lookUp: 1.0, fov: 58 },
    { behind: 4.3, up: 1.55, ahead: 8, lookUp: 0.9, fov: 62 },
    { behind: 0.15, up: 1.12, ahead: 22, lookUp: 1.0, fov: 68, cockpit: true },
  ];
  const cam = (i) => CAMS[Math.max(0, Math.min(CAMS.length - 1, i | 0))];

  // Small deterministic hash 0..1 (prop size and colour variation stays the same every lap).
  const hash = (i) => { let x = Math.imul(i ^ 0x9e3779b9, 0x85ebca6b); x ^= x >>> 13; x = Math.imul(x, 0xc2b2ae35); x ^= x >>> 16; return (x >>> 0) / 4294967296; };

  const api = { STRIDE, POSE_LEN, TRAFFIC_STRIDE, propKind, parseWorld, setRoadW, hwAt, kerbAt, at, grade, terrain, carLoft, carLook, KNOWN_CARS, meshVolume, CAR_STYLES, WHEEL_R, fingerprint, env, ENVS, cam, CAMS, hash };
  if (typeof module !== "undefined") module.exports = api;
  if (typeof window !== "undefined") window.World3D = api;
})();
