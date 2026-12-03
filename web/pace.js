// ⚡ Frame pacing (ADR-0021): which animation frames to draw. Pure, tested in js_test/pace.test.cjs.
// Skip a frame only if it comes less than MIN_GAP ms after the last drawn one. At 60 Hz nothing is
// skipped (16.7 ms, even with ±1.5 ms jitter); at 120 Hz every 2nd frame (→ 60 Hz); at 144 Hz ≈ 72 Hz.
// The old rule (skip under 1000/64 = 15.6 ms) dropped about 15 % of 60 Hz frames to rAF jitter.
(function () {
  "use strict";
  const MIN_GAP = 10;
  const skip = (gapMs) => gapMs < MIN_GAP;
  const api = { MIN_GAP, skip };
  if (typeof module !== "undefined") module.exports = api;
  if (typeof window !== "undefined") window.Pace = api;
})();
