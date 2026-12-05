// 🎨 Render3D (ADR-0017): the 3D view of the sim, drawn with three.js (WebGPU, falls back to WebGL2).
// Render-only. The Rust sim stays the single source of truth: each frame this reads the car pose
// (sim_pose), the traffic (sim_traffic3d) and, when the road changes, the road (sim_world).
// Everything is built in code: no model files, every texture is drawn on a canvas.
import * as THREE from "./vendor/three/three.webgpu.js";
import { pass } from "./vendor/three/three.tsl.js";
import { bloom } from "./vendor/three/addons/BloomNode.js";

const W3 = window.World3D;
const TAU = Math.PI * 2;
const MAX_TRAFFIC = 32;

// ---------- canvas textures ----------
function canvasTex(w, h, draw, opts = {}) {
  const c = document.createElement("canvas");
  c.width = w; c.height = h;
  draw(c.getContext("2d"), w, h);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = opts.linear ? THREE.NoColorSpace : THREE.SRGBColorSpace;
  t.anisotropy = 8;
  if (opts.repeat) { t.wrapS = THREE.RepeatWrapping; t.wrapT = THREE.RepeatWrapping; }
  return t;
}

function noise(g, w, h, base, spread, n, seed = 1) {
  g.fillStyle = base; g.fillRect(0, 0, w, h);
  for (let i = 0; i < n; i++) {
    const r = W3.hash(i * 7 + seed), r2 = W3.hash(i * 13 + seed + 1), r3 = W3.hash(i * 3 + seed + 2);
    const v = Math.floor((r3 - 0.5) * spread);
    g.fillStyle = `rgba(${v > 0 ? 255 : 0},${v > 0 ? 255 : 0},${v > 0 ? 255 : 0},${Math.abs(v) / 255})`;
    g.fillRect(r * w, r2 * h, 1 + (r3 * 2 | 0), 1 + (r * 2 | 0));
  }
}

const asphaltTex = () => canvasTex(512, 1024, (g, w, h) => {
  noise(g, w, h, "#2c2d31", 60, 60000, 3);
  // patches and tyre marks
  for (let i = 0; i < 18; i++) { g.fillStyle = `rgba(20,20,22,${0.08 + W3.hash(i) * 0.1})`; g.fillRect(W3.hash(i + 50) * w, W3.hash(i + 90) * h, 30 + W3.hash(i + 5) * 120, 60 + W3.hash(i + 7) * 260); }
  g.fillStyle = "rgba(15,15,16,.25)"; g.fillRect(w * 0.27, 0, w * 0.06, h); g.fillRect(w * 0.67, 0, w * 0.06, h);
  g.fillStyle = "#e9e9e4"; g.fillRect(w * 0.015, 0, w * 0.018, h); g.fillRect(w * 0.967, 0, w * 0.018, h);
  for (const u of [1 / 3, 2 / 3]) { g.fillRect(w * u - 4, 0, 8, h * 0.42); }
});
const asphaltRough = () => canvasTex(256, 512, (g, w, h) => noise(g, w, h, "#d0d0d0", 120, 20000, 9), { linear: true, repeat: true });
const grassTex = () => canvasTex(512, 512, (g, w, h) => {
  noise(g, w, h, "#335f24", 80, 70000, 5);
  for (let i = 0; i < 8; i++) { g.fillStyle = i % 2 ? "rgba(255,255,200,.05)" : "rgba(0,30,0,.06)"; g.fillRect(0, (i * h) / 8, w, h / 8); }
}, { repeat: true });
const kerbTex = () => canvasTex(64, 256, (g, w, h) => {
  for (let i = 0; i < 4; i++) { g.fillStyle = i % 2 ? "#f2f2ee" : "#c8262b"; g.fillRect(0, (i * h) / 4, w, h / 4); }
  noise(g, 0, 0, "#000", 0, 0);
}, { repeat: true });

function skyTex(e) {
  return canvasTex(2048, 1024, (g, w, h) => {
    const hz = h * 0.5;
    const sky = g.createLinearGradient(0, 0, 0, hz);
    sky.addColorStop(0, e.top); sky.addColorStop(0.62, e.mid); sky.addColorStop(1, e.horizon);
    g.fillStyle = sky; g.fillRect(0, 0, w, hz);
    // sun / moon glow at the sun's azimuth (equirect u = 0.5 + atan2(x, -z) / 2π)
    const [sx, sy, sz] = e.sun, sl = Math.hypot(sx, sy, sz);
    const su = (0.5 + Math.atan2(sx, -sz) / TAU) * w, sv = (0.5 - Math.asin(sy / sl) / Math.PI) * h;
    const glow = g.createRadialGradient(su, sv, 0, su, sv, h * (e.night ? 0.08 : 0.35));
    glow.addColorStop(0, e.night ? "rgba(230,235,255,1)" : "rgba(255,245,220,1)");
    glow.addColorStop(0.08, e.night ? "rgba(200,210,255,.5)" : "rgba(255,210,150,.75)");
    glow.addColorStop(1, "rgba(255,180,120,0)");
    g.fillStyle = glow; g.fillRect(0, 0, w, hz + 40);
    if (e.night) for (let i = 0; i < 1400; i++) { g.fillStyle = `rgba(255,255,255,${W3.hash(i + 4) * 0.8})`; g.fillRect(W3.hash(i) * w, W3.hash(i + 2) * hz * 0.85, 1.4, 1.4); }
    // soft clouds
    for (let i = 0; i < 60; i++) {
      const x = W3.hash(i + 200) * w, y = hz * (0.45 + W3.hash(i + 300) * 0.45), rw = 60 + W3.hash(i + 400) * 220;
      g.fillStyle = e.night ? "rgba(40,50,90,.18)" : `rgba(255,${200 + (W3.hash(i) * 40 | 0)},${170 + (W3.hash(i + 1) * 60 | 0)},.13)`;
      g.beginPath(); g.ellipse(x, y, rw, rw * 0.18, 0, 0, TAU); g.fill();
    }
    // distant hills: 3 layers of silhouettes at the horizon for depth
    const layers = e.night ? ["#0a0d1c", "#070912", "#05060b"] : [shade(e.horizon, -0.35), shade(e.mid, -0.55), shade(e.ground, -0.2)];
    layers.forEach((col, L) => {
      g.fillStyle = col; g.beginPath(); g.moveTo(0, hz + 2);
      for (let x = 0; x <= w; x += 8) {
        const k = x / w * TAU;
        const y = hz - (18 + L * 6) * (1.2 + Math.sin(k * (3 + L) + L) * 0.6 + Math.sin(k * (11 + L * 3) + L * 2) * 0.25 + Math.sin(k * 29 + L) * 0.08);
        g.lineTo(x, y);
      }
      g.lineTo(w, hz + 2); g.closePath(); g.fill();
    });
    const gr = g.createLinearGradient(0, hz, 0, h);
    gr.addColorStop(0, shade(e.ground, 0.1)); gr.addColorStop(1, shade(e.ground, -0.5));
    g.fillStyle = gr; g.fillRect(0, hz, w, h - hz);
  });
}

function shade(hex, k) {
  const c = new THREE.Color(hex);
  if (k < 0) c.multiplyScalar(1 + k); else c.lerp(new THREE.Color("#ffffff"), k);
  return "#" + c.getHexString();
}

