# murmur-server: Advanced (without Docker, and the details)

The quick start is Docker: [`docs/server-setup.md`](server-setup.md), with
the container settings in [`docs/container.md`](container.md). This page
is the rest: installing the binary with systemd (no Docker, e.g. an
air-gapped host), keys, TLS, firewall, the app settings, Hebrew and AI
cleanup, the model library and the debug capture. Sections 3-10 apply to
the container too (its config is `/data/config.toml` in the volume; run
the commands as `docker exec murmur-server murmur-server …`). Design and rules:
`docs/hybrid-architecture.md` §2.6 (transport security) and §3 (server),
`docs/protocol.md` §1.

The server only listens: it makes no outbound connections, unless you turn on
AI key sign-in (§4), which asks your AI server whether a key is good. It never
writes audio or text to disk (unless you turn on the debug capture, §9).

Running with no internet at all (server, PCs and phones on a closed
network): the short owner guide is `docs/air-gapped.md`.

## 1. Prerequisites (nothing is downloaded by the installer)

* The Parakeet model: `tools/fetch-models.sh --parakeet` (explicit, one-time
  download into `models/`), or an existing copy passed with `--model DIR`.
* Supported model folders (any sherpa-onnx NeMo transducer directory with
  `encoder*.onnx`, `decoder*.onnx`, `joiner*.onnx` and `tokens.txt`; int8
  files are preferred):
  * `sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8` (the default `install.sh`
    and `fetch-models.sh` use);
  * `sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8-non-streaming`
    (2026-10-23 survey, `docs/proposals/stt-model-survey.md`: same WER and
    speed as v2 on our set, no utterance drops on 43-56 s one-shot
    decodes; NVIDIA Open Model License). Point `[model] asr_path` (or
    `--model DIR`) at the folder; nothing else changes. Load-tested by
    `murmur-asr-sherpa/tests/model.rs` with `MURMUR_PARAKEET_UNIFIED_DIR`.
* Decoding (2026-10-23): greedy search when the session has no
  dictionary hotwords, beam search with them; an empty or implausibly short
  beam result is re-decoded greedy, and clips over 20 s are decoded in
  ≤ 20 s pieces cut at pauses (fixes the v2 beam-4 empty results and the
  long-decode sentence drops). This loads two recognizers (≈ +0.6 GB RSS);
  `ModelConfig.parakeet_decoding = "greedy"` keeps one. The earlier
  workaround, `Environment=MURMUR_PARAKEET_HOTWORDS_SCORE=0` in a systemd
  drop-in (e.g. `~/.config/systemd/user/murmur-server.service.d/greedy.conf`),
  can be removed once a server with this fix is installed: it still forces
  greedy-only and turns hotwords off.
* The sherpa-onnx shared libraries (`libsherpa-onnx-c-api.so`,
  `libonnxruntime.so`), passed with `SHERPA_ONNX_LIB_DIR=<dir>` or
  `--sherpa-lib <dir>`.
* A Rust toolchain. The build is `cargo build --release --offline -p murmur-server
  --no-default-features --features whisper,parakeet,tls` (plus `llm` and
  `-p murmur-llm` with `--llm`, see "LLM cleanup" below). `whisper`
  (whisper.cpp, needs cmake) carries language ID (`lid_path`), the Silero
  VAD and the whisper engine; `--no-whisper` leaves it out unless the
  existing config uses one of them. whisper.cpp is tuned for the building
  machine's CPU; for another machine build with `GGML_NATIVE=OFF` (D118).
* Optional, for LLM cleanup: a GGUF (`tools/fetch-models.sh --llm 1.5b` puts
  `qwen2.5-1.5b-instruct-q4_k_m.gguf` in `models/`), libclang and cmake for
  the llama.cpp build.
* Recommended: a WireGuard-based mesh VPN on the server and on every client
  device (one that hands out 100.64.0.0/10 addresses).

## 2. Install

```sh
tools/server/install.sh --dry-run          # print every step, change nothing
tools/server/install.sh                    # system install (sudo, confirmed first)
tools/server/install.sh --user             # per-user install, no sudo
tools/server/install.sh --start            # ... and enable + (re)start the service
```

| | `--system` (default) | `--user` |
|---|---|---|
| Binary | `/opt/murmur-server/bin/murmur-server` | `~/.local/bin/murmur-server` |
| Libraries | `/opt/murmur-server/lib` | `~/.local/lib/murmur-server` |
| Model | `/opt/murmur-server/models/<name>` | `~/.local/share/murmur-server/models/<name>` |
| Config, token | `/etc/murmur-server/{config.toml,token}` | `~/.config/murmur-server/{config.toml,token}` |
| Unit | `/etc/systemd/system/murmur-server.service`: the packaged hardened unit (`DynamicUser`, `ProtectSystem=strict`) with these paths | `~/.config/systemd/user/murmur-server.service`: lighter hardening; the bind address, the firewall and the keys are the boundary |
| Logs | `sudo journalctl -u murmur-server -f` | `journalctl --user -u murmur-server -f` |

