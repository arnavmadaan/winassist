# Scripted stand-in for an OpenAI-compatible model, used only to drive the UI in screenshots.
import json, http.server, datetime
def call(name, args):
    return {"role": "assistant", "content": None, "tool_calls": [{"id": "c%d" % datetime.datetime.now().microsecond, "type": "function", "function": {"name": name, "arguments": json.dumps(args)}}]}
def reply(text):
    return {"role": "assistant", "content": text}
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        msgs = body["messages"]; last = msgs[-1]
        if last["role"] == "tool":
            prev_call = msgs[-2]["tool_calls"][0]["function"]["name"]
            r = json.loads(last["content"])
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
            t = last["content"].lower()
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
            elif "delete" in t:
                msg = call("files_delete", {"path": "Downloads/old-installer.exe"})
            else:
                msg = reply("Hi!")
        out = json.dumps({"choices": [{"message": msg}], "usage": {"prompt_tokens": 900, "completion_tokens": 40}}).encode()
        self.send_response(200); self.send_header('Content-Type', 'application/json'); self.send_header('Content-Length', str(len(out))); self.end_headers(); self.wfile.write(out)
    def log_message(self, *a): pass
if __name__ == '__main__':
    http.server.HTTPServer(('127.0.0.1', 18090), H).serve_forever()