function signTex(text, bg, fg, w = 256, h = 256) {
  return canvasTex(w, h, (g) => {
    g.fillStyle = bg; g.fillRect(0, 0, w, h);
    g.strokeStyle = fg; g.lineWidth = w * 0.04; g.strokeRect(w * 0.05, h * 0.05, w * 0.9, h * 0.9);
    g.fillStyle = fg; g.font = `900 ${Math.floor(h * 0.5)}px system-ui, sans-serif`; g.textAlign = "center"; g.textBaseline = "middle";
    g.fillText(text, w / 2, h / 2 + h * 0.03);
  });
}
const boardTex = (bars) => canvasTex(256, 256, (g, w, h) => {
  g.fillStyle = "#f4f4f0"; g.fillRect(0, 0, w, h);
  g.fillStyle = "#151515";
  for (let i = 0; i < bars; i++) g.fillRect(w * 0.2, h * (0.15 + i * 0.27), w * 0.6, h * 0.14);
});
const ADS = [["DRIVE SAFE", "#ff5500", "#121212"], ["FIND THE LINE", "#1f6feb", "#ffffff"], ["BRAKE EARLY", "#f5b400", "#121212"], ["LOOK AHEAD", "#2e9e4f", "#ffffff"], ["SMOOTH IS FAST", "#9b5de5", "#ffffff"]];
const adTex = ([t, bg, fg]) => canvasTex(512, 192, (g, w, h) => {
  const gr = g.createLinearGradient(0, 0, w, h); gr.addColorStop(0, bg); gr.addColorStop(1, shade(bg, -0.35));
  g.fillStyle = gr; g.fillRect(0, 0, w, h);
  g.fillStyle = fg; g.font = `900 ${Math.floor(h * 0.36)}px system-ui, sans-serif`; g.textAlign = "center"; g.textBaseline = "middle"; g.fillText(t, w / 2, h / 2);
});

