// Operate the PC from the phone app against the real WinAssist: give it a task
// in an app, answer an approval over the live screen, touch and type directly,
// and use Sky on the selected text.
// usage: node control.cjs <pair-url> <out-dir>
// Linux: run WinAssist with WINASSIST_SCREEN_MOCK=1 (a pretend mail window).
// WINDOWS=1: works in the real Notepad; the caller checks what it contains.
const { chromium, devices } = require("playwright");
const fs = require("fs");
const [url, out = "screenshots/phone-control"] = process.argv.slice(2);
if (!url) { console.error("usage: node control.cjs <pair-url> [out-dir]"); process.exit(2); }
const win = process.env.WINDOWS === "1";
fs.mkdirSync(out, { recursive: true });

(async () => {
  const browser = await chromium.launch(process.env.CHROME_PATH ? { executablePath: process.env.CHROME_PATH } : {});
  const page = await (await browser.newContext({ ...devices["Pixel 7"] })).newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  const shot = (n) => page.screenshot({ path: `${out}/${n}.png` });
  const step = async (name, fn) => {
    process.stdout.write(`- ${name} … `);
    try { await fn(); } catch (e) { await shot("failed"); console.log("activity: " + await page.textContent("#activity") + " | sky: " + await page.textContent("#skyNote")); throw e; }
    console.log("ok");
  };
  const says = (re, timeout = 40000) => page.waitForFunction((s) => new RegExp(s).test(document.querySelector("#activity").textContent), re.source, { timeout });
  const ask = async (t) => { await page.click("#modeAsk"); await page.fill("#taskInput", t); await page.click("#taskGo"); };
  const idle = () => page.waitForFunction(() => document.querySelector("#taskGo").textContent === "Go", null, { timeout: 40000 });

  await step("pair and open the live screen", async () => {
    await page.goto(url);
    await page.waitForSelector("#dot.on", { timeout: 20000 });
    await page.click("#screenBtn");
    await page.waitForFunction(() => document.getElementById("screenImg").naturalWidth > 0, null, { timeout: 15000 });
  });
  await step("a task runs in an app", async () => {
    await ask(win ? "Open Notepad and write hello" : "Write a reply to this mail");
    await says(win ? /wrote your message/ : /wrote the reply/);
    await idle();
    await page.waitForTimeout(700); // let the picture catch up
    await shot("01-task-done");
  });
  await step("a risky step asks over the live screen; deny it", async () => {
    await ask(win ? "Close the window" : "Clear the inbox");
    await page.waitForSelector("#sheet:not(.hidden) button:has-text('Deny')", { timeout: 30000 });
    const t = await page.textContent("#sheet");
    if (!(win ? /Alt\+F4/ : /Delete all/).test(t)) throw new Error("approval says: " + t);
    await shot("02-approval");
    await page.click("#sheet button:has-text('Deny')");
    await says(/I didn't do that/);
    await idle();
    await page.waitForSelector("#sheet.hidden", { state: "attached" });
  });
  if (win) await step("the text really is in Notepad", async () => {
    await page.click("#modeTouch");
    await page.click("[data-combo='ctrl+a']");
    await page.waitForTimeout(500);
    await page.click("#modeSky");
    await page.waitForFunction(() => document.querySelector("#skySel").textContent.includes("Hello from my phone"), null, { timeout: 20000 });
  });
  if (win) await step("shortcuts and typing reach the app", async () => {
    await page.click("#modeTouch");
    await page.click("[data-combo='ctrl+a']");
    await page.fill("#typeBox", "hey can u send me the report by tmrw, thx");
    await page.click("#typeGo");
    await page.waitForTimeout(1500);
    await shot("03-typed");
    await page.click("[data-mod='ctrl']"); // Ctrl, then a letter
    await page.click("#typeBox");
    await page.keyboard.type("a");
    await page.waitForTimeout(700);
  });
  await step("Sky reads the selection and fixes it", async () => {
    await page.click("#modeSky");
    await page.waitForSelector("#skyActions:not(.hidden)", { timeout: 20000 });
    const sel = await page.textContent("#skySel");
    if (!sel.includes("send me the report by tmrw")) throw new Error("selection: " + sel);
    await page.click("[data-sky='fix_grammar']");
    await page.waitForFunction(() => /by tomorrow/.test(document.querySelector("#skyResult").textContent), null, { timeout: 20000 });
    await shot("04-sky-result");
  });
  await step("and puts it back", async () => {
    await page.click("#skyReplace");
    await page.waitForSelector("#skyNote.ok", { timeout: 20000 });
    await page.waitForTimeout(700);
    await shot("05-sky-replaced");
  });
  await step("the chat has the whole task", async () => {
    await page.click("#closeScreen");
    await page.waitForSelector(".tool.denied");
    await shot("06-chat");
  });
  await browser.close();
  if (errors.length) { console.error("page errors:\n" + errors.join("\n")); process.exit(1); }
  console.log("PHONE CONTROL OK");
})().catch((e) => { console.error(e); process.exit(1); });