The script never overwrites an existing config or token. Every root command is
printed as `[sudo] …` and confirmed once before anything runs (`--yes` skips
the question). Other options: `--prefix`, `--bind ADDR` (repeatable),
`--port`, `--threads`, `--no-build`, `--llm`, `--llm-model FILE`. `--model`
may name the installed model folder itself (re-install in place); it is then
not copied.

### LLM cleanup (optional)

```sh
tools/server/install.sh --user --llm-model models/qwen2.5-1.5b-instruct-q4_k_m.gguf
tools/server/install.sh --user --llm       # build + install the plugin only
```

`--llm` builds murmur-server with the `llm` feature (it only adds the plugin
loader) and the llama.cpp plugin `libmurmur_llm.so` (`-p murmur-llm`, a separate
library because llama.cpp's ggml clashes with whisper.cpp's), and installs
the plugin into the libraries dir. `--llm-model FILE` implies `--llm`,
copies the GGUF next to the ASR model and writes `llm_path` and `llm_lib`
into a **new** config; an existing config is never edited, so add them to
`[model]` yourself:

```toml
llm_path = "<models dir>/qwen2.5-1.5b-instruct-q4_k_m.gguf"
llm_lib = "<libraries dir>/libmurmur_llm.so"
```

If the existing config already sets `llm_path`, the installer turns `--llm`
on by itself: a murmur-server built without the feature refuses to start with
`llm_path` set, so a plain re-install would otherwise take the server down.
It warns when the config's `llm_lib` is not the path it installs to.

bindgen (llama-cpp-sys-2) can miss the compiler's own headers (`stdbool.h`
not found, e.g. Ubuntu with gcc 13). The installer then passes
`BINDGEN_EXTRA_CLANG_ARGS=-I$(gcc -print-file-name=include)` unless you set
that variable yourself. On a memory-tight box, `CARGO_BUILD_JOBS=4` keeps the
llama.cpp build from swapping.

The `ready` log line does not show LLM state. Check
`curl -H "Authorization: Bearer $(cat <token file>)" http://127.0.0.1:7313/v1/health`
for `"llm":true`. Cleanup runs only for sessions that ask for it
(`cleanup_level` not `none`, `raw_mode` off), within the session's
`llm_timeout_ms` plus `llm_timeout_per_char_ms` (default 15) per transcript
character, at most `llm_timeout_max_ms` (default 8000; top-level config
keys, 0 = fixed budget), since a long or Hebrew dictation decodes more
tokens. Each worker's LLM cleans one throwaway sentence at startup, so the
first dictation after a restart is not cold. It adds about 1.8 GB RSS and roughly 2-7 s per dictation on
a CPU-only i7-6700 (`docs/findings/2026-10-23-server-llm-cleanup-cost.md`).

`--user` needs a running systemd user manager. Without a login session
(ssh without `pam_systemd`, cron, an agent shell) the installer stops before
building and asks for `loginctl enable-linger $USER` (no sudo needed for your
own user on most distros; it also keeps the server running after logout). If
only `XDG_RUNTIME_DIR` points elsewhere (e.g. rootless Docker sets it), the
installer falls back to `/run/user/$UID`; for later `systemctl --user` /
`journalctl --user` calls in that shell, run them with
`XDG_RUNTIME_DIR=/run/user/$(id -u)`. Test the preflight with
`tools/server/test-install.sh`.

A healthy start logs `ready workers=1 asr=parakeet languages= load_ms=… listening=…`.
Check a config without starting: `murmur-server check-config --config <path>`.

### Hebrew (optional, D33)

English stays on Parakeet; Hebrew gets its own model, used only by sessions
whose language is forced to Hebrew (the app's language set to Hebrew: `he`,
`he-IL` and `iw` all match). Auto-detect stays on the default model.

```sh
MURMUR_MODELS_DIR=<models dir> tools/fetch-models.sh --hebrew   # zipformer-he int8, 69 MiB
# optional alternative, 642 MiB: --hebrew-parakeet (parakeet-tdt-0.6b-v3-he-int8)
```

The script downloads pinned revisions and checks each file's SHA-256
(`docs/findings/2026-10-30-hebrew-model-pins.md`); files already present with
the right hash are skipped, so re-running it is cheap. Without
`MURMUR_MODELS_DIR` it uses `models/`. Then add to the config's `[model]`
(the installer never edits an existing config; the block is in
`crates/murmur-server/dist/config.example.toml`):

```toml
[model.languages.he]
asr_backend = "sherpa_online"     # streaming zipformer (alias "zipformer")
asr_path = "<models dir>/zipformer2-66m-streaming-he-int8"
# threads = 4                     # optional, default [model] threads
```

`sherpa_online` needs the `parakeet` feature, which `install.sh` always
builds. Every worker loads the Hebrew model next to the default one at
startup (the zipformer is 69 MiB of int8 weights; the Parakeet-he
alternative costs about as much memory as the English Parakeet). After a restart the `ready` line shows
`languages=he=sherpa_online`, `check-config` prints the language route, and
`/v1/health` (`hello_ok`) lists `"languages":["he"]`. Each `result` log line
carries the decoded `language`; a Hebrew session's result has
`"language":"he"`. Measured on the i7-6700: FLEURS-dev WER 26.8 %, RTF 0.05
(`docs/findings/2026-10-28-hebrew-stt-models.md`).