// ---------- road ----------
// A strip along the lap: `cols` = lateral offsets (m) with height offsets; u across, v along (metres / vLen).
// `cols` = [[offset m, dy, u], …] or a function (segment index) → that list (📏 ADR-0040 widths).
function ribbon(w, colsIn, vLen) {
  const colsAt = typeof colsIn === "function" ? colsIn : () => colsIn;
  const n = w.n, C = colsAt(0).length;
  const pos = new Float32Array((n + 1) * C * 3), uv = new Float32Array((n + 1) * C * 2);
  const idx = [];
  for (let r = 0; r <= n; r++) {
    const i = r % n, rx = -w.fz[i], rz = w.fx[i], cols = colsAt(i);
    for (let c = 0; c < C; c++) {
      const [off, dy, u] = cols[c], k = r * C + c;
      pos[k * 3] = w.px[i] + rx * off; pos[k * 3 + 1] = w.py[i] + dy; pos[k * 3 + 2] = w.pz[i] + rz * off;
      uv[k * 2] = u; uv[k * 2 + 1] = w.dist[r] / vLen;
    }
  }
  for (let r = 0; r < n; r++) for (let c = 0; c < C - 1; c++) {
    const a = r * C + c, b = a + 1, d = a + C, e = d + 1;
    idx.push(a, b, d, b, e, d); // counter-clockwise seen from above: faces up
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  geo.setAttribute("uv", new THREE.BufferAttribute(uv, 2));
  geo.setIndex(idx);
  geo.computeVertexNormals();
  return geo;
}

// Height grid → mesh (uv in 12 m tiles).
function terrainMesh(t) {
  const { nx, nz, cell, x0, z0, h } = t;
  const pos = new Float32Array(nx * nz * 3), uv = new Float32Array(nx * nz * 2), idx = [];
  for (let j = 0; j < nz; j++) for (let i = 0; i < nx; i++) {
    const k = j * nx + i, x = x0 + i * cell, z = z0 + j * cell;
    pos[k * 3] = x; pos[k * 3 + 1] = h[k]; pos[k * 3 + 2] = z;
    uv[k * 2] = x / 12; uv[k * 2 + 1] = z / 12;
  }
  for (let j = 0; j < nz - 1; j++) for (let i = 0; i < nx - 1; i++) {
    const a = j * nx + i, b = a + 1, c = a + nx, d = c + 1;
    idx.push(a, c, b, b, c, d); // +z rows: counter-clockwise seen from above
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  geo.setAttribute("uv", new THREE.BufferAttribute(uv, 2));
  geo.setIndex(idx); // three picks 32-bit indices past 65535 vertices
  geo.computeVertexNormals();
  const m = new THREE.Mesh(geo, terrainMat);
  m.receiveShadow = true;
  return m;
}
let terrainMat = null, skirtMat = null;

// ---------- car (procedural, nose at −z, origin on the ground at the car's centre) ----------
const tyreMat = new THREE.MeshStandardMaterial({ color: 0x141414, roughness: 0.9 });
const rimMat = new THREE.MeshStandardMaterial({ color: 0xb8bcc2, metalness: 1, roughness: 0.25 });
const glassMat = new THREE.MeshPhysicalMaterial({ color: 0x0a0e13, metalness: 0.1, roughness: 0.05, clearcoat: 1, clearcoatRoughness: 0.02 });
const trimMat = new THREE.MeshStandardMaterial({ color: 0x101113, roughness: 0.55 });
const chromeMat = new THREE.MeshStandardMaterial({ color: 0xe8ebef, metalness: 1, roughness: 0.12 });
const headMat = new THREE.MeshStandardMaterial({ color: 0xffffff, emissive: 0xfff3d6, emissiveIntensity: 0.4 });

function paintMat(color) {
  return new THREE.MeshPhysicalMaterial({ color, metalness: 0.45, roughness: 0.3, clearcoat: 1, clearcoatRoughness: 0.05 });
}
function loftGeo(l) {
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.BufferAttribute(l.pos, 3));
  g.setIndex(l.idx);
  g.computeVertexNormals();
  return g;
}

// Brake lights: tail lamps glow dim red while driving and bright (bloom) when braking.
const TAIL_ON = 0.9, TAIL_BRAKE = 9;
function setBrake(car, b) {
  const u = car.userData;
  if (!u.tail || u.braking === b) return;
  u.braking = b;
  u.tail.emissiveIntensity = b ? TAIL_BRAKE : u.tailBase;
  u.chmsl.emissiveIntensity = b ? TAIL_BRAKE : 0;
  u.chmsl.color.set(b ? 0xff2a2a : 0x2a0606);
}

// Turn signals: dir −1 left, 1 right, 0 off; `on` = the blink phase.
function setBlink(car, dir, on) {
  const i = car.userData.ind;
  if (!i) return;
  i.L.emissiveIntensity = (dir < 0 || dir === 2) && on ? 3 : 0; // 2 = hazards (both)
  i.R.emissiveIntensity = (dir > 0 && dir !== 0) && on ? 3 : 0;
}

// `look` = World3D.carLook(spec) (or a traffic look); `color` = paint.
function makeCar(color, look) {
  const lf = W3.carLoft(look);
  const s = lf.style, L = s.L, W = s.W;
  const car = new THREE.Group();
  const paint = paintMat(color);
  car.add(new THREE.Mesh(loftGeo(lf.body), paint), new THREE.Mesh(loftGeo(lf.glass), glassMat), new THREE.Mesh(loftGeo(lf.roof), paint));
  // Wheels: tyre radius and width from the spec, rim with five spokes.
  const tyreG = new THREE.CylinderGeometry(s.wheelR, s.wheelR, s.tyreW, 30); tyreG.rotateZ(Math.PI / 2);
  const rimG = new THREE.CylinderGeometry(s.rimR, s.rimR, s.tyreW + 0.01, 20); rimG.rotateZ(Math.PI / 2);
  const spokeG = new THREE.BoxGeometry(s.tyreW + 0.02, s.rimR * 1.8, 0.035);
  car.userData.wheels = [];
  for (const w of lf.wheels) for (const side of [-1, 1]) {
    const hub = new THREE.Group(); hub.position.set(side * w.x, w.y, w.z);
    const spin = new THREE.Group();
    spin.add(new THREE.Mesh(tyreG, tyreMat), new THREE.Mesh(rimG, trimMat));
    for (let k = 0; k < 5; k++) { const sp = new THREE.Mesh(spokeG, rimMat); sp.rotation.x = (k * Math.PI * 2) / 5; spin.add(sp); }
    hub.add(spin); car.add(hub);
    car.userData.wheels.push({ hub, spin, front: w.front });
  }
  const add = (geo, mat, x, y, z, rx = 0, ry = 0) => { const m = new THREE.Mesh(geo, mat); m.position.set(x, y, z); m.rotation.set(rx, ry, 0); car.add(m); return m; };
  const hz = lf.head.z, hy = lf.head.y;
  // Headlights by type.
  for (const side of [-1, 1]) {
    if (s.lights === "round2") { // Mk2-style: big outer lamp + small inner lamp, chrome rims
      const big = new THREE.CylinderGeometry(0.11, 0.11, 0.06, 24); big.rotateX(Math.PI / 2);
      const small = new THREE.CylinderGeometry(0.065, 0.065, 0.05, 20); small.rotateX(Math.PI / 2);
      add(big, headMat, side * W * 0.31, hy, hz - 0.03); add(small, headMat, side * W * 0.17, hy - 0.06, hz - 0.05);
      const ring = new THREE.TorusGeometry(0.115, 0.014, 8, 24); add(ring, chromeMat, side * W * 0.31, hy, hz - 0.06);
    } else if (s.lights === "slim") {
      add(new THREE.BoxGeometry(0.42, 0.06, 0.06), headMat, side * W * 0.3, hy + 0.02, hz + 0.02, 0, side * 0.12);
    } else { // swept: wide lamp wrapping into the wing
      add(new THREE.BoxGeometry(0.46, 0.12, 0.06), headMat, side * W * 0.3, hy, hz + 0.01, 0, side * 0.2);
    }
  }
  // Grille.
  if (s.grille === "oval") {
    const ov = new THREE.CapsuleGeometry(0.11, 0.22, 6, 16); ov.rotateZ(Math.PI / 2); ov.scale(1, 1.3, 0.3);
    add(ov, chromeMat, 0, hy - 0.14, hz - 0.05);
  } else if (s.grille === "mesh") add(new THREE.BoxGeometry(W * 0.5, 0.16, 0.05), trimMat, 0, hy - 0.16, hz + 0.02);
  else { add(new THREE.BoxGeometry(W * 0.42, 0.1, 0.05), trimMat, 0, hy - 0.04, hz + 0.03); add(new THREE.BoxGeometry(W * 0.42, 0.02, 0.055), chromeMat, 0, hy + 0.02, hz + 0.03); }
  // Bumpers: chrome bars on the retro car, dark lower lips on the rest.
  const bumpG = new THREE.BoxGeometry(W * 0.86, 0.08, 0.1);
  add(bumpG, s.chrome ? chromeMat : trimMat, 0, 0.36, -L / 2 + 0.06);
  add(bumpG, s.chrome ? chromeMat : trimMat, 0, 0.38, L / 2 - 0.06);
  // Tail lamps (own material per car, so each car brakes on its own) + centre brake light.
  const tail = new THREE.MeshStandardMaterial({ color: 0x4a0000, emissive: 0xff1010, emissiveIntensity: TAIL_ON });
  const chmsl = new THREE.MeshStandardMaterial({ color: 0x2a0606, emissive: 0xff1a1a, emissiveIntensity: 0 });
  for (const side of [-1, 1]) add(new THREE.BoxGeometry(s.lights === "round2" ? 0.16 : 0.42, s.lights === "round2" ? 0.16 : 0.13, 0.06), tail, side * lf.tail.x, lf.tail.y, lf.tail.z, 0, -side * 0.15);
  add(new THREE.BoxGeometry(0.5, 0.045, 0.04), chmsl, 0, lf.chmsl.y, lf.chmsl.z);
  // Turn signals (amber, one material per side so each side blinks on its own).
  const ind = { L: new THREE.MeshStandardMaterial({ color: 0x5a3a00, emissive: 0xffa000, emissiveIntensity: 0 }), R: null };
  ind.R = ind.L.clone();
  for (const side of [-1, 1]) {
    const m = side < 0 ? ind.L : ind.R;
    add(new THREE.BoxGeometry(0.12, 0.07, 0.05), m, side * W * 0.44, hy - 0.02, hz + 0.05);
    add(new THREE.BoxGeometry(0.1, 0.07, 0.05), m, side * (lf.tail.x + 0.2), lf.tail.y + 0.02, lf.tail.z - 0.02);
  }
  // Mirrors, wing.
  const mirrors = [];
  for (const side of [-1, 1]) mirrors.push(add(new THREE.BoxGeometry(0.17, 0.11, 0.08), paint, side * (W / 2 + 0.05), s.belt + 0.07, -L / 2 + L * s.c0 + 0.28));
  if (s.wing) {
    const wy = s.roof + 0.06, wz = L / 2 - 0.32;
    add(new THREE.BoxGeometry(W * 0.86, 0.04, 0.34), trimMat, 0, wy, wz, -0.12);
    for (const side of [-1, 1]) add(new THREE.BoxGeometry(0.03, 0.2, 0.38), trimMat, side * W * 0.43, wy - 0.04, wz);
  }
  // Soft contact shadow under the car (keeps it on the road even where the sun shadow is thin).
  const blob = new THREE.Mesh(new THREE.PlaneGeometry(W * 1.15, L * 1.05), new THREE.MeshBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.45, depthWrite: false, map: blobTex() }));
  blob.rotation.x = -Math.PI / 2; blob.position.y = 0.02; blob.renderOrder = 1; car.add(blob);
  car.traverse((o) => { if (o.isMesh && o !== blob) { o.castShadow = true; o.receiveShadow = true; } });
  Object.assign(car.userData, { paint, tail, chmsl, mirrors, ind, tailBase: TAIL_ON, braking: false, look: s, loft: lf });
  return car;
}
// Traffic: a few everyday bodies.
const TRAFFIC_LOOKS = [{ name: "sedan", mass: 1250 }, { name: "hatch", mass: 1050, body: { bodyStyle: "Hatchback" } }, { name: "wagon", mass: 1450, body: { bodyStyle: "Wagon" } }, { name: "coupe", mass: 1300, body: { bodyStyle: "Coupe" } }].map((i) => W3.carLook(i));
let _blob = null;
function blobTex() {
  if (_blob) return _blob;
  _blob = canvasTex(128, 256, (g, w, h) => {
    const gr = g.createRadialGradient(w / 2, h / 2, 4, w / 2, h / 2, w / 2);
    gr.addColorStop(0, "rgba(255,255,255,1)"); gr.addColorStop(1, "rgba(255,255,255,0)");
    g.fillStyle = gr; g.save(); g.scale(1, h / w); g.fillRect(0, 0, w, w); g.restore();
  }, { linear: true });
  return _blob;
}

