// WinAssist phone app. Plain JS, no build step.
// Crypto: tweetnacl box (X25519 + XSalsa20-Poly1305), same as the PC side.
// Pairing link: https://<host>/#v1.<pc public key>.<one-time token>
"use strict";

const $ = (id) => document.getElementById(id);
const enc = new TextEncoder(), dec = new TextDecoder();
// In pieces: spreading a recording or a photo into one call overflows the stack.
const bin = (u8) => { let s = ""; for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000)); return s; };
const b64 = (u8) => btoa(bin(u8)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const unb64 = (s) => { s = s.replace(/-/g, "+").replace(/_/g, "/"); while (s.length % 4) s += "="; return Uint8Array.from(atob(s), (c) => c.charCodeAt(0)); };
const concat = (a, b) => { const o = new Uint8Array(a.length + b.length); o.set(a); o.set(b, a.length); return o; };

function seal(key, obj) { // key = precomputed shared key (nacl.box.before)
  const nonce = nacl.randomBytes(24);
  return b64(concat(nonce, nacl.box.after(enc.encode(JSON.stringify(obj)), nonce, key)));
}
function open(key, s) {
  const raw = unb64(s);
  const pt = nacl.box.open.after(raw.subarray(24), raw.subarray(0, 24), key);
  if (!pt) throw new Error("decrypt failed");
  return JSON.parse(dec.decode(pt));
}

// ---- storage (per origin) ----
const store = {
  get() { try { return JSON.parse(localStorage.getItem("winassist") || "null"); } catch { return null; } },
  set(v) { localStorage.setItem("winassist", JSON.stringify(v)); },
};

function deviceName() {
  const ua = navigator.userAgent;
  if (/iPhone/.test(ua)) return "iPhone";
  if (/iPad/.test(ua)) return "iPad";
  const m = ua.match(/Android [\d.]+; ([^;)]+)/);
  if (m) return m[1].replace(/ Build.*/, "").trim().slice(0, 40);
  if (/Android/.test(ua)) return "Android phone";
  return "Browser";
}

// ---- state ----
let ws = null, session = null, sent = 0, received = 0, retry = 0;
let pairToken = null;
const tools = new Map(), confirms = new Map();

function toast(t, ms = 2500) { const e = $("toast"); e.textContent = t; e.classList.remove("hidden"); clearTimeout(toast.h); toast.h = setTimeout(() => e.classList.add("hidden"), ms); }
function status(s) { $("dot").className = "dot " + s; }
function enable(on) { for (const id of ["input", "micBtn", "sendBtn", "newBtn", "screenBtn", "setBtn"]) $(id).disabled = !on; }
function scroll() { const c = $("chat"); c.scrollTop = c.scrollHeight; }
function add(cls, text) { const d = document.createElement("div"); d.className = cls; if (text !== undefined) d.textContent = text; $("chat").appendChild(d); scroll(); return d; }

// ---- boot ----
(function boot() {
  const h = location.hash.slice(1);
  let st = store.get();
  if (h.startsWith("v1.")) {
    const [, pc, token] = h.split(".");
    history.replaceState(null, "", location.pathname); // don't leave the token in history
    const kp = st && st.pc === pc && st.secret ? null : nacl.box.keyPair();
    if (kp) st = { pc, secret: b64(kp.secretKey), paired: false };
    st.pc = pc; store.set(st);
    pairToken = token;
  }
  if (!st || !st.pc) { $("unpaired").classList.remove("hidden"); $("chat").classList.add("hidden"); $("composer").classList.add("hidden"); return; }
  if ("serviceWorker" in navigator) navigator.serviceWorker.register("sw.js").catch(() => {});
  connect();
})();

function connect() {
  const st = store.get();
  const device = nacl.box.keyPair.fromSecretKey(unb64(st.secret));
  const pcPub = unb64(st.pc);
  const longterm = nacl.box.before(pcPub, device.secretKey);
  const eph = nacl.box.keyPair();
  const hello = pairToken
    ? { kind: "pair", token: pairToken, name: deviceName(), eph: b64(eph.publicKey) }
    : { kind: "resume", eph: b64(eph.publicKey), ts: Math.floor(Date.now() / 1000) };
  status("wait");
  ws = new WebSocket((location.protocol === "https:" ? "wss://" : "ws://") + location.host + "/ws");
  let handshaken = false;
  ws.onopen = () => ws.send(JSON.stringify({ v: 1, device: b64(device.publicKey), box: seal(longterm, hello) }));
  ws.onmessage = (ev) => {
    if (!handshaken) {
      const m = JSON.parse(ev.data);
      if (m.error) { add("error", m.error); status("off"); ws.onclose = null; ws.close(); if (/not paired|removed/.test(m.error)) { const s = store.get(); s.paired = false; store.set(s); } return; }
      const w = open(longterm, m.box);
      session = nacl.box.before(unb64(w.eph), eph.secretKey);
      sent = 0; received = 0; handshaken = true; retry = 0;
      if (pairToken) { pairToken = null; const s = store.get(); s.paired = true; store.set(s); toast("Paired with your PC"); }
      $("chat").textContent = ""; tools.clear(); confirms.clear();
      status("on"); enable(true); setBusy(false);
      if (window.onReconnected) window.onReconnected();
      return;
    }
    let env;
    try { env = open(session, ev.data); } catch { ws.close(); return; }
    if (env.n <= received) { ws.close(); return; } // replay
    received = env.n;
    onMsg(env.m);
  };
  ws.onclose = () => {
    status("off"); enable(false); session = null;
    if (pairToken && !handshaken) return; // pairing failed: don't loop
    const delay = Math.min(30000, 1000 * 2 ** retry++);
    setTimeout(connect, delay);
  };
}

