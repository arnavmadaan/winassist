// The live screen: watch the PC, give it tasks, touch it directly, and use Sky
// (the on-screen assistant) on whatever is open there.
// Uses send()/sendTask()/busy/toast()/confirms/$ from app.js.
"use strict";

(function () {
  let allowed = false, on = false, mode = "ask", monitor = 0;
  let frameUrl = null;
  const wrap = $("screenWrap"), img = $("screenImg");

  // ---- open / close ----
  const watch = () => send({ t: "screen", on: true, fps: 8, max_width: Math.min(1920, Math.max(1280, Math.round(Math.max(screen.width, screen.height) * devicePixelRatio))), monitor });
  $("screenBtn").onclick = () => {
    cancelVoice(); // the box being spoken into is about to be covered
    on = true; $("screen").classList.remove("hidden"); resetZoom(); setMode(mode); watch(); showBusy();
    // An approval that is already waiting would be hidden behind this view.
    for (const m of openConfirms.values()) window.settingsConfirm(m);
  };
  $("closeScreen").onclick = () => {
    cancelVoice();
    on = false; $("screen").classList.add("hidden"); send({ t: "screen", on: false });
    window.hideSheet();
  };
  window.onReconnected = () => { openConfirms.clear(); if (on) watch(); };

  function setMode(m) {
    if (m !== "ask") cancelVoice();
    mode = m;
    for (const [id, name] of [["modeAsk", "ask"], ["modeTouch", "touch"], ["modeSky", "sky"]]) $(id).classList.toggle("on", name === m);
    $("askPane").classList.toggle("hidden", m !== "ask");
    $("keys").classList.toggle("hidden", m !== "touch" || !allowed);
    $("skyPane").classList.toggle("hidden", m !== "sky" || !allowed);
    $("controlOff").classList.toggle("hidden", m === "ask" || allowed);
    if (m === "sky" && allowed && on) refreshSky();
  }
  $("modeAsk").onclick = () => setMode("ask");
  $("modeTouch").onclick = () => setMode("touch");
  $("modeSky").onclick = () => setMode("sky");

  // ---- messages from the PC ----
  const openConfirms = new Map();
  window.onControlMsg = (m) => {
    switch (m.t) {
      case "hello": allowed = !!m.allow_control; if (on) setMode(mode); break;
      case "frame": showFrame(m); break;
      case "monitors": showMonitors(m); break;
      case "confirm": openConfirms.set(m.id, m); break;
      case "confirm_resolved": openConfirms.delete(m.id); break;
      case "user": activity(m.text); showBusy(); break;
      case "thinking": if (!replying) activity("Thinking…"); break;
      case "tool_started": activity(m.summary); break;
      case "assistant": activity(m.text, "reply"); break;
      case "error": activity(m.text, "bad"); break;
      case "turn_done": case "chat_cleared": showBusy(); break;
      case "sky_context": showSky(m); break;
      case "sky_result": showResult(m); break;
      case "sky_note": skyBusy(false); skyNote(m.text, m.ok ? "ok" : "bad"); break;
    }
  };

  let replying = false;
  function activity(text, cls) {
    replying = cls === "reply";
    const e = $("activity"); e.textContent = text; e.className = cls || "";
  }

  function showFrame(m) {
    send({ t: "frame_ack", seq: m.seq });
    if (!on) return;
    const url = URL.createObjectURL(new Blob([unb64(m.jpeg)], { type: "image/jpeg" }));
    img.src = url; if (frameUrl) URL.revokeObjectURL(frameUrl); frameUrl = url;
    $("screenInfo").textContent = "";
  }
  function showMonitors(m) {
    const s = $("monitorSel"); s.textContent = ""; monitor = m.current;
    m.list.forEach((x, i) => { const o = document.createElement("option"); o.value = i; o.textContent = `Screen ${i + 1}${x.primary ? " (main)" : ""}`; s.appendChild(o); });
    s.value = m.current; s.classList.toggle("hidden", m.list.length < 2);
  }
  $("monitorSel").onchange = (e) => { monitor = +e.target.value; resetZoom(); watch(); };

  // ---- ask ----
  const task = $("taskInput");
  function showBusy() { $("taskGo").textContent = busy ? "Stop" : "Go"; $("taskGo").className = "send icon " + (busy ? "danger" : "primary"); }
  function go() {
    if (busy) return send({ t: "stop" });
    const text = task.value.trim(); if (!text || !sendTask(text)) return;
    task.value = ""; task.style.height = "auto"; task.blur(); showBusy();
  }
  $("taskGo").onclick = go;
  task.addEventListener("input", () => { task.style.height = "auto"; task.style.height = Math.min(120, task.scrollHeight) + "px"; });
  task.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !matchMedia("(pointer:coarse)").matches) { e.preventDefault(); go(); } });

  // ---- zoom (only on the phone; the PC doesn't change) ----
  const view = { s: 1, x: 0, y: 0 };
  function applyView() {
    // Keep the picture covering the space it had, so it can't be lost.
    const w = img.offsetWidth, h = img.offsetHeight;
    view.x = Math.min(0, Math.max(w - w * view.s, view.x));
    view.y = Math.min(0, Math.max(h - h * view.s, view.y));
    img.style.transform = view.s === 1 ? "" : `translate(${view.x}px, ${view.y}px) scale(${view.s})`;
    $("zoomReset").classList.toggle("hidden", view.s === 1);
  }
  function resetZoom() { view.s = 1; view.x = view.y = 0; applyView(); }
  $("zoomReset").onclick = resetZoom;

  // ---- touch ----
  const HOLD_MS = 450, SLOP = 10, DOUBLE_MS = 230, NOTCH_PX = 28;
  const fingers = new Map();
  let g = null;        // the current one-finger gesture
  let pinch = null;    // two fingers: last distance and middle
  let lastTap = null;  // waiting to see whether a second tap follows

  const canTouch = () => mode === "touch" && allowed;
  const input = (kind, extra) => send(Object.assign({ t: "input", kind }, extra));
  // Position on the PC's screen (0..1), or null outside the picture.
  function norm(x, y) {
    const r = img.getBoundingClientRect();
    const p = [(x - r.left) / r.width, (y - r.top) / r.height];
    return r.width && p.every((v) => v >= 0 && v <= 1) ? p : null;
  }
  const clamp = (x, y) => { const r = img.getBoundingClientRect(), c = (v) => Math.min(1, Math.max(0, v)); return [c((x - r.left) / r.width), c((y - r.top) / r.height)]; };
  function dot(x, y, hold) {
    const d = $("tapDot"), r = wrap.getBoundingClientRect();
    d.style.left = x - r.left + "px"; d.style.top = y - r.top + "px"; d.className = hold ? "hold" : "";
    clearTimeout(dot.h); if (!hold) dot.h = setTimeout(() => d.classList.add("hidden"), 250);
  }
  const hideDot = () => $("tapDot").classList.add("hidden");
  const cancel = () => { if (g) clearTimeout(g.timer); g = null; hideDot(); };

  wrap.addEventListener("contextmenu", (e) => e.preventDefault());
  wrap.addEventListener("pointerdown", (e) => {
    e.preventDefault();
    if (document.activeElement) document.activeElement.blur(); // put the phone keyboard away
    wrap.setPointerCapture(e.pointerId);
    fingers.set(e.pointerId, [e.clientX, e.clientY]);
    if (fingers.size === 2) { cancel(); pinch = measure(); return; }
    if (fingers.size > 2 || !(canTouch() ? norm(e.clientX, e.clientY) : view.s > 1)) return cancel();
    g = { x0: e.clientX, y0: e.clientY, x: e.clientX, y: e.clientY, kind: "tap", sent: 0 };
    if (canTouch()) g.timer = setTimeout(() => { if (g && g.kind === "tap") { g.kind = "hold"; dot(g.x, g.y, true); if (navigator.vibrate) navigator.vibrate(30); } }, HOLD_MS);
  });
  function measure() { const [a, b] = [...fingers.values()]; return { d: Math.hypot(a[0] - b[0], a[1] - b[1]) || 1, x: (a[0] + b[0]) / 2, y: (a[1] + b[1]) / 2 }; }
  wrap.addEventListener("pointermove", (e) => {
    if (!fingers.has(e.pointerId)) return;
    fingers.set(e.pointerId, [e.clientX, e.clientY]);
    if (pinch && fingers.size === 2) {
      const n = measure(), s = Math.min(6, Math.max(1, view.s * n.d / pinch.d)), k = s / view.s;
      const r = img.getBoundingClientRect(); // includes the current pan
      view.x += (n.x - pinch.x) - (pinch.x - r.left) * (k - 1);
      view.y += (n.y - pinch.y) - (pinch.y - r.top) * (k - 1);
      view.s = s; pinch = n; applyView();
      return;
    }
    if (!g) return;
    const px = g.x, py = g.y; g.x = e.clientX; g.y = e.clientY;
    const far = Math.hypot(g.x - g.x0, g.y - g.y0) > SLOP;
    if (g.kind === "tap" && far) { clearTimeout(g.timer); g.kind = canTouch() ? "scroll" : "pan"; }
    else if (g.kind === "hold" && far) g.kind = "drag";
    if (g.kind === "pan") { view.x += g.x - px; view.y += g.y - py; applyView(); }
    if (g.kind === "drag") dot(g.x, g.y, true);
    if (g.kind === "scroll") sendScroll(false);
  });
  // Swiping up moves the page up, i.e. scrolls down, like on the phone itself.
  function sendScroll(last) {
    const now = Date.now();
    if (!last && now - (g.at || 0) < 60) return;
    const dy = Math.trunc((g.y0 - g.y) / NOTCH_PX) - g.sent;
    if (!dy) return;
    g.sent += dy; g.at = now;
    const [x, y] = clamp(g.x0, g.y0); input("scroll", { x, y, dy });
  }
  function up(e) {
    if (!fingers.delete(e.pointerId)) return;
    if (pinch) { if (fingers.size === 0) pinch = null; return; }
    const t = g; if (!t) return;
    if (e.type === "pointercancel") return cancel();
    if (t.kind === "scroll") sendScroll(true);
    cancel();
    if (t.kind === "drag") { const [x0, y0] = clamp(t.x0, t.y0), [x1, y1] = clamp(t.x, t.y); return input("drag", { x0, y0, x1, y1 }); }
    if (!canTouch() || (t.kind !== "tap" && t.kind !== "hold")) return;
    const [x, y] = clamp(t.x0, t.y0); dot(t.x0, t.y0);
    if (t.kind === "hold") return input("tap", { x, y, right: true });
    // Hold a tap back for a moment so a double tap isn't also a single click.
    if (lastTap && Math.hypot(lastTap.px - t.x0, lastTap.py - t.y0) < 30) { clearTimeout(lastTap.timer); lastTap = null; return input("double_tap", { x, y }); }
    if (lastTap) { clearTimeout(lastTap.timer); lastTap.fire(); }
    const fire = () => { lastTap = null; input("tap", { x, y, right: false }); };
    lastTap = { px: t.x0, py: t.y0, fire, timer: setTimeout(fire, DOUBLE_MS) };
  }
  wrap.addEventListener("pointerup", up);
  wrap.addEventListener("pointercancel", up);

  // ---- keyboard ----
  const mods = new Set(), box = $("typeBox");
  const chord = (key) => { input("key", { key: ["ctrl", "alt", "shift", "win"].filter((m) => mods.has(m)).concat(key).join("+") }); clearMods(); };
  function clearMods() { mods.clear(); for (const b of document.querySelectorAll("[data-mod]")) b.classList.remove("on"); }
  for (const b of document.querySelectorAll("[data-mod]")) b.onclick = () => { const m = b.dataset.mod; if (!mods.delete(m)) mods.add(m); b.classList.toggle("on", mods.has(m)); };
  for (const b of document.querySelectorAll("[data-key]")) b.onclick = () => chord(b.dataset.key);
  for (const b of document.querySelectorAll("[data-combo]")) b.onclick = () => { clearMods(); input("key", { key: b.dataset.combo }); };
  function type() {
    const v = box.value; box.value = "";
    if (!v) return chord("enter");
    // Small pieces, so the picture keeps moving while a long text is typed.
    const chars = [...v];
    for (let i = 0; i < chars.length; i += 60) input("text", { text: chars.slice(i, i + 60).join("") });
  }
  $("typeGo").onclick = type;
  box.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); type(); } });
  // Ctrl and a letter: a shortcut, not text.
  box.addEventListener("input", () => { if (mods.size && [...box.value].length === 1) { const k = box.value; box.value = ""; chord(k); } });

  // ---- Sky ----
  let result = null; // the last quick action's text
  function skyNote(t, cls) { const e = $("skyNote"); e.textContent = t || ""; e.className = "status " + (cls || ""); }
  function skyBusy(b) { for (const e of document.querySelectorAll("#skyActions button, #skyAsk, #skyLangGo, #skyReplace, #skyRefresh")) e.disabled = b; }
  // Until the PC answers, don't show (or act on) what was selected before.
  function forgetSky() { skyBusy(true); result = null; $("skySel").textContent = ""; for (const id of ["skyActions", "skyAskRow", "skyLangRow", "skyResult", "skyDone"]) $(id).classList.add("hidden"); }
  function refreshSky() { forgetSky(); skyNote("Looking at the PC…", "busy"); send({ t: "sky_context" }); }
  $("skyRefresh").onclick = refreshSky;
  $("skyWin").onchange = (e) => { if (!e.target.value) return; forgetSky(); skyNote("Switching…", "busy"); send({ t: "focus_window", hwnd: +e.target.value }); };
  function showSky(m) {
    skyBusy(false); skyNote(m.note, m.note ? "bad" : "");
    const s = $("skyWin"); s.textContent = "";
    const opt = (v, t) => { const o = document.createElement("option"); o.value = v; o.textContent = t; s.appendChild(o); };
    const name = (a, t) => (t ? t + " · " : "") + a.replace(/\.exe$/i, "");
    let cur = m.windows.findIndex((w) => w.app === m.app && w.title === m.title);
    if (cur < 0) opt("", m.app ? name(m.app, m.title) : "No app in front");
    for (const w of m.windows) opt(w.hwnd, name(w.app, w.title));
    s.selectedIndex = Math.max(0, cur);
    $("skySel").textContent = m.selection ? "Selected: " + m.selection : "No text is selected on the PC. Select some there or with Touch, then press Refresh.";
    for (const id of ["skyActions", "skyAskRow"]) $(id).classList.toggle("hidden", !m.selection);
  }
  function quick(action) { skyBusy(true); skyNote("Working…", "busy"); send({ t: "sky_quick", action }); }
  for (const b of document.querySelectorAll("[data-sky]")) b.onclick = () => {
    if (b.dataset.sky === "translate") { $("skyLangRow").classList.toggle("hidden"); return; }
    quick({ kind: b.dataset.sky });
  };
  $("skyLangGo").onclick = () => quick({ kind: "translate", to: $("skyLang").value.trim() || "English" });
  $("skyAsk").onclick = () => { const p = $("skyPrompt").value.trim(); if (p) quick({ kind: "custom", prompt: p }); };
  function showResult(m) {
    skyBusy(false); skyNote("");
    result = m.text; const e = $("skyResult"); e.textContent = m.text; e.classList.remove("hidden");
    $("skyDone").classList.remove("hidden"); $("skyReplace").classList.toggle("hidden", !m.replace);
    $("skyUndo").classList.add("hidden");
  }
  $("skyReplace").onclick = () => { if (result === null) return; skyBusy(true); skyNote("Replacing…", "busy"); send({ t: "sky_replace", text: result }); $("skyReplace").classList.add("hidden"); $("skyUndo").classList.remove("hidden"); };
  $("skyUndo").onclick = () => { send({ t: "sky_undo" }); $("skyUndo").classList.add("hidden"); };
})();
