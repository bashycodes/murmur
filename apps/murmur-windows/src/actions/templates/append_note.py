# A Murmur plugin script (a copy of Murmur's "Notes file" template;
# yours to edit, Murmur never overwrites it).
#
# Appends "- <time> <text>" to the file chosen on the plugin's script step
# (else the MURMUR_NOTES_FILE environment variable). The dictation comes as
# JSON on stdin.
import datetime
import json
import os
import sys

d = json.load(sys.stdin)
path = os.environ.get("MURMUR_NOTES_FILE")
if not path:
    sys.exit("Choose the notes file on the plugin's script step")
now = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")
with open(path, "a", encoding="utf-8") as f:
    f.write(f"- {now} {d['text']}\n")
print("Noted in", os.path.basename(path))