function send(m) { if (!session || ws.readyState !== 1) return toast("Not connected"); ws.send(seal(session, { n: ++sent, m })); }

// ---- drawing ----
function el(tag, cls, text) { const e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e; }

// The Markdown models use most: paragraphs, headings, lists, code, bold. Same
// rules as the desktop (assistant-app/src/markdown.rs). Text only, never HTML.
function inline(e, text) {
  let at = 0;
  for (const m of text.matchAll(/`([^`\n]+)`|\*\*(\S(?:[^\n]*?\S)??)\*\*/g)) {
    e.append(text.slice(at, m.index), m[1] !== undefined ? el("code", "", m[1]) : el("b", "", m[2]));
    at = m.index + m[0].length;
  }
  e.append(text.slice(at));
  return e;
}
function rich(box, text) {
  const out = []; let code = null, para = null, table = null;
  const flush = () => { if (para !== null) out.push(inline(el("p"), para)); if (table !== null) out.push(el("pre", "", table)); para = table = null; };
  for (const line of text.split(/\r?\n/)) {
    const t = line.trimStart(); let m;
    if (t.startsWith("```")) { if (code === null) { flush(); code = []; } else { out.push(el("pre", "", code.join("\n"))); code = null; } }
    else if (code) code.push(line);
    else if (!t) flush();
    else if ((m = t.match(/^#{1,6} (.*)/))) { flush(); out.push(inline(el("h3"), m[1])); }
    else if ((m = t.match(/^(?:[-*]|(\d{1,3}\.)) (.*)/))) {
      flush();
      const li = el("div", "li d" + Math.min(2, (line.length - t.length) >> 1));
      li.append(el("span", "", m[1] || "•"), inline(el("span"), m[2])); out.push(li);
    }
    else if (t[0] === "|") { if (para !== null) flush(); table = table === null ? t : table + "\n" + t; }
    else { if (table !== null) flush(); para = para === null ? line : para + "\n" + line; }
  }
  flush(); if (code) out.push(el("pre", "", code.join("\n"))); // still streaming
  box.replaceChildren(...out);
}

// A failed step says why, without a mouse to hover with.
function why(d, output) {
  let text = output; try { text = JSON.parse(output).error || output; } catch { /* plain text */ }
  d.querySelector("b").append(el("small", "", String(text).slice(0, 300)));
}

// Pour text into its slab: as large as fits in `tall` pixels, and as wide a cut
// of the typeface as that size allows. Same idea as the desktop's theme::pour.
const WIDTHS = [125, 112, 100, 88, 75, 62];
function pour(e, tall, [small, large]) {
  e.poured = [tall, [small, large]];
  if (!e.clientWidth) return;
  e.style.overflowWrap = "normal";
  for (let size = large; size >= small; size -= 2) {
    e.style.fontSize = size + "px";
    for (const w of WIDTHS) {
      e.style.fontStretch = w + "%";
      if (e.scrollWidth <= e.clientWidth && e.offsetHeight <= tall) return;
    }
  }
  e.style.overflowWrap = ""; // one word longer than the line: let it break
}
function unpour(e) { delete e.poured; e.classList.remove("big"); e.removeAttribute("style"); }
function repour() { for (const e of document.querySelectorAll(".user, .sum")) if (e.poured) pour(e, ...e.poured); }
addEventListener("resize", repour);
document.fonts.ready.then(repour);
const ASK = [150, [20, 46]];

// Used by the card in the chat and by the sheet (settings.js).
function approval(m) {
  const risky = m.risk === "dangerous", ask = el("div", "ask"), row = el("div", "row");
  ask.append(risky ? "Approve this risky action?" : "Approve this action?");
  const deny = el("button", "", "Deny"), allow = el("button", risky ? "danger" : "primary", "Allow");
  deny.onclick = () => send({ t: "approve", id: m.id, allow: false });
  allow.onclick = () => send({ t: "approve", id: m.id, allow: true });
  row.append(deny, allow);
  return [ask, el("div", "sum", m.summary), row];
}

// The latest request is the headline; the ones before it become plain slabs.
function request(d, text) {
  for (const old of document.querySelectorAll(".user.big")) unpour(old);
  if (text.length > 140) return;
  d.classList.add("big"); pour(d, 210, [24, 60]); scroll();
}

// ---- incoming ----
let thinking = null;
let live = null; // assistant bubble being streamed
function onMsg(m) {
  if (m.t !== "thinking" && thinking) { thinking.remove(); thinking = null; }
  if (m.t !== "assistant_delta" && m.t !== "assistant" && m.t !== "frame" && m.t !== "pong") live = null;
  switch (m.t) {
    case "assistant_delta": if (!live) { live = add("msg assistant"); live.raw = ""; } live.raw += m.text; rich(live, live.raw); scroll(); break;
    case "hello": $("pcname").textContent = m.pc_name || "WinAssist"; break;
    case "user": { setBusy(true); const d = add("msg user"); if (m.from && m.from !== deviceName()) { const f = document.createElement("span"); f.className = "from"; f.textContent = "from " + m.from; d.appendChild(f); } d.appendChild(document.createTextNode(m.text)); request(d, m.text); break; }
    case "thinking": if (!thinking) thinking = add("thinking", "Working"); break;
    case "assistant": rich(live || add("msg assistant"), m.text); live = null; scroll(); break;
    case "tool_started": { const d = add("tool running"); const b = document.createElement("b"); b.textContent = m.summary; d.appendChild(b); tools.set(m.id, d); break; }
    case "tool_finished": { const d = tools.get(m.id); if (d) { d.className = "tool " + (m.ok ? "ok" : "fail"); if (!m.ok) why(d, m.output); } break; }
    case "tool_denied": { const d = tools.get(m.id); if (d) d.className = "tool denied"; break; }
    case "error": add("error", m.text); break;
    case "turn_done": setBusy(false); break;
    case "confirm": showConfirm(m); break;
    case "confirm_resolved": resolveConfirm(m); break;
    case "alarm": { const d = add("alarm"); d.append(el("small", "", "Alarm"), m.label); } if (navigator.vibrate) navigator.vibrate(300); break;
    case "chat_cleared": setBusy(false); $("chat").textContent = ""; tools.clear(); confirms.clear(); break;
    case "screen_error": toast(m.text, 4000); break;
    case "transcript": if (window.onTranscript) window.onTranscript(m); break;
    case "tool_result": case "config": case "config_error": if (window.onSettingsMsg) window.onSettingsMsg(m); break;
  }
  if (window.onControlMsg) window.onControlMsg(m); // live screen (control.js)
}

function showConfirm(m) {
  if (confirms.has(m.id)) return;
  const d = add("confirm " + m.risk);
  d.append(...approval(m)); pour(d.querySelector(".sum"), ...ASK); scroll();
  confirms.set(m.id, d);
  if (window.settingsConfirm) window.settingsConfirm(m);
  if (navigator.vibrate) navigator.vibrate([80, 60, 80]);
}
function resolveConfirm(m) {
  if (window.settingsConfirmDone) window.settingsConfirmDone(m);
  const d = confirms.get(m.id); if (!d) return;
  const row = d.querySelector(".row"); if (row) row.remove(); d.classList.add("settled"); unpour(d.querySelector(".sum"));
  const done = document.createElement("div"); done.className = "done"; done.textContent = (m.allow ? "Allowed" : "Denied") + " on " + m.by;
  d.appendChild(done);
}

// ---- composer ----
const input = $("input");
input.addEventListener("input", () => { input.style.height = "auto"; input.style.height = Math.min(140, input.scrollHeight) + "px"; });
input.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !matchMedia("(pointer:coarse)").matches) { e.preventDefault(); submit(); } });
$("sendBtn").onclick = () => submit();
let busy = false; // a task is running, whoever started it
function setBusy(on) { busy = on; $("sendBtn").textContent = on ? "Stop" : "Send"; $("sendBtn").classList.toggle("danger", on); }
function sendTask(text) { if (!session || ws.readyState !== 1) { toast("Not connected"); return false; } send({ t: "send", text }); setBusy(true); return true; }
function submit() {
  if (busy) { send({ t: "stop" }); return; }
  const text = input.value.trim(); if (!text || !sendTask(text)) return;
  input.value = ""; input.style.height = "auto";
}
$("newBtn").onclick = () => { if (confirm("Start a new chat?")) send({ t: "new_chat" }); };

for (const b of document.querySelectorAll(".idea")) b.onclick = () => { if (!busy) sendTask(b.textContent); };

setInterval(() => { if (session && ws.readyState === 1) send({ t: "ping" }); }, 25000);
