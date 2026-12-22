// Settings screen: change Windows settings on the PC directly (each control
// runs one settings tool; risky ones still ask for approval) and edit
// WinAssist's own settings. Uses send()/toast()/$ from app.js.
"use strict";

(function () {
  const pending = new Map(); // req -> { name, section, done }
  let reqSeq = Math.floor(Math.random() * 1e9);
  let cfg = null, cfgDirty = false;

  const PAGES = [["home", "Settings home"], ["display", "Display"], ["night_light", "Night light"], ["sound", "Sound"], ["bluetooth", "Bluetooth"], ["wifi", "Wi-Fi"], ["network", "Network"], ["personalization", "Personalisation"], ["background", "Background"], ["colors", "Colours"], ["themes", "Themes"], ["taskbar", "Taskbar"], ["start_menu", "Start"], ["notifications", "Notifications"], ["power", "Power"], ["battery", "Battery"], ["storage", "Storage"], ["apps", "Apps"], ["default_apps", "Default apps"], ["startup", "Startup apps"], ["date_time", "Date and time"], ["language", "Language"], ["mouse", "Mouse"], ["keyboard", "Keyboard"], ["printers", "Printers"], ["windows_update", "Windows Update"], ["privacy", "Privacy"], ["about", "About"]];
  for (const [v, l] of PAGES) { const o = document.createElement("option"); o.value = v; o.textContent = l; $("pageSel").appendChild(o); }

  const stat = (section, text, cls) => { const e = document.querySelector(`.status[data-for="${section}"]`); if (!e) return; e.textContent = text || ""; e.className = "status " + (cls || ""); };
  const errText = (out) => (out && out.error) ? String(out.error).replace(/^not supported on this platform: /, "") : "Failed";

  function run(name, args, section, done) {
    const req = ++reqSeq;
    pending.set(req, { name, section, done });
    if (section) stat(section, "Working…", "busy");
    send({ t: "tool", req, name, args: args || {} });
    return req;
  }

  // ---- open / close ----
  function open() {
    $("settings").classList.remove("hidden");
    refreshPc();
    send({ t: "get_config" });
  }
  $("setBtn").onclick = open;
  $("closeSettings").onclick = () => { $("settings").classList.add("hidden"); hideSheet(); };
  $("tabPc").onclick = () => tab(true);
  $("tabApp").onclick = () => tab(false);
  function tab(pc) {
    $("tabPc").classList.toggle("on", pc); $("tabApp").classList.toggle("on", !pc);
    $("pcPane").classList.toggle("hidden", !pc); $("appPane").classList.toggle("hidden", pc);
  }

  function refreshPc() {
    run("personalization_get", {}, "appearance", (ok, out) => { if (ok) { showLook(out); stat("appearance", ""); } else { stat("appearance", errText(out), "bad"); stat("taskbar", errText(out), "bad"); } });
    run("wallpaper_list", {}, null, (ok, out) => { if (ok) showWallpapers(out.wallpapers || []); });
    run("volume_get", {}, "sound", (ok, out) => { if (ok) { showVol(out); stat("sound", out.device ? "Playing on " + out.device : ""); } else { stat("sound", errText(out), "bad"); $("vol").disabled = $("mute").disabled = true; } });
    run("brightness_get", {}, "brightness", (ok, out) => { if (ok && out.screens && out.screens.length) { showBri(out.screens[0].brightness); stat("brightness", ""); } else { stat("brightness", errText(out), "bad"); $("bri").disabled = true; } });
    run("bluetooth_list", {}, "bt", (ok, out) => { if (ok) { showBt(out); stat("bt", ""); } else stat("bt", errText(out), "bad"); });
    run("wifi_list", { scan: false }, "wifi", (ok, out) => { if (ok) { showWifi(out); stat("wifi", ""); } else stat("wifi", errText(out), "bad"); });
  }

  // ---- appearance ----
  function showLook(s) {
    const dark = s.theme && s.theme.apps === "dark";
    $("themeDark").classList.toggle("on", dark); $("themeLight").classList.toggle("on", !dark);
    if (s.accent && s.accent.color) $("accentPick").value = s.accent.color.toLowerCase();
    $("accentAuto").classList.toggle("on", !!(s.accent && s.accent.automatic));
    const w = s.wallpaper || {};
    $("wallNow").textContent = w.path ? "Now: " + w.path.split(/[\\/]/).pop() : "";
    if (w.style) $("wallStyle").value = w.style;
    const t = s.taskbar || {};
    $("tbLeft").classList.toggle("on", t.alignment === "left"); $("tbCenter").classList.toggle("on", t.alignment !== "left");
    $("tbAutoHide").checked = !!t.auto_hide; $("tbTaskView").checked = !!t.show_task_view_button;
    $("tbWidgets").checked = !!t.show_widgets; if (t.search) $("tbSearch").value = t.search;
  }
  const reread = () => run("personalization_get", {}, null, (ok, out) => { if (ok) showLook(out); });
  const change = (name, args, section) => run(name, args, section, (ok, out) => { stat(section, ok ? "Done" : errText(out), ok ? "ok" : "bad"); reread(); });
  $("themeLight").onclick = () => change("theme_set", { mode: "light" }, "appearance");
  $("themeDark").onclick = () => change("theme_set", { mode: "dark" }, "appearance");
  $("accentApply").onclick = () => change("accent_color_set", { color: $("accentPick").value }, "appearance");
  $("accentAuto").onclick = () => change("accent_color_set", { color: "auto" }, "appearance");
  function showWallpapers(list) {
    const sel = $("wallList"); sel.length = 1;
    for (const w of list) { const o = document.createElement("option"); o.value = w.path; o.textContent = (w.source === "phone" ? "📱 " : "") + String(w.path).split(/[\\/]/).slice(-2).join(" / "); sel.appendChild(o); }
  }
  $("wallUse").onclick = () => { const p = $("wallList").value; if (!p) return toast("Pick a picture first"); change("wallpaper_set", { path: p, style: $("wallStyle").value }, "appearance"); };
  $("wallFile").onchange = async (e) => {
    const f = e.target.files[0]; e.target.value = ""; if (!f) return;
    stat("appearance", "Preparing picture…", "busy");
    try {
      const data = await shrink(f);
      const req = ++reqSeq;
      pending.set(req, { name: "wallpaper_set", section: "appearance", done: (ok, out) => { stat("appearance", ok ? "Wallpaper changed" : errText(out), ok ? "ok" : "bad"); reread(); run("wallpaper_list", {}, null, (k, o) => { if (k) showWallpapers(o.wallpapers || []); }); } });
      stat("appearance", "Sending picture…", "busy");
      send({ t: "wallpaper", req, data, style: $("wallStyle").value });
    } catch (err) { stat("appearance", "Could not read that picture", "bad"); }
  };
  // Scale to at most 3840 px and re-encode, so it fits in one message.
  async function shrink(file) {
    const bmp = await createImageBitmap(file);
    const k = Math.min(1, 3840 / Math.max(bmp.width, bmp.height));
    const c = document.createElement("canvas"); c.width = Math.round(bmp.width * k); c.height = Math.round(bmp.height * k);
    c.getContext("2d").drawImage(bmp, 0, 0, c.width, c.height);
    for (const q of [0.9, 0.8, 0.65, 0.5]) { const u = c.toDataURL("image/jpeg", q); if (u.length < 5.5e6) return u; }
    throw new Error("too big");
  }

  // ---- taskbar ----
  $("tbLeft").onclick = () => change("taskbar_set", { alignment: "left" }, "taskbar");
  $("tbCenter").onclick = () => change("taskbar_set", { alignment: "center" }, "taskbar");
  $("tbAutoHide").onchange = (e) => change("taskbar_set", { auto_hide: e.target.checked }, "taskbar");
  $("tbTaskView").onchange = (e) => change("taskbar_set", { show_task_view_button: e.target.checked }, "taskbar");
  $("tbWidgets").onchange = (e) => change("taskbar_set", { show_widgets: e.target.checked }, "taskbar");
  $("tbSearch").onchange = (e) => change("taskbar_set", { search: e.target.value }, "taskbar");

  // ---- sound / brightness ----
  function showVol(o) { $("vol").disabled = $("mute").disabled = false; $("vol").value = o.level; $("volVal").textContent = o.level + "%"; $("mute").checked = !!o.muted; }
  function showBri(v) { $("bri").disabled = false; $("bri").value = v; $("briVal").textContent = v + "%"; }
  $("vol").oninput = (e) => $("volVal").textContent = e.target.value + "%";
  $("vol").onchange = (e) => run("volume_set", { level: +e.target.value }, "sound", (ok, out) => { stat("sound", ok ? "Done" : errText(out), ok ? "ok" : "bad"); if (ok) showVol(out); });
  $("mute").onchange = (e) => run("volume_set", { mute: e.target.checked }, "sound", (ok, out) => { stat("sound", ok ? "Done" : errText(out), ok ? "ok" : "bad"); if (ok) showVol(out); });
  $("bri").oninput = (e) => $("briVal").textContent = e.target.value + "%";
  $("bri").onchange = (e) => run("brightness_set", { level: +e.target.value }, "brightness", (ok, out) => { stat("brightness", ok ? "Done" : errText(out), ok ? "ok" : "bad"); });

  // ---- Wi-Fi ----
  function showWifi(o) {
    const box = $("wifiNets"); box.textContent = "";
    for (const n of o.networks || []) {
      const row = document.createElement("div"); row.className = "item";
      const t = document.createElement("span"); t.textContent = `${n.ssid || "(hidden)"} · ${n.signal}%${n.connected ? " · connected" : n.saved ? " · saved" : ""}`;
      row.appendChild(t);
      if (!n.connected && n.ssid) {
        const b = document.createElement("button"); b.textContent = "Connect";
        b.onclick = () => connectWifi(n, row);
        row.appendChild(b);
      }
      box.appendChild(row);
    }
    if (!(o.networks || []).length) box.textContent = "No networks found.";
  }
  function connectWifi(n, row) {
    if (n.saved || n.security === "open") return run("wifi_connect", { ssid: n.ssid }, "wifi", wifiDone);
    if (row.querySelector("input")) return;
    const pw = document.createElement("input"); pw.type = "password"; pw.placeholder = "Password for " + n.ssid; pw.autocomplete = "off";
    const go = document.createElement("button"); go.textContent = "Join"; go.className = "primary";
    go.onclick = () => { const p = pw.value; pw.value = ""; run("wifi_connect", { ssid: n.ssid, password: p }, "wifi", wifiDone); };
    row.append(pw, go); pw.focus();
  }
  function wifiDone(ok, out) { stat("wifi", ok ? "Connected to " + out.connected_to : errText(out), ok ? "ok" : "bad"); if (ok) run("wifi_list", { scan: false }, null, (k, o) => { if (k) showWifi(o); }); }
  $("wifiScan").onclick = () => run("wifi_list", { scan: true }, "wifi", (ok, out) => { if (ok) { showWifi(out); stat("wifi", ""); } else stat("wifi", errText(out), "bad"); });
  $("wifiDisc").onclick = () => run("wifi_disconnect", {}, "wifi", (ok, out) => stat("wifi", ok ? "Disconnected" : errText(out), ok ? "ok" : "bad"));
  $("wifiOn").onclick = () => run("radio_set", { radio: "wifi", on: true }, "wifi", (ok, out) => stat("wifi", ok ? "Wi-Fi on" : errText(out), ok ? "ok" : "bad"));
  $("wifiOff").onclick = () => run("radio_set", { radio: "wifi", on: false }, "wifi", (ok, out) => stat("wifi", ok ? "Wi-Fi off" : errText(out), ok ? "ok" : "bad"));

  // ---- Bluetooth ----
  function showBt(o) {
    $("btState").textContent = o.radio ? "(" + o.radio + ")" : "";
    const box = $("btDevs"); box.textContent = "";
    const add = (d, nearby) => {
      const row = document.createElement("div"); row.className = "item";
      const t = document.createElement("span"); t.textContent = `${d.name}${d.connected ? " · connected" : ""}${nearby ? " · nearby" : ""}`;
      const button = (label, tool) => {
      const b = document.createElement("button"); b.textContent = label;
      b.onclick = () => run(tool, { device: d.id }, "bt", (ok, out) => { stat("bt", ok ? "Done" : errText(out), ok ? "ok" : "bad"); if (ok) run("bluetooth_list", {}, null, (k, x) => { if (k) showBt(x); }); });
      return b;
      };
      row.append(t);
      // Classic Bluetooth only: LE mice and keyboards reconnect by themselves.
      if (!nearby && d.kind === "bluetooth") row.append(d.connected ? button("Disconnect", "bluetooth_disconnect") : button("Connect", "bluetooth_connect"));
      row.append(nearby ? button("Pair", "bluetooth_pair") : button("Remove", "bluetooth_unpair")); box.appendChild(row);
    };
    for (const d of o.paired || []) add(d, false);
    for (const d of o.nearby || []) if (!d.paired) add(d, true);
    if (!box.childElementCount) box.textContent = "No devices.";
  }
  $("btScan").onclick = () => run("bluetooth_list", { include_nearby: true, scan_seconds: 8 }, "bt", (ok, out) => { if (ok) { showBt(out); stat("bt", ""); } else stat("bt", errText(out), "bad"); });
  $("btOn").onclick = () => run("radio_set", { radio: "bluetooth", on: true }, "bt", (ok, out) => { stat("bt", ok ? "Bluetooth on" : errText(out), ok ? "ok" : "bad"); });
  $("btOff").onclick = () => run("radio_set", { radio: "bluetooth", on: false }, "bt", (ok, out) => { stat("bt", ok ? "Bluetooth off" : errText(out), ok ? "ok" : "bad"); });

  $("pageOpen").onclick = () => run("settings_open", { page: $("pageSel").value }, "page", (ok, out) => stat("page", ok ? "Opened on the PC" : errText(out), ok ? "ok" : "bad"));

  // ---- WinAssist settings ----
  function showConfig(c, by) {
    if (cfgDirty) { if (by) $("cfgStatus").textContent = "Changed on " + by + " too; saving will overwrite that."; return; }
    cfg = c; cfgDirty = false;
    const kind = $("cfgKind"); kind.textContent = "";
    for (const p of c.providers) { const o = document.createElement("option"); o.value = p.kind; o.textContent = p.label; kind.appendChild(o); }
    kind.value = c.provider.kind;
    fillModels(c.provider.kind);
    $("cfgModel").value = c.provider.model; $("cfgUrl").value = c.provider.base_url; $("cfgReason").value = c.provider.reasoning || "off";
    $("cfgKeyState").textContent = c.has_key ? "(saved on the PC)" : "(none saved)"; $("cfgKey").value = "";
    $("cfgDanger").checked = c.policy.confirm !== "all_changes"; $("cfgAll").checked = c.policy.confirm === "all_changes";
    const tools = $("cfgTools"); tools.textContent = "";
    const off = new Set(c.policy.disabled_tools || []);
    for (const t of c.tools) {
      const l = document.createElement("label"); l.className = "field"; l.title = t.description;
      const s = document.createElement("span"); s.textContent = t.name;
      const cb = document.createElement("input"); cb.type = "checkbox"; cb.checked = !off.has(t.name); cb.dataset.tool = t.name; cb.onchange = dirty;
      l.append(s, cb); tools.appendChild(l);
    }
    showRoots(c.allowed_roots);
    $("cfgTray").checked = c.close_to_tray;
    $("cfgLogin").checked = !!c.start_at_login;
    const v = c.voice, vs = $("cfgVoice"); vs.textContent = "";
    for (const [id, label] of v.services) { const o = document.createElement("option"); o.value = id; o.textContent = label; vs.appendChild(o); }
    vs.value = v.service; $("cfgVoiceSend").checked = v.auto_send; $("cfgVoiceState").textContent = v.status;
    const r = c.remote;
    $("cfgRemote").textContent = `${{ lan: "Same Wi-Fi only", tailscale: "Permanent address (Tailscale)", cloudflare_named: "Permanent address (your domain)" }[r.transport] || "From anywhere (temporary address)"} · mouse and keyboard control ${r.allow_control ? "allowed" : "off"} · ${r.confirm_all_from_phone ? "asks before every change from a phone" : "asks before risky changes"}`;
    $("cfgStatus").textContent = by ? "Changed on " + by + "." : "";
  }
  function fillModels(kind) {
    const dl = $("cfgModels"); dl.textContent = "";
    const p = cfg.providers.find((x) => x.kind === kind); if (!p) return;
    for (const m of p.models) { const o = document.createElement("option"); o.value = m; dl.appendChild(o); }
  }
  function showRoots(roots) {
    const box = $("cfgRoots"); box.textContent = "";
    for (const r of roots) {
      const row = document.createElement("div"); row.className = "item";
      const t = document.createElement("code"); t.textContent = r;
      const b = document.createElement("button"); b.textContent = "Remove";
      b.onclick = () => { row.remove(); dirty(); };
      row.dataset.root = r; row.append(t, b); box.appendChild(row);
    }
  }
  function dirty() { cfgDirty = true; $("cfgStatus").textContent = "Not saved yet"; }
  for (const id of ["cfgModel", "cfgUrl", "cfgReason", "cfgKey", "cfgDanger", "cfgAll", "cfgTray", "cfgLogin", "cfgVoice", "cfgVoiceSend"]) $(id).addEventListener("input", dirty);
  $("cfgKind").onchange = (e) => {
    const p = cfg.providers.find((x) => x.kind === e.target.value);
    if (p) { $("cfgUrl").value = p.base_url; $("cfgModel").value = p.models[0] || ""; fillModels(p.kind); }
    $("cfgKeyState").textContent = "(enter the key for this provider if it isn't saved)";
    dirty();
  };
  $("cfgAddRoot").onclick = () => {
    const v = $("cfgNewRoot").value.trim(); if (!v) return;
    const row = document.createElement("div"); row.className = "item"; row.dataset.root = v;
    const t = document.createElement("code"); t.textContent = v;
    const b = document.createElement("button"); b.textContent = "Remove"; b.onclick = () => { row.remove(); dirty(); };
    row.append(t, b); $("cfgRoots").appendChild(row); $("cfgNewRoot").value = ""; dirty();
  };
  $("cfgSave").onclick = () => {
    if (!cfg) return;
    const disabled = [...document.querySelectorAll("#cfgTools input[data-tool]")].filter((c) => !c.checked).map((c) => c.dataset.tool);
    const key = $("cfgKey").value.trim();
    const config = {
      provider: { kind: $("cfgKind").value, base_url: $("cfgUrl").value.trim(), model: $("cfgModel").value.trim(), reasoning: $("cfgReason").value },
      policy: { confirm: $("cfgAll").checked ? "all_changes" : "dangerous_only", disabled_tools: disabled },
      allowed_roots: [...document.querySelectorAll("#cfgRoots [data-root]")].map((r) => r.dataset.root),
      close_to_tray: $("cfgTray").checked,
      start_at_login: $("cfgLogin").checked,
      voice: { service: $("cfgVoice").value, auto_send: $("cfgVoiceSend").checked },
    };
    if (key) config.api_key = key;
    $("cfgKey").value = "";
    $("cfgStatus").textContent = "Saving…";
    cfgDirty = false;
    send({ t: "set_config", config });
  };

  // ---- approvals while the settings screen is open ----
  const sheetIds = new Set();
  window.settingsConfirm = (m) => {
    // Over the chat the card itself is visible; elsewhere it needs the sheet.
    if ($("settings").classList.contains("hidden") && $("screen").classList.contains("hidden")) return;
    sheetIds.add(m.id);
    const s = $("sheet"); s.textContent = "";
    const h = document.createElement("div"); h.className = "muted"; h.textContent = "Approve this change?";
    const sum = document.createElement("div"); sum.className = "sum"; sum.textContent = m.summary;
    const row = document.createElement("div"); row.className = "row";
    const deny = document.createElement("button"); deny.textContent = "Deny";
    const allow = document.createElement("button"); allow.textContent = "Allow"; allow.className = m.risk === "dangerous" ? "danger" : "primary";
    deny.onclick = () => send({ t: "approve", id: m.id, allow: false });
    allow.onclick = () => send({ t: "approve", id: m.id, allow: true });
    row.append(deny, allow); s.append(h, sum, row); s.className = m.risk;
  };
  window.settingsConfirmDone = (m) => { if (sheetIds.delete(m.id)) hideSheet(); };
  window.hideSheet = hideSheet;
  function hideSheet() { $("sheet").className = "hidden"; $("sheet").textContent = ""; }

  // ---- replies ----
  window.onSettingsMsg = (m) => {
    if (m.t === "tool_result") {
      const p = pending.get(m.req); if (!p) return; pending.delete(m.req);
      if (p.done) p.done(m.ok, m.output); else if (p.section) stat(p.section, m.ok ? "Done" : errText(m.output), m.ok ? "ok" : "bad");
    } else if (m.t === "config") {
      showConfig(m.config, m.changed_by);
      if (m.changed_by) toast("Settings saved");
    } else if (m.t === "config_error") {
      $("cfgStatus").textContent = m.text; cfgDirty = true; toast(m.text, 4000);
    }
  };
})();
