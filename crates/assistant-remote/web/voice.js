// Voice input: record the phone's microphone, stop when the speaker pauses, and
// send a 16 kHz WAV to the PC, which turns it into text with the user's own key.
// attachVoice(button, textarea, submit) adds it to any text box.
// Uses send()/toast()/$/b64 from app.js.
"use strict";

(function () {
  const RATE = 16000, FRAME = RATE / 50, MAX = RATE * 115;
  // Keep these in step with Endpointer in assistant-core/src/speech.rs.
  const END_SILENCE = 1300, NO_SPEECH = 8000, MIN_SPEECH = 120;

  // End-of-speech detector: 20 ms frames against a threshold that follows the
  // background noise. push() returns "waiting", "speaking", "done" or "nothing".
  function detector() {
    let noise = 0.01, loud = 0, quiet = 0, total = 0, spoke = false, frame = [];
    const d = { level: 0, state: "waiting" };
    d.push = (samples) => {
      for (const v of samples) {
        frame.push(v);
        if (frame.length < FRAME) continue;
        const rms = Math.sqrt(frame.reduce((a, x) => a + x * x, 0) / FRAME);
        frame = [];
        if (d.state === "done" || d.state === "nothing") continue;
        total += 20;
        d.level = d.level * 0.7 + Math.min(1, rms * 6) * 0.3;
        noise = rms < noise ? noise * 0.8 + rms * 0.2 : Math.min(0.05, noise * 1.002);
        if (rms > Math.min(0.06, Math.max(0.004, noise * 3))) { loud += 20; quiet = 0; spoke = spoke || loud >= MIN_SPEECH; }
        else { quiet += 20; if (quiet > 200 && !spoke) loud = 0; }
        d.state = spoke ? (quiet >= END_SILENCE ? "done" : "speaking") : total >= NO_SPEECH ? "nothing" : "waiting";
      }
      return d.state;
    };
    return d;
  }

  // Average the input each 16 kHz sample covers.
  function resampler(rate) {
    const step = rate / RATE;
    let pos = 0, acc = 0;
    return (input) => {
      const out = [];
      for (const v of input) {
        let left = 1;
        while (left > 1e-9) {
          const take = Math.min(left, step - pos);
          acc += v * take; pos += take; left -= take;
          if (pos >= step - 1e-9) { out.push(acc / step); pos = 0; acc = 0; }
        }
      }
      return out;
    };
  }

  function wav(pieces, length) {
    const b = new ArrayBuffer(44 + length * 2), v = new DataView(b);
    const str = (at, s) => { for (let i = 0; i < s.length; i++) v.setUint8(at + i, s.charCodeAt(i)); };
    str(0, "RIFF"); v.setUint32(4, 36 + length * 2, true); str(8, "WAVEfmt ");
    v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
    v.setUint32(24, RATE, true); v.setUint32(28, RATE * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
    str(36, "data"); v.setUint32(40, length * 2, true);
    let at = 44;
    for (const p of pieces) for (const s of p) { v.setInt16(at, Math.max(-1, Math.min(1, s)) * 32767, true); at += 2; }
    return new Uint8Array(b);
  }

  let rec = null;            // the recording in progress
  const waiting = new Map(); // req -> { button, box, submit, timer }
  let seq = Math.floor(Math.random() * 1e9);

  function look(button, state, text) {
    button.classList.toggle("listening", state === "listening");
    button.classList.toggle("busy", state === "busy");
    button.setAttribute("aria-label", state === "listening" ? "Stop listening" : "Speak");
    const bar = $("voiceBar");
    if (state) button.parentElement.before(bar); // next to the box being spoken into
    bar.classList.toggle("hidden", !state);
    $("voiceText").textContent = text || "";
    $("voiceLevel").classList.toggle("hidden", state !== "listening");
  }

  async function start(target) {
    if (!navigator.mediaDevices || !window.AudioWorkletNode) {
      return toast("The browser only allows the microphone on a secure address. Use \"From anywhere\" on the PC, or your keyboard's own mic key.", 6000);
    }
    const r = rec = { target, pieces: [], length: 0, detect: detector() };
    look(target.button, "busy", "Starting the microphone…");
    try {
      // Create the context inside the tap: iOS keeps it suspended otherwise.
      r.ctx = new (window.AudioContext || window.webkitAudioContext)();
      r.ctx.resume();
      r.stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
      await r.ctx.audioWorklet.addModule("mic-worklet.js");
    } catch (e) {
      if (rec === r) rec = null;
      release(r); look(target.button, "");
      const denied = e && (e.name === "NotAllowedError" || e.name === "SecurityError");
      return toast(denied ? "Allow the microphone for this page in the browser's site settings." : e && e.name === "NotFoundError" ? "No microphone found." : "Could not use the microphone.", 5000);
    }
    if (rec !== r) return release(r); // cancelled while the permission prompt was open
    const down = resampler(r.ctx.sampleRate);
    r.node = new AudioWorkletNode(r.ctx, "mic");
    r.node.port.onmessage = (e) => {
      if (rec !== r) return;
      const s = down(e.data);
      r.pieces.push(s); r.length += s.length;
      const state = r.detect.push(s);
      $("voiceLevel").value = r.detect.level;
      if (state === "nothing") { cancel(); toast("I didn't hear anything.", 4000); }
      else if (state === "done" || r.length >= MAX) finish();
    };
    r.ctx.createMediaStreamSource(r.stream).connect(r.node);
    look(target.button, "listening", "Listening…");
    if (navigator.vibrate) navigator.vibrate(30);
  }

  function release(r) {
    if (r.stream) for (const t of r.stream.getTracks()) t.stop();
    if (r.ctx && r.ctx.state !== "closed") r.ctx.close();
  }

  function cancel() {
    const r = rec; rec = null;
    if (r) { release(r); look(r.target.button, ""); }
    for (const [req, w] of waiting) { clearTimeout(w.timer); waiting.delete(req); look(w.button, ""); }
  }

  function finish() {
    const r = rec; if (!r) return;
    rec = null; release(r);
    if (r.length < RATE / 5) { look(r.target.button, ""); return toast("That was too short. Tap, speak, then pause."); }
    if (!session || ws.readyState !== 1) { look(r.target.button, ""); return toast("Not connected"); }
    const req = ++seq;
    const timer = setTimeout(() => { if (waiting.delete(req)) { look(r.target.button, ""); toast("The PC didn't answer. Try again."); } }, 75000);
    waiting.set(req, { ...r.target, timer });
    look(r.target.button, "busy", "Writing down what you said…");
    send({ t: "voice", req, data: b64(wav(r.pieces, r.length)) });
  }

  // The PC's answer. Other phones see it too and ignore it.
  window.onTranscript = (m) => {
    const w = waiting.get(m.req); if (!w) return;
    clearTimeout(w.timer); waiting.delete(m.req); look(w.button, "");
    if (!m.ok) return toast(m.text, 5000);
    const fresh = !w.box.value.trim();
    w.box.value = fresh ? m.text : w.box.value.trimEnd() + " " + m.text;
    w.box.dispatchEvent(new Event("input"));
    // Never send a half-typed message on the user's behalf.
    if (m.send && fresh) w.submit(); else w.box.focus();
  };

  window.attachVoice = (button, box, submit) => {
    const target = { button, box, submit };
    button.addEventListener("click", () => {
      if (rec && rec.target.button === button) return rec.node ? finish() : cancel();
      cancel(); start(target);
    });
  };
  $("voiceCancel").onclick = cancel;
  window.cancelVoice = cancel;
  // Don't keep listening in the background.
  document.addEventListener("visibilitychange", () => { if (document.hidden && rec) cancel(); });

  attachVoice($("micBtn"), $("input"), () => { if (!busy) submit(); });
  attachVoice($("taskMic"), $("taskInput"), () => { if (!busy) $("taskGo").click(); });
})();
