// ⚡ ADR-0021 frame pacing. Run: node js_test/pace.test.cjs
const P = require("../web/pace.js");
let fails = 0;
const t = (name, ok) => { console.log((ok ? "ok  " : "FAIL") + "  " + name); if (!ok) fails++; };
// Simulate a display: vsync every `hz`, timestamps with ±jitter ms; return drawn-frame stats over 10 s.
function run(hz, jitter) {
  let last = 0, drawn = 0, slow = 0, seed = 7;
  const rnd = () => ((seed = (seed * 1103515245 + 12345) >>> 0) / 4294967296 - 0.5) * 2;
  for (let i = 1; i <= hz * 10; i++) {
    const now = (i * 1000) / hz + rnd() * jitter;
    if (P.skip(now - last)) continue;
    if (now - last > 25) slow++;
    drawn++; last = now;
  }
  return { fps: drawn / 10, slow };
}
const a = run(60, 1.5), b = run(120, 1.0), c = run(144, 1.0);
t("60 Hz with ±1.5 ms jitter: every frame drawn, none slow", a.fps >= 59.9 && a.slow === 0);
t("120 Hz: every 2nd frame → 60 fps", Math.abs(b.fps - 60) < 1 && b.slow === 0);
t("144 Hz: about 72 fps", Math.abs(c.fps - 72) < 2 && c.slow === 0);
t("old rule (15.6 ms) would have dropped 60 Hz frames", (() => { let last = 0, skipped = 0, seed = 7; const rnd = () => ((seed = (seed * 1103515245 + 12345) >>> 0) / 4294967296 - 0.5) * 2; for (let i = 1; i <= 600; i++) { const now = (i * 1000) / 60 + rnd() * 1.5; if (now - last < 1000 / 64) { skipped++; continue; } last = now; } return skipped > 30; })());
console.log(fails ? `pace: ${fails} failed` : "pace: all passed");
process.exit(fails ? 1 : 0);