// Cockpit: dashboard + steering wheel, parented to the car, shown only in the cockpit camera.
function makeCockpit() {
  const g = new THREE.Group();
  const dash = new THREE.Mesh(new THREE.BoxGeometry(1.7, 0.2, 0.55), new THREE.MeshStandardMaterial({ color: 0x15161a, roughness: 0.8 }));
  dash.position.set(0, 0.74, -0.8); g.add(dash);
  const wheel = new THREE.Group(); wheel.position.set(-0.36, 0.8, -0.4); wheel.rotation.x = -0.5;
  const rim = new THREE.Mesh(new THREE.TorusGeometry(0.19, 0.022, 10, 36), new THREE.MeshStandardMaterial({ color: 0x0c0c0c, roughness: 0.55 }));
  const spoke = new THREE.Mesh(new THREE.BoxGeometry(0.34, 0.03, 0.02), rim.material);
  const mark = new THREE.Mesh(new THREE.BoxGeometry(0.03, 0.035, 0.025), new THREE.MeshStandardMaterial({ color: 0xff5500, emissive: 0xff5500, emissiveIntensity: 0.4 }));
  mark.position.y = 0.19; wheel.add(rim, spoke, mark); g.add(wheel);
  g.userData.wheel = wheel;
  // The body is one solid loft, so its top runs through the cabin. From the driver's eye nothing but
  // glass sits between you and the dash, so draw the dash and wheel last, over the body.
  g.traverse((m) => { if (m.isMesh) { m.material = m.material.clone(); m.material.depthTest = false; m.material.depthWrite = false; m.renderOrder = 20; } });
  wheel.traverse((m) => { if (m.isMesh) m.renderOrder = 21; }); // the wheel in front of the dash
  g.visible = false;
  return g;
}

// ---------- props ----------
function instanced(geo, mat, list, place, shadow = true) {
  if (!list.length) return null;
  const m = new THREE.InstancedMesh(geo, mat, list.length);
  const o = new THREE.Object3D();
  list.forEach((p, k) => { place(o, p, k); o.updateMatrix(); m.setMatrixAt(k, o.matrix); });
  m.castShadow = shadow; m.receiveShadow = true;
  return m;
}