## 3. Address: VPN (recommended)

* Server address: the server's VPN IPv4, `100.x.y.z` (`ip -4 addr`). By default
  the installer binds `127.0.0.1:7313` plus the first 100.64.0.0/10 address it
  finds. Without one it binds loopback only; add `--bind <LAN IP>:7313`.
* If the VPN's 100.x address is not up yet at boot, the bind fails and systemd restarts the server (`RestartSec=3`).
* Plain `ws://` is fine on a WireGuard VPN, because it already encrypts the
  traffic. The apps connect over `ws://` to any address, a public one or a
  DNS name included, with no extra setting (D111).
* Optional: restrict port 7313 to your own devices with your VPN's access rules.

The server serves plain `ws://` on any bind, `0.0.0.0`, `::` and public
addresses included, and accepts any peer with a valid key (D111): the key is
the only gate, with or without TLS, and the default compose file publishes on
`0.0.0.0`. **On a machine reachable from the internet, set up `[tls]` or
firewall the port**: without `[tls]`, audio, text and keys cross the network
unencrypted. The server logs a warning at startup for a wildcard or public
bind without `[tls]`. `--insecure-bind-any` is still accepted and does nothing.

Wrong keys are rate-limited per address (D112; an IPv6 address counts as
its /64): after 10 failed attempts within 60 s, that address gets `429 Too Many Requests` (with `Retry-After`)
on every authenticated route for 30 s, even with the right key. Each repeat
lockout doubles the wait, up to 15 min; 15 min without one resets it, and a
successful login clears the count. Loopback is never locked out, and
`auth = "none"` has nothing to throttle. Each lockout logs one warning with
the address. Tune it in `config.toml` (`max_failures = 0` turns it off):

```toml
[auth_throttle]
max_failures = 10   # failed attempts per address within 60 s
lockout_secs = 30   # first lockout; doubles on each repeat, at most 15 min
```

The throttle keys on the peer address the server sees. In these setups every
client looks like one address:

* hairpin or host-local connections through docker-proxy (Docker's published
  ports): they show the bridge gateway, which is not loopback, so not exempt;
* rootless Docker and Docker Desktop;
* any reverse proxy in front of the server.

There, one client sending wrong keys locks **everyone** out for up to 15 min.
A reverse proxy on the same host reaches the server on loopback, so the
throttle is silently off. Either set `[auth_throttle] max_failures = 0`, or
run with host networking (the default Linux host-network setup sees real
client addresses and is fine).

## 4. Keys (who may connect)

Every person or device gets its own **key** (D38): a named secret, pasted into
the app's Token field. Keys are managed with the CLI, on the server, and a
running server picks changes up without a restart.

```sh
sudo murmur-server keys add phone            # prints the secret once (stdout)
sudo murmur-server keys add laptop --admin   # admin keys can manage keys from the Windows app
sudo murmur-server keys list                 # name, id, admin, created, last used, last connected, client, dictations, audio minutes, downloads
sudo murmur-server keys revoke phone         # by name or id
sudo murmur-server keys revoke owner --force # --force: even the last admin key
sudo murmur-server keys revoke --sign-in-keys # every key made by AI key sign-in, see below
sudo murmur-server keys import keys.csv      # keys people already have, see below
```

With an admin key saved in the Windows app, Settings → **Users & keys** does
the same from the app (D39): the key list with usage, **Create key** (the
secret is shown once, in a copy box) and **Revoke**. The server refuses to
revoke its last admin key (the app and the CLI both; only `--force` on the
CLI overrides), so you cannot lock yourself out from the app.

The binary is the installed one (`/opt/murmur-server/bin/murmur-server` or
`~/.local/bin/murmur-server`); a Parakeet build needs
`LD_LIBRARY_PATH=<libraries dir>` (§2) like any other run, e.g.
`sudo env LD_LIBRARY_PATH=/opt/murmur-server/lib /opt/murmur-server/bin/murmur-server keys list`.
For a user install drop `sudo` and pass `--config ~/.config/murmur-server/config.toml`.

* The secret is 32 random bytes, base64url (43 characters), shown only by
  `keys add`. The server keeps only its SHA-256, so a lost secret cannot be
  read back: revoke the key and add a new one.
* Files, in the state dir (§9: `/var/lib/murmur-server` for the system unit,
  `~/.local/state/murmur-server` for a user install; `state_dir` in the config
  or `--state-dir` overrides it): `keys.json` (names, ids, hashes, admin
  flag, created / revoked times) and `key-usage.json` (per key: last used =
  last dictation or model download, last connected = last request of any
  kind, including connection checks and admin page visits; the app's
  client string, dictation count, audio milliseconds; written by
  the server every 30 s and at shutdown). Both mode 0600, replaced
  atomically. No text or audio, ever. `keys.json.lock` (empty) serialises
  the CLI and the server (admin API) when both change keys at once, and
  the server's edits of the team dictionary.
* With the config under `/etc`, `keys` defaults to `/var/lib/murmur-server`
  even though root has no `$STATE_DIRECTORY`; it hands the files to the
  service user so the service can read them.
