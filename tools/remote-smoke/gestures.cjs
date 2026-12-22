// Check that touches on the live screen become the right mouse and keyboard
// input. Runs against the demo server, which prints the input it receives.
// usage: node gestures.cjs <pair-url> <demo-log> <out-dir>
const { chromium, devices } = require("playwright");
const fs = require("fs");
const [url, log, out = "screenshots/phone-gestures"] = process.argv.slice(2);
if (!url || !log) { console.error("usage: node gestures.cjs <pair-url> <demo-log> [out-dir]"); process.exit(2); }
fs.mkdirSync(out, { recursive: true });
const seen = () => fs.readFileSync(log, "utf8").split("\n").filter((l) => l.startsWith("INPUT ")).map((l) => { const [, mon, ...j] = l.split(" "); return { mon: +mon, ...JSON.parse(j.join(" ")) }; });
const near = (a, b) => Math.abs(a - b) < 0.03;

(async () => {
  const browser = await chromium.launch(process.env.CHROME_PATH ? { executablePath: process.env.CHROME_PATH } : {});
  const page = await (await browser.newContext({ ...devices["Pixel 7"] })).newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  await page.goto(url);
  await page.waitForSelector("#dot.on", { timeout: 15000 });
  await page.click("#screenBtn");
  await page.waitForFunction(() => document.getElementById("screenImg").naturalWidth > 0);
  const cdp = await page.context().newCDPSession(page);
  const touch = (type, pts) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: pts.map(([x, y], id) => ({ x, y, id })) });
  const wait = (ms) => page.waitForTimeout(ms);
  const box = async () => page.evaluate(() => { const r = document.getElementById("screenImg").getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; });
  let b = await box();
  const at = (fx, fy) => [b.x + b.w * fx, b.y + b.h * fy];
  const tap = async (p, ms = 40) => { await touch("touchStart", [p]); await wait(ms); await touch("touchEnd", []); };
  const swipe = async (from, to, hold = 0) => {
    await touch("touchStart", [from]); await wait(hold);
    for (let i = 1; i <= 8; i++) { await touch("touchMove", [[from[0] + (to[0] - from[0]) * i / 8, from[1] + (to[1] - from[1]) * i / 8]]); await wait(25); }
    await touch("touchEnd", []);
  };
  // Run `fn` and compare the input it caused.
  const expect = async (name, fn, ok) => {
    const before = seen().length; await fn();
    let got;
    // A busy machine can take a while to deliver it; then wait for any extras.
    for (let i = 0; i < 100 && !ok(got = seen().slice(before)); i++) await wait(100);
    await wait(600); got = seen().slice(before);
    console.log(`- ${name}: ${JSON.stringify(got)}`);
    if (!ok(got)) { await page.screenshot({ path: `${out}/failed.png` }); throw new Error(name); }
  };

  await expect("watching sends no input", () => tap(at(0.5, 0.5)), (g) => g.length === 0);
  await page.click("#modeTouch"); await wait(150); b = await box();
  await page.screenshot({ path: `${out}/01-touch.png` });
  await expect("tap", () => tap(at(0.25, 0.75)), (g) => g.length === 1 && g[0].kind === "tap" && !g[0].right && near(g[0].x, 0.25) && near(g[0].y, 0.75));
  await expect("double tap is one double click", async () => { await tap(at(0.5, 0.5)); await wait(60); await tap(at(0.5, 0.5)); }, (g) => g.length === 1 && g[0].kind === "double_tap");
  await expect("hold is a right click", () => tap(at(0.5, 0.5), 600), (g) => g.length === 1 && g[0].right);
  await expect("swipe up scrolls down", () => swipe(at(0.5, 0.9), at(0.5, 0.1)), (g) => g.length > 0 && g.every((e) => e.kind === "scroll" && e.dy > 0));
  await expect("hold and move drags", () => swipe(at(0.2, 0.2), at(0.8, 0.6), 600), (g) => g.length === 1 && g[0].kind === "drag" && near(g[0].x0, 0.2) && near(g[0].x1, 0.8) && near(g[0].y1, 0.6));
  await expect("pinch zooms the picture only", async () => {
    const [cx, cy] = at(0.5, 0.5);
    await touch("touchStart", [[cx - 30, cy], [cx + 30, cy]]);
    for (let d = 40; d <= 90; d += 10) { await touch("touchMove", [[cx - d, cy], [cx + d, cy]]); await wait(20); }
    await touch("touchEnd", []);
  }, (g) => g.length === 0);
  const z = await box(); if (z.w < b.w * 2.5) throw new Error(`zoom: ${b.w} -> ${z.w}`);
  await page.screenshot({ path: `${out}/02-zoomed.png` });
  const c = at(0.6, 0.35); b = z;
  await expect("tap lands right while zoomed", () => tap(c), (g) => g.length === 1 && near(g[0].x, (c[0] - z.x) / z.w) && near(g[0].y, (c[1] - z.y) / z.h));
  await page.click("#zoomReset");
  await expect("sticky Ctrl then a letter", async () => { await page.click("[data-mod='ctrl']"); await page.click("#typeBox"); await page.keyboard.type("c"); }, (g) => g.length === 1 && g[0].key === "ctrl+c");
  await expect("typing", async () => { await page.fill("#typeBox", "héllo 👋"); await page.click("#typeGo"); }, (g) => g.length === 1 && g[0].text === "héllo 👋");
  await expect("shortcut button", () => page.click("[data-combo='alt+tab']"), (g) => g.length === 1 && g[0].key === "alt+tab");
  await page.selectOption("#monitorSel", "1"); await wait(500); b = await box();
  await expect("second monitor", () => tap(at(0.5, 0.5)), (g) => g.length === 1 && g[0].mon === 1);
  await page.screenshot({ path: `${out}/03-second-monitor.png` });
  await browser.close();
  if (errors.length) { console.error("page errors:\n" + errors.join("\n")); process.exit(1); }
  console.log("GESTURES OK");
})().catch((e) => { console.error(e); process.exit(1); });
