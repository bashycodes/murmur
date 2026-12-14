# Local API (Windows)

Other apps on the PC can use Murmur as their speech-to-text provider. The
Windows app serves an OpenAI-compatible endpoint on `127.0.0.1`, so any
OpenAI SDK or tool with a "custom OpenAI URL" field works after changing
the base URL and the key. An app can also ask Murmur to listen to you and
hand it the text (`/v1/murmur/dictate`), or stream audio and get live
text back (`/v1/realtime`). Decisions D201-D205.

What an app gets is exactly what your own dictation would give: your
Speech to text engine (Settings › Functions), then your cleanup level
(Rules only = no AI call; higher levels run AI cleanup on your AI cleanup
engine) in the Other style group, with your dictionary. There is one model,
`murmur`, and no raw option.

## Turn it on

Settings › Apps › **Local API**. It is off by default; while it is off
nothing listens. The default port is **47201** (change it on the same
page). Base URL: `http://127.0.0.1:47201/v1`.

While it is on, the app writes `%APPDATA%\Murmur\api.json`:

```json
{"port": 47201, "api": 1}
```

It holds no secret, and it is removed when the API is turned off or the
app quits. `api` changes only for a breaking change.

## Keys

Settings › Apps › **New key** asks for a name and shows the key once:
`mm_app_` followed by 32 letters and digits. Copy it into the app. Murmur
keeps only its SHA-256 hash (`%APPDATA%\Murmur\api_keys.json`), the name
and when it was last used. **Remove** stops a key at once.

Every request sends it as `Authorization: Bearer mm_app_…`.

## Endpoints

### `GET /v1/models`

```json
{"object":"list","data":[{"id":"murmur","object":"model","created":0,"owned_by":"murmur"}]}
```

### `POST /v1/audio/transcriptions`

OpenAI's multipart form:

| Field | |
|---|---|
| `file` | Required. WAV (PCM or float), MP3, M4A (AAC), WebM (Opus) or Ogg (Opus or Vorbis); 8-192 kHz, 1-8 channels, converted to 16 kHz mono. Up to 25 MB and 2 hours. The format is read from the file's bytes, not its name. |
| `model` | Any value; ignored (always `murmur`). |
| `language` | ISO 639-1 code such as `en`; empty or missing = your language setting. |
| `prompt` | Extra vocabulary for this request, added to your dictionary hints: terms separated by commas or new lines. |
| `response_format` | `json` (default): `{"text":"…"}`. `text`: the text alone. `verbose_json`: the text plus `segments` (below). |
| `stream` | `true`: the text as server-sent events (below); only with `response_format` `json`. |

MP3, M4A, WebM and Ogg are decoded by Windows (Media Foundation); Murmur
ships no codec. MP3 and M4A work on every Windows 10/11 (N editions need
the Media Feature Pack), WebM on Windows 10 and later, Ogg needs Web Media
Extensions from the Microsoft Store (in Windows 11 by default). A format
the PC can't decode is `unsupported_format`.

Other OpenAI fields (`temperature`, `timestamp_granularities`, …) are
accepted and ignored.

Long files are cut at pauses into pieces of up to 30 seconds (as the
Notetaker does). Each piece runs as one dictation, cleanup level included:
one AI call per piece, so a long transcript stays inside the size and time
an AI cleanup handles. A piece that fails fails the request.