* Revoke: the next connection or health check with that key gets 401, and its
  open connections close within a few seconds (D227), from the CLI and from the
  app alike. A dictation that is running still gets its result; one that never
  ends stops at `max_session_s`. A running AI cleanup, summary or translation
  is dropped, and a model download is cut off, which the app reports as a
  network error. The app's next request says the key was refused.
* A `keys.json` that can't be read (half-written, wrong permissions) changes
  nothing: the server keeps the keys it read before and logs one `keys file:`
  line. A `keys.json` that is gone means no keys, so everybody is refused.
* Several servers behind a load balancer: each one reads only the `keys.json`
  in its own state dir. Revoke the key on every one of them; until then it
  still works on the others.
* The key id (`k-` + 16 hex digits) is stable and never reused; the log's
  `connected` and `result` lines carry it, never the secret.

### Import keys people already have

If people already have a key for another system of yours, that key can be their
Murmur key, too (D236). `keys import` reads a list, from a file or with `-` from
a pipe, and can be run again any time:

```sh
sudo murmur-server keys import keys.csv           # add the new ones
sudo murmur-server keys import keys.csv --prune   # and revoke those no longer listed
```

One key on each line, the key itself or its SHA-256, so nobody has to collect
real keys when the other system can list hashes:

```text
alice,the-key-alice-already-has
bob,sha256:<64 hex digits>
```

* **A key removed at its source keeps working in Murmur until the next import
  with `--prune`.** Murmur never asks the other system. The same goes for a key
  that is blocked or expires there. Run the import on a schedule, and to shut
  somebody out at once also `keys revoke` them here.
* **One key on several devices is one key here**: its dictations are counted
  together, and revoking it cuts off all of them.
* `--prune` revokes imported keys only, never one added another way. It says how
  many and asks first; `--yes` skips the question and is needed without a
  terminal, also when the list comes from a pipe. It refuses an empty list. All
  imported keys count as one list: with several sources, put them together.
* A key you revoked by hand stays revoked, listed or not. One that `--prune`
  revoked comes back, with its usage, when it is listed again, unless you also
  `keys revoke` it.
* Imported keys are never admin keys. A listed key that was added another way,
  such as your own, stays as it is.
* Names: anything but `A-Z a-z 0-9 . _ -` becomes a dash, a name that is taken
  gets `-2`, `-3` …, and one with nothing left is `imported`. A key keeps the
  name it was imported with, also when the list has a new one.
* A line has one comma, so a name can't contain any. One bad line stops the
  import before it changes anything, and the error has the line's number.
* A hash needs `sha256:` in front. Without it, 64 hex digits are refused, because
  whoever sees the hash could use it as the key. If a real key looks like that,
  list its hash.
* A plain key needs at least 16 characters. **A hash can't be checked for that**:
  make sure the other system's keys are long and random, because anybody who
  reaches the server may guess (§3 has the limit on wrong keys).
* `--ai` says that these keys also work on your AI server. Apps can read it as
  `ai_key` in `GET /v1/whoami`. The last import counts: without `--ai` the mark
  goes away.
* A list with plain keys is as secret as the keys: delete it afterwards.
* *Users & keys* in the apps takes a key list of up to 1 MiB, about 3500 keys in
  use, revoked ones included. With more, use `keys list` and `keys revoke` here.

It ends with one line:
`3 added, 41 already there, 1 revoked, 0 still revoked (in …/keys.json)`.
"Added" includes keys that came back, and "still revoked" are listed keys that
you revoked by hand.

**Example: LiteLLM.** It keeps the same SHA-256 of its virtual keys and lists
them to an admin, 100 at a time. This script imports all keys that are neither
blocked nor expired. It needs `curl`, `jq`, and `LITELLM_URL` and
`LITELLM_ADMIN_KEY` in its environment.

**Use the master key or a key of a proxy admin.** LiteLLM gives anybody else a
list, too, with only their own keys, and importing that would revoke everyone
else's. So the script first asks for something only admins get, and stops when it
is refused, for example because the admin was made a normal user. A key limited to
certain routes needs `/config/list` and `/key/list`.

```sh
#!/bin/sh
# Stops at the first error: --prune would revoke a good key missing in the list.
set -eu
litellm() {
  printf 'Authorization: Bearer %s' "$LITELLM_ADMIN_KEY" |
    curl -fsS -H @- "$LITELLM_URL$1"
}
stop() {
  echo "nothing imported: $1" >&2
  exit 1
}
litellm '/config/list?config_type=general_settings' >/dev/null ||
  stop "LITELLM_ADMIN_KEY is no proxy admin's key, or LiteLLM can't be reached"
page=1 pages=1 total='' list=''
while [ "$page" -le "$pages" ]; do
  answer=$(litellm "/key/list?return_full_object=true&size=100&page=$page")
  pages=$(printf '%s' "$answer" | jq -e .total_pages)
  count=$(printf '%s' "$answer" | jq -e .total_count)
  # A key deleted meanwhile moves another one to a page already read.
  [ "${total:=$count}" = "$count" ] || stop "the keys changed meanwhile, run it again"
  list="$list$(printf '%s' "$answer" | jq -r '.keys[] |
    select(.blocked != true) |
    select(.expires == null or .expires[:19] > (now | todate[:19])) |
    "\(.key_alias // "" | gsub("[,\\s]+"; " ")),sha256:\(.token)"')
"
  page=$((page + 1))
done
printf '%s' "$list" | murmur-server keys import - --ai --prune --yes
```

