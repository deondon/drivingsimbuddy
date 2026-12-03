// 🎨 World3D maths (ADR-0017): road placement, prop codes, presets. Run: node js_test/world3d.test.cjs
const W = require("../web/world3d.js");
let fails = 0;
const t = (name, ok) => { console.log((ok ? "ok  " : "FAIL") + "  " + name); if (!ok) fails++; };
const near = (a, b, e = 1e-4) => Math.abs(a - b) <= e;

// A square-ish loop: 400 points on a circle of radius 100 m, driving clockwise seen from above
// (forward starts at −z, turning right), like a sim lap with positive curves.
function circle(n, r) {
  const buf = new Float32Array(n * W.STRIDE);
  for (let i = 0; i < n; i++) {
    const a = (i / n) * Math.PI * 2;
    buf[i * W.STRIDE] = r * (1 - Math.cos(a)) - r;   // starts at x = −r + r = 0 … x grows to the right
    buf[i * W.STRIDE + 2] = -r * Math.sin(a);
    buf[i * W.STRIDE + 3] = a;
  }
  return buf;
}

const n = 400, r = 100;
const w = W.parseWorld(circle(n, r), n);
t("lap length ≈ 2πr", near(w.length, 2 * Math.PI * r, 0.5));
const p0 = W.at(w, 0, 0);
t("forward at the start is −z", near(p0.fx, 0, 0.02) && near(p0.fz, -1, 0.02));
t("right at the start is +x", near(p0.rx, 1, 0.02) && near(p0.rz, 0, 0.02));
t("right is perpendicular to forward", [0, 37.5, 123.25, 399.9].every((s) => { const p = W.at(w, s, 0); return near(p.fx * p.rx + p.fz * p.rz, 0, 1e-5); }));
const pr = W.at(w, 0, 3);
t("+x lateral offset moves right", near(pr.x - p0.x, 3, 0.05));
t("position wraps: s = n equals s = 0", near(W.at(w, n, 0).x, p0.x) && near(W.at(w, -n, 0).z, p0.z));
t("yaw 0 when driving −z (three.js nose at −z)", near(p0.yaw, 0, 0.02));
const half = W.at(w, n / 2, 0);
t("half a lap later the car faces +z", near(Math.abs(half.yaw), Math.PI, 0.03));
t("interpolates between segments", (() => { const a = W.at(w, 10, 0), b = W.at(w, 11, 0), m = W.at(w, 10.5, 0); return near(m.x, (a.x + b.x) / 2, 0.01) && near(m.z, (a.z + b.z) / 2, 0.01); })());

// Props: codes from sim/src/world3d.rs.
t("prop codes decode", JSON.stringify([1, 2, 3, 4, 5, 13, 107, 1002, 2002].map((c) => W.propKind(c)))
  === JSON.stringify([{ kind: "pine", n: 0 }, { kind: "post", n: 0 }, { kind: "palm", n: 0 }, { kind: "lamp", n: 0 }, { kind: "billboard", n: 0 },
    { kind: "board", n: 3 }, { kind: "turn", n: 7 }, { kind: "landmark", n: 2 }, { kind: "sector", n: 2 }]));
t("code 0 = no prop", W.propKind(0) === null);
const pb = new Float32Array(3 * W.STRIDE);
pb[4] = -1.6; pb[5] = 1;            // segment 0: pine on the left
pb[W.STRIDE + 6] = 1.4; pb[W.STRIDE + 7] = 4; // segment 1: lamp on the right (prop slot 1)
pb[2 * W.STRIDE + 8] = 0; pb[2 * W.STRIDE + 9] = 5; // offset 0 = empty, even with a code
const pw = W.parseWorld(pb, 3);
t("props: empty slots skipped, side kept", pw.props.length === 2 && pw.props[0].kind === "pine" && pw.props[0].off < 0 && pw.props[1].kind === "lamp" && pw.props[1].i === 1);

