// 🎮 ADR-0049 end-to-end runner: a fake G29 drives the real page in headless Chromium.
// Run (after ./build.sh built server/drivesim):
//   cd js_test/e2e && bun install && bun run.ts            # every *.json script here
//   bun run.ts pedals steer                                # only these
// Each script gets its own Go server (the built binary) on a free 127.0.0.1 port with a fresh
// temp data dir (settings = the owner's measured wheel setup + the script's "settings"), its own
// browser page opened at /?fakepad<url>, and is played by static/fakepad.js inside the page.
// Exit code 0 = every check passed. Nothing binds a fixed port; the server stops after each script.
import { chromium, type Browser } from "playwright";
import { spawn, type ChildProcess } from "node:child_process";
import { createServer } from "node:net";
import { mkdtempSync, writeFileSync, readFileSync, readdirSync, existsSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const HERE = import.meta.dir;
const ROOT = resolve(HERE, "../..");
const BIN = join(ROOT, "server", "drivesim");
const Fake = require(join(ROOT, "web/fakepad.js"));

const TEST_PREFS: Record<string, string> = { "ds.render3d": "0", "ds.engineMuted": "1" };

// path: page to open (default "/"); local: localStorage set before the page runs (pages without
// prefs.js, e.g. /arcade); noServerCalls: fail on any request to /api, /laps, /progress, /settings.
type Script = { name?: string; url?: string; path?: string; local?: Record<string, string>; noServerCalls?: boolean; settings?: Record<string, unknown>; prefs?: Record<string, string>; timeout?: number; steps: any[] };

function freePort(): Promise<number> {
  return new Promise((res, rej) => {
    const s = createServer();
    s.unref();
    s.on("error", rej);
    s.listen(0, "127.0.0.1", () => {
      const port = (s.address() as any).port;
      s.close(() => res(port));
    });
  });
}

// 🕹️ ADR-0050 E2: DS_DIST=<dir> serves that static build (no Go server) and runs only the /arcade scripts.
const DIST = process.env.DS_DIST ? resolve(process.env.DS_DIST) : "";

type Srv = { base: string; dir: string; log: string[]; stop: () => Promise<unknown> };

async function startStatic(): Promise<Srv> {
  const port = await freePort();
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port,
    fetch(req) {
      let p = decodeURIComponent(new URL(req.url).pathname);
      if (p.endsWith("/")) p += "index.html";
      const file = resolve(join(DIST, p));
      if (!file.startsWith(DIST) || !existsSync(file) || !statSync(file).isFile()) return new Response("not found", { status: 404 });
      return new Response(Bun.file(file));
    },
  });
  return { base: `http://127.0.0.1:${port}`, dir: "", log: [], stop: async () => server.stop(true) };
}

async function startServer(script: Script): Promise<Srv> {
  if (DIST) return startStatic();
  const dir = mkdtempSync(join(tmpdir(), "ds-e2e-"));
  writeFileSync(join(dir, "settings.json"), JSON.stringify({ ...Fake.OWNER_SETTINGS, ...(script.settings || {}) }));
  // 🎨 Classic 2D view + 🔇 engine muted: no GPU on a CI runner, and the checks are about input wiring.
  writeFileSync(join(dir, "prefs.json"), JSON.stringify({ ...TEST_PREFS, ...(script.prefs || {}) }));
  const port = await freePort();
  const log: string[] = [];
  const proc = spawn(BIN, [], { env: { ...process.env, DRIVESIM_DATA: dir, DRIVESIM_ADDR: `127.0.0.1:${port}` }, stdio: ["ignore", "pipe", "pipe"] });
  proc.stdout!.on("data", (d) => log.push(String(d)));
  proc.stderr!.on("data", (d) => log.push(String(d)));
  const base = `http://127.0.0.1:${port}`;
  for (let i = 0; i < 100; i++) {
    if (proc.exitCode != null) throw new Error("server exited: " + log.join(""));
    const stop = () => { proc.kill(); return new Promise((r) => (proc.exitCode != null ? r(null) : proc.once("exit", r))); };
    try { if ((await fetch(base + "/static/sim.wasm", { method: "HEAD" })).ok) return { base, dir, log, stop }; } catch (_) {}
    await Bun.sleep(100);
  }
  proc.kill();
  throw new Error("server did not answer on " + base);
}

