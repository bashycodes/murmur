# A Murmur voice action script (a copy of Murmur's "TickTick task" template;
# yours to edit, Murmur never overwrites it).
#
# Adds a task through TickTick's Open API (developer.ticktick.com) with the
# access token in the TICKTICK_TOKEN environment variable (set it in
# Windows' environment variables, then restart Murmur). The action's AI step
# reads `title`, `due` (YYYY-MM-DD) and `list` out of the dictation; they
# come as JSON on stdin with the text. Without a list it goes to the Inbox.
import json
import os
import sys
import urllib.request

API = "https://api.ticktick.com/open/v1"


def call(method, path, body=None):
    req = urllib.request.Request(
        API + path,
        method=method,
        data=None if body is None else json.dumps(body).encode("utf-8"),
        headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=8) as r:
        return json.load(r)


d = json.load(sys.stdin)
token = os.environ.get("TICKTICK_TOKEN")
if not token:
    sys.exit("Set TICKTICK_TOKEN to your TickTick Open API access token")
f = d.get("fields") or {}
task = {"title": f.get("title") or d["text"]}
if f.get("due"):
    task.update(dueDate=f["due"] + "T00:00:00+0000", isAllDay=True)
where = "Inbox"
if f.get("list"):
    want = f["list"].strip().lower()
    match = [p for p in call("GET", "/project") if p.get("name", "").strip().lower() == want]
    if match:
        task["projectId"] = match[0]["id"]
        where = match[0]["name"]
call("POST", "/task", task)
print("Added to", where + ":", task["title"])