The master key isn't in LiteLLM's list. The script fits the code of LiteLLM
1.75.8, 1.77.0, 1.80.0 and 1.115.1. In Docker and Kubernetes only the last line
changes: [`docs/container.md`](container.md) §4.

### AI key sign-in

With `ai_url` and `ai_sign_in = true`, a person's app can get its key by
itself (D220; how to turn it on: [`docs/server-setup.md`](server-setup.md)
§"Sign in with an AI key"). `POST /v1/sign-in` takes their AI key, and the
server asks `GET {ai_url}/models` with it (`/v1` is added to an address without
a path, as in the apps). On an OpenAI-compatible server this lists the models
and costs nothing.

* Every sign-in also tries a made-up key, which the AI server must refuse,
  and then the person's key again. A bad key stops at the first call.
* At most 30 sign-ins a minute from everybody together, and 8 s for each one's
  check, looking up the AI server's name included. Redirects are not followed,
  and no proxy is used. A plain `http://` AI server on the internet needs
  `ai_sign_in_plain_http = true` (D234). An `https://` one with a private certificate
  authority: add it to the system's store, or point `SSL_CERT_FILE` at a file
  with your authorities.
* The key is named `signin-<device>` (`-2`, `-3` … when taken) and is never an
  admin key. Signing in again on the same device keeps the key's name, id and
  usage and replaces its secret; the old secret stops working. A reinstalled
  app is a new device, and so is one that signs in at another address of the
  server, such as its name instead of its IP address (D234): the old key stays
  until you revoke it. Someone who signs in for the first time and then cancels leaves a key, too.
  In `keys list`, *last connected* of such a key stays at that day; revoke it by
  its id (`keys revoke k-…`) or under *Users & keys*. The server
  keeps at most 1000 of these keys, revoked ones included: the one revoked
  longest ago makes room, and with none revoked nobody new can sign in. One
  person with a working AI key can make up 1000 devices in about half an hour;
  revoke them to make room.
* `murmur-server keys revoke --sign-in-keys` revokes all of these keys at once,
  for when you can't tell whose is whose. It says how many there are and asks
  first; `--yes` skips the question and is needed without a terminal, as in a
  script or `docker exec` without `-it`. Admin keys and keys added by name
  stay, also one called `signin-…`. People whose AI key still works sign in
  again.
* `keys.json` holds a hash of the app's random device id with the key. The AI
  key is not stored or logged anywhere.
* A person whose AI key is limited to certain routes needs `/v1/models` among
  them. A LiteLLM key that is over its budget still signs in: listing models
  costs nothing, so LiteLLM allows it.
* The log says why a sign-in failed: `the AI server refused the key (HTTP
  401)`, `could not connect to the AI server`, `the AI server accepts any key`
  … HTTP 400 or 403 for keys you know are good means something else answers,
  such as a proxy in front of the AI server. `check-config` shows the status of
  a made-up key; it can't see this by itself, because a refusal is what it
  hopes for. Fix it soon: each of those counts as a wrong key, and 10 in a
  minute lock the person's address out of every route.

### Team dictionary

One word list per server, shared by everyone who uses it (D115). Every app
downloads it and uses it like its own dictionary words (help hearing them,
the AI cleanup spelling them, "heard as" rewrites); a word in someone's own
dictionary wins over the same word here. Admin keys edit it in the apps'
**Users & keys**; every key can read it.

* API: `GET /v1/dictionary` (any key; `ETag`, `If-None-Match` → 304),
  `POST /v1/admin/dictionary` `{"word": "acme corp", "replacement": "AcmeCorp"}`
  (adds, or replaces the entry with the same word, case and spacing
  ignored), `DELETE /v1/admin/dictionary` `{"word": "acme corp"}`. Edits
  need an admin key (403 otherwise). Types: `crates/murmur-protocol/src/dictionary.rs`.
* Entries: at most 64 characters and 6 words each (word and replacement),
  no line breaks, control characters, `<` `>` `{` `}` `[` `]`, backticks or
  backslashes; at most 500
  entries. A refused entry gets 400 with the reason. No snippets.
* File: `team-dictionary.json` in the state dir next to `keys.json` (0600,
  replaced atomically). Back it up with the keys. If the file does not
  parse, the server logs an error, serves an empty list and refuses every
  edit (500 `store_corrupt`) rather than overwrite it: repair or remove the
  file and restart.
* Apps fetch it at start and when Settings opens (one request, usually a
  304) and keep the last copy, so they use it offline too. An edit reaches
  other devices at their next start or Settings open. A revoked key drops
  the app's copy.
* With `auth = "none"` there are no admin keys, so there is no team
  dictionary (the routes answer 404 `auth_off`).

### Upgrade from the single token

