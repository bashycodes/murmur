# murmur-server wire protocol v1 (normative)

Our own protocol between a hybrid client (`murmur-remote`, reached through
`murmur_router::Router`) and `murmur-server` (D17). It is the project's own
protocol. Types: `crates/murmur-protocol/src/lib.rs`. Golden
fixtures: `crates/murmur-protocol/fixtures/*.json` (one message per file,
`client_*` / `server_*`; `cargo test -p murmur-protocol` round-trips each).
Design rationale: `docs/hybrid-architecture.md` §2.

## 1. Transport

| Item | Rule |
|---|---|
| Stream endpoint | `GET /v1/stream`, upgraded to WebSocket. The client offers subprotocol `murmur.v1`; the server echoes it |
| Auth | `Authorization: Bearer <token>` on the upgrade request. No query-string token (it would land in access logs). Missing/wrong token → HTTP 401 before the upgrade (clients report `auth_failed`) |
| Health | `GET /v1/health` with the same auth → `200` + a `hello_ok` JSON body (without `"t"`) |
| Model library (D40) | `GET /v1/models` with the same auth → `200` + `{"models":[{id, title, kind, language?, catalogue_id?, engine?, files:[{name, size, sha256}]}]}` (`murmur_protocol::library::ModelList`; `kind` = `stt`/`hebrew`/`llm`/`lid`/`vad`). `GET /v1/models/{id}/files/{name}` → the file (`application/octet-stream`, `ETag` = `"<sha256>"`, `Accept-Ranges: bytes`); one `Range: bytes=` range → `206` + `Content-Range`, unsatisfiable → `416`, `If-Range` with another ETag → whole file. Unknown id/file → `404`; file changed since the last scan → `503` + `Retry-After`. Ids and names use only `A-Z a-z 0-9 . _ -` (plus `/` inside a file name), so paths need no escaping. Clients verify every file against the listed `sha256`, and a model with a `catalogue_id` against their built-in pins |
| Versioning | Path major `/v1/` changes only on a breaking change; the minor `proto` integer is negotiated in `hello` |
| Schemes | `ws://` or `wss://` to any address, public ones included (D111: the user's own server; no client-side address rule). Without TLS, audio, text and the token cross the network unencrypted |
| TLS | rustls, trusting Mozilla's roots plus the device's (D162); self-signed leaf certificates may be pinned by SHA-256 of the leaf DER (`tls_pin_sha256`, 64 hex) |
| Sockets | TCP_NODELAY on both ends. WebSocket ping every 15 s; 45 s without any frame = dead |
| Sessions per connection | At most one active session. The client keeps an idle connection for 60 s for the next session |
| Admin API | Plain HTTP JSON on the same port and TLS (D39): `GET /v1/whoami` (any key; `ai_key: true` when the key also works on the organization's AI server, left out otherwise, D236), `GET`/`POST /v1/admin/keys`, `DELETE /v1/admin/keys/{id}` (admin keys; 403 `forbidden` otherwise). Types and error codes: `crates/murmur-protocol/src/admin.rs`; client: `murmur_remote::admin::AdminClient`. Team dictionary (D115): `GET /v1/dictionary` (any key, `ETag` / `If-None-Match` → 304), `POST`/`DELETE /v1/admin/dictionary` (admin keys); types `crates/murmur-protocol/src/dictionary.rs`, client cache `murmur_remote::team_dict` |
| AI key sign-in (D220, additive) | `POST /v1/sign-in`, no `Authorization`, `Content-Type: application/json`, body ≤ 4 KiB `{ai_key, device_id, device_name}` → `201` `{key, secret}` as `POST /v1/admin/keys`: a non-admin key for this device. `ai_key` = the person's key for the server's AI address (`hello_ok.ai_server`), visible ASCII; `device_id` = 22-128 characters `A-Z a-z 0-9 _ -`, random, made once per device and kept private; `device_name` = any text, may be empty. The same `device_id` again → the same key record with a new `secret`; the old secret stops working. Errors as the admin API: `401` `unauthorized` = the AI server refused the key (counts towards the lockout, §7), `502` `ai_server_error` = it is down or gave no clear answer (doesn't count), `503` `sign_in_unavailable` = it accepts any key, or its address is unsafe, `409` `too_many`, `429` `throttled` with `Retry-After`, `400` `bad_request`, `404` `not_found` = sign-in is off; an older server's `404` has no body. No answer carries the AI key. Not advertised in `hello_ok`. A client signs in only when the person asks, never by itself on a `401`: the key may have been revoked. Types: `crates/murmur-protocol/src/sign_in.rs`; client `murmur_remote::admin::AdminClient::sign_in` |
| Organization setup (D214, additive) | `GET /v1/org-setup` (any key, `ETag` / `If-None-Match` → 304) → `200` + the settings a new app starts with, all optional: `{name, languages:[…], cleanup_level, summary_prompt, engines:{<function>:<engine>}, ai:{chat_model, speech_model, voice_model, timeout_ms}, speech_model_source:{folder} or {library}}` (names of `murmur_core::engines`, without `calls`; `languages: []` = Automatic; `summary_prompt` ≤ 1 500 characters, `murmur_protocol::MAX_SUMMARY_PROMPT_CHARS`). Never keys, addresses, pins, scripts or consent. `404` `not_found` = no setup file, `500` `server_error` = the file is broken and never was good, `401` / `429` / `404 auth_off` as the admin API; an older server's `404` has no body. It is meant as defaults, not policy. A client ignores entries it doesn't know, one by one. Not advertised in `hello_ok`. Types: `crates/murmur-protocol/src/org_setup.rs`; client `murmur_remote::org_setup` |
| Plugins (D224, additive) | `GET /v1/plugins` (any key, `ETag` / `If-None-Match` → 304) → `200` + a plugins file as an app exports it (D155): `{"format":"murmur-plugins","version":1,"voice_actions":{v, items:[…]}}`, at most 256 KiB on the server's disk. A catalogue: a client shows it and the person adds what they want; nothing installs itself, and `enabled` in it means nothing. The server refuses a file with an entry a plugin doesn't have (so cloud consent too), an AI key, or invisible characters (direction marks, zero-width and control characters); a client checks those and the format again. `404` `not_found` = no plugins file, `500` `server_error` = the file is broken and never was good, `401` / `429` / `404 auth_off` as the admin API; an older server's `404` has no body. Not advertised in `hello_ok`. Path and checks: `crates/murmur-protocol/src/plugins.rs`; client and cache `murmur_remote::plugins`; preview and merge `murmur_core::plugins_file` |
| App updates (D232, additive) | `GET /v1/updates` with the same auth → `200` + `{manifest, signature}`: `manifest` = the JSON text `{version, notes, files:[{platform, name, size, sha256}]}`, `signature` = base64 of an Ed25519 signature over its bytes. `GET /v1/updates/files/{name}` → a file it names, with `ETag` and `Range` as the model library. `platform` = `windows-x64`; a client skips others. `404` = no release there, or an older server. The server checks the form, never the signature: a client must, with a key built into it, before it shows or runs anything. Not advertised in `hello_ok`. Types: `crates/murmur-protocol/src/updates.rs`; client `murmur_remote::updates` |

## 2. Frames

* **Binary frame = audio** for the current session: raw PCM16 little-endian,
  mono, 16 kHz, even byte count, at most 65 536 bytes (recommended: 100 ms =
  3 200 bytes). No header. Audio while no session is active is dropped and
  counted, not an error. An odd-length frame → `error bad_request`; a frame
  over 64 KiB → `error too_large` (both non-fatal; the frame is dropped).
* **Text frame = JSON control message** tagged by `"t"`. Receivers ignore
  unknown fields. An unknown `"t"` or unparsable JSON → non-fatal
  `error bad_request`.

## 3. Messages

`<SessionConfig>`, `<FieldContext>` and `<CommitResult>` are murmur-core's serde
types verbatim; every field has a default, so partial objects are valid and
additive core fields need no protocol change. The server never sets
`CommitResult.route` (the client's router does).

| Direction | Message | Meaning |
|---|---|---|
| C→S | `{"t":"hello","proto_min":1,"proto_max":1,"client":"murmur-android 0.2.0","core":"0.1.0","postprocess_rev":"…"}` | First message on a connection |
| S→C | `{"t":"hello_ok","proto":1,"server":"murmur-server 0.2.0+1a2b3c4","core":"0.1.0","postprocess_rev":"…","asr_backend":"parakeet","asr_model":"…","llm":false,"workers":1,"busy":0,"max_samples":19200000}` | Handshake accepted |
| C→S | `{"t":"start","sid":7,"config":<SessionConfig>}` | `start_session`. A `start` while a session is active cancels that session |
| S→C | `{"t":"started","sid":7,"queued":false}` | `queued:true` = no free worker; audio is buffered server-side until one frees |
| C→S | binary PCM | `push_audio` |
| C→S | `{"t":"context","sid":7,"ctx":<FieldContext>}` | `set_context` (any time before `commit`) |
| S→C | `{"t":"partial","sid":7,"text":"ask not"}` | Live preview, sent when it changes; only if `partial_interval_ms` is set |
| C→S | `{"t":"commit","sid":7}` | `commit` |
| S→C | `{"t":"result","sid":7,"result":<CommitResult>,"server_timings":{"queue_ms":0,"recv_audio_ms":11000}}` | Final answer for the session (any status, including `ERROR`) |
| C→S | `{"t":"cancel","sid":7}` | `cancel` |
| S→C | `{"t":"cancelled","sid":7}` | |
| C→S | `{"t":"ping","n":3}` | Application-level health ping |
| S→C | `{"t":"pong","n":3,"busy":0}` | `busy` = leased workers |
| C→S | `{"t":"clean","id":4,"req":<CleanRequest>}` | D36 text-only AI cleanup, outside any session (needs `hello_ok.features` ∋ `"clean"`) |
| S→C | `{"t":"cleaned","id":4,"text":"…","llm_ms":640,"queue_ms":0,"model":"…"}` | Answer to `clean` with the same `id`: `text` on success, else `error` (`llm_timeout`, `llm_error: <code>`, `no_llm`, `busy`, `too_large`, `unauthorized`, `server_error`) |
| S→C | `{"t":"error","sid":7,"code":"…","message":"…","fatal":false}` | `sid` omitted for connection-level errors. `fatal:true` = the server closes after sending |

* `sid`: client-chosen u64, increasing per connection. A control message
  whose `sid` is not the current session's → non-fatal `error stale_sid`.
* No dictionary or `learn_edit` sync: the dictionary travels in every
  `start.config`; `learn_edit` runs on the client. The server keeps no
  per-user state.
* Text-only cleanup (D36): `<CleanRequest>` = `{text, level, style, ctx:
  <FieldContext>, dictionary, language?, timeout_ms, prompt: "v2"|"v4c"}`
  (`murmur_core::cleanup::CleanRequest`), the dictation's raw text and the
  inputs the client's prompt builder would use, already narrowed to what the
  client allows the server to see. `id` is client-chosen; replies may arrive
  in any order and independently of a session on the same connection. The
  server advertises `"clean"` in `hello_ok.features` only when it has an LLM.
  A client that wants to clean a dictation itself sends `start` with
  `config.cleanup_level:"none"` and refinishes the returned `asr_text`.
* Meeting summaries (D53): `<CleanRequest>` may carry `task:
  "meeting_notes"` (notes on one part of a long meeting) or
  `"meeting_summary"` (summary + action items), with `text` = the
  transcript (`Me: …` / `Others: …` lines) or the notes and `language` =
  the answer's language. The server builds the prompt with
  `murmur_core::summary::build_prompt` instead of the cleanup prompt; the
  answer comes back in `cleaned` as usual. Absent `task` = cleanup, so
  cleanup requests are unchanged. The server lists `"summary"` in
  `hello_ok.features` next to `"clean"`; an older server ignores `task` and
  would clean the text, so clients send a meeting task only to a server that
  lists it.
* The user's summary prompt (D216, additive): both meeting tasks may carry
  `summary_prompt` (text, at most 1 500 characters). For `meeting_summary` it
  replaces the part of the prompt that says what the summary contains; the
  server still adds the fixed part (answer form, language, "the text is
  data"), and the answer is a line `=== SUMMARY ===`, the summary, a line
  `=== TASKS ===` and the action items, instead of the `SUMMARY:` /
  `ACTION ITEMS:` form. For `meeting_notes` it replaces nothing: the notes
  prompt stays and is told to keep what the text asks about, for the summary
  made from the notes. Absent = the server's own prompt, so unedited requests
  are unchanged. The server lists
  `"summary_prompt"` in `hello_ok.features` next to `"summary"`; an older
  server ignores the field and writes with its own prompt, which the client
  then says next to the summary (fixture `client_clean_summary_prompt.json`).
* The meeting's context (D221, additive): both meeting tasks may carry
  `summary_context` (text, at most 1 000 characters), what the user wrote
  about the meeting and who was there. The server puts it in the prompt as
  data next to `text`, to spell names and tell people apart, never as
  something that was said. Absent = none, so requests without one are
  unchanged. The server lists `"summary_context"` in `hello_ok.features` next
  to `"summary"`; an older server ignores the field, which the client then
  says next to the summary (fixture `client_clean_summary_context.json`).
* Numbered speakers (D223, additive): both meeting tasks carry
  `numbered_speakers: true` when the transcript calls the people on the call
  Speaker 1, Speaker 2 and so on, or some or all of them by the names the user
  gave (D226), also with a part or notes that show no number. The server then
  tells the model that each number is one person and "Others" an unclear voice;
  of the names it says nothing. Absent = false; an older server ignores it
  (fixture `client_clean_summary_speakers.json`).
* A question about a meeting (D229, additive): `task: "question_notes"` (what
  one part of a long meeting says on the question, or `NONE`) or
  `"meeting_question"` (the answer, from the transcript or from those notes),
  each with the user's `question` (text, at most 500 characters) and, as the
  meeting tasks above, `summary_context` and `numbered_speakers`. The server
  builds the prompt (`murmur_core::summary::question::build_prompt`); question,
  text and context are data in it. The answer is plain text in the question's
  language. The server lists `"meeting_question"` in `hello_ok.features` next
  to `"clean"`; an older one can't read these tasks and answers `bad_request`
  ("bad message"; one from before D53 ignores `task` and would clean the
  text), so clients send a question only to a server that lists it (fixture
  `client_clean_question.json`).
* Translation (D90): `task: "translate"` with `target_language` (ISO 639-1,
  e.g. `"en"`) and `language` = the spoken language when known. The server
  builds `murmur_core::translate::build_prompt` (clean and translate in one
  call, no field context). It lists `"translate"` in `hello_ok.features`
  next to `"clean"`; clients send a translation only to a server that lists
  it (fixture `client_clean_translate.json`).
* `ModelConfig` (model paths, threads) is server configuration only.
* Language routing (D33): a session whose `config.languages` is one forced
  language (`["he"]`, `["he-IL"]`, `["iw"]`) decodes on the server's model
  for that language when it has one; `hello_ok.languages` lists those keys
  (e.g. `"languages":["he"]`, omitted when none). Every other session,
  `["auto"]` included, uses `asr_backend`/`asr_model`. The language the
  engine decoded comes back as `result.language` (`"he"` from the Hebrew
  model). A server without a model for the forced language still answers,
  on its default model.
* Model names (D98, additive): `hello_ok.models` names what the server
  runs: `cleanup` (only with an LLM loaded), `speech` (the default model)
  and `languages` (keyed like `hello_ok.languages`), each
  `{"id":…,"title":…}`. `id` is the library folder (D40) holding the
  configured path, else its file or folder name (`.gguf` dropped); `title`
  is that folder's `model.toml` title, else the id. Every part is omitted
  when unknown and the whole key when empty; an older server sends none, so
  a client shows no name (fixture `server_hello_ok_models.json`).
* Recommended AI server (D121, additive): `hello_ok.ai_server` is the
  OpenAI-compatible address the operator set (`ai_url` / `MURMUR_AI_URL`),
  e.g. `"http://ai.example.lan:4000"`. A client only prefills its empty
  own-AI-server address with it and never sends a key through the server.
  Omitted when not set; an older server sends none (fixture
  `server_hello_ok_ai_server.json`).
* Read aloud (D137, additive): a server with a voice model lists `"tts"` in
  `hello_ok.features` and its voices in `hello_ok.models.voices` (the
  default first, e.g. `["F1",…,"M5"]`) and the base languages they read in
  `hello_ok.models.voice_languages` (e.g. `["en","de",…]`). `POST /v1/audio/speech` (same port,
  TLS and bearer key as the stream) takes OpenAI's body: `input` (≤ 4096
  characters), optional `voice`, `speed` (held to 0.5–2) and
  `response_format` (only `"wav"`; `model` is ignored), plus Murmur's
  optional `language` (BCP-47, default English). The answer is a 16-bit
  mono WAV (`audio/wav`, 44.1 kHz for Supertonic 3). Errors are OpenAI's
  JSON `{"error":{"message","type","code"}}`: 400 `bad_json`,
  `empty_input`, `input_too_long`, `unknown_voice`, `unsupported_format`,
  `unsupported_language` (the voice does not speak it: the app reads with
  its own voice); 404 `no_voice_model`; 503 `busy` (two readings already
  run; `Retry-After`) or `synthesis_timeout` (over 120 s); 500
  `synthesis_failed`. Nothing is
  stored or logged but sizes and timings.

### 3.1 Server limits

The server bounds every client-controlled size (`crates/murmur-server/src/limits.rs`):

| Item | Limit |
|---|---|
| WebSocket message / frame | 128 KiB (larger → the connection closes) |
| `max_samples` | clamped to the server's `max_session_s` × 16 000 (advertised as `hello_ok.max_samples`) |
| `ring_capacity_samples` | ≤ that cap + 30 s replay headroom, else `too_large` |
| `llm_timeout_ms` | ≤ 120 000, else `too_large` |
| `clean.req.text` | ≤ 32 KiB (`MAX_CLEAN_TEXT_BYTES`), else `cleaned{error:"too_large"}` |
| `clean.req.summary_prompt` | ≤ 1 500 characters (`murmur_core::summary::MAX_PROMPT_CHARS`), else `too_large` |
| `clean.req.summary_context` | ≤ 1 000 characters (`murmur_core::summary::MAX_CONTEXT_CHARS`), else `too_large` |
| `clean.req.question` | ≤ 500 characters (`murmur_core::summary::question::MAX_QUESTION_CHARS`), else `too_large` |
| `clean.req.timeout_ms` | ≤ 120 000, else `too_large`; `0` = the session default |
| `partial_interval_ms` | raised to at least 100 |
| `context` | `before`/`selected`/`after`/`app_id`/`url_host` ≤ 8 KiB each; `screen_words` + `file_names` ≤ 1 000 entries, else `too_large` |

## 4. Error codes

| Code | When | Fatal |
|---|---|---|
| `unauthorized` | HTTP 401 on upgrade. After it: the connection's key was revoked (§7); followed by close 4001 | yes |
| `proto_mismatch` | `hello` range disjoint from the server's; followed by close 4002 | yes |
| `busy` | queue full at `start`, or `queue_timeout_ms` passed while queued; the session ends | no |
| `bad_request` | unparsable JSON, unknown `t`, odd-length audio, anything before `hello` (fatal then) | no / yes |
| `stale_sid` | control message for a session that is not current | no |
| `no_session` | `commit`/`context` with no active session | no |
| `too_large` | audio frame > 64 KiB, or session longer than the server's `max_session_s` (the session is cancelled), or a `start`/`context` over the server limits (§3.1; the message is ignored). Audio over the session's `max_samples` is not an error: the core sets `truncated` | no |
| `server_error` | anything else | no |

## 5. Version negotiation

`proto` = 1. The server speaks `[PROTO_MIN, PROTO_MAX]` = `[1, 1]` and picks
`min(client.proto_max, server.proto_max)` if that is ≥ both minimums
(`murmur_protocol::negotiate`), else `proto_mismatch`. Additive changes (new
optional fields, new message types the peer may ignore, new error codes) do
not bump `proto`; bump it when a peer must understand something new; bump the
path to `/v2/` only for a breaking change. `core` / `postprocess_rev`
differences are not fatal; the client records `route.server_core` and the
Developer page warns. `proto` is deliberately independent of the product
version (D26, `docs/versioning.md`): `server` = `murmur-server <version>+<commit>`
and `core` = the plain product version are informational only.

## 6. Client behaviour (murmur-remote)

* New connection: TCP connect (+TLS) + upgrade + `hello`/`hello_ok`, all within
  `connect_timeout_ms`. A warm connection skips all of it.
* `start` is pipelined: the client sends `start` and audio immediately, without
  waiting for `started`. `started{queued:true}` or `error busy` marks the
  session busy; no `started` within `connect_timeout_ms` marks it lost.
* Audio goes through a bounded writer queue (64 frames ≈ 6.4 s); a full queue
  marks the session lost (the router then replays its own buffer locally).
* `commit` waits for `result` until the router's deadline
  `commit_timeout_base_ms + 0.3 × audio_ms + llm_timeout_ms`.

## 7. Server behaviour (murmur-server)

* Runs an unmodified `MurmurCore` session per `start`, fed the client's
  `SessionConfig` / `FieldContext`: VAD → ASR → hallucination guard → spoken
  cleanup → optional LLM → guard → post-processing → segments.
* Bind policy (D111, replaces S10's): any bind address, `0.0.0.0`, `::` and
  public addresses included, with or without `[tls]`; a wildcard or public
  bind without `[tls]` is listed in the startup log. Any peer may connect;
  the bearer key is the gate. `--insecure-bind-any` is accepted as a no-op.
* Connection limits (S7): the TLS handshake and the HTTP request head must
  complete within `handshake_timeout_ms` (default 10 s; a silent socket is
  dropped too); at most `max_connections` (64) sockets in total and
  `max_connections_per_ip` (16) per peer are open, upgraded WebSockets
  included. Excess connections are closed at accept.
* Failed-auth lockout (D112): `[auth_throttle] max_failures` (10) failed
  auths from one non-loopback IP within 60 s lock it for `lockout_secs`
  (30 s, doubling per repeat, ≤ 15 min). While locked, every authenticated
  route answers `429` with `Retry-After` before the key is checked (the
  stream upgrade included; the admin API with code `throttled`). An AI key
  the AI server refused (D220) counts as a failed auth, and in a second count
  that locks only `/v1/sign-in` and that no good key resets.
* Keepalive (C5): the server sends a WebSocket ping every `ws_ping_ms`
  (15 s) and drops a connection that has sent no frame at all, pongs
  included, for `ws_dead_ms` (45 s), with or without a session; its session
  ends and the worker is freed. A session that has not committed after
  `max_session_s` of wall-clock time ends with `error too_large`.
* Revoked key (D227): every connection looks its key up when it opens and
  every 2 s after that. Once the key is revoked no `start` or `clean` is
  accepted, a session that is running gets its `result` (within the limits
  above), and then the server sends `error unauthorized` and close 4001. A
  running `clean` is dropped. A client treats it like the 401 it gets when it
  connects again: no retry until its settings change.
* `cancel` (or a replacing `start`, or a disconnect) while a commit is
  running is answered at once; the result is dropped and the server calls
  `MurmurCore::cancel()` on the in-flight core (only until the job ends, so it
  never reaches the worker's next lessee). The worker returns to the pool
  when the core stops the job.
* A session leases a worker at `start` and returns it at `result`,
  `cancelled` or disconnect.
* `clean` (D36) leases a worker like a session (queued up to
  `queue_timeout_ms`, `busy` when the queue is full), runs the worker's LLM
  on the full-scope prompt built from the request (V2 or V4c, the language
  hint, the dictionary) for at most `timeout_ms`, and returns the worker. The
  answer is not judged server-side: the client applies its own answer guard
  and post-processing.
* Never written to disk: audio, transcripts, contexts, dictionaries. Logs
  carry sizes and timings only, unless `log_text = true`. This holds at any
  `RUST_LOG` level: events from dependencies (tungstenite, hyper, axum) are
  capped at INFO so frame and request dumps never reach the log.