// ---------- the view ----------
export async function create(opts) {
  const { ex, sim, screen, base } = opts;
  if (!W3 || !ex.sim_world || !ex.sim_pose) throw new Error("3D needs world3d.js and a sim with sim_world");
  const canvas = document.createElement("canvas");
  canvas.className = "ds-3d";
  canvas.setAttribute("aria-hidden", "true");
  base.after(canvas);
  // trackTimestamp: GPU time per frame for the ⚡ speed work (ADR-0019 P0; ignored where unsupported).
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: true, powerPreference: "high-performance", trackTimestamp: true });
  await renderer.init();
  renderer.info.autoReset = false; // counters per whole frame (scene + shadow + bloom passes), reset in endFrame
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFShadowMap; // WebGPU: PCFSoft was removed, PCF is soft already
  const backend = renderer.backend && renderer.backend.isWebGPUBackend ? "WebGPU" : "WebGL2";

  const scene = new THREE.Scene();
  // near 0.25 m (not 0.1): 2.5× the depth precision, so far road and grass do not flicker into each other.
  const camera = new THREE.PerspectiveCamera(58, 16 / 9, 0.25, 2500);
  scene.add(camera);
  const hemi = new THREE.HemisphereLight(0xffffff, 0x333333, 1);
  const sun = new THREE.DirectionalLight(0xffffff, 3);
  sun.castShadow = true;
  sun.shadow.mapSize.set(2048, 2048);
  Object.assign(sun.shadow.camera, { left: -45, right: 45, top: 45, bottom: -45, near: 1, far: 400 });
  sun.shadow.bias = -0.0004; sun.shadow.normalBias = 0.03;
  sun.shadow.camera.updateProjectionMatrix();
  scene.add(hemi, sun, sun.target);

  const pipeline = new THREE.RenderPipeline(renderer);
  const scenePass = pass(scene, camera);
  const color = scenePass.getTextureNode("output");
  const glow = bloom(color, 0.35, 0.45, 0.82);
  pipeline.outputNode = color.add(glow);

  // Materials that change with the weather.
  const asphalt = new THREE.MeshStandardMaterial({ map: asphaltTex(), roughnessMap: asphaltRough(), roughness: 0.9, metalness: 0 });
  asphalt.map.wrapT = THREE.RepeatWrapping;
  const grass = new THREE.MeshStandardMaterial({ map: grassTex(), roughness: 1 });
  const kerb = new THREE.MeshStandardMaterial({ map: kerbTex(), roughness: 0.7 });
  terrainMat = grass;

  // Player car, cockpit, ghost, traffic pool.
  let lookKey = "";
  let player = null;
  const cockpit = makeCockpit();
  let ghost = null;
  const traffic = [];
  const trafficGroup = new THREE.Group(); scene.add(trafficGroup);
  const headlights = [];

  let carInfo = opts.carInfo || null, tailBaseNow = TAIL_ON;
  const tailBase = (c) => { if (!c) return; c.userData.tailBase = tailBaseNow; if (!c.userData.braking) c.userData.tail.emissiveIntensity = tailBaseNow; };
  function setPlayer(style, r, g, b) {
    const look = W3.carLook(carInfo || { name: ["sedan", "retro", "sport", "classic", "hatch"][style] || "sedan" });
    const key = `${look.key}|${r.toFixed(3)}|${g.toFixed(3)}|${b.toFixed(3)}`;
    if (key === lookKey) return;
    lookKey = key;
    if (player) { player.remove(cockpit); scene.remove(player); }
    if (ghost) scene.remove(ghost);
    headlights.length = 0;
    const col = new THREE.Color().setRGB(r, g, b, THREE.SRGBColorSpace);
    player = makeCar(col, look);
    const bl = new THREE.PointLight(0xff1a1a, 0, 9, 2); bl.position.set(0, 0.7, look.L / 2 + 0.6); player.add(bl); player.userData.brakeGlow = bl;
    player.add(cockpit);
    cockpit.visible = false; // next draw re-applies the cockpit look to this new body
    for (const side of [-1, 1]) {
      const l = new THREE.SpotLight(0xfff1d6, 0, 150, 0.46, 0.6, 1.5);
      l.position.set(side * 0.6, 0.65, -look.L / 2); l.target.position.set(side * 1.2, 0, -32);
      player.add(l, l.target); headlights.push(l);
    }
    scene.add(player);
    ghost = makeCar(col, look);
    // See-through ghost; its brake lights stay strong so you can see where it braked.
    ghost.traverse((o) => {
      if (!o.isMesh) return;
      const lamp = o.material === ghost.userData.tail || o.material === ghost.userData.chmsl;
      if (!lamp) { o.material = o.material.clone(); o.material.transparent = true; o.material.opacity = 0.32; o.material.depthWrite = false; }
      else { o.material.transparent = true; o.material.opacity = 0.95; }
      o.castShadow = false;
    });
    ghost.visible = false;
    scene.add(ghost);
    tailBase(player); tailBase(ghost);
  }

  function trafficCar(k) {
    while (traffic.length <= k) {
      const c = makeCar(new THREE.Color(0xffffff), TRAFFIC_LOOKS[(traffic.length * 3) % TRAFFIC_LOOKS.length]);
      trafficGroup.add(c); traffic.push(c); tailBase(c);
    }
    return traffic[k];
  }

  // 💡 Light pools: the few street lamps nearest ahead of the car get a real light at night.
  const lampHeads = [];
  const pools = Array.from({ length: 6 }, () => { const l = new THREE.PointLight(0xffd59a, 0, 28, 1.8); scene.add(l); return l; });
  let poolHeads = lampHeads; // the lamps of the world being drawn (track or town)
  // Light pools fade in and out (≈ 0.5 s) and a lamp keeps its light until it is clearly out of range
  // (hysteresis), so lights never snap on and off as the nearest-lamp set changes.
  const poolLamp = pools.map(() => null), POOL_I = 130, POOL_IN = 110, POOL_OUT = 140;
  function updatePools(night, dt = 1 / 60) {
    const fade = Math.min(1, dt * 2.2);
    if (!night || !poolHeads.length || !player) {
      pools.forEach((l, k) => { l.intensity = Math.max(0, l.intensity - POOL_I * fade); if (l.intensity === 0) poolLamp[k] = null; });
      return;
    }
    const p = player.position, dist = (h) => Math.hypot(h.pos.x - p.x, h.pos.z - p.z);
    // Keep lamps still in range; queue the nearest new ones.
    pools.forEach((l, k) => { if (poolLamp[k] && dist(poolLamp[k]) > POOL_OUT) poolLamp[k] = { ...poolLamp[k], leaving: true }; });
    const held = new Set(poolLamp.filter((h) => h && !h.leaving).map((h) => h.pos));
    const want = poolHeads.filter((h) => !held.has(h.pos) && dist(h) < POOL_IN).sort((a, b) => dist(a) - dist(b));
    pools.forEach((l, k) => {
      const h = poolLamp[k];
      if (!h && want.length) { poolLamp[k] = want.shift(); l.position.copy(poolLamp[k].pos); l.intensity = 0; }
      const target = poolLamp[k] && !poolLamp[k].leaving ? POOL_I : 0;
      l.intensity += Math.sign(target - l.intensity) * Math.min(Math.abs(target - l.intensity), POOL_I * fade);
      if (poolLamp[k] && poolLamp[k].leaving && l.intensity <= 0) { l.intensity = 0; poolLamp[k] = null; }
    });
  }

  // 🌧️ Rain: streaks in a box that moves with the camera.
  const DROPS = 2600, rainBox = [44, 22, 44];
  const rainPos = new Float32Array(DROPS * 6);
  for (let k = 0; k < DROPS; k++) { const x = (W3.hash(k) - 0.5) * rainBox[0], y = W3.hash(k + 9999) * rainBox[1], z = (W3.hash(k + 7777) - 0.5) * rainBox[2]; rainPos.set([x, y, z, x + 0.05, y - 0.55, z], k * 6); }
  const rainGeo = new THREE.BufferGeometry(); rainGeo.setAttribute("position", new THREE.BufferAttribute(rainPos, 3));
  const rain = new THREE.LineSegments(rainGeo, new THREE.LineBasicMaterial({ color: 0xb8c4d2, transparent: true, opacity: 0.38, depthWrite: false }));
  rain.frustumCulled = false; rain.visible = false; scene.add(rain);
  function updateRain(dt) {
    if (!rain.visible) return;
    const fall = dt * 16;
    for (let k = 0; k < DROPS; k++) { // each drop falls and wraps to the top of the box
      const o = k * 6; let y = rainPos[o + 1] - fall;
      if (y < 0) y += rainBox[1];
      rainPos[o + 1] = y; rainPos[o + 4] = y - 0.55;
    }
    rainGeo.attributes.position.needsUpdate = true;
    rain.position.set(camera.position.x, camera.position.y - rainBox[1] / 2, camera.position.z);
  }

  // ---------- road and scenery (rebuilt when the road changes) ----------
  let world = null, worldGroup = null, fp = null, worldBuf = 0, worldCap = 0;
  let rwBuf = 0, rwCap = 0;
  let hw = 6.1;
  function buildWorld(n) {
    if (worldCap < n * W3.STRIDE) { worldCap = n * W3.STRIDE; worldBuf = ex.sim_alloc_f32(worldCap); }
    ex.sim_world(sim, worldBuf);
    const buf = new Float32Array(ex.memory.buffer, worldBuf, n * W3.STRIDE);
    const f = W3.fingerprint(buf, n);
    if (f === fp && world) return;
    fp = f;
    world = W3.parseWorld(buf, n);
    // 📏 Per-segment road width + kerbs (ADR-0040).
    let rw = null;
    if (ex.sim_road_w) {
      if (rwCap < n * 2) { rwCap = n * 2; rwBuf = ex.sim_alloc_f32(rwCap); }
      ex.sim_road_w(sim, rwBuf);
      rw = new Float32Array(ex.memory.buffer, rwBuf, n * 2).slice();
    }
    W3.setRoadW(world, rw, hw);
    if (worldGroup) { scene.remove(worldGroup); worldGroup.traverse((o) => { if (o.geometry) o.geometry.dispose(); }); }
    worldGroup = new THREE.Group();
    const H = (i) => world.hw[i];
    const road = new THREE.Mesh(ribbon(world, (i) => [[-H(i), 0.0, 0], [H(i), 0.0, 1]], 24), asphalt);
    road.receiveShadow = true;
    // Kerbs only where the track has them (a flat zero-width strip elsewhere).
    const kL = new THREE.Mesh(ribbon(world, (i) => W3.kerbAt(world, i, -1) ? [[-H(i) - 1.3, 0.0, 0], [-H(i) - 1.2, 0.05, 0.1], [-H(i), 0.05, 1]] : [[-H(i), 0, 0], [-H(i), 0, 0.1], [-H(i), 0, 1]], 8), kerb);
    const kR = new THREE.Mesh(ribbon(world, (i) => W3.kerbAt(world, i, 1) ? [[H(i), 0.05, 0], [H(i) + 1.2, 0.05, 0.9], [H(i) + 1.3, 0.0, 1]] : [[H(i), 0, 0], [H(i), 0, 0.9], [H(i), 0, 1]], 8), kerb);
    for (const m of [kL, kR]) m.receiveShadow = true;
    // A short grass skirt down from each outer edge: where the ground grid (5 m cells) cannot follow a
    // steep road, the gap under the edge reads as a bank instead of a floating road.
    if (!skirtMat) { skirtMat = terrainMat.clone(); skirtMat.side = THREE.DoubleSide; }
    const edge = (i, side) => (W3.kerbAt(world, i, side) ? H(i) + 1.3 : H(i)) * side;
    const sL = new THREE.Mesh(ribbon(world, (i) => [[edge(i, -1), 0, 0], [edge(i, -1) - 0.6, -3.5, 1]], 8), skirtMat);
    const sR = new THREE.Mesh(ribbon(world, (i) => [[edge(i, 1), 0, 0], [edge(i, 1) + 0.6, -3.5, 1]], 8), skirtMat);
    worldGroup.add(road, kL, kR, sL, sR, terrainMesh(W3.terrain(world, { clear: world.hwMax + 8 })));
    // A wide ring of ground past the terrain grid, at the mean height.
    let minY = Infinity; for (let i = 0; i < n; i++) minY = Math.min(minY, world.py[i]);
    const ground = new THREE.Mesh(new THREE.CircleGeometry(6000, 48), grass);
    ground.rotation.x = -Math.PI / 2; ground.position.y = minY - 2.5; ground.receiveShadow = true;
    worldGroup.add(ground);
    buildProps(worldGroup);
    scene.add(worldGroup);
  }

  const propMats = {
    leaf: new THREE.MeshStandardMaterial({ color: 0x24502a, roughness: 0.95 }),
    palm: new THREE.MeshStandardMaterial({ color: 0x2f7a33, roughness: 0.9 }),
    bark: new THREE.MeshStandardMaterial({ color: 0x5a3e2b, roughness: 1 }),
    metal: new THREE.MeshStandardMaterial({ color: 0x8b9096, metalness: 0.8, roughness: 0.35 }),
    white: new THREE.MeshStandardMaterial({ color: 0xf2f2f0, roughness: 0.6 }),
    lampHead: new THREE.MeshStandardMaterial({ color: 0xfff2d0, emissive: 0xffd28a, emissiveIntensity: 0.2 }),
    concrete: new THREE.MeshStandardMaterial({ color: 0x9a9690, roughness: 0.9 }),
    seats: new THREE.MeshStandardMaterial({ color: 0x2f5fb3, roughness: 0.7 }),
  };
  const texCache = new Map();
  const cachedTex = (key, make) => { if (!texCache.has(key)) texCache.set(key, make()); return texCache.get(key); };

  function buildProps(group) {
    const by = {};
    for (const p of world.props) (by[p.kind] = by[p.kind] || []).push(p);
    const placeAt = (o, p, extraOff = 0) => {
      const side = Math.sign(p.off) || 1;
      const q = W3.at(world, p.i, p.off * W3.hwAt(world, p.i, hw) + side * extraOff);
      o.position.set(q.x, q.y, q.z);
      o.rotation.set(0, q.yaw, 0);
      return q;
    };
    const sc = (o, p, a, b) => { const k = a + W3.hash(p.i * 2 + p.slot) * (b - a); o.scale.set(k, k, k); };
    // 🌲 Pines: trunk + two cones.
    const pines = by.pine || [];
    const trunkG = new THREE.CylinderGeometry(0.18, 0.28, 2.4, 7); trunkG.translate(0, 1.2, 0);
    const coneG = new THREE.ConeGeometry(2.3, 6.5, 9); coneG.translate(0, 5.2, 0);
    const cone2G = new THREE.ConeGeometry(1.6, 4.2, 9); cone2G.translate(0, 7.6, 0);
    const pinePlace = (o, p) => { placeAt(o, p, 4); sc(o, p, 0.8, 1.5); o.rotation.y = W3.hash(p.i) * TAU; };
    [instanced(trunkG, propMats.bark, pines, pinePlace), instanced(coneG, propMats.leaf, pines, pinePlace), instanced(cone2G, propMats.leaf, pines, pinePlace)].forEach((m) => m && group.add(m));
    // 🌴 Palms: tall trunk + flat crown.
    const palms = by.palm || [];
    const ptG = new THREE.CylinderGeometry(0.16, 0.3, 9, 7); ptG.translate(0, 4.5, 0);
    const crownG = new THREE.SphereGeometry(2.6, 10, 6); crownG.scale(1, 0.32, 1); crownG.translate(0, 9.1, 0);
    const palmPlace = (o, p) => { placeAt(o, p, 3); sc(o, p, 0.85, 1.25); o.rotation.y = W3.hash(p.i) * TAU; };
    [instanced(ptG, propMats.bark, palms, palmPlace), instanced(crownG, propMats.palm, palms, palmPlace)].forEach((m) => m && group.add(m));
    // 💡 Lamps: pole, arm over the road side, glowing head.
    const lamps = by.lamp || [];
    const poleG = new THREE.CylinderGeometry(0.09, 0.14, 9, 8); poleG.translate(0, 4.5, 0);
    const armG = new THREE.BoxGeometry(2.2, 0.1, 0.1); armG.translate(-1.0, 8.9, 0);
    const headG = new THREE.BoxGeometry(0.8, 0.14, 0.32); headG.translate(-2.0, 8.8, 0);
    const lampPlace = (o, p) => { const q = placeAt(o, p, 1); o.rotation.y = q.yaw + (p.off > 0 ? 0 : Math.PI); };
    [instanced(poleG, propMats.metal, lamps, lampPlace), instanced(armG, propMats.metal, lamps, lampPlace), instanced(headG, propMats.lampHead, lamps, lampPlace, false)].forEach((m) => m && group.add(m));
    lampHeads.length = 0;
    const lo = new THREE.Object3D();
    for (const p of lamps) { lampPlace(lo, p); lo.updateMatrix(); lampHeads.push({ i: p.i, pos: new THREE.Vector3(-2.0, 8.6, 0).applyMatrix4(lo.matrix) }); }
    // ▫️ Reflector posts.
    const posts = by.post || [];
    const postG = new THREE.BoxGeometry(0.12, 1.0, 0.12); postG.translate(0, 0.5, 0);
    const pm = instanced(postG, propMats.white, posts, (o, p) => placeAt(o, p, 0.4), false); if (pm) group.add(pm);
    // 🪧 Billboards: one mesh per ad face (few of them).
    (by.billboard || []).forEach((p, k) => {
      const o = new THREE.Group(); placeAt(o, p, 5);
      const ad = ADS[Math.floor(W3.hash(p.i) * ADS.length)];
      const face = new THREE.Mesh(new THREE.PlaneGeometry(8, 3), new THREE.MeshStandardMaterial({ map: cachedTex("ad" + ad[0], () => adTex(ad)), roughness: 0.6, emissive: 0xffffff, emissiveIntensity: 0.05, emissiveMap: cachedTex("ad" + ad[0], () => adTex(ad)) }));
      face.position.y = 5.2; face.castShadow = true;
      const back = new THREE.Mesh(new THREE.BoxGeometry(8.2, 3.2, 0.2), propMats.metal); back.position.set(0, 5.2, -0.12);
      for (const x of [-2.8, 2.8]) { const leg = new THREE.Mesh(new THREE.BoxGeometry(0.2, 3.8, 0.2), propMats.metal); leg.position.set(x, 1.9, -0.12); o.add(leg); }
      o.add(face, back); group.add(o);
    });
    // 🛑 Brake boards (3·2·1), 🔢 turn signs, 🟨 sector signs: textured panels on a post.
    const panel = (p, tex, w, h, extra = 1.5) => {
      const o = new THREE.Group(); placeAt(o, p, extra);
      const f = new THREE.Mesh(new THREE.PlaneGeometry(w, h), new THREE.MeshStandardMaterial({ map: tex, roughness: 0.5, emissive: 0xffffff, emissiveIntensity: 0.06, emissiveMap: tex }));
      f.position.y = 1.2 + h / 2; f.castShadow = true;
      const pole = new THREE.Mesh(new THREE.BoxGeometry(0.1, 1.2 + h / 2, 0.1), propMats.metal); pole.position.set(0, (1.2 + h / 2) / 2, -0.06);
      o.add(f, pole); group.add(o);
    };
    (by.board || []).forEach((p) => panel(p, cachedTex("b" + p.n, () => boardTex(p.n)), 1.6, 1.6));
    (by.turn || []).forEach((p) => panel(p, cachedTex("t" + p.n, () => signTex("T" + p.n, "#121212", "#f2f2f2")), 2.2, 2.2, 2));
    (by.sector || []).forEach((p) => panel(p, cachedTex("s" + p.n, () => signTex("S" + p.n, "#f5b400", "#121212")), 2.2, 2.2, 2));
    // 🏟️ Landmarks: grandstand, gantry over the road, water tower, big board, flags, marshal tower.
    (by.landmark || []).forEach((p) => {
      const o = new THREE.Group(); const q = placeAt(o, p, 6);
      const style = p.n % 6;
      if (style === 0) {
        const side = Math.sign(p.off) || 1; // face the road: local +z points back across the track
        o.rotation.y = Math.atan2(-q.rx * side, -q.rz * side);
        for (let r = 0; r < 6; r++) { const step = new THREE.Mesh(new THREE.BoxGeometry(40, 0.8, 1.6), r % 2 ? propMats.seats : propMats.concrete); step.position.set(0, 0.4 + r * 0.8, -r * 1.6); o.add(step); }
        const roof = new THREE.Mesh(new THREE.BoxGeometry(42, 0.3, 11), propMats.white); roof.position.set(0, 9, -4.5); o.add(roof);
      } else if (style === 1) {
        const c0 = W3.at(world, p.i, 0); o.position.set(c0.x, c0.y, c0.z);
        const gw = W3.hwAt(world, p.i, hw);
        for (const x of [-(gw + 3), gw + 3]) { const leg = new THREE.Mesh(new THREE.BoxGeometry(0.8, 7, 0.8), propMats.concrete); leg.position.set(x, 3.5, 0); o.add(leg); }
        const beam = new THREE.Mesh(new THREE.BoxGeometry(gw * 2 + 8, 1.6, 1.2), new THREE.MeshStandardMaterial({ map: cachedTex("adg", () => adTex(ADS[1])), roughness: 0.5 })); beam.position.y = 7.6; o.add(beam);
      } else if (style === 2) {
        for (const [x, z] of [[-2, -2], [2, -2], [-2, 2], [2, 2]]) { const leg = new THREE.Mesh(new THREE.CylinderGeometry(0.15, 0.15, 14, 6), propMats.metal); leg.position.set(x, 7, z); o.add(leg); }
        const tank = new THREE.Mesh(new THREE.CylinderGeometry(4, 4, 5, 20), propMats.white); tank.position.y = 16; o.add(tank);
      } else if (style === 3) {
        const ad = ADS[(p.n + 2) % ADS.length];
        const f = new THREE.Mesh(new THREE.PlaneGeometry(16, 6), new THREE.MeshStandardMaterial({ map: cachedTex("adL" + ad[0], () => adTex(ad)), roughness: 0.5, emissive: 0xffffff, emissiveIntensity: 0.08, emissiveMap: cachedTex("adL" + ad[0], () => adTex(ad)) }));
        f.position.y = 8; o.add(f);
        for (const x of [-6, 6]) { const leg = new THREE.Mesh(new THREE.BoxGeometry(0.4, 8, 0.4), propMats.metal); leg.position.set(x, 4, -0.2); o.add(leg); }
      } else if (style === 4) {
        ["#ff5500", "#f2f2f2", "#1f6feb", "#f5b400"].forEach((c, k) => {
          const pole = new THREE.Mesh(new THREE.CylinderGeometry(0.06, 0.08, 9, 6), propMats.metal); pole.position.set(k * 3 - 4.5, 4.5, 0); o.add(pole);
          const flag = new THREE.Mesh(new THREE.PlaneGeometry(1.8, 1.1), new THREE.MeshStandardMaterial({ color: c, side: THREE.DoubleSide, roughness: 0.8 })); flag.position.set(k * 3 - 3.6, 8.3, 0); o.add(flag);
        });
      } else {
        for (const [x, z] of [[-1.2, -1.2], [1.2, -1.2], [-1.2, 1.2], [1.2, 1.2]]) { const leg = new THREE.Mesh(new THREE.BoxGeometry(0.2, 5, 0.2), propMats.metal); leg.position.set(x, 2.5, z); o.add(leg); }
        const hut = new THREE.Mesh(new THREE.BoxGeometry(3, 2.4, 3), propMats.white); hut.position.y = 6.2; o.add(hut);
        const win = new THREE.Mesh(new THREE.PlaneGeometry(2.4, 0.9), glassMat); win.position.set(0, 6.5, 1.51); o.add(win);
      }
      o.traverse((m) => { if (m.isMesh) { m.castShadow = true; m.receiveShadow = true; } });
      void q;
      group.add(o);
    });
  }

  // ---------- weather / time ----------
  let envIx = -1;
  function applyEnv(i) {
    if (i === envIx) return;
    envIx = i;
    const e = W3.env(i);
    const sky = skyTex(e);
    sky.mapping = THREE.EquirectangularReflectionMapping;
    if (scene.background && scene.background.dispose) scene.background.dispose();
    scene.background = sky;
    scene.environment = sky;
    scene.environmentIntensity = e.night ? 0.25 : 0.8;
    scene.fog = new THREE.Fog(e.fog, e.fogNear, e.fogFar);
    hemi.color.set(e.hemiSky); hemi.groundColor.set(e.hemiGround); hemi.intensity = e.hemiI;
    sun.color.set(e.sunColor); sun.intensity = e.sunI;
    renderer.toneMappingExposure = e.exposure;
    glow.strength.value = e.bloom;
    glow.threshold.value = e.night ? 0.96 : 0.82; // at night only the brightest points glow (no 'buildings on fire')
    asphalt.roughness = e.wet ? 0.28 : 0.9;
    asphalt.metalness = e.wet ? 0.15 : 0;
    asphalt.color.set(e.wet ? "#9a9a9a" : "#ffffff");
    propMats.lampHead.emissiveIntensity = e.night ? 1.3 : 0.2;
    headMat.emissiveIntensity = e.night || e.wet || e.name === "fog" ? 3 : 0.4;
    // Tail lamps glow brighter in the dark; braking always wins (setBrake).
    tailBaseNow = e.night || e.wet || e.name === "fog" ? 2.4 : TAIL_ON;
    for (const c of [player, ghost, ...traffic]) tailBase(c);
    for (const l of headlights) l.intensity = e.night ? 1400 : e.wet || e.name === "fog" ? 250 : 0;
    rain.visible = !!e.wet;
  }

  // ---------- size ----------
  function resize() {
    const r = screen.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(320, Math.round(r.width)), h = Math.max(180, Math.round(r.height));
    if (canvas._w === w && canvas._h === h && canvas._d === dpr) return;
    canvas._w = w; canvas._h = h; canvas._d = dpr;
    renderer.setPixelRatio(dpr);
    renderer.setSize(w, h, false);
    camera.aspect = w / h; camera.updateProjectionMatrix();
  }
  const ro = typeof ResizeObserver === "function" ? new ResizeObserver(resize) : null;
  if (ro) ro.observe(screen);
  resize();

  // ---------- per frame ----------
  const pose = new Float32Array(W3.POSE_LEN);
  const poseBuf = ex.sim_alloc_f32(W3.POSE_LEN);
  const trafBuf = ex.sim_alloc_f32(MAX_TRAFFIC * W3.TRAFFIC_STRIDE);
  let lastX = null, yawOff = 0, wheelSpin = 0, frames = 0, camPos = null;
  const tmp = new THREE.Vector3(), look = new THREE.Vector3();

  function placeCar(obj, s, xm, yaw, pitch) {
    const q = W3.at(world, s, xm);
    obj.position.set(q.x, q.y, q.z);
    obj.rotation.set(pitch, q.yaw + yaw, 0, "YXZ");
    return q;
  }

  // 👓 🤢 Calm camera (ADR-0048, comfort.js): no crash shake, FOV −10°, and a steady horizon (the look
  // point's height above the eye eases slowly instead of following every crest). Up stays world-up: no roll.
  const CF0 = { camFov: (f) => f, camShake: () => 1, look: (p, t) => t };
  const CF = { camFov: (f) => (window.Comfort || CF0).camFov(f), camShake: () => (window.Comfort || CF0).camShake(), look: (p, t, dt) => (window.Comfort || CF0).look(p, t, dt) };
  let lookDy = null;
  function steadyLook(dt) {
    camera.up.set(0, 1, 0);
    lookDy = CF.look(lookDy, look.y - camera.position.y, dt);
    look.y = camera.position.y + lookDy;
  }

  let ghostLast = null, ghostV = 0, ghostBrakeT = 0;
  function drawTrack(dt, ext) {
    const n = ex.sim_world_len(sim);
    if (!n) return false;
    if (!world || frames % 30 === 0) buildWorld(n);
    if (worldGroup) worldGroup.visible = true;
    poolHeads = lampHeads;
    frames++;
    ex.sim_pose(sim, poseBuf);
    pose.set(new Float32Array(ex.memory.buffer, poseBuf, W3.POSE_LEN));
    const [s, x, kmh, camIx, envI, crash, , gOn, gS, gX, halfW, wheelDeg, style, r, g, b] = pose;
    hw = halfW || hw;
    applyEnv(envI | 0);
    setPlayer(style | 0, r, g, b);

    // Car yaw from its sideways speed (the sim is a lateral offset on a road, not a free body).
    const v = Math.max(1, kmh / 3.6);
    const xm = x * W3.hwAt(world, s, hw);
    if (lastX !== null && dt > 0) {
      const lat = (xm - lastX) / dt;
      const target = Math.max(-0.5, Math.min(0.5, Math.atan2(lat, v)));
      yawOff += (target - yawOff) * Math.min(1, dt * 8);
    }
    lastX = xm;
    const pitch = Math.atan(W3.grade(world, s)) * 0.9;
    const q = placeCar(player, s, xm, -yawOff, pitch);
    wheelSpin -= (kmh / 3.6 / 0.33) * dt;
    const steerRad = Number.isFinite(wheelDeg) ? (wheelDeg / 450) * 0.6 : 0;
    for (const w of player.userData.wheels) { w.spin.rotation.x = wheelSpin; if (w.front) w.hub.rotation.y = -steerRad; }
    cockpit.userData.wheel.rotation.z = Number.isFinite(wheelDeg) ? (-wheelDeg * Math.PI) / 180 : 0;

    // 🛑 Brake lights: yours follow the brake pedal; the ghost's follow its own slowing down
    // (the ghost recording has no pedal channel): over 2.5 m/s² of deceleration = braking.
    const braking = (ext.brake || 0) > 0.05;
    setBrake(player, braking);
    setBlink(player, 0, false);
    if (player.userData.brakeGlow) player.userData.brakeGlow.intensity = braking ? (W3.env(envIx).night ? 6 : 2) : 0;
    ghost.visible = gOn > 0.5;
    if (ghost.visible) {
      placeCar(ghost, gS, gX * W3.hwAt(world, gS, hw), 0, 0);
      const segM = world.length / world.n;
      if (ghostLast !== null && dt > 0) {
        let ds = gS - ghostLast; if (ds < -world.n / 2) ds += world.n; if (ds > world.n / 2) ds -= world.n;
        const v = (ds * segM) / dt, a = (v - ghostV) / dt;
        ghostV += (v - ghostV) * Math.min(1, dt * 6);
        if (a < -2.5 && ghostV > 3) ghostBrakeT = 0.25; else ghostBrakeT = Math.max(0, ghostBrakeT - dt);
      }
      ghostLast = gS;
      setBrake(ghost, ghostBrakeT > 0);
    } else { ghostLast = null; ghostV = 0; }

    const k = ex.sim_traffic3d(sim, trafBuf, MAX_TRAFFIC);
    const tb = new Float32Array(ex.memory.buffer, trafBuf, MAX_TRAFFIC * W3.TRAFFIC_STRIDE);
    for (let i = 0; i < Math.max(k, traffic.length); i++) {
      if (i >= k) { traffic[i].visible = false; continue; }
      const o = i * W3.TRAFFIC_STRIDE, c = trafficCar(i);
      const ahead = ((tb[o] - s) % world.n + world.n) % world.n;
      c.visible = ahead < 900 || ahead > world.n - 60; // segments: ~1 km ahead, ~65 m behind
      if (!c.visible) continue;
      placeCar(c, tb[o], tb[o + 1] * W3.hwAt(world, tb[o], hw), 0, Math.atan(W3.grade(world, tb[o])) * 0.9);
      c.userData.paint.color.setRGB(tb[o + 2], tb[o + 3], tb[o + 4], THREE.SRGBColorSpace);
    }

    // Camera.
    const preset = W3.cam(camIx | 0);
    const cock = !!preset.cockpit;
    cockpitLook(cock); // driver's seat: no mirrors in your face, satin hood (no sun glare)
    camera.fov = CF.camFov(preset.fov); camera.updateProjectionMatrix(); // 👓 🤢 calm: −10° (ADR-0048)
    const shake = crash > 0 ? (Math.random() - 0.5) * crash * 0.25 * CF.camShake() : 0;
    if (cock) {
      // Driver's eye (left seat), looking down the car's own axis.
      player.updateMatrixWorld();
      camera.position.copy(player.localToWorld(tmp.set(-0.36, preset.up, preset.behind)));
      look.copy(player.localToWorld(new THREE.Vector3(-0.36, preset.lookUp, -preset.ahead)));
      camPos = null;
    } else {
      // Chase cameras follow the road direction (not the car's slide) and ease in.
      const back = W3.at(world, s - preset.behind / ((world.length / world.n) || 1), xm * 0.85);
      tmp.set(back.x, Math.max(back.y, q.y) + preset.up, back.z);
      if (!camPos || camPos.distanceTo(tmp) > 30) camPos = tmp.clone();
      camPos.lerp(tmp, Math.min(1, dt * 10));
      camera.position.copy(camPos);
      const ah = W3.at(world, s + preset.ahead / ((world.length / world.n) || 1), xm * 0.6);
      look.set(ah.x, ah.y + preset.lookUp, ah.z);
    }
    camera.position.y += shake;
    steadyLook(dt);
    camera.lookAt(look);

    endFrame(dt);
    return true;
  }

  // Shared end of a frame: sun + shadow box follow the car, light pools, rain, render.
  function endFrame(dt) {
    const e = W3.env(envIx);
    sun.position.set(player.position.x + e.sun[0] * 120, player.position.y + e.sun[1] * 120 + 20, player.position.z + e.sun[2] * 120);
    sun.target.position.copy(player.position);
    updatePools(!!e.night, dt);
    updateRain(dt);
    resize();
    renderer.info.reset();
    pipeline.render();
    // ⚡ ADR-0019 P0: per-frame draw calls / triangles, GPU ms averaged over the last 30 frames.
    stats.calls = renderer.info.render.drawCalls; stats.tris = renderer.info.render.triangles; stats.frames++;
    if (stats.frames % 30 === 0 && renderer.backend.trackTimestamp && !stats.busy) {
      stats.busy = true;
      renderer.resolveTimestampsAsync("render").then((ms) => { if (Number.isFinite(ms)) stats.gpu = ms / 30; }).catch(() => {}).finally(() => { stats.busy = false; });
    }
  }
  const stats = { calls: 0, tris: 0, gpu: null, frames: 0, busy: false };

  // Cockpit look on the player's body (mirrors hidden, satin hood) when the camera changes.
  function cockpitLook(cock) {
    if (cockpit.visible !== cock) {
      for (const m of player.userData.mirrors) m.visible = !cock;
      const pm = player.userData.paint;
      pm.clearcoat = cock ? 0.15 : 1; pm.roughness = cock ? 0.55 : 0.3; pm.metalness = cock ? 0.2 : 0.45;
    }
    cockpit.visible = cock;
  }


  // One entry point: the track. false = draw classic.
  function draw(dt, ext = {}) {
    return drawTrack(dt, ext);
  }

  // Console handle for debugging: window.__r3d.scene / .camera / .world() / .info().
  window.__r3d = { scene, camera, renderer, world: () => world, info: () => ({ backend, segs: world && world.n, props: world && world.props.length, cam: camera.position.toArray().map((v) => +v.toFixed(1)), calls: stats.calls, tris: stats.tris, gpuMs: stats.gpu == null ? null : +stats.gpu.toFixed(2) }) };
  function setVisible(on) { canvas.hidden = !on; }
  function setCarInfo(info) { carInfo = info || null; lookKey = ""; }
  function dispose() { if (ro) ro.disconnect(); renderer.dispose(); canvas.remove(); }
  return { draw, setVisible, setCarInfo, dispose, backend, canvas };
}