// Fingerprint changes with the road, not with nothing.
const f1 = W.fingerprint(circle(n, r), n), f2 = W.fingerprint(circle(n, r), n), f3 = W.fingerprint(circle(n, 120), n);
t("fingerprint is stable and sees a new road", f1 === f2 && f1 !== f3);

// Terrain: never above the road near the road, bounded size, follows the road's height.
{
  const hilly = circle(n, r);
  for (let i = 0; i < n; i++) hilly[i * W.STRIDE + 1] = 8 * Math.sin((i / n) * Math.PI * 2); // ±8 m hills
  const hw = W.parseWorld(hilly, n);
  const tr = W.terrain(hw, { clear: 14 });
  const hAt = (x, z) => { const i = Math.round((x - tr.x0) / tr.cell), j = Math.round((z - tr.z0) / tr.cell); return tr.h[j * tr.nx + i]; };
  t("terrain grid stays under 90k vertices", tr.nx * tr.nz <= 90000 && tr.nx > 10 && tr.nz > 10);
  t("terrain is under the road on every sample", [0, 50, 100, 150, 200, 250, 300, 350].every((s) => { const p = W.at(hw, s, 0); return hAt(p.x, p.z) <= p.y - 0.1 + 1e-3; }));
  t("terrain follows the hills (high side higher than low side)", hAt(W.at(hw, 100, 9).x, W.at(hw, 100, 9).z) > hAt(W.at(hw, 300, 9).x, W.at(hw, 300, 9).z) + 8);
  t("terrain heights are finite", tr.h.every(Number.isFinite));
}

// 🚗 Car loft: closed outward shape, sits on the ground, arches show the wheels.
for (let st = 0; st < W.CAR_STYLES.length; st++) {
  const c = W.carLoft(st);
  const ys = [], zs = [];
  for (let i = 1; i < c.body.pos.length; i += 3) ys.push(c.body.pos[i]);
  for (let i = 2; i < c.body.pos.length; i += 3) zs.push(c.body.pos[i]);
  const ok = W.meshVolume(c.body.pos, c.body.idx) > 1 && W.meshVolume(c.glass.pos, c.glass.idx) > 0 && W.meshVolume(c.roof.pos, c.roof.idx) > 0
    && Math.min(...ys) >= 0.15 && Math.max(...ys) <= c.style.tail + 0.2
    && near(Math.max(...zs) - Math.min(...zs), c.style.L, 0.01)
    && c.body.pos.every(Number.isFinite);
  t(`car style ${st}: outward, on the ground, right length`, ok);
}
{
  // Over the front wheel the body's lowest point is above the tyre's top (an arch), between the wheels it is low.
  const c = W.carLoft(3, { stations: 112 });
  const R = 32, S = c.body.pos.length / 3 / R;
  const lowAt = (z) => { let best = 1e9, bz = 0; for (let k = 0; k < S; k++) { const zz = c.body.pos[(k * R) * 3 + 2]; if (Math.abs(zz - z) < Math.abs(bz - z) || k === 0) bz = zz; } let m = 1e9; for (let k = 0; k < S; k++) if (c.body.pos[(k * R) * 3 + 2] === bz) for (let j = 0; j < R; j++) m = Math.min(m, c.body.pos[(k * R + j) * 3 + 1]); return m; };
  t("wheel arch: body clears the front tyre top", lowAt(c.wheels[0].z) > W.WHEEL_R * 2 - 0.05);
  t("between the wheels the sill is low", lowAt(0) < 0.3);
}

