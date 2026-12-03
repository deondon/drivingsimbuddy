// Unit checks for server/web/static/tracks.js (🏁 real tracks, ADR-0016). Run: node js_test/tracks.test.cjs
// Also loads the built sim.wasm (after build.sh copies it) to check the list matches the Rust table.
const assert = require("node:assert/strict");
const fs = require("node:fs"), path = require("node:path"), vm = require("node:vm");
const win = {};
vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../web/tracks.js"), "utf8"), { window: win });
// The script runs in another realm: round-trip through JSON so deepEqual sees plain objects.
const R = Object.assign({}, win.RealTracks, { LIST: JSON.parse(JSON.stringify(win.RealTracks.LIST)) });
const plain = (o) => JSON.parse(JSON.stringify(o));
const T = R.Timing;
const tests = [];
const test = (name, fn) => tests.push([name, fn]);
const bins = (k) => Array.from({ length: R.BINS }, (_, i) => (i * k) / R.BINS);

test("0 laps: no best, no delta", () => {
  const s = T.empty();
  assert.equal(s.bestMs, null);
  assert.equal(T.delta(s, 0.5, 30), null);
  assert.equal(T.fmt(s.bestMs), "–");
});

test("exactly 1 valid lap becomes the best, with its splits", () => {
  const r = T.record(T.empty(), { ms: 90000, valid: true, sectors: [30000, 31000, 29000], bins: bins(90) });
  assert.equal(r.best, true);
  assert.equal(r.store.bestMs, 90000);
  assert.equal(r.store.laps, 1);
  assert.deepEqual(plain(r.store.bestSectors), [30000, 31000, 29000]);
  // Half way round in 44 s vs the best's 45 s → 1 s ahead.
  assert.ok(Math.abs(T.delta(r.store, 0.5, 44) - -1) < 1e-9);
});

test("a new best replaces the old one; a slower lap does not", () => {
  let s = T.record(T.empty(), { ms: 90000, valid: true, sectors: [30000, 31000, 29000], bins: bins(90) }).store;
  let r = T.record(s, { ms: 95000, valid: true, sectors: [29500, 33000, 32500], bins: bins(95) });
  assert.equal(r.best, false);
  assert.equal(r.store.bestMs, 90000);
  assert.deepEqual(plain(r.pbSectors), [true, false, false]);
  assert.deepEqual(plain(r.store.bestSectors), [29500, 31000, 29000]);
  r = T.record(r.store, { ms: 88000, valid: true, sectors: [29000, 30000, 29000], bins: bins(88) });
  assert.equal(r.best, true);
  assert.equal(r.store.bestMs, 88000);
  assert.equal(r.store.bins[50], 44);
  assert.equal(r.store.laps, 3);
});

test("a voided lap (track limits / reversed over the line) never becomes the best", () => {
  const r = T.record(T.empty(), { ms: 20000, valid: false, sectors: [5000, 5000, 10000], bins: bins(20) });
  assert.equal(r.best, false);
  assert.equal(r.store.bestMs, null);
  assert.deepEqual(plain(r.store.bestSectors), [null, null, null]);
  assert.equal(r.store.last.valid, false);
  assert.equal(r.store.last.ms, 20000);
});

test("formatting", () => {
  assert.equal(T.fmt(83400), "1:23.4");
  assert.equal(T.fmt(9000), "9.0");
  assert.equal(T.fmtDelta(-0.42), "−0.42");
  assert.equal(T.fmtDelta(1.5), "+1.50");
});

test("the list has one easy start-here track first and the Toronto street circuit", () => {
  assert.equal(R.LIST[0].easy, true);
  assert.equal(R.LIST.filter((t) => t.easy).length, 1);
  assert.ok(R.LIST.some((t) => t.toronto && t.key === "real-toronto"));
  for (const t of R.LIST) assert.match(t.key, /^real-[a-z0-9-]+$/);
  assert.equal(new Set(R.LIST.map((t) => t.key)).size, R.LIST.length);
});

