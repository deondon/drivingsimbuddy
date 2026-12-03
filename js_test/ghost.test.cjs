// Unit checks for server/web/static/ghost.js (ADR-0002). Run: node js_test/ghost.test.cjs
// ghost.js is a plain browser script, so load it the way the page does: into a `window`.
const assert = require("node:assert/strict");
const fs = require("node:fs"), path = require("node:path"), vm = require("node:vm");
const win = {};
vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../web/ghost.js"), "utf8"), { window: win });
const G = win.Ghost;
const tests = [];
const test = (name, fn) => tests.push([name, fn]);
const near = (a, b, eps = 1e-3) => assert.ok(Math.abs(a - b) < eps, `${a} ≉ ${b}`);

// A 10 s lap at constant pace: progress = t/10, x = 0.5, 60 fps.
function lap(secs, xOf = () => 0.5) {
  const r = G.recorder();
  for (let t = 0; t <= secs + 1e-9; t += 1 / 60) r.push(t, (t / secs) % 1, xOf(t), 100);
  return r.take();
}

test("records one sample per 50 ms", () => {
  const s = lap(10);
  assert.equal(s.length % 4, 0);
  const n = s.length / 4;
  assert.ok(n >= 199 && n <= 202, "samples " + n);
  for (let i = 1; i < n; i++) assert.ok(s[i * 4] - s[(i - 1) * 4] >= 0.049, "gap at " + i);
});

test("unwrap keeps progress continuous across the line", () => {
  assert.equal(G.unwrap(null, 0.98), 0.98 - 1);
  assert.equal(G.unwrap(null, 0.02), 0.02);
  near(G.unwrap(0.99, 0.01), 1.01);
  near(G.unwrap(-0.01, 0.995), -0.005);
  // The recorder's last samples of a lap run past 1.0, never back to 0.
  const s = lap(10);
  for (let i = 1; i < s.length / 4; i++) assert.ok(s[i * 4 + 1] >= s[(i - 1) * 4 + 1]);
});

test("at() interpolates position and wraps progress to 0..1", () => {
  const s = lap(10, (t) => t / 10);
  const p = G.at(s, 2.525);
  near(p.p, 0.2525, 2e-3);
  near(p.x, 0.2525, 2e-3);
  assert.equal(G.at(s, -1), null);
  assert.equal(G.at(s, 99), null);
  assert.equal(G.at([], 1), null);
});

test("delta: slower than the ghost is +, faster is −", () => {
  const ghost = lap(10);
  near(G.delta(ghost, 0.5, 5.42), 0.42, 0.01);
  near(G.delta(ghost, 0.5, 4.82), -0.18, 0.01);
  assert.equal(G.delta(ghost, 1.5, 3), null);
  assert.equal(G.fmtDelta(-0.4234), "👻 −0.42 s");
  assert.equal(G.fmtDelta(0.18), "👻 +0.18 s");
});

test("recorder caps at MAX samples", () => {
  const r = G.recorder();
  for (let i = 0; i < G.MAX + 50; i++) r.push(i * 0.05, 0.1, 0, 0);
  assert.equal(r.count(), G.MAX);
});

test("local store keeps only the faster lap", async () => {
  const mem = new Map();
  const ls = { getItem: (k) => (mem.has(k) ? mem.get(k) : null), setItem: (k, v) => mem.set(k, v) };
  const st = G.store(null, ls);
  assert.equal(await st.load("default"), null);
  assert.equal(await st.save("default", 60000, [0, 0, 0, 0]), true);
  assert.equal(await st.save("default", 61000, [0, 0, 0, 0]), false);
  assert.equal(await st.save("default", 59000, [1, 0, 0, 0]), true);
  assert.equal((await st.load("default")).lap_ms, 59000);
});

test("server store falls back to localStorage when fetch fails", () => {
  const mem = new Map();
  const ls = { getItem: (k) => (mem.has(k) ? mem.get(k) : null), setItem: (k, v) => mem.set(k, v) };
  const st = G.store(() => Promise.reject(new Error("offline")), ls);
  return st.save("x", 1000, [0, 0, 0, 0]).then((ok) => { assert.equal(ok, true); return st.load("x"); })
    .then((g) => assert.equal(g.lap_ms, 1000));
});

test("any real lap can become the ghost: another car, barriers, traffic off", () => {
  const base = { lapMs: 60000, voided: false, debug: false };
  assert.equal(G.counts(base), true);
  // The old rule refused these (snap.tainted): a Garage car made every lap tainted.
  assert.equal(G.counts({ ...base, tainted: true }), true);
  assert.equal(G.counts({ ...base, voided: true }), false, "broke the track limits");
  assert.equal(G.counts({ ...base, debug: true }), false, "debug jump / short lap");
  assert.equal(G.counts({ ...base, lapMs: 4999 }), false);
  assert.equal(G.counts({ ...base, lapMs: 5000 }), true);
  assert.equal(G.counts(null), false);
});

test("ghost keys: Clutch School per car, Arcade shared", () => {
  assert.equal(G.carSlug("Qlourie Astral R"), "qlourie-astral-r");
  assert.equal(G.carSlug("  2002 Toyota Corolla 1.8 (manual)"), "2002-toyota-coro");
  assert.equal(G.carSlug(""), "");
  assert.equal(G.key("arcade", "default", "Qlourie Astral R"), "default");
  assert.equal(G.key("arcade", "real-ctmp-ddt~rain", ""), "real-ctmp-ddt~rain");
  // Every key fits the server's ghost file rule: [A-Za-z0-9,.@_~-], at most 80 chars.
  const k = G.key("trainer", "real-" + "x".repeat(32) + "~night", "Some Very Long Car Name Indeed");
  assert.match(k, /^[A-Za-z0-9,.@_~-]{1,80}$/);
});

(async () => {
  for (const [name, fn] of tests) {
    try { await fn(); } catch (e) { console.error("FAIL " + name + ": " + e.message); process.exit(1); }
  }
  console.log(`ghost.js: ${tests.length} tests ok`);
})();
