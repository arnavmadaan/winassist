"""Speech service for voice tests: speaks both wire formats WinAssist uses
(OpenAI-style /audio/transcriptions and DeepSeek's /tools/asr).

usage: stt_server.py [--whisper MODEL] [--say TEXT] [--port N] [--save DIR]

With --whisper it really transcribes (faster-whisper), so a test proves the
recording was intelligible. Without it, it checks the WAV and answers --say.
"""
import argparse, email.parser, email.policy, http.server, io, json, os, wave

ap = argparse.ArgumentParser()
ap.add_argument("--whisper"); ap.add_argument("--say", default="Switch to dark mode")
ap.add_argument("--port", type=int, default=18091); ap.add_argument("--save")
a = ap.parse_args()
model = None
if a.whisper:
    from faster_whisper import WhisperModel
    model = WhisperModel(a.whisper, device="cpu", compute_type="int8")
n = 0


class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.reply(200, {"ready": True})

    def do_POST(self):
        global n
        body = self.rfile.read(int(self.headers["Content-Length"]))
        msg = email.parser.BytesParser(policy=email.policy.HTTP).parsebytes(
            b"Content-Type: " + self.headers["Content-Type"].encode() + b"\r\n\r\n" + body)
        parts = {p.get_param("name", header="content-disposition"): p.get_payload(decode=True) for p in msg.iter_parts()}
        openai = self.path.endswith("/audio/transcriptions")
        if not openai and not self.path.endswith("/tools/asr"):
            return self.reply(404, {"error": {"message": "no such endpoint"}})
        if openai and "model" not in parts:
            return self.reply(400, {"error": {"message": "model is required"}})
        audio = parts.get("file", b"")
        try:
            w = wave.open(io.BytesIO(audio))
            assert (w.getnchannels(), w.getsampwidth(), w.getframerate()) == (1, 2, 16000), "want 16 kHz mono 16-bit"
        except Exception as e:
            return self.reply(400, {"error": {"message": f"bad audio: {e}"}})
        n += 1
        if a.save:
            os.makedirs(a.save, exist_ok=True)
            open(os.path.join(a.save, f"heard-{n}.wav"), "wb").write(audio)
        secs = w.getnframes() / 16000
        if model:
            # Raw samples: faster-whisper's own file decoding breaks with newer PyAV.
            import numpy as np
            pcm = np.frombuffer(w.readframes(w.getnframes()), dtype="<i2").astype("float32") / 32768
            try:
                segs, _ = model.transcribe(pcm, language="en", beam_size=5)
                text = " ".join(s.text.strip() for s in segs)
            except Exception as e:
                print(f"BROKEN {e!r}", flush=True)
                return self.reply(500, {"error": {"message": repr(e)}})
        else:
            text = a.say
        print(f"HEARD {secs:.2f}s auth={'yes' if self.headers.get('Authorization') else 'no'} text={text!r}", flush=True)
        self.reply(200, {"text": text, "duration_ms": int(secs * 1000), "request_id": str(n)})

    def reply(self, code, obj):
        out = json.dumps(obj).encode()
        self.send_response(code); self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(out))); self.end_headers(); self.wfile.write(out)

    def log_message(self, *_):
        pass


class Server(http.server.HTTPServer):
    allow_reuse_address = False  # on Windows a second copy would silently share the port


server = Server(("127.0.0.1", a.port), H)
print("READY", flush=True)
server.serve_forever()
