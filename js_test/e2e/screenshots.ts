// 📸 README screenshots of the built Arcade page (dist/), made fresh for every release.
//
//   bun screenshots.ts <dist_dir> <out_dir>
//
// Serves <dist_dir> on a free local port, drives the page in headless Chromium with real key
// presses, and writes PNGs to <out_dir>. No network: everything comes from <dist_dir>.
import { chromium, type Page } from "playwright";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { join, resolve, extname } from "node:path";

const DIST = resolve(process.argv[2] || "../../dist");
const OUT = resolve(process.argv[3] || "../../docs/screenshots");
if (!existsSync(join(DIST, "index.html"))) { console.error(DIST + "/index.html missing · run ./build.sh first"); process.exit(2); }
mkdirSync(OUT, { recursive: true });

const TYPES: Record<string, string> = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".png": "image/png" };
const server = Bun.serve({
  port: 0, hostname: "127.0.0.1",
  fetch(req) {
    let p = new URL(req.url).pathname;
    if (p === "/") p = "/index.html";
    const f = join(DIST, p);
    if (!f.startsWith(DIST) || !existsSync(f)) return new Response("not found", { status: 404 });
    return new Response(readFileSync(f), { headers: { "content-type": TYPES[extname(f)] || "application/octet-stream" } });
  },
});
const URL0 = `http://127.0.0.1:${server.port}/`;
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function shot(page: Page, name: string, what: string, fullPage = false) {
  // Software 3D can keep the page busy: allow 90 s and one retry.
  for (let i = 0; ; i++) {
    try { await page.screenshot({ path: join(OUT, name + ".png"), fullPage, timeout: 90000 }); break; }
    catch (e) { if (i >= 1) throw e; console.error(`retrying ${name}.png`); await wait(2000); }
  }
  console.log(`📸 ${name}.png · ${what}`);
}
async function open(page: Page) {
  await page.goto(URL0);
  await page.waitForSelector('[data-d="start"]:not([hidden])', { timeout: 30000 });
  await wait(1500);
}
// Software rendering in CI is slow, so wait for game state, not wall time.
const click = (page: Page, sel: string) => page.evaluate((s) => (document.querySelector(s) as HTMLElement | null)?.click(), sel);
const kmh = (page: Page) => page.evaluate(() => Number(document.querySelector('[data-d="speed"]')?.textContent || 0));
async function gasTo(page: Page, target: number, maxMs = 120000) {
  await page.locator('[data-d="canvas"]').focus();
  await page.keyboard.down("ArrowUp");
  const t0 = Date.now();
  while ((await kmh(page)) < target && Date.now() - t0 < maxMs) await wait(250);
  await page.keyboard.up("ArrowUp");
}

const browser = await chromium.launch({ headless: true, args: ["--use-gl=swiftshader", "--enable-unsafe-swiftshader", "--autoplay-policy=no-user-gesture-required"] });
try {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 760 }, deviceScaleFactor: 1 });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => console.error("page error:", e.message));

  await open(page);
  await shot(page, "01-start", "the start screen: ▶ Drive, track chooser, controls hint");

  await click(page, '[data-d="start"]');
  await gasTo(page, 90);
  await shot(page, "02-driving", "driving: speed, lap time, best lap, traffic");

  await click(page, '[data-a="gear"]');
  await wait(300);
  await shot(page, "03-settings", "⚙️ settings: sound, camera, 3D / classic view");
  const q = page.locator('[data-s="quality"]');
  for (let i = 0; i < 3 && !/classic|🕹️|pixel/i.test((await q.textContent()) || ""); i++) { await click(page, '[data-s="quality"]'); await wait(600); }
  await click(page, '[data-a="gear"]');
  await gasTo(page, 120, 20000);
  await shot(page, "04-classic", "the classic pixel view (no 3D needed)");

  const picker = page.locator("#track-picker button, #track-picker summary, #track-picker select").first();
  if (await picker.count()) { await picker.evaluate((el) => (el as HTMLElement).click()); await wait(600); await shot(page, "05-tracks", "🏁 track chooser: real circuits and generated tracks", true); }

  // 🏁 A real circuit, then a finished lap (the lap card). The lap is driven to just before the line.
  const real = await page.evaluate(() => {
    const b = [...document.querySelectorAll("#track-picker button, #track-picker [role=option], #track-picker li")]
      .find((e) => /Lime Rock/.test(e.textContent || "")) as HTMLElement | undefined;
    b?.click(); return !!b;
  });
  if (real) {
    await wait(1500);
    await click(page, '[data-d="start"]');
    await gasTo(page, 110, 20000);
    await shot(page, "06-real-track", "🏁 a real circuit (Lime Rock Park, from OpenStreetMap)");
  }
} finally {
  await browser.close();
  server.stop(true);
}
