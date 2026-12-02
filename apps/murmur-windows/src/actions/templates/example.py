# A Murmur voice action script (a copy of Murmur's "Python script" template;
# yours to edit, Murmur never overwrites it).
#
# Murmur runs it with the dictation as JSON on stdin: text, raw, app, time
# and, with the AI step on, fields. Nothing comes in as arguments. The first
# line printed shows on the Murmur bar; a failure shows its first error line.
import json
import sys

d = json.load(sys.stdin)
print(d["text"])
