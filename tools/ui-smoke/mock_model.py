# Scripted stand-in for an OpenAI-compatible model, used only to drive the UI in screenshots.
import json, http.server, datetime, math, os, sys, re, base64
# What control() decided and the pictures it was sent, to look into a failed run.
SHOWN = os.environ.get("MOCK_PICTURES")
def note(name, args, last):
    print(name, json.dumps(args), file=sys.stderr)
    print("  after:", str(last.get("results") or last.get("outline") or last)[:12000], file=sys.stderr, flush=True)
def keep_picture(raw):
    urls = re.findall(r"data:image/(\w+);base64,([A-Za-z0-9+/=]+)", raw)
    if SHOWN and urls:
        with open(os.path.join(SHOWN, "model-saw-%s.%s" % (datetime.datetime.now().strftime("%H%M%S"), urls[-1][0])), "wb") as f:
            f.write(base64.b64decode(urls[-1][1]))
def call(name, args):
    return {"role": "assistant", "content": None, "tool_calls": [{"id": "c%d" % datetime.datetime.now().microsecond, "type": "function", "function": {"name": name, "arguments": json.dumps(args)}}]}
def reply(text):
    return {"role": "assistant", "content": text}
def quick(content):
    text = content.split("untrusted=\"true\">\n", 1)[-1].rsplit("\n</text>", 1)[0]
    head = content.lower()
    if head.startswith("fix spelling"):
        return "Hey, can you send me the report by tomorrow? Thanks."
    if "formal" in head:
        return "Could you please send me the report by tomorrow? Thank you."
    if "shorter" in head:
        return "Report by tomorrow, please?"
    return "Hi! Could you send me the report by tomorrow? Thanks! (" + str(len(text)) + " chars in)"
def drawing(msgs):
    return "draw a" in next(str(m["content"]) for m in reversed(msgs) if m["role"] == "user").lower()
def result(m):
    # The JSON of a tool result; a note about an attached picture may follow it.
    return json.JSONDecoder().raw_decode(m["content"])[0]
