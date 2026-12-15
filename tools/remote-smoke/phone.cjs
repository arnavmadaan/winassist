// Drive the phone web app in a phone-sized browser against a running WinAssist
// phone server (the `demo` example, or the real app). Saves screenshots.
// usage: node phone.cjs <pair-url> <out-dir>
const { chromium, devices } = require("playwright");
const fs = require("fs");
const [url, out = "screenshots/phone"] = process.argv.slice(2);
if (!url) { console.error("usage: node phone.cjs <pair-url> [out-dir]"); process.exit(2); }
fs.mkdirSync(out, { recursive: true });

(async () => {
  const browser = await chromium.launch(process.env.CHROME_PATH ? { executablePath: process.env.CHROME_PATH } : {});
  const ctx = await browser.newContext({ ...devices["Pixel 7"] });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  const shot = (n) => page.screenshot({ path: `${out}/${n}.png` });
  const step = async (name, fn) => { process.stdout.write(`- ${name} … `); await fn(); console.log("ok"); };

  await step("pair via QR link", async () => {
    await page.goto(url);
    await page.waitForSelector("#dot.on", { timeout: 15000 });
    if (page.url().includes("#")) throw new Error("token left in URL");
    await page.waitForSelector("text=Chrome (1.2 GB)", { timeout: 5000 }).catch(() => {}); // demo history
    await shot("01-paired");
  });
  await step("chat", async () => {
    await page.fill("#input", "Switch to dark mode");
    await page.click("#sendBtn");
    await page.waitForSelector(".tool >> text=dark mode", { timeout: 15000 });
    await page.waitForFunction(() => document.querySelectorAll(".assistant").length >= 2 || document.querySelector(".assistant"), null, { timeout: 15000 });
    await page.waitForSelector("#sendBtn:has-text('Send')", { timeout: 15000 });
    await shot("02-chat");
  });
  await step("approval on the phone", async () => {
    await page.fill("#input", "Delete the old installer in Downloads");
    await page.click("#sendBtn");
    await page.waitForSelector(".confirm.dangerous button:has-text('Allow')", { timeout: 15000 });
    await shot("03-approval");
    await page.click(".confirm.dangerous button:has-text('Allow')");
    await page.waitForSelector(".confirm .done", { timeout: 10000 });
    await page.waitForSelector(".tool.ok >> text=Delete", { timeout: 15000 });
    await page.waitForSelector("#sendBtn:has-text('Send')", { timeout: 15000 });
    await shot("04-approved");
  });
  await step("reconnect resumes with device key", async () => {
    await page.reload();
    await page.waitForSelector("#dot.on", { timeout: 15000 });
    await page.waitForSelector(".tool.ok >> text=Delete", { timeout: 5000 });
  });
  await step("screen viewer", async () => {
    await page.click("#screenBtn");
    await page.waitForFunction(() => document.getElementById("screenImg").naturalWidth > 0, null, { timeout: 15000 });
    await page.waitForTimeout(800);
    await shot("05-screen");
    if (await page.isVisible("#controlLabel")) {
      await page.check("#controlToggle");
      const box = await page.locator("#screenImg").boundingBox();
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
      await page.fill("#typeBox", "hello");
      await page.press("#typeBox", "Enter");
      await page.waitForTimeout(500);
      await shot("06-control");
    }
    await page.click("#closeScreen");
  });
  if (errors.length) { console.error("page errors:\n" + errors.join("\n")); process.exit(1); }
  await browser.close();
  console.log("phone flow passed");
})().catch((e) => { console.error(e); process.exit(1); });
