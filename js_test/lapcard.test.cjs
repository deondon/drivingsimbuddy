// 🏁 Lap card comparisons: `node drivesim/js_test/lapcard.test.cjs`.
"use strict";
const fs = require("fs"), path = require("path"), vm = require("vm");
const mod = { exports: {} };
vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../web/lapcard.js"), "utf8"), { module: mod });
const C = mod.exports;
let bad = 0;
const t = (n, ok, why) => { if (!ok) bad++; console.log(ok ? "ok  " : "FAIL", n, ok ? "" : why || ""); };
const laps = (...ms) => ms.map((m) => ({ ms: m }));

// 0 earlier laps
let c = C.compare(62000, []);
t("first lap: rank 1 of 1, marked first, no deltas", c.first && c.rank === 1 && c.total === 1 && c.dBest === null);
t("first lap text", C.lines(c).head === "🆕 First lap here" && C.lines(c).facts.length === 0 && C.lines(c).time === "🏁 1:02.000");
// 1 earlier lap
c = C.compare(61000, laps(62000));
t("1 earlier, faster: new best #1 of 2, −1.000 vs best and last", c.best && c.rank === 1 && c.total === 2 && C.delta(c.dBest) === "−1.000" && C.delta(c.dPrev) === "−1.000");
c = C.compare(62500, laps(62000));
t("1 earlier, slower: #2 of 2, +0.500", !c.best && c.rank === 2 && C.delta(c.dBest) === "+0.500");
// many earlier laps
c = C.compare(60500, laps(65000, 60000, 61000, 70000));
t("rank counts every faster earlier lap", c.rank === 2 && c.total === 5);
t("vs best / last / average", c.bestMs === 60000 && c.dBest === 500 && c.dPrev === -9500 && c.avgMs === 64000 && c.dAvg === -3500);
t("🥈 for #2", C.lines(c).head === "🥈 #2 of 5");
t("a tie with the best is not a new best", !C.compare(60000, laps(60000)).best && C.delta(0) === "±0.000");
t("garbage entries are ignored", C.compare(60000, [{ ms: null }, { ms: -1 }, null]).first);
// bars
const b = C.bars(60500, laps(65000, 60000, 70000));
t("bars: one per lap + this one, this lap last", b.length === 4 && b[3].kind === "self");
t("bars: fastest is tallest (1), slowest shortest (0.2)", b[1].kind === "best" && b[1].h === 1 && Math.abs(b[2].h - 0.2) < 1e-9);
t("bars: capped at the max, newest kept", C.bars(1, laps(...Array.from({ length: 100 }, (_, i) => 1000 + i)), 40).length === 40);
t("bars: all equal → full height, no NaN", C.bars(5000, laps(5000)).every((x) => x.h === 1));
// groups
t("track groups: coach laps together, other tracks by key", C.groupKey({ mode: "dynamic", track: "3,0.2,99" }) === "coach" && C.groupKey({ mode: "arcade", track: "real-ctmp~rain" }) === "real-ctmp~rain");
t("time format over a minute and under ten seconds", C.fmt(125432) === "2:05.432" && C.fmt(9001) === "0:09.001");
console.log(`lapcard.test: ${bad ? "FAILED" : "all passed"}`);
process.exit(bad ? 1 : 0);
