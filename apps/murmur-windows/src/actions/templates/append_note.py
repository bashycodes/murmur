# A Murmur voice action script (a copy of Murmur's "Notes file" template;
# yours to edit, Murmur never overwrites it).
#
# Appends "- <time> <text>" to the file named by the MURMUR_NOTES_FILE
# environment variable (set it in Windows' environment variables, then
# restart Murmur). The dictation comes as JSON on stdin.
import datetime
import json
import os
import sys

d = json.load(sys.stdin)
path = os.environ.get("MURMUR_NOTES_FILE")
if not path:
    sys.exit("Set MURMUR_NOTES_FILE to the notes file's path")
now = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")
with open(path, "a", encoding="utf-8") as f:
    f.write(f"- {now} {d['text']}\n")
print("Noted in", os.path.basename(path))
