"""Scripted stand-in for the AI model while filming the demo. It only chooses
the steps; WinAssist carries every one of them out for real, and the answers
are made from the real results. Needs no key and no internet."""
import datetime, http.server, json, re, sys, time

def call(*cs):
    return {"role": "assistant", "content": None, "tool_calls": [
        {"id": "c%d" % (time.time_ns() // 1000 + i), "type": "function", "function": {"name": n, "arguments": json.dumps(a)}} for i, (n, a) in enumerate(cs)]}
def reply(t): return {"role": "assistant", "content": t}
def parsed(m):
    try: return json.JSONDecoder().raw_decode(m["content"])[0]
    except Exception: return {}

DL = "Downloads/"
SORT = {"Documents": ("pdf", "docx", "xlsx", "txt", "pptx"), "Pictures": ("jpg", "png"), "Music": ("mp3",), "Archives": ("zip",)}
def sort_moves(r):
    out = []
    for e in r.get("entries", []):
        if e["type"] != "file": continue
        ext = e["name"].rsplit(".", 1)[-1].lower()
        for k, v in SORT.items():
            if ext in v: out.append(("files_move", {"from": DL + e["name"], "to": DL + k + "/" + e["name"]}))
    return out

def refs(outline):
    found, big = {}, (0, "e0")
    for l in outline.splitlines():
        m = re.match(r'\s*(e\d+)\s+(\w+)(?:\s+"([^"]*)")?', l)
        if not m: continue
        found.setdefault((m[3] or "").lower(), m[1])
        a = re.search(r"(\d+)x(\d+)", l)
        if "open" in l and "area" in l and a and int(a[1]) * int(a[2]) > big[0]: big = (int(a[1]) * int(a[2]), m[1])
    return found, big[1]

def paint(results, n):
    snap = next((r for r in results if "outline" in r), None)
    start = [[("app_open", {"target": "mspaint"})], [("window_wait", {"text": "paint", "timeout_secs": 30})], [("screen_snapshot", {"max_nodes": 1500})]]
    if n < len(start): return call(*start[n])
    f, canvas = refs(snap["outline"])
    def shape(tool, colour, x0, y0, x1, y1):
        c = [("ui_click", {"ref": f[colour]})] if colour in f else []
        return c + [("ui_click", {"ref": f.get(tool, "e0")}), ("input_drag", {"ref": canvas, "points": [{"x": x0, "y": y0}, {"x": x1, "y": y1}]})]
    steps = [shape("rectangle", "indigo", 30, 48, 62, 86), shape("triangle", "red", 26, 20, 66, 48),
             shape("rectangle", "brown", 42, 62, 50, 86), shape("rectangle", "turquoise", 33, 56, 39, 66), shape("rectangle", "turquoise", 53, 56, 59, 66),
             shape("oval", "orange", 74, 10, 84, 28)]
    n -= len(start)
    return call(*steps[n]) if n < len(steps) else reply("Done. I drew a house in Paint, with a door, two windows and a sun.")

def brain(msgs, tools):
    i = max(k for k, m in enumerate(msgs) if m["role"] == "user")
    asked = str(msgs[i]["content"]).split("\nUser: ")[-1].lower()
    results = [parsed(m) for m in msgs[i:] if m["role"] == "tool"]
    n = sum(1 for m in msgs[i:] if m.get("tool_calls"))      # answers so far
    last = results[-1] if results else {}
    if not tools and "<text app=" in asked:                       # pop-up quick action
        head = asked.split("<text", 1)[0]
        if "formal" in head: return reply("Hello Priya,\n\nCould you please send me the final report by tomorrow? I would like to review it before the client call on Friday.\n\nThank you.")
        return reply("Hey Priya, can you send me the final report by tomorrow? I want to check it before the client call on Friday. Thanks!")
    bad = next((r["error"] for r in results if "error" in r), None)
    if bad and "paint" not in asked: return reply("I didn't do that: " + str(bad))
    if "go dark" in asked:
        plan = [[("theme_set", {"mode": "dark"})], [("wallpaper_set", {"path": "Pictures/night.png", "style": "fill"})],
                [("accent_color_set", {"color": "#E2572B", "show_on_start_and_taskbar": False})], [("taskbar_set", {"alignment": "left", "search": "hidden"})]]
        return call(*plan[n]) if n < len(plan) else reply("Done. Dark mode is on, the night wallpaper is up, the accent is orange and your taskbar icons are on the left.")
    if "sort my downloads" in asked:
        if n == 0: return call(("files_list", {"path": "Downloads"}))
        moves = sort_moves(results[0])
        if n == 1: return call(*[("files_create_folder", {"path": DL + k}) for k in SORT])
        k = (n - 2) * 2
        if k < len(moves): return call(*moves[k:k + 2])
        left = [e["name"] for e in results[0]["entries"] if e["type"] == "file"]
        return reply("Sorted %d files into Documents, Pictures, Music and Archives." % len(moves) + (" I left %s where it is: it's an old installer." % "old-installer.exe" if "old-installer.exe" in left else ""))
    if "old installer" in asked:
        return call(("files_delete", {"path": DL + "old-installer.exe"})) if n == 0 else reply("It's in the Recycle Bin, so you can still get it back.")
    if "budget" in asked and "every" not in asked:
        if n == 0: return call(("files_search", {"root": "Documents", "contains": "budget"}))
        names = [p["path"].replace("\\", "/").split("/")[-1] for p in last["results"]]
        return reply("%d files mention it: %s." % (len(names), ", ".join(names)))
    if "memory" in asked:
        if n == 0: return call(("process_list", {"sort_by": "memory", "limit": 5}))
        return reply("Top memory users right now: " + ", ".join("%s (%.0f MB)" % (p["name"], p["memory_mb"]) for p in last["processes"][:3]) + ".")
    if "every weekday" in asked:
        d = datetime.date.today() + datetime.timedelta(days=1)
        if n == 0: return call(("schedule_create", {"name": "Open Notepad", "program": "C:\\Windows\\System32\\notepad.exe",
            "trigger": {"type": "weekly", "at": d.isoformat() + "T09:00:00", "days": ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday"]}}))
        return reply("Scheduled. Notepad will open at 09:00 every weekday.")
    if "remind" in asked:
        at = (datetime.datetime.now() + datetime.timedelta(minutes=1)).strftime("%Y-%m-%dT%H:%M:00")
        if n == 0: return call(("alarm_set", {"time": at, "label": "Stretch", "kind": "alarm"}))
        return reply("Okay. I'll remind you to stretch at %s." % last["fires_at"][11:16])
    if "house" in asked: return paint(results, n)
    if "packing list" in asked:
        text = "Goa packing list\r\n\r\n- Sunscreen\r\n- Swimwear\r\n- Camera and charger\r\n- Light jacket\r\n- Tickets and ID"
        if n < 3: return call([("app_open", {"target": "notepad"}), ("window_wait", {"text": "notepad"}), ("screen_snapshot", {})][n])
        if n == 3:
            e = next((l.split()[0] for l in last["outline"].splitlines() if len(l.split()) > 1 and l.split()[1] in ("edit", "document")), "e0")
            return call(("ui_set_text", {"ref": e, "text": text}))
        return reply("Notepad is open on your PC with a packing list for Goa.")
    return reply("Hi! Tell me what to do.")

class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        msgs = [m for m in body["messages"] if "[Screenshot from tool call" not in str(m.get("content"))]
        try: msg = brain(msgs, body.get("tools"))
        except Exception as e:
            import traceback; traceback.print_exc(); msg = reply("Something went wrong: %r" % e)
        print(json.dumps(msg)[:400], file=sys.stderr, flush=True)
        for m in msgs[-3:]:
            if m["role"] == "tool": print("   <-", str(m["content"])[:(9000 if "outline" in str(m["content"]) else 300)], file=sys.stderr, flush=True)
        time.sleep(.35)
        if not body.get("stream"):
            out = json.dumps({"choices": [{"message": msg}], "usage": {"prompt_tokens": 900, "completion_tokens": 40}}).encode()
            self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(out))); self.end_headers(); self.wfile.write(out); return
        self.send_response(200); self.send_header("Content-Type", "text/event-stream"); self.end_headers()
        def ev(d): self.wfile.write(b"data: " + json.dumps(d).encode() + b"\n\n"); self.wfile.flush()
        words = re.findall(r"\S+\s*", msg.get("content") or "")
        for w in words: ev({"choices": [{"delta": {"content": w}}]}); time.sleep(.045)
        for k, c in enumerate(msg.get("tool_calls") or []):
            ev({"choices": [{"delta": {"tool_calls": [{"index": k, "id": c["id"], "type": "function", "function": c["function"]}]}}]})
        ev({"choices": [{"delta": {}, "finish_reason": "tool_calls" if msg.get("tool_calls") else "stop"}]})
        ev({"choices": [], "usage": {"prompt_tokens": 900, "completion_tokens": 40}})
        self.wfile.write(b"data: [DONE]\n\n"); self.wfile.flush()
    def log_message(self, *a): pass
if __name__ == "__main__":
    http.server.ThreadingHTTPServer(("127.0.0.1", 18090), H).serve_forever()
