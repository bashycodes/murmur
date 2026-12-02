# A Murmur voice action script (a copy of Murmur's "TickTick task" template;
# yours to edit, Murmur never overwrites it).
#
# Adds a task through TickTick's Open API (developer.ticktick.com) with the
# access token in the TICKTICK_TOKEN environment variable (set it in
# Windows' environment variables, then restart Murmur). The action's AI step
# reads `title`, `due` (YYYY-MM-DD) and `list` out of the dictation; they
# come as JSON on stdin with the text. Without a list it goes to the Inbox.
import datetime
import json
import os
import sys
import urllib.error
import urllib.request

API = "https://api.ticktick.com/open/v1"


def call(method, path, body=None):
    req = urllib.request.Request(
        API + path,
        method=method,
        data=None if body is None else json.dumps(body).encode("utf-8"),
        headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(req, timeout=8) as r:
            return json.load(r)
    except urllib.error.HTTPError as e:
        sys.exit(f"TickTick said {e.code} {e.reason}")
    except urllib.error.URLError as e:
        sys.exit(f"Couldn't reach TickTick: {e.reason}")


d = json.load(sys.stdin)
token = os.environ.get("TICKTICK_TOKEN")
if not token:
    sys.exit("Set TICKTICK_TOKEN to your TickTick Open API access token")
f = d.get("fields") or {}
task = {"title": f.get("title") or d["text"]}
if f.get("due"):
    try:
        # Local midnight of that day, with this PC's offset on that date.
        day = datetime.datetime.strptime(f["due"], "%Y-%m-%d").astimezone()
    except ValueError:
        sys.exit(f"The due date isn't YYYY-MM-DD: {f['due']}")
    task.update(dueDate=day.strftime("%Y-%m-%dT%H:%M:%S%z"), isAllDay=True)
where = "Inbox"
if f.get("list"):
    want = f["list"].strip().lower()
    match = [p for p in call("GET", "/project") if p.get("name", "").strip().lower() == want]
    if match:
        task["projectId"] = match[0]["id"]
        where = match[0]["name"]
call("POST", "/task", task)
print("Added to", where + ":", task["title"])
