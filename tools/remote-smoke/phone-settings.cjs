// Drive the phone Settings screen against the real WinAssist (Linux or Windows).
// usage: node phone-settings.cjs <pair-url> <out-dir> <expected-folder-to-add>
// On Windows (WINDOWS=1) it also expects the settings tools to really work:
// dark mode and taskbar alignment are changed from the phone, and the caller
// checks the registry afterwards.
const { chromium, devices } = require("playwright");
const fs = require("fs");
const path = require("path");
const [url, out = "screenshots/phone-settings", folder] = process.argv.slice(2);
if (!url || !folder) { console.error("usage: node phone-settings.cjs <pair-url> <out-dir> <folder>"); process.exit(2); }
const onWindows = process.env.WINDOWS === "1";
fs.mkdirSync(out, { recursive: true });

(async () => {
  const browser = await chromium.launch(process.env.CHROME_PATH ? { executablePath: process.env.CHROME_PATH } : {});
  const ctx = await browser.newContext({ ...devices["Pixel 7"] });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  const shot = (n, full = false) => page.screenshot({ path: `${out}/${n}.png`, fullPage: full });
  const step = async (name, fn) => { process.stdout.write(`- ${name} … `); await fn(); console.log("ok"); };
  const statusOf = (s) => page.locator(`.status[data-for="${s}"]`);
  const waitStatus = async (s, re, timeout = 20000) => {
    await page.waitForFunction(([sel, src]) => { const e = document.querySelector(sel); return e && new RegExp(src).test(e.textContent); }, [`.status[data-for="${s}"]`, re.source], { timeout });
    return statusOf(s).textContent();
  };

  await step("pair", async () => {
    await page.goto(url);
    await page.waitForSelector("#dot.on", { timeout: 20000 });
  });

  await step("reply streams in as it is written", async () => {
    await page.fill("#input", "Explain streaming");
    await page.click("#sendBtn");
    const bubble = page.locator(".msg.assistant").last();
    await page.waitForFunction(() => { const b = [...document.querySelectorAll(".msg.assistant")].pop(); return b && b.textContent.length > 0; }, null, { timeout: 20000 });
    const early = (await bubble.textContent()).length;
    await shot("00-streaming");
    await page.waitForFunction(() => { const b = [...document.querySelectorAll(".msg.assistant")].pop(); return b && b.textContent.endsWith("is done."); }, null, { timeout: 20000 });
    const full = (await bubble.textContent()).length;
    if (!(early < full)) throw new Error(`no streaming seen (${early} then ${full} chars)`);
    const n = await page.$$eval(".msg.assistant", (b) => b.filter((x) => x.textContent.startsWith("Streaming means")).length);
    if (n !== 1) throw new Error("reply shown " + n + " times");
  });

  await step("open Settings, This PC tab loads", async () => {
    await page.click("#setBtn");
    await page.waitForSelector("#settings:not(.hidden)");
    // Every section finishes loading: either real values or a clear message.
    for (const s of ["appearance", "sound", "brightness", "wifi", "bt"]) {
      await page.waitForFunction((sel) => { const e = document.querySelector(sel); return e && !/Working/.test(e.textContent); }, `.status[data-for="${s}"]`, { timeout: 30000 });
    }
    await shot("01-this-pc", true);
  });

  if (onWindows) {
    await step("switch to dark mode from the phone", async () => {
      await page.click("#themeDark");
      await waitStatus("appearance", /Done/);
      await page.waitForSelector("#themeDark.on", { timeout: 10000 });
    });
    await step("accent colour from the phone", async () => {
      await page.fill("#accentPick", "#2e8b57").catch(async () => page.$eval("#accentPick", (e) => { e.value = "#2e8b57"; }));
      await page.click("#accentApply");
      await waitStatus("appearance", /Done/);
    });
    await step("taskbar icons left from the phone", async () => {
      await page.click("#tbLeft");
      await waitStatus("taskbar", /Done/);
      await page.waitForSelector("#tbLeft.on", { timeout: 10000 });
    });
    await step("built-in wallpaper from the phone", async () => {
      const n = await page.$$eval("#wallList option", (o) => o.length);
      if (n < 2) throw new Error("no built-in wallpapers listed");
      await page.selectOption("#wallList", { index: 1 });
      await page.click("#wallUse");
      await waitStatus("appearance", /Done/);
    });
  } else {
    await step("theme change reports 'not supported' cleanly", async () => {
      await page.click("#themeDark");
      const t = await waitStatus("appearance", /only available on Windows|Done/);
      if (!/Windows/.test(t)) throw new Error("unexpected: " + t);
    });
  }

  await step("upload a wallpaper photo from the phone", async () => {
    // A generated picture stands in for a photo from the camera roll.
    const png = await page.evaluate(async () => {
      const c = document.createElement("canvas"); c.width = 640; c.height = 360;
      const g = c.getContext("2d"); const gr = g.createLinearGradient(0, 0, 640, 360);
      gr.addColorStop(0, "#1e3c72"); gr.addColorStop(1, "#f7797d"); g.fillStyle = gr; g.fillRect(0, 0, 640, 360);
      g.fillStyle = "#fff"; g.font = "bold 44px sans-serif"; g.fillText("Sent from my phone", 90, 195);
      return c.toDataURL("image/png").split(",")[1];
    });
    const file = path.join(out, "phone-photo.png");
    fs.writeFileSync(file, Buffer.from(png, "base64"));
    await page.setInputFiles("#wallFile", file);
    const t = await waitStatus("appearance", onWindows ? /Wallpaper changed/ : /Wallpaper changed|only available on Windows/, 30000);
    if (onWindows && !/changed/.test(t)) throw new Error(t);
    // The picture is listed for reuse.
    await page.waitForFunction(() => [...document.querySelectorAll("#wallList option")].some((o) => o.textContent.startsWith("📱")), null, { timeout: 15000 });
    await shot("02-wallpaper-sent", true);
  });

  await step("Wi-Fi off needs approval; deny it", async () => {
    await page.click("#wifiOff");
    await page.waitForSelector("#sheet:not(.hidden)", { timeout: 15000 });
    const s = await page.textContent("#sheet");
    if (!/Wi-Fi off/i.test(s)) throw new Error("approval says: " + s);
    await shot("03-approval-sheet");
    await page.click("#sheet button:has-text('Deny')");
    await waitStatus("wifi", /Not allowed/);
    await page.waitForSelector("#sheet.hidden", { state: "attached", timeout: 5000 });
  });

  await step("WinAssist tab: change model, safety, add a folder, save", async () => {
    await page.click("#tabApp");
    await page.waitForFunction(() => document.querySelector("#cfgKind").options.length > 0, null, { timeout: 15000 });
    if ((await page.inputValue("#cfgKey")) !== "") throw new Error("key field should start empty");
    const remote = await page.textContent("#cfgRemote");
    if (!/control/.test(remote)) throw new Error("phone access summary missing");
    await page.fill("#cfgModel", "phone-picked-model");
    await page.check("#cfgAll");
    await page.fill("#cfgNewRoot", folder);
    await page.click("#cfgAddRoot");
    await shot("04-winassist-settings", true);
    await page.click("#cfgSave");
    await page.waitForFunction(() => /Changed on/.test(document.querySelector("#cfgStatus").textContent), null, { timeout: 15000 });
  });

  await step("a bad folder is refused", async () => {
    await page.fill("#cfgNewRoot", onWindows ? "C:\\no\\such\\folder" : "/no/such/folder");
    await page.click("#cfgAddRoot");
    await page.click("#cfgSave");
    await page.waitForFunction(() => /does not exist/.test(document.querySelector("#cfgStatus").textContent), null, { timeout: 15000 });
    await shot("05-bad-folder");
  });

  await page.click("#closeSettings");
  await shot("06-chat-after");
  await browser.close();
  if (errors.length) { console.error("page errors:\n" + errors.join("\n")); process.exit(1); }
  console.log("PHONE SETTINGS OK");
})().catch((e) => { console.error(e); process.exit(1); });
