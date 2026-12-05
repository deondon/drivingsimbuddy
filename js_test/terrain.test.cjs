// 🌱 The 3D ground never shows through the road or kerbs, on every track, and stays close under them.
// Builds each track's road and ground the way render3d.js does (sim_world + sim_road_w + terrain) and
// checks the exact ground mesh height (triangles a,c,b / b,c,d) under points across the road + kerbs.
const fs = require("fs");
const path = require("path");
const W = require(path.join(__dirname, "../web/world3d.js"));
const WASM = path.join(__dirname, "../dist/sim-arcade.wasm");
let fails = 0;
const t = (name, ok, info = "") => { console.log(`${ok ? "ok  " : "FAIL"} ${name}${info ? " · " + info : ""}`); if (!ok) fails++; };
(async () => {
  const { instance } = await WebAssembly.instantiate(fs.readFileSync(WASM), {});
  const ex = instance.exports, sim = ex.sim_new(64, 36);
  const tracks = [["classic lap", 255], ...Array.from({ length: ex.sim_real_count() }, (_, i) => ["real track " + i, i])];
  for (const [name, idx] of tracks) {
    ex.sim_set_real(sim, idx);
    const n = ex.sim_world_len(sim), p = ex.sim_alloc_f32(n * W.STRIDE);
    ex.sim_world(sim, p);
    const w = W.parseWorld(new Float32Array(ex.memory.buffer, p, n * W.STRIDE).slice(), n);
    let rw = null;
    if (ex.sim_road_w) { const q = ex.sim_alloc_f32(n * 2); ex.sim_road_w(sim, q); rw = new Float32Array(ex.memory.buffer, q, n * 2).slice(); }
    W.setRoadW(w, rw, 6.1);
    const g = W.terrain(w, { clear: w.hwMax + 8 });
    const hAt = (x, z) => {
      const fi = (x - g.x0) / g.cell, fj = (z - g.z0) / g.cell, i = Math.floor(fi), j = Math.floor(fj), u = fi - i, v = fj - j;
      const H = (a, b) => g.h[Math.min(g.nz - 1, Math.max(0, b)) * g.nx + Math.min(g.nx - 1, Math.max(0, a))];
      const ha = H(i, j), hb = H(i + 1, j), hc = H(i, j + 1), hd = H(i + 1, j + 1);
      return u + v <= 1 ? ha + (hb - ha) * u + (hc - ha) * v : hd + (hc - hd) * (1 - u) + (hb - hd) * (1 - v);
    };
    let worst = -Infinity, gaps = [];
    for (let s = 0; s < w.length; s += 1) {
      const hw = w.hw[Math.floor((s / w.length) * n) % n] + 1.3;
      for (let o = -hw; o <= hw + 1e-6; o += 0.5) {
        const pt = W.at(w, s, o), above = hAt(pt.x, pt.z) - pt.y;
        if (above > worst) worst = above;
        if (Math.abs(o) > hw - 0.26) gaps.push(-above);
      }
    }
    gaps.sort((a, b) => a - b);
    const med = gaps[gaps.length >> 1];
    t(`${name}: ground under the road and kerbs everywhere`, worst <= -0.1, `closest ${(-worst).toFixed(2)} m below`);
    t(`${name}: ground stays close under the road edge`, med < 0.8, `median gap ${med.toFixed(2)} m`);
  }
  console.log(fails ? `terrain: ${fails} failed` : "terrain: all passed");
  process.exit(fails ? 1 : 0);
})();
