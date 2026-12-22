// Speak into the phone page with a fake microphone that plays a WAV file.
// usage: node phone-voice.cjs <pair-url> <speech.wav> <out-dir> [expected-tool-text]
// The spoken text must come back, be sent, and lead to the expected action.
// EXPECT_APPROVAL=1: the PC asks before every change, so speaking alone must not act.
const { chromium, devices } = require("playwright");
const fs = require("fs"), path = require("path");
const [url, wav, out = "screenshots/voice", want = "dark mode"] = process.argv.slice(2);
fs.mkdirSync(out, { recursive: true });
(async () => {
  const browser = await chromium.launch({
    ...(process.env.CHROME_PATH ? { executablePath: process.env.CHROME_PATH } : {}),
    args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", `--use-file-for-fake-audio-capture=${path.resolve(wav)}%noloop`],
  });
  const ctx = await browser.newContext({ ...devices["Pixel 7"], permissions: ["microphone"] });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  const shot = (n) => page.screenshot({ path: `${out}/${n}.png` });
  const step = async (name, fn) => {
    process.stdout.write(`- ${name} … `);
    try { await fn(); } catch (e) { await shot("phone-failed").catch(() => {}); throw e; }
    console.log("ok");
  };
  const idle = () => page.waitForSelector("#voiceBar.hidden", { state: "attached", timeout: 90000 });

  await step("pair", async () => { await page.goto(url); await page.waitForSelector("#dot.on", { timeout: 30000 }); await page.waitForTimeout(500); });
  const before = await page.locator(".msg.user").count();
  const toolsBefore = await page.locator(".tool.ok").count();
  await step("tap and speak; stops by itself", async () => {
    await page.click("#micBtn");
    await page.waitForSelector("#micBtn.listening", { timeout: 15000 });
    await page.waitForFunction(() => document.getElementById("voiceLevel").value > 0.02, null, { timeout: 15000 });
    await shot("phone-1-listening");
    await page.waitForSelector("#micBtn:not(.listening)", { timeout: 30000 });
  });
  await step("the words are sent and acted on", async () => {
    await idle();
    await page.waitForFunction((n) => document.querySelectorAll(".msg.user").length > n, before, { timeout: 15000 });
    console.log("heard:", JSON.stringify(await page.locator(".msg.user").last().innerText()));
    if (process.env.EXPECT_APPROVAL) {
      const allow = page.locator(".confirm button:has-text('Allow')").last();
      await allow.waitFor({ timeout: 20000 });
      if ((await page.locator(".tool.ok").count()) !== toolsBefore) throw new Error("acted before the approval");
      await shot("phone-1b-approval");
      await allow.click();
    }
    await page.waitForFunction((n) => document.querySelectorAll(".tool.ok").length > n, toolsBefore, { timeout: 20000 });
    const t = await page.locator(".tool.ok").last().innerText();
    if (!t.toLowerCase().includes(want)) throw new Error(`expected "${want}", got "${t}"`);
    await page.waitForSelector("#sendBtn:has-text('Send')", { timeout: 20000 });
    await shot("phone-2-done");
  });
  await step("cancel sends nothing", async () => {
    const n = await page.locator(".msg.user").count();
    await page.click("#micBtn"); await page.waitForSelector("#micBtn.listening", { timeout: 15000 });
    await page.waitForTimeout(700);
    await page.click("#voiceCancel"); await idle(); await page.waitForTimeout(2500);
    if ((await page.locator(".msg.user").count()) !== n) throw new Error("a cancelled recording was sent");
  });
  await step("spoken words join typed text without sending", async () => {
    const n = await page.locator(".msg.user").count();
    await page.fill("#input", "Please");
    await page.evaluate(() => { const real = window.onTranscript; window.onTranscript = (m) => { window.__got = m; real(m); }; });
    await page.click("#micBtn"); await page.waitForSelector("#micBtn.listening", { timeout: 15000 });
    await page.waitForTimeout(1500); await page.click("#micBtn"); // tap again = done
    await page.waitForFunction(() => window.__got, null, { timeout: 90000 });
    await page.waitForTimeout(300);
    const v = await page.inputValue("#input");
    if (!v.startsWith("Please")) throw new Error("typed text lost: " + v);
    if ((await page.locator(".msg.user").count()) !== n) throw new Error("half-typed text was sent");
    await page.fill("#input", "");
  });
  await step("speak a task on the live screen", async () => {
    await page.click("#screenBtn");
    await page.click("#taskMic"); await page.waitForSelector("#taskMic.listening", { timeout: 15000 });
    await page.waitForSelector("#askPane #voiceBar:not(.hidden)");
    await shot("phone-3-live-screen");
    await idle();
    await page.waitForFunction((n) => document.querySelectorAll(".msg.user").length > n, before + 1, { timeout: 15000 });
    await shot("phone-4-live-screen-sent");
  });
  await browser.close();
  if (errors.length) { console.error("page errors:\n" + errors.join("\n")); process.exit(1); }
  console.log("phone voice passed");
})().catch((e) => { console.error(e); process.exit(1); });