test("the list matches sim/src/real_tracks.rs (same keys, same order)", () => {
  const rs = fs.readFileSync(path.join(__dirname, "../sim/src/real_tracks.rs"), "utf8");
  const keys = [...rs.matchAll(/track!\("[a-z_]+", "(real-[a-z0-9-]+)"/g)].map((m) => m[1]);
  assert.deepEqual(keys, R.LIST.map((t) => t.key));
});

test("the wasm knows the same number of tracks, with sane facts", async () => {
  const p = path.join(__dirname, "../dist/sim-arcade.wasm");
  if (!fs.existsSync(p)) return; // run build.sh first
  const { instance } = await WebAssembly.instantiate(fs.readFileSync(p), {});
  const ex = instance.exports;
  // Built-ins first, in LIST order; a local build may add 🧳 tracks after them.
  const count = ex.sim_real_count();
  assert.ok(count >= R.LIST.length, "count " + count);
  const lb0 = ex.sim_alloc_u8(96);
  const label = (i) => new TextDecoder().decode(new Uint8Array(ex.memory.buffer, lb0, ex.sim_real_label(i, lb0, 96)));
  for (let i = 0; i < count; i++) {
    const [key, name] = label(i).split("\t");
    if (i < R.LIST.length) assert.equal(key, R.LIST[i].key);
    else assert.ok(R.localEntry({ key, name }), "local track label " + key);
  }
  assert.equal(ex.sim_real_label(count, lb0, 96), 0);
  const buf = ex.sim_alloc_f32(9);
  for (let i = 0; i < count; i++) {
    assert.equal(ex.sim_real_info(i, buf), 1);
    const a = new Float32Array(ex.memory.buffer, buf, 9);
    // 📏 ADR-0040: narrowest / widest full road width, sane, and the card can say it.
    assert.ok(a[7] >= 3 && a[7] <= a[8] && a[8] <= 25, label(i) + " width " + a[7] + "–" + a[8]);
    assert.match(R.widthLabel(a[7], a[8]), /^↔️ \d+(–\d+)? m$/);
    assert.ok(a[1] > 1000 && a[1] < 6000, label(i) + " length " + a[1]);
    assert.ok(a[3] >= 5 && a[3] <= 30, label(i) + " turns " + a[3]);
    assert.ok(a[5] > 20 && a[5] < 300, label(i) + " line " + a[5]);
  }
  assert.equal(ex.sim_real_info(count, buf), 0);
  // Labels: a real corner name on Brands Hatch.
  const sim = ex.sim_new(64, 36);
  ex.sim_set_real(sim, R.LIST.findIndex((t) => t.key === "real-brands-indy"));
  const lb = ex.sim_alloc_u8(96), names = [];
  for (let id = 1; id <= ex.sim_corner_count(sim); id++) {
    const n = ex.sim_corner_label(sim, id, lb, 96);
    names.push(new TextDecoder().decode(new Uint8Array(ex.memory.buffer, lb, n)));
  }
  assert.ok(names.some((s) => s.includes("Druids")), names.join(" | "));
});

test("📏 width label: ↔️ min–max m, one number when even, empty when unknown", () => {
  assert.equal(R.widthLabel(9.2, 14.4), "↔️ 9–14 m");
  assert.equal(R.widthLabel(12.0, 12.2), "↔️ 12 m");
  assert.equal(R.widthLabel(0, 0), "");
  assert.equal(R.widthLabel(undefined, 12), "");
  assert.equal(R.WIDTH_V, "~w1");
});

test("🧳 local track cards: only real-* keys, never a place claim", () => {
  assert.equal(R.localEntry(null), null);
  assert.equal(R.localEntry({ key: "evil<script>", name: "x" }), null);
  const t = R.localEntry({ key: "real-ctmp-gp-ac", name: "CTMP Grand Prix (AC scan)" });
  assert.equal(t.local, true);
  assert.equal(t.key, "real-ctmp-gp-ac");
  assert.match(t.place, /Local/);
});

(async () => {
  let fail = 0;
  for (const [name, fn] of tests) {
    try { await fn(); console.log("ok  " + name); } catch (e) { fail++; console.log("FAIL " + name + "\n  " + e.message); }
  }
  if (fail) { console.log(fail + " failed"); process.exit(1); }
  console.log("tracks.js: all " + tests.length + " passed");
})();