async function runOne(browser: Browser, file: string): Promise<boolean> {
  const script: Script = JSON.parse(readFileSync(file, "utf8"));
  const name = script.name || file;
  const srv = await startServer(script);
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push("pageerror: " + e.message));
  page.on("console", (m) => { if (m.type() === "error") errors.push("console: " + m.text()); });
  if (script.local) await page.addInitScript((kv) => { for (const [k, v] of Object.entries(kv)) localStorage.setItem(k, v); }, script.local);
  const calls: string[] = [];
  if (script.noServerCalls) page.on("request", (r) => { const p = new URL(r.url()).pathname; if (/^\/(api|laps|progress|settings)(\/|$)/.test(p)) calls.push(r.method() + " " + p); });
  let ok = false;
  try {
    await page.goto(`${srv.base}${DIST ? "/" : script.path || "/"}?fakepad${script.url ?? (script.path ? "" : "#drive")}`, { waitUntil: "load" });
    await page.waitForFunction(() => (window as any).__drive && (window as any).__fakepad, null, { timeout: 20000 });
    const limit = (script.timeout || 60) * 1000;
    const res: any = await Promise.race([
      page.evaluate((s) => (window as any).__fakepad.play(s), script as any),
      Bun.sleep(limit).then(() => { throw new Error(`timed out after ${limit / 1000} s`); }),
    ]);
    ok = res.ok && !calls.length;
    if (calls.length) console.log("      ✗ server calls: " + calls.slice(0, 5).join(", "));
    if (script.noServerCalls && errors.length) { ok = false; console.log("      ✗ page errors:\n        " + errors.slice(0, 8).join("\n        ")); }
    console.log(`${ok ? "ok  " : "FAIL"}  ${name}`);
    for (const r of res.results) {
      if (!r.ok || process.env.E2E_VERBOSE) console.log(`      ${r.ok ? "✓" : "✗"} t=${r.at}s ${r.note} want ${JSON.stringify(r.want)} got ${JSON.stringify(r.got)}`);
    }
  } catch (e: any) {
    console.log(`FAIL  ${name}: ${e.message}`);
  } finally {
    if (!ok && errors.length) console.log("      page errors:\n        " + errors.slice(0, 8).join("\n        "));
    await ctx.close().catch(() => {});
    await srv.stop();
    if (srv.dir) rmSync(srv.dir, { recursive: true, force: true });
  }
  return ok;
}

async function main() {
  if (DIST && !existsSync(join(DIST, "index.html"))) { console.error(DIST + "/index.html missing · run scripts/build_static.sh first"); process.exit(2); }
  if (!DIST && !existsSync(BIN)) { console.error("server/drivesim missing · run ./build.sh first"); process.exit(2); }
  // The binary embeds server/web: a page file newer than the binary means the test would run old code.
  // (DS_DIST runs need no binary: the public repo has no server/ at all.)
  const built = DIST ? 0 : statSync(BIN).mtimeMs;
  const stale = DIST ? [] : ["static", "templates"].flatMap((d) => readdirSync(join(ROOT, "server/web", d)).map((f) => join(ROOT, "server/web", d, f)))
    .filter((f) => statSync(f).isFile() && statSync(f).mtimeMs > built);
  if (stale.length) { console.error("server/drivesim is older than " + stale.map((f) => f.slice(ROOT.length + 1)).join(", ") + " · run ./build.sh (or cd server && go build -o drivesim .)"); process.exit(2); }
  const want = process.argv.slice(2);
  const files = readdirSync(HERE).filter((f) => f.endsWith(".json") && f !== "package.json" && !f.startsWith("tsconfig"))
    .filter((f) => !want.length || want.includes(f.replace(/\.json$/, "")))
    .filter((f) => !DIST || JSON.parse(readFileSync(join(HERE, f), "utf8")).path === "/arcade")
    .sort().map((f) => join(HERE, f));
  if (!files.length) { console.error("no e2e scripts matched"); process.exit(2); }
  // --use-gl=swiftshader: WebGL without a GPU (the 3D view falls back to the 2D canvas if it still fails).
  const browser = await chromium.launch({ headless: true, args: ["--use-gl=swiftshader", "--autoplay-policy=no-user-gesture-required"] });
  let fails = 0;
  try {
    for (const f of files) if (!(await runOne(browser, f))) fails++;
  } finally {
    await browser.close();
  }
  console.log(fails ? `${fails} of ${files.length} e2e scripts failed` : `all ${files.length} e2e scripts passed`);
  process.exit(fails ? 1 : 0);
}
main();