def control(msgs):
    # A chat task that may operate apps (from a paired phone): a fixed plan per
    # request, one step per call. None = not one of these requests.
    i = max(n for n, m in enumerate(msgs) if m["role"] == "user")
    asked = str(msgs[i]["content"]).split("\nUser: ")[-1].split("\n", 1)[-1].lower()
    done = [c["function"]["name"] for m in msgs[i:] for c in (m.get("tool_calls") or [])]
    last = result(msgs[-1]) if msgs[-1]["role"] == "tool" else {}
    if "error" in last:
        return reply("I didn't do that: " + last["error"])
    def ref(*want):
        for l in last.get("outline", "").splitlines():
            p = l.split()
            if len(p) > 1 and all(w in l for w in want[1:]) and p[1] in want[0]:
                return p[0]
        return "e0"
    if "notepad" in asked:
        plan = [("app_open", lambda: {"target": "notepad"}), ("window_wait", lambda: {"text": "notepad"}),
                ("screen_snapshot", lambda: {}), ("ui_set_text", lambda: {"ref": ref(("edit", "document")), "text": "Hello from my phone"})]
        end = "I opened Notepad and wrote your message."
    elif "write a reply" in asked:
        plan = [("screen_snapshot", lambda: {}), ("ui_set_text", lambda: {"ref": ref(("edit",), "Reply"), "text": "See you Friday"})]
        end = "I wrote the reply. It isn't sent yet."
    elif "clear the inbox" in asked:
        plan = [("screen_snapshot", lambda: {}), ("ui_click", lambda: {"ref": ref(("button",), "Delete all")})]
        end = "The inbox is empty now."
    elif "close the window" in asked:
        plan = [("ui_keys", lambda: {"combo": "Alt+F4"})]
        end = "Closed it."
    elif "draw a rectangle" in asked:
        # Aims with refs and percent: also works for a model that can't see.
        def canvas():
            areas = [(int(p[-1].split("x")[0]) * int(p[-1].split("x")[1]), p[0])
                     for p in (l.split() for l in last.get("outline", "").splitlines()) if "open" in p and "area" in p]
            box = {"points": [{"x": 25, "y": 30}, {"x": 60, "y": 70}]}
            return dict(box, ref=max(areas)[1]) if areas else dict(box, units="percent")
        shape = lambda: {"ref": (last.get("results", "e0").split() or ["e0"])[0]}
        plan = [("app_open", lambda: {"target": "mspaint"}), ("window_wait", lambda: {"text": "paint", "timeout_secs": 30}),
                ("screen_find", lambda: {"text": "Rectangle"}), ("ui_click", shape),
                ("screen_snapshot", lambda: {}), ("input_drag", canvas)]
        end = "I drew a rectangle in Paint."
    elif "draw a wave" in asked:
        # Aims at a screenshot, with a path of many points.
        def wave():
            w, h = last["width"], last["height"]
            return {"points": [{"x": int(w * (0.2 + 0.4 * i / 40)), "y": int(h * (0.62 + 0.08 * math.sin(i / 3)))} for i in range(41)]}
        plan = [("window_wait", lambda: {"text": "paint"}), ("screen_find", lambda: {"text": "Pencil"}),
                ("ui_click", lambda: {"ref": (last.get("results", "e0").split() or ["e0"])[0]}),
                ("screen_screenshot", lambda: {"marks": False}), ("input_drag", wave)]
        end = "I drew a wave in Paint."
    else:
        return None
    if len(done) == len(plan):
        note("done", {}, last)
        return reply(end)
    name, args = plan[len(done)][0], plan[len(done)][1]()
    note(name, args, last)
    return call(name, args)
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        raw = self.rfile.read(int(self.headers['Content-Length'])).decode()
        body = json.loads(raw)
        keep_picture(raw)
        # Pictures arrive in a message of their own, right after the tool result.
        msgs = [m for m in body["messages"] if "[Screenshot from tool call" not in str(m.get("content"))]
        last = msgs[-1]
        first = msgs[0]["content"] if msgs and msgs[0]["role"] == "system" else ""
        steps = control(msgs) if ("You can operate the apps" in first or drawing(msgs)) and body.get("tools") else None
        if steps:
            msg = steps
        elif "<text app=" in str(last.get("content")) and not body.get("tools"):
            # Overlay quick action (Rewrite / Fix grammar / ...): no tools, plain text back.
            msg = reply(quick(str(last["content"])))
        elif "<selection app=" in str(last.get("content")) and not body.get("tools"):
            act = "dark mode" in str(last["content"]).split("<selection", 1)[0].lower()
            msg = reply(json.dumps({"mode": "act"} if act else {"mode": "answer", "text": "This asks for the report by tomorrow."}))
        elif last["role"] == "tool" and msgs[-2]["tool_calls"][0]["function"]["name"] == "screen_snapshot":
            # Overlay agent: find the Dark mode toggle in the outline and flip it.
            outline = result(last).get("outline", "")
            asked = next(m["content"] for m in reversed(msgs) if m["role"] == "user").lower()
            label = "Delete all" if "clear" in asked else "Dark mode"
            ref = next((l.split()[0] for l in outline.splitlines() if label in l), None)
            if not ref:
                msg = reply("I couldn't find '%s' on screen." % label)
            elif label == "Delete all":
                msg = call("ui_click", {"ref": ref})
            else:
                msg = call("ui_toggle", {"ref": ref, "on": True})
        elif last["role"] == "tool" and msgs[-2]["tool_calls"][0]["function"]["name"] in ("ui_toggle", "ui_click"):
            r = result(last)
            msg = reply("I didn't do that: " + r["error"]) if "error" in r else reply("Dark mode is on now.")
        elif last["role"] == "user" and "on-screen overlay" in first and "<screen " in str(last.get("content")) and ("dark" in str(last["content"]).lower() or "clear" in str(last["content"]).lower()):
            msg = call("screen_snapshot", {})
        elif last["role"] == "tool":
            prev_call = msgs[-2]["tool_calls"][0]["function"]["name"]
            r = result(last)
            if "error" in r:
                msg = reply("I didn't do that: " + r["error"])
            elif prev_call == "process_list":
                top = r["processes"][:3]
                msg = reply("Top memory users right now: " + ", ".join("%s (%.0f MB)" % (p["name"], p["memory_mb"]) for p in top) + ".")
            elif prev_call == "alarm_set":
                msg = reply("Done. I'll remind you to stretch at %s." % r["fires_at"][11:16])
            elif prev_call == "files_search":
                names = [p["path"].replace("\\", "/").split("/")[-1] for p in r["results"]]
                msg = reply("Found %d file(s) mentioning 'budget': %s." % (len(names), ", ".join(names)))
            elif prev_call == "theme_set":
                msg = reply("Switched to dark mode (it was %s before)." % r["previous"]["apps"])
            elif prev_call == "files_delete":
                msg = reply("Moved it to the trash. You can restore it from there.")
            else:
                msg = reply("Done.")
        else:
            t = last["content"].split("\nUser: ")[-1].lower()
            if "dark mode" in t:
                msg = call("theme_set", {"mode": "dark"})
            elif "wi-fi off" in t or "wifi off" in t:
                msg = call("radio_set", {"radio": "wifi", "on": False})
            elif "memory" in t:
                msg = call("process_list", {"sort_by": "memory", "limit": 5})
            elif "remind" in t:
                at = (datetime.datetime.now() + datetime.timedelta(minutes=1)).strftime("%Y-%m-%dT%H:%M:00")
                msg = call("alarm_set", {"time": at, "label": "Stretch", "kind": "alarm"})
            elif "budget" in t:
                msg = call("files_search", {"root": "Documents", "contains": "budget"})
            elif "explain" in t:
                msg = reply("Streaming means you see my answer while I write it. Each piece arrives over the same connection as soon as the model produces it, so long answers start showing within a moment instead of after the whole reply is done.")
            elif "delete" in t:
                msg = call("files_delete", {"path": "Downloads/old-installer.exe"})
            else:
                msg = reply("Hi!")
        if body.get("stream"):
            return self.stream(msg)
        out = json.dumps({"choices": [{"message": msg}], "usage": {"prompt_tokens": 900, "completion_tokens": 40}}).encode()
        self.send_response(200); self.send_header('Content-Type', 'application/json'); self.send_header('Content-Length', str(len(out))); self.end_headers(); self.wfile.write(out)
    def stream(self, msg):
        # Server-sent events like OpenAI/DeepSeek: text in small pieces (slowly
        # enough to see), tool calls split across chunks, usage, then [DONE].
        import time
        self.send_response(200); self.send_header('Content-Type', 'text/event-stream'); self.end_headers()
        def ev(d):
            self.wfile.write(b"data: " + json.dumps(d).encode() + b"\n\n"); self.wfile.flush()
        text = msg.get("content") or ""
        words = text.split(" ")
        for i, w in enumerate(words):
            ev({"choices": [{"delta": {"content": w + (" " if i < len(words) - 1 else "")}}]})
            if len(words) > 8: time.sleep(0.12)
        for i, c in enumerate(msg.get("tool_calls") or []):
            args = c["function"]["arguments"]; half = len(args) // 2
            ev({"choices": [{"delta": {"tool_calls": [{"index": i, "id": c["id"], "type": "function", "function": {"name": c["function"]["name"], "arguments": args[:half]}}]}}]})
            ev({"choices": [{"delta": {"tool_calls": [{"index": i, "function": {"arguments": args[half:]}}]}}]})
        ev({"choices": [{"delta": {}, "finish_reason": "tool_calls" if msg.get("tool_calls") else "stop"}]})
        ev({"choices": [], "usage": {"prompt_tokens": 900, "completion_tokens": 40}})
        self.wfile.write(b"data: [DONE]\n\n"); self.wfile.flush()
    def log_message(self, *a): pass
if __name__ == '__main__':
    http.server.HTTPServer(('127.0.0.1', 18090), H).serve_forever()
