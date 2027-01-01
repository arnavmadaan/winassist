// The phone side of the demo: a phone-sized browser on the real phone page,
// filmed with time stamps so it can be lined up with the recording of the PC.
const { chromium, devices } = require("playwright");
const fs = require("fs");
const [url, out] = process.argv.slice(2);
fs.mkdirSync(out, { recursive: true });
const log = fs.createWriteStream(`${out}/events.txt`), now = () => Date.now() / 1000;
const mark = (...a) => { const l = [now().toFixed(3), ...a].join(" "); log.write(l + "\n"); console.log(l); };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
(async () => {
  // Scaling the whole browser films at 1072 x 2182; emulated scaling would film at 412 x 839.
  const browser = await chromium.launch({ args: ["--force-device-scale-factor=2.6"] });
  const { deviceScaleFactor, ...pixel } = devices["Pixel 7"];
  const ctx = await browser.newContext(pixel); const page = await ctx.newPage();
  const cdp = await ctx.newCDPSession(page); let n = 0;
  cdp.on("Page.screencastFrame", ({ data, metadata, sessionId }) => {
    fs.writeFile(`${out}/f${String(n).padStart(5, "0")}-${metadata.timestamp.toFixed(3)}.jpg`, Buffer.from(data, "base64"), () => {}); n++;
    cdp.send("Page.screencastFrameAck", { sessionId }).catch(() => {});
  });
  const at = async (sel) => { const b = await page.locator(sel).first().boundingBox(); return [b.x + b.width / 2, b.y + b.height / 2]; };
  const tap = async (sel) => { const [x, y] = await at(sel); mark("tap", x.toFixed(0), y.toFixed(0), sel); await wait(120); await page.click(sel); };
  const type = async (sel, text) => { await tap(sel); await wait(250); mark("type", text); await page.locator(sel).pressSequentially(text, { delay: 42 }); await wait(350); };
  await page.goto(url);
  await cdp.send("Page.startScreencast", { format: "jpeg", quality: 88, maxWidth: 1100, maxHeight: 2400 });
  await page.waitForSelector("#dot.on", { timeout: 20000 }); mark("paired"); await wait(2200);
  const idle = () => page.waitForFunction(() => !busy, null, { timeout: 40000 });
  try {
    await type("#input", "Delete the old installer"); await tap("#sendBtn");
    await page.waitForSelector(".confirm.dangerous button:has-text('Allow')", { timeout: 20000 }); mark("asks"); await wait(1800);
    await tap(".confirm.dangerous button:has-text('Allow')"); await wait(1500); await idle(); mark("allowed"); await wait(1500);
    await tap("#screenBtn"); await page.waitForFunction(() => document.getElementById("screenImg").naturalWidth > 0, null, { timeout: 20000 }); mark("screen"); await wait(1500);
    await type("#taskInput", "Open Notepad and write a packing list for Goa"); await tap("#taskGo"); await wait(2000); await idle(); mark("written"); await wait(2200);
    // Hold and drag the Notepad window by its title bar, from the phone.
    await tap("#modeTouch"); await wait(1200);
    const b = await page.locator("#screenImg").boundingBox();
    const pos = JSON.parse(process.env.DRAG || "[[0.5,0.15],[0.25,0.3]]").map(([x, y]) => [b.x + x * b.width, b.y + y * b.height]);
    fs.writeFileSync(`${out}/need-drag`, ""); // the PC side writes where Notepad is
    for (let i = 0; i < 20 && !fs.existsSync(`${out}/drag.json`); i++) await wait(200);
    const d = fs.existsSync(`${out}/drag.json`) ? JSON.parse(fs.readFileSync(`${out}/drag.json`, "utf8").replace(/^\uFEFF/, "")).map(([x, y]) => [b.x + x * b.width, b.y + y * b.height]) : pos;
    await page.mouse.move(...d[0]); mark("hold", ...d[0].map((v) => v.toFixed(0))); await page.mouse.down(); await wait(650);
    for (let i = 1; i <= 60; i++) { const u = i / 60, e = u < .5 ? 2 * u * u : 1 - (-2 * u + 2) ** 2 / 2, p = [0, 1].map((k) => d[0][k] + (d[1][k] - d[0][k]) * e); await page.mouse.move(...p); mark("drag", ...p.map((v) => v.toFixed(1))); await wait(28); }
    await page.mouse.up(); mark("release"); await wait(2500);
    await tap("#closeScreen"); await wait(900);
    await tap("#setBtn"); await wait(1200); await tap("#themeDark"); await wait(3500); mark("dark");
  } catch (e) { mark("FAILED", String(e).split("\n")[0]); await page.screenshot({ path: `${out}/failed.png` }); }
  await cdp.send("Page.stopScreencast").catch(() => {}); await wait(300); await browser.close(); mark("frames", n); log.end();
})();