`verbose_json`, one segment per piece (times in seconds; `language` is the
request's, else the one the engine reported):

```json
{"task":"transcribe","language":"en","duration":43.0,"text":"Part one. Part two.",
 "segments":[{"id":0,"seek":0,"start":1.0,"end":13.0,"text":"Part one.","tokens":[],
   "temperature":0.0,"avg_logprob":0.0,"compression_ratio":0.0,"no_speech_prob":0.0}, …]}
```

`stream=true` sends OpenAI's transcription events, a delta per piece as soon
as it is ready, then the whole text:

```
data: {"type":"transcript.text.delta","delta":"Part one."}
data: {"type":"transcript.text.delta","delta":" Part two."}
data: {"type":"transcript.text.done","text":"Part one. Part two."}
```

The deltas joined are the final text. A failure after the stream started
comes as `data: {"type":"error","error":{…}}` (shape below). A `: ping`
comment every 10 s keeps the connection open while a piece runs. Hanging
up stops the job after the current piece.

One job runs at a time across all apps. Each job runs on its own engine,
built from your settings, so you can keep dictating while an app
transcribes and neither ever gets the other's speech. While you dictate, a
job waits before its next piece, so it doesn't slow your dictation down;
after 30 s it goes on anyway.
Audio and text exist only for the request: they never go to History or a
log. OpenRouter needs your existing consent, as for a dictation; without it
the request fails the way a dictation would. OpenRouter spend counts in the
same monthly total as your dictations, and the monthly budget stops API
requests too.

### `POST /v1/murmur/dictate`

An app asks Murmur to listen. Murmur shows its recording bar, with
**Sending to <key name>** above it, and records from your microphone like
a hands-free dictation: your mic, your Speech to text engine, your cleanup
level (Other style group) and your dictionary. The text goes back to the
app: nothing is pasted, nothing goes to History, Insights or a log, and no
plugin runs.

JSON body, every field optional (an empty body is fine):

| Field | |
|---|---|
| `language` | ISO 639-1 code such as `en`; `auto`, empty or missing = your language setting (the keyboard layout is not followed). |
| `stream` | `true`: server-sent events (below). Default `false`. |
| `model` | Any value; ignored. Other fields are ignored too. |

The recording stops when:

- you press **your dictation key** (push-to-talk or hands-free) or the
  bar's ✓: the text goes to the app;
- you go quiet, if Settings › Dictation › **Hands-free stops after** is
  set: the text goes to the app;
- you press **Esc** or the bar's ✕: the app gets `409 cancelled`;
- the app hangs up: the recording (or its transcription) is cancelled;
- it reaches your maximum dictation length: the text goes to the app.

The answer is `{"text":"…"}` (`""` when no speech was heard). With
`stream: true` the live transcript comes as deltas, whole words only, then
the final text, cleaned at your level:

```
data: {"type":"transcript.text.delta","delta":"ship it"}
data: {"type":"transcript.text.delta","delta":" on"}
data: {"type":"transcript.text.done","text":"Ship it on Friday."}
```

The deltas are a live preview of the raw speech and may differ from the
final text; `done.text` is the result. Esc or a failure ends the stream with
an `error` event.

If you are already dictating, the request gets `503 busy` (with
`Retry-After`) before anything is streamed. A command or read-aloud that is
running, or a dictation started in the same instant, also gives `busy`
(with `stream`, as an `error` event). While an app's recording runs, your own
dictation key ends it instead of starting a dictation.
### `GET /v1/realtime?intent=transcription` (WebSocket)

Live transcription with OpenAI's realtime transcription events. Open
`ws://127.0.0.1:47201/v1/realtime?intent=transcription` with the key in the
upgrade request's `Authorization: Bearer mm_app_…` header. A refused
upgrade is a plain HTTP error from the table below.

Send JSON text messages:

| Event | |
|---|---|
| `session.update` | Optional. `session.audio.input.format` `{"type":"audio/pcm","rate":24000}` (the default, as OpenAI) or `16000`; `session.audio.input.transcription.language`. Only this current shape is read, not the beta `transcription_session.update`. `turn_detection` must be null or missing; the model is ignored. Rate and language apply from the next turn. |
| `input_audio_buffer.append` | `audio`: base64 PCM16, little-endian mono. An odd last byte joins the next append. |
| `input_audio_buffer.commit` | Ends the turn; needs at least 100 ms of audio. |
| `input_audio_buffer.clear` | Drops the turn's audio. |

Murmur sends (every event has an `event_id`):

| Event | |
|---|---|
| `session.created`, `session.updated` | The session: rate, language (`null` = yours), `turn_detection: null`. |
| `conversation.item.input_audio_transcription.delta` | `item_id`, `content_index`, `delta`: new live text while you send audio. |
| `input_audio_buffer.committed`, `input_audio_buffer.cleared` | `item_id`, `previous_item_id` on a commit. |
| `conversation.item.input_audio_transcription.completed` | `item_id`, `content_index`, `transcript`: the turn's final text, after your cleanup level. |
| `conversation.item.input_audio_transcription.failed` | The engine failed this turn (`error` as below); the socket stays open. |
| `error` | `{"type":"error","error":{"message","type","code"}}`: a bad event (the socket stays open), or the end of the socket (`preempted`, `api_off`, `invalid_api_key`, `idle_timeout`, `session_expired`). |

```
→ {"type":"input_audio_buffer.append","audio":"AAAB…"}
← {"type":"conversation.item.input_audio_transcription.delta","item_id":"item_…_1","content_index":0,"delta":"ship the","event_id":"event_2"}
→ {"type":"input_audio_buffer.commit"}
← {"type":"input_audio_buffer.committed","item_id":"item_…_1","previous_item_id":null,"event_id":"event_3"}
← {"type":"conversation.item.input_audio_transcription.completed","item_id":"item_…_1","content_index":0,"transcript":"Ship the build on Friday.","event_id":"event_4"}
```

Each turn is one dictation on the socket's own engine. Unlike OpenAI,
deltas come while you send audio, before `input_audio_buffer.committed`.
Deltas only ever add text; when the live text is revised the deltas pause, and `completed`
is the turn's real text. You commit each turn yourself (no voice activity
detection). The socket holds the one job slot until it closes, so a file
request meanwhile is `busy`, and so is a second socket.