// 👀 Car look from the 🚘 Garage spec.
{
  const corolla = W.carLook({ name: "2002 Toyota Corolla 1.8", mass: 1160, wheelR: 0.31 });
  t("Corolla → E120 saloon, 4.53 m, 2.60 m wheelbase, swept lights", /Corolla/.test(corolla.label) && near(corolla.L, 4.53) && near(corolla.wb, 2.6) && corolla.lights === "swept" && !corolla.wing);
  t("Corolla wheels: spec tyre radius 0.31 m", near(corolla.wheelR, 0.31));
  const viewt = W.carLook({ name: "Mitsuoka Viewt", wheelR: 0.288, body: { rimR: 0.1778, tyreW: 0.185, tags: ["street", "fwd"] } });
  t("Viewt → retro saloon: twin round lamps, chrome, short 2.36 m wheelbase", viewt.lights === "round2" && viewt.chrome && near(viewt.wb, 2.36) && viewt.L < corolla.L);
  t("Viewt wheels from tyres.ini (radius, rim, width)", near(viewt.wheelR, 0.288) && near(viewt.rimR, 0.1778) && near(viewt.tyreW, 0.185));
  const astral = W.carLook({ name: "Qlourie Astral R", body: { bodyStyle: "Hatchback" } });
  t("Astral R → rally hatch with a wing", astral.wing && astral.c1 > 0.9);
  const unknownHatch = W.carLook({ name: "Some Car", mass: 1000, body: { bodyStyle: "Hatchback" } });
  const unknownBig = W.carLook({ name: "Big Thing", mass: 2000 });
  t("unknown car: body style from the spec, size from mass", unknownHatch.c1 > 0.9 && unknownBig.L > unknownHatch.L && unknownBig.L <= 5.0);
  t("wheel arches sit on the wheelbase", near(corolla.wr * corolla.L - corolla.wf * corolla.L, 2.6));
  t("silly spec values are clamped", (() => { const x = W.carLook({ wheelR: 5, body: { rimR: 9, tyreW: -1 } }); return x.wheelR <= 0.45 && x.rimR < x.wheelR && x.tyreW >= 0.14; })());
  t("every look lofts to a closed outward body", [corolla, viewt, astral, unknownHatch, unknownBig].every((l) => W.meshVolume(W.carLoft(l).body.pos, W.carLoft(l).body.idx) > 1));
}


// Presets.
t("4 weather presets, out-of-range clamps", W.ENVS.length === 4 && W.env(9).name === "fog" && W.env(-1).name === "sunset");
t("3 camera presets, cockpit last", W.CAMS.length === 3 && W.cam(2).cockpit === true && !W.cam(0).cockpit);
t("hash is 0..1 and repeatable", [0, 1, 99, 12345].every((i) => W.hash(i) >= 0 && W.hash(i) < 1 && W.hash(i) === W.hash(i)));

// 📏 ADR-0040: per-segment road width + kerbs.
{
  const w = W.parseWorld(circle(n, r), n);
  t("no sim_road_w → every segment at the fallback width", W.setRoadW(w, null, 6.1) && w.hw.every((h) => near(h, 6.1)) && W.hwAt(w, 12.5, 0) === w.hw[12]);
  t("old fixed-width lap (no KERB_KNOWN) keeps kerbs both sides", W.kerbAt(w, 3, -1) && W.kerbAt(w, 3, 1));
  const rb = new Float32Array(n * 2);
  for (let i = 0; i < n; i++) { rb[i * 2] = i < 200 ? 3.0 : 7.0; rb[i * 2 + 1] = 128 | (i === 10 ? 2 : 0); }
  W.setRoadW(w, rb, 6.1);
  t("widths read per segment", near(w.hw[0], 3.0) && near(w.hw[300], 7.0) && near(w.hwMax, 7.0));
  t("width interpolates between segments", near(W.hwAt(w, 199.5, 0), 5.0));
  t("kerbs only where the track has them", W.kerbAt(w, 10, 1) && !W.kerbAt(w, 10, -1) && !W.kerbAt(w, 11, 1));
  t("junk widths fall back", W.setRoadW(w, new Float32Array(n * 2).fill(NaN), 6.1) && w.hw.every((h) => near(h, 6.1)));
}

console.log(fails ? `world3d: ${fails} failed` : "world3d: all passed");
process.exit(fails ? 1 : 0);
