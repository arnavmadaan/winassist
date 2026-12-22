// Runs on the audio thread: passes microphone samples to voice.js in ~40 ms pieces.
class Mic extends AudioWorkletProcessor {
  constructor() { super(); this.buf = []; this.n = 0; }
  process(inputs) {
    const ch = inputs[0];
    if (!ch || !ch.length) return true;
    const mono = new Float32Array(ch[0].length);
    for (const c of ch) for (let i = 0; i < mono.length; i++) mono[i] += c[i] / ch.length;
    this.buf.push(mono); this.n += mono.length;
    if (this.n >= sampleRate / 25) {
      const out = new Float32Array(this.n);
      let at = 0;
      for (const b of this.buf) { out.set(b, at); at += b.length; }
      this.port.postMessage(out, [out.buffer]);
      this.buf = []; this.n = 0;
    }
    return true;
  }
}
registerProcessor("mic", Mic);
