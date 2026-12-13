# A Murmur plugin script (a copy of Murmur's "Start Claude agent"
# template; yours to edit, Murmur never overwrites it).
#
# Starts `claude -p` in the folder chosen on the plugin's script step (else
# the MURMUR_AGENT_DIR environment variable), with the dictation as its
# prompt, and returns at once: the agent leaves Murmur's job, so it keeps
# running past Murmur's 10 s limit, and writes its answer to
# murmur-agent.log in that folder. The prompt goes to claude on its input,
# never on a command line, so the dictated text stays data. Add claude
# flags (such as a permission mode) to ARGS.
import json
import os
import shutil
import subprocess
import sys

ARGS = ["-p"]

d = json.load(sys.stdin)
cwd = os.environ.get("MURMUR_AGENT_DIR")
if not cwd or not os.path.isdir(cwd):
    sys.exit("Choose the agent's folder on the plugin's script step")
claude = shutil.which("claude")
if not claude:
    sys.exit("claude was not found on PATH")
# DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB
flags = 0x08 | 0x200 | 0x01000000 if os.name == "nt" else 0
with open(os.path.join(cwd, "murmur-agent.log"), "ab") as log:
    p = subprocess.Popen(
        [claude, *ARGS],
        cwd=cwd,
        stdin=subprocess.PIPE,
        stdout=log,
        stderr=subprocess.STDOUT,
        creationflags=flags,
        start_new_session=os.name != "nt",
    )
p.stdin.write(d["text"].encode("utf-8"))
p.stdin.close()
print("Agent started")