Nothing to do. The first start (or the first `keys` command) imports the
existing `token_file` as the admin key `owner`, and the apps keep using the
same token. `gen-token --out PATH` still writes a token file (fresh installs
use it for the first key); regenerating the file and restarting moves the
`owner` key to the new secret, as rotation did before. Once `owner` is
revoked it is never re-imported. A server with a `keys.json` needs no
`token_file` at all.

* Read the owner token to paste into the apps: `sudo cat /etc/murmur-server/token`
  (system install) or `cat ~/.config/murmur-server/token` (user install).
* The system unit hands the token file to the service through
  `LoadCredential`, so the dynamic service user never reads `/etc` directly.
* Keys travel only in the `Authorization: Bearer` header of the upgrade
  and health requests. Neither side logs them.

## 5. TLS (optional: LAN without a VPN)

Use `wss://` when the clients reach the server over a LAN that WireGuard
doesn't cover. The apps trust what the device trusts (D162): a certificate
from a public CA, or from a CA installed on the PC (Windows certificate
store) or phone (Settings › Security › Encryption & credentials › Install a
certificate › CA certificate), works with no pin. A plain self-signed
certificate is pinned by the SHA-256 of the leaf certificate DER.

```sh
# on the server: a self-signed P-256 cert for the address the apps will use
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 825 \
  -subj "/CN=murmur-server" -addext "subjectAltName=IP:192.168.1.20" \
  -keyout key.pem -out cert.pem
# the pin to paste into the apps (64 hex)
openssl x509 -in cert.pem -outform DER | sha256sum | cut -d' ' -f1
```

* User install: put both files in `~/.config/murmur-server/` (key mode 0600) and
  uncomment `[tls] cert/key` in the config.
* System install: the dynamic service user can't read a root-only key.
  1. Put both files in `/etc/murmur-server/` (key mode 0600).
  2. Add `LoadCredential=tls-cert:/etc/murmur-server/cert.pem` and
     `LoadCredential=tls-key:/etc/murmur-server/key.pem` with
     `sudo systemctl edit murmur-server`.
  3. Set `cert = "/run/credentials/murmur-server.service/tls-cert"` and
     `key = "/run/credentials/murmur-server.service/tls-key"` under `[tls]`.

  `check-config` run by hand then reports the credential paths as missing;
  the service itself sees them.

## 6. Firewall

