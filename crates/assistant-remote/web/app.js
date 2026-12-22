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
let allowControl = false, screenOn = false, lastFrameUrl = null, frameSize = [0, 0];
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
      status("on"); enable(true);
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

// ---- incoming ----
let thinking = null;
let live = null; // assistant bubble being streamed
function onMsg(m) {
  if (m.t !== "thinking" && thinking) { thinking.remove(); thinking = null; }
  if (m.t !== "assistant_delta" && m.t !== "assistant" && m.t !== "frame" && m.t !== "pong") live = null;
  switch (m.t) {
    case "assistant_delta": if (live) { live.textContent += m.text; scroll(); } else live = add("msg assistant", m.text); break;
    case "hello": $("pcname").textContent = m.pc_name || "WinAssist"; allowControl = m.allow_control; $("controlLabel").classList.toggle("hidden", !allowControl); break;
    case "user": { const d = add("msg user"); if (m.from && m.from !== deviceName()) { const f = document.createElement("span"); f.className = "from"; f.textContent = "from " + m.from; d.appendChild(f); } d.appendChild(document.createTextNode(m.text)); break; }
    case "thinking": if (!thinking) thinking = add("thinking", "Thinking…"); break;
    case "assistant": if (live) { live.textContent = m.text; live = null; scroll(); } else add("msg assistant", m.text); break;
    case "tool_started": { const d = add("tool running"); const b = document.createElement("b"); b.textContent = m.summary; d.appendChild(b); tools.set(m.id, d); break; }
    case "tool_finished": { const d = tools.get(m.id); if (d) { d.className = "tool " + (m.ok ? "ok" : "fail"); if (!m.ok) d.title = m.output; } break; }
    case "tool_denied": { const d = tools.get(m.id); if (d) d.className = "tool denied"; break; }
    case "error": add("error", m.text); break;
    case "turn_done": $("sendBtn").textContent = "Send"; break;
    case "confirm": showConfirm(m); break;
    case "confirm_resolved": resolveConfirm(m); break;
    case "alarm": add("msg assistant", "⏰ " + m.label); if (navigator.vibrate) navigator.vibrate(300); break;
    case "chat_cleared": $("chat").textContent = ""; tools.clear(); confirms.clear(); break;
    case "frame": showFrame(m); break;
    case "screen_error": toast(m.text, 4000); break;
    case "transcript": if (window.onTranscript) window.onTranscript(m); break;
    case "tool_result": case "config": case "config_error": if (window.onSettingsMsg) window.onSettingsMsg(m); break;
  }
}

function showConfirm(m) {
  if (confirms.has(m.id)) return;
  const d = add("confirm " + m.risk);
  const h = document.createElement("div"); h.className = "muted"; h.textContent = "WinAssist wants to (" + m.tool + "):";
  const s = document.createElement("div"); s.className = "sum"; s.textContent = m.summary;
  const row = document.createElement("div"); row.className = "row";
  const deny = document.createElement("button"); deny.textContent = "Deny";
  const allow = document.createElement("button"); allow.textContent = "Allow"; allow.className = m.risk === "dangerous" ? "danger" : "primary";
  deny.onclick = () => send({ t: "approve", id: m.id, allow: false });
  allow.onclick = () => send({ t: "approve", id: m.id, allow: true });
  row.append(deny, allow); d.append(h, s, row);
  confirms.set(m.id, d);
  if (window.settingsConfirm) window.settingsConfirm(m);
  if (navigator.vibrate) navigator.vibrate([80, 60, 80]);
}
function resolveConfirm(m) {
  if (window.settingsConfirmDone) window.settingsConfirmDone(m);
  const d = confirms.get(m.id); if (!d) return;
  const row = d.querySelector(".row"); if (row) row.remove();
  const done = document.createElement("div"); done.className = "done"; done.textContent = (m.allow ? "Allowed" : "Denied") + " on " + m.by;
  d.appendChild(done);
}

// ---- composer ----
const input = $("input");
input.addEventListener("input", () => { input.style.height = "auto"; input.style.height = Math.min(140, input.scrollHeight) + "px"; });
input.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !matchMedia("(pointer:coarse)").matches) { e.preventDefault(); submit(); } });
$("sendBtn").onclick = () => submit();
function submit() {
  if ($("sendBtn").textContent === "Stop") { send({ t: "stop" }); return; }
  const text = input.value.trim(); if (!text) return;
  send({ t: "send", text }); input.value = ""; input.style.height = "auto";
  $("sendBtn").textContent = "Stop";
}
$("newBtn").onclick = () => { if (confirm("Start a new chat?")) send({ t: "new_chat" }); };

// ---- screen ----
$("screenBtn").onclick = () => { screenOn = true; $("screen").classList.remove("hidden"); send({ t: "screen", on: true, fps: 4, max_width: Math.min(1600, Math.round(screen.width * devicePixelRatio)) }); };
$("closeScreen").onclick = () => { screenOn = false; $("screen").classList.add("hidden"); send({ t: "screen", on: false }); };
$("controlToggle").onchange = (e) => $("keys").classList.toggle("hidden", !e.target.checked);
function showFrame(m) {
  if (!screenOn) return;
  const blob = new Blob([unb64(m.jpeg)], { type: "image/jpeg" });
  const url = URL.createObjectURL(blob);
  $("screenImg").src = url; if (lastFrameUrl) URL.revokeObjectURL(lastFrameUrl); lastFrameUrl = url;
  frameSize = [m.w, m.h]; $("screenInfo").textContent = m.w + "×" + m.h;
}
function norm(e) { const r = $("screenImg").getBoundingClientRect(); return [Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)), Math.min(1, Math.max(0, (e.clientY - r.top) / r.height))]; }
let down = null;
$("screenImg").addEventListener("pointerdown", (e) => { if ($("controlToggle").checked) down = { p: norm(e), t: Date.now() }; });
$("screenImg").addEventListener("pointerup", (e) => {
  if (!down || !$("controlToggle").checked) return;
  const [x, y] = norm(e), [x0, y0] = down.p, held = Date.now() - down.t; down = null;
  if (Math.hypot(x - x0, y - y0) > 0.02) send({ t: "input", kind: "drag", x0, y0, x1: x, y1: y });
  else send({ t: "input", kind: "tap", x, y, right: held > 600 });
});
$("screenImg").addEventListener("dblclick", (e) => { if (!$("controlToggle").checked) return; const [x, y] = norm(e); send({ t: "input", kind: "double_tap", x, y }); });
$("typeBox").addEventListener("keydown", (e) => { if (e.key === "Enter") { const v = e.target.value; if (v) send({ t: "input", kind: "text", text: v }); e.target.value = ""; } });
for (const b of document.querySelectorAll("#keys button")) b.onclick = () => send({ t: "input", kind: "key", key: b.dataset.key });

setInterval(() => { if (session && ws.readyState === 1) send({ t: "ping" }); }, 25000);