When you start your own dictation, the socket ends with an `error`
`preempted` and closes: you always win. While you dictate, a new socket is
refused with 409 `preempted`. Turning the API off (`api_off`) or removing
the socket's key (`invalid_api_key`) also ends it.

Limits: a turn holds up to your Longest dictation setting (later audio is
dropped, with one `too_large` error, until you commit); messages up to
1 MB; 60 s with no audio or commit closes the socket (`idle_timeout`;
pings don't count, a running commit does); a socket lasts at most 30
minutes (`session_expired`). While a commit runs, Murmur stops reading the
socket after a few messages, so a fast sender waits instead of piling up.

## Errors

OpenAI's error shape: `{"error":{"message":"…","type":"…","code":"…"}}`.

| HTTP | `code` | When |
|---|---|---|
| 400 | `bad_request` | Not a multipart form, no `file`, a bad `language` or `response_format`, `stream=true` without `json`, or a `Host` header other than `127.0.0.1:<port>` / `localhost:<port>` |
| 400 | `unsupported_format` | Not one of the formats above, corrupt, not decodable on this PC, or outside 8-192 kHz / 1-8 channels; realtime: not PCM16 at 24 or 16 kHz |
| 400 | `empty_audio` | A WAV with no samples |
| 400 | `too_large` | Over 25 MB or 2 hours; realtime: a turn over your Longest dictation setting |
| 400 | `input_audio_buffer_commit_empty` | Realtime: a commit with under 100 ms of audio |
| 401 | `invalid_api_key` | Missing or wrong key |
| 408 | `idle_timeout` | Realtime: no audio or commit for 60 s |
| 408 | `session_expired` | Realtime: the socket reached 30 minutes |
| 409 | `preempted` | Realtime: you are dictating, or started to |
| 429 | `rate_limited` | Over 60 requests a minute for this key (`Retry-After` is set) |
| 503 | `api_off` | The API was turned off (realtime: also ends an open socket) |
| 503 | `no_engine` | Speech to text has no engine chosen |
| 503 | `busy` | Another request or realtime socket is running, or (dictate) you are dictating (`Retry-After` is set) |
| 409 | `cancelled` | Dictate: you pressed Esc or ✕ |
| 503 | `mic_unavailable` | Dictate: the microphone couldn't be opened or stopped working |
| 502 | `engine_failed` | The engine failed; the message names it (dictate: only where it ran, such as "Speech to text failed on the Murmur server", or that it timed out; the details show on your bar) |

## Security

The listener binds `127.0.0.1` only, never the LAN. It sends no CORS
headers and refuses any other `Host`, so a web page can't call it (DNS
rebinding included). Any program running as you on this PC can reach the
port, which is why every request needs a key. A key also lets an app turn
on your microphone with `/v1/murmur/dictate`; the bar is always up while it
records and names the key, and Esc stops it.

## Examples

curl:

```bash
curl http://127.0.0.1:47201/v1/audio/transcriptions \
  -H "Authorization: Bearer mm_app_…" \
  -F file=@note.wav -F model=murmur
# {"text":"Ship the build on Friday."}
```

Python, with the official `openai` package:

```python
from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:47201/v1", api_key="mm_app_…")
with open("note.wav", "rb") as f:
    result = client.audio.transcriptions.create(model="murmur", file=f)
print(result.text)
```

Dictate, with curl:

```bash
curl http://127.0.0.1:47201/v1/murmur/dictate \
  -H "Authorization: Bearer mm_app_…" -d '{}'
# speak, then press your dictation key
# {"text":"Ship the build on Friday."}
```

Reading the port from `api.json`:

```python
import json, os
port = json.load(open(os.path.expandvars(r"%APPDATA%\Murmur\api.json")))["port"]
```