Any peer with a valid key may connect (D111), so the firewall decides who can
reach the port. The system unit has a commented `IPAddressDeny=any` /
`IPAddressAllow=…` example: uncomment it to let the kernel allow only your
client ranges (and stop the server reaching anything else; with AI key
sign-in on, list the AI server's address too). With ufw:

```sh
sudo ufw allow in on <vpn-iface> to any port 7313 proto tcp        # VPN
sudo ufw allow from 192.168.1.0/24 to any port 7313 proto tcp       # LAN (TLS)
```

Never forward port 7313 on your router. The server is not meant to be
reachable from the internet.

**Docker:** ports published with `docker run -p` / Compose bypass `ufw`
(Docker inserts its own iptables rules ahead of ufw's), and the container
has no systemd `IPAddressDeny`. With the quick start's `-p 0.0.0.0:7313:7313`
the server's keys are the only guard. To
limit who reaches the port, publish it on one address
(`-p 192.168.1.20:7313:7313`, Compose `MURMUR_PUBLISH_ADDR`) or add rules to
the `DOCKER-USER` iptables chain.

## 7. App settings (Developer page, same keys on Windows and Android)

| App setting (`RouterConfig`, hybrid-architecture §5) | Value |
|---|---|
| Allow server (`allow_server`) | on |
| Prefer / order | "Server first" to use the server whenever it is up, with the local model as fallback (`allow_client` on) |
| Server host (`server.host`) | VPN: `100.x.y.z` (or its VPN DNS name). LAN: the LAN IP. Host only, without port or scheme |
| Port (`server.port`) | `7313` (or your `--port`) |
| Use TLS (`server.tls`) | off on a VPN and plain LAN. On when `[tls]` is configured. Never forced: plain `ws://` works to any address (D111) |
| Certificate pin (`server.tls_pin_sha256`) | the `sha256sum` above (TLS only) |
| Token (`server.token`) | a key's secret (`keys add`), or the token file's content for the `owner` key |
| Timeouts | defaults (connect 800 ms, commit base 3000 ms) |

Then press **Test connection**. It should show `OK · … · parakeet`. Hints for
the common errors:

* `auth_failed`: wrong or revoked key.
* `connect_failed`: the server isn't running, the VPN is down, or the bind
  address is wrong.
* `proto_mismatch`: update the app or the server.

**Test session** runs one second of silence through the full route and
expects EMPTY `no_speech`.

Windows stores the token encrypted with DPAPI, and Android stores it with
Keystore. Neither puts it in exported settings.

## 8. Update or remove

* Update: pull, then run `tools/server/install.sh` again (`--start` restarts
  the service for you). Config, token, keys and models are kept; without
  `--model` the config's `asr_path` is reused in place. A config with
  `llm_path` keeps its LLM build, one with `lid_path` / `vad_model_path` /
  a whisper engine its whisper build. Without `--start`, `sudo systemctl
  restart murmur-server` (`systemctl --user restart murmur-server` for `--user`). The installer replaces the binary while the old
  one keeps running, so the downtime is only the restart and model load.
* Remove (system): `sudo systemctl disable --now murmur-server`, then
  `sudo rm -r /opt/murmur-server /etc/murmur-server /etc/systemd/system/murmur-server.service`,
  then `sudo systemctl daemon-reload`.

## 9. Debug capture (optional, beta)

Off by default. When a dictation that went through the server comes out
wrong, the server can keep what it received so the session can be replayed
on the PC (murmur-cli), like the Android app's "Keep last dictation audio".

```toml
[debug]
capture = true
max_files = 30   # newest WAVs kept (default 30)
max_age_h = 72   # older ones deleted (default 72)
# dir = "/var/lib/murmur-server/debug"   # default: <state dir>/debug
```

* State dir: `state_dir` in the config or `--state-dir`, else
  `$STATE_DIRECTORY` (the system unit's `StateDirectory=`, i.e.
  `/var/lib/murmur-server`), else `$XDG_STATE_HOME/murmur-server`, else
  `~/.local/state/murmur-server` (user install).
* Up to 2.6.3 the recordings ignored `state_dir` and went to the `debug` folder
  in the default state dir. While capture is on, with `state_dir` and without
  `[debug] dir`, the server still deletes the ones there that are older than
  `max_age_h`, and names the folder in its startup log. That folder can belong
  to another server, whose recordings then go after this server's `max_age_h`
  too; give this one its own `[debug] dir` to prevent that. In every other
  case nothing deletes them: delete that folder yourself.
* Layout, same as the phone's `files/debug/`:
  `debug/audio/<ts>.wav` (16 kHz mono PCM16, every sample the client sent,
  named by the session start in UTC with colons as dashes, e.g.
  `2026-10-27T10-15-30.123Z.wav`) and `debug/dictations.jsonl`, one line per
  session: `ts`, `audio` (the WAV name), `route` (`server`), `engine`,
  `model`, `raw` (transcript), `text` (after AI cleanup), `status`,
  `empty_reason`, `fallback_reason`, `cleanup_route`, the core timings (`audio_ms`,
  `asr_ms`, `llm_ms`, `post_ms`, `total_ms`, …), `queue_ms`,
  `start_to_commit_ms` and the peer IP.
* Never written: the token, the client's `Authorization` header, any API
  key, the field context or the dictionary. Nothing is uploaded.
* Files are mode 0600, directories 0700. The newest `max_files` WAVs are
  kept and none older than `max_age_h`; a line goes when its WAV goes.
  Pruning runs after every save and at server start.
* `check-config` validates the section (`max_files` and `max_age_h` ≥ 1,
  `dir` absolute) and prints the capture directory when it is on. Startup
  logs a warning while it is on.
* To stop: set `capture = false` and restart; delete the `debug` folder to
  remove what was kept, and the one in the default state dir if an older
  version recorded there.

## 10. Model library (serve models to the apps, D40)

The server can hand model files to the apps, so a PC or phone with no
internet gets its models from your own server. Nothing is downloaded from
anywhere: you copy model folders into the library folder by hand and tag
each one; the server lists the tagged ones and serves their files on the
same port and TLS as dictation, to any valid key.

* Folder: `[library] dir` in the config, default `<state dir>/library`
  (`/var/lib/murmur-server/library` for the system unit,
  `~/.local/state/murmur-server/library` for a user install). It must be
  readable by the service; the system unit can read its state dir, but not
  `/home` (`ProtectHome=yes`).
* One folder per model. The folder name is the model's id (only
  `A-Z a-z 0-9 . _ -`). A single-file model (a GGUF, a whisper `.bin`) still
  gets its own folder. Subfolders are allowed (up to 4 deep); hidden files
  (`.name`) are ignored.
* Each folder needs a `model.toml` tag. Folders without one, or with an
  invalid one, are skipped; the log says why when the set changes, and so
  does `murmur-server library list`.
* Changes are picked up without a restart: the server rescans every
  `rescan_s` seconds (default 60; one `stat` per file, and every
  `model.toml` is read again, so a tag edit shows on the next scan; tap
  *From your server* again on Android, or Refresh on Windows' *Models on
  your server*, to see it). A file is hashed
  (SHA-256) only when it is new or its size or mtime changed; the hashes are
  cached in `<state dir>/library-hashes.json`. A model shows up once all its
  files are hashed (a few seconds per GB, in the background).
* Symlinks inside the library are followed; a symlink that leads out of it
  skips the model. Only files the scan listed can be downloaded.
* Each download counts toward the key that made it (`keys list` →
  DOWNLOADS: requests that sent bytes, and the bytes).

```sh
sudo mkdir -p /var/lib/murmur-server/library/whisper-base
sudo cp ggml-base.bin /var/lib/murmur-server/library/whisper-base/
sudoedit /var/lib/murmur-server/library/whisper-base/model.toml
sudo murmur-server library list   # what is served, and why folders were skipped
```

### The tag: `model.toml`

| Key | Required | Meaning |
|---|---|---|
| `kind` | yes | `stt` (speech to text, every language), `hebrew` (the Hebrew route), `llm` (AI cleanup), `lid` (language detection), `vad` (voice activity, and speaker labels) |
| `title` | yes | Shown in the apps |
| `language` | no | `en`, `he`, …; leave out for a multilingual model |
| `catalogue_id` | no | The app catalogue id this folder is a copy of (list below). The apps then check the files against the hashes built into them, and `engine` may be left out (the server fills it in from the catalogue) |
| `engine` | no, with a known `catalogue_id` | How the app loads it: `whisper` (whisper.cpp ggml `.bin`), `parakeet` (sherpa-onnx NeMo transducer), `sherpa_online` (sherpa-onnx streaming transducer), `gguf` (llama.cpp), `nemo_speech` (speaker labels in meetings, Windows), or another short name |

Catalogue ids (`murmur_protocol::library::CATALOGUE`; the folder must hold the
catalogue's files under their upstream names):

| `catalogue_id` | Files | Engine |
|---|---|---|
| `parakeet-unified-en-0.6b-int8` | encoder/decoder/joiner `.int8.onnx` + `tokens.txt` (`sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8-non-streaming`) | `parakeet` |
| `parakeet-tdt-0.6b-v2-int8` | encoder/decoder/joiner `.int8.onnx` + `tokens.txt` | `parakeet` |
| `whisper-base`, `whisper-small-q5_1` | `ggml-base.bin`, `ggml-small-q5_1.bin` | `whisper` |
| `whisper-base-en-q5_1`, `whisper-base-q5_1`, `whisper-tiny-en-q5_1`, `whisper-small-en-q5_1` | `ggml-base.en-q5_1.bin`, `ggml-base-q5_1.bin`, `ggml-tiny.en-q5_1.bin`, `ggml-small.en-q5_1.bin` | `whisper` |
| `zipformer-he-int8`, `parakeet-tdt-0.6b-v3-he-int8` | the Hebrew folders (kind `hebrew`) | `sherpa_online`, `parakeet` |
| `ivrit-whisper-large-v3-turbo-q5_0` | `ggml-ivrit-large-v3-turbo-q5_0.bin` (kind `hebrew`; Windows, and the server's CUDA image as `[model.languages.he]`) | `whisper` |
| `whisper-large-v3-turbo-q5_0` | `ggml-large-v3-turbo-q5_0.bin` (GPU: the server's CUDA image, Windows with Vulkan) | `whisper` |
| `qwen2.5-0.5b-instruct-q4_k_m`, `qwen2.5-1.5b-instruct-q4_k_m`, `llama-3.2-3b-instruct-q4_k_m`, `gemma-3-12b-it-q4_k_m` (server only) | the `.gguf` (kind `llm`) | `gguf` |
| `nemotron-3-diarization-q8_0` | `Nemotron-3-Diarization.q8_0.gguf` (kind `vad`; Windows, speaker labels in meetings) | `nemo_speech` |

Unknown keys are an error (a typo would otherwise vanish silently).

```toml
# whisper-base/model.toml  (next to ggml-base.bin)
kind = "stt"
title = "Whisper base"
catalogue_id = "whisper-base"
engine = "whisper"
```

```toml
# zipformer-he/model.toml  (next to encoder/decoder/joiner .onnx + tokens.txt)
kind = "hebrew"
title = "Zipformer Hebrew"
language = "he"
catalogue_id = "zipformer-he-int8"
engine = "sherpa_online"
```

```toml
# qwen2.5-1.5b/model.toml  (next to the .gguf)
kind = "llm"
title = "Qwen 2.5 1.5B (cleanup)"
catalogue_id = "qwen2.5-1.5b-instruct-q4_k_m"
engine = "gguf"
```

```toml
# whisper-tiny-lid/model.toml  (next to ggml-tiny-q5_1.bin)
kind = "lid"
title = "Whisper tiny (language detection)"
engine = "whisper"
```

```toml
# silero-vad/model.toml  (next to silero_vad.onnx)
kind = "vad"
title = "Silero VAD"
engine = "silero"
```

The wire format (`GET /v1/models`, downloads with `Range`) is in
`docs/protocol.md` §1.

### What the apps do with it (D41)

With this server set, the Windows app downloads models from the library
by default (setup's model steps and Settings → Speech to text → Advanced →
Download from: **Murmur server**, D79): it then never contacts Hugging Face,
even for a model the library lacks (that one shows *Not on your server*;
pick Hugging Face there to get it from the internet). Built-in models
download from their usual rows; anything else from Settings → Murmur server →
*Models on your server*.
Folders with a
`catalogue_id` must match the hashes built into the app (a different copy
is refused); other folders are trusted by the hash the server lists. `kind`
+ `engine` decide what a model is used for: `stt` + `whisper` / `parakeet`,
`hebrew` + `sherpa_online` / `parakeet`, `llm` + `gguf`, `lid` + `whisper`.
Speaker labels are the `nemotron-3-diarization-q8_0` copy only. Any other
`vad` and other engines are listed with the reason and can't be chosen.
Interrupted downloads resume. The Android app does the same from
each model screen (*From your server*); with a server set it never contacts
Hugging Face.
