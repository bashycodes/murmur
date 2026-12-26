# Installing Murmur on an Android phone

Murmur for Android is one APK (D123; application id `dev.murmur`). It dictates with the speech
model on the phone, with your own `murmur-server` (your LAN or a VPN, falling back to the phone's
model), or, opt-in, with a cloud provider. It uses the internet only for the server address you
enter, a cloud provider you turn on yourself and, without a server, the speech model you tap to
download (from huggingface.co). It can also see whether the phone is on mobile data, to ask before
an app update or a model uses it.

Older releases also had `local` (no network) and `remote` (server only) APKs; they are retired.
Installing this APK over either one is an in-place update that keeps settings, dictionary and
history.

No internet at all (a home network with only your own server): see `docs/air-gapped.md`.
The app then downloads its models from the server's library (each model
screen → *From your server*), and an admin key manages the other devices' keys
(Settings → *Murmur server* → *Users & keys*).

Requirements: Android 13 or newer (minSdk 33), an arm64 phone, and about 200 MB free
(APK about 14 MB, model 30–150 MB). Optional AI cleanup needs another 0.5–1.1 GB of storage
and roughly as much free RAM. Android 15 phones with 16 KB pages are supported: every
`.so` is 16 KB aligned (checked by `tools/check_native_so.sh`).

## Live test on phone (VPN, ~10 minutes)

The fastest end-to-end test of the whole system: phone → your `murmur-server` over a VPN, with
the phone's own model as the fallback.

**Which APK.** `dist/murmur-debug.apk` (or `murmur-android-<version>-debug.apk` from a release):
it talks to your server and falls back to the on-device engine (the mock engine works without any
model), so it exercises both routes and the live "via …" label.

Build it on this PC with `tools/build-native.sh` then `tools/dist.sh` (`dist/` is git-ignored;
`dist/sizes.txt` lists the size and SHA-256 of each APK it built).

Check a copy with `sha256sum murmur-debug.apk` before installing it (a release APK against the
sha256 GitHub shows next to it). The CI artifact
and the release APKs (`.github/workflows/android-build.yml`) are signed with the same fixed debug
key as this PC's builds (D56; cert SHA-256 in `apps/murmur-android/debug-cert.sha256`, checked by
CI), so either installs over the other with `install -r` and keeps the app's data. An APK built
on a machine with its own debug key (or by CI on a fork, without the key) is refused as an
update: uninstall the old app first. This deletes its settings, dictionary and history, so export
a backup before that (§3 "Another signing key").

**1. Server (on the PC).** Join the PC and the phone to the same VPN (any WireGuard-based mesh
VPN that hands out 100.64.0.0/10 addresses works), or put both on one LAN. Then on the PC:

```sh
murmur-server gen-token --out ~/.config/murmur-server/token        # writes a new token (mode 0600), never overwrites
# config.toml: bind = ["127.0.0.1:7313", "<the PC's VPN IP, e.g. 100.x.y.z>:7313"], token_file = that path
murmur-server --config config.toml                                # crates/murmur-server/dist/config.example.toml
```

Your VPN client (or `ip -4 addr`) shows the 100.x address; the Murmur key is the content of that file. Copy it to the phone over a channel you trust
(e.g. your VPN's file transfer or typing it); never paste it into a chat.

**2. Install + permissions (phone).** Copy the APK to the phone and open it in Files ("Install
unknown apps" for Files), or use the platform-tools install command over USB. Open Murmur
and grant, in this order: *Microphone* → *Display over other apps* → *Accessibility service*
(Settings → Accessibility → Murmur → on; if the switch is greyed out: Settings → Apps →
Murmur → ⋮ → *Allow restricted settings*, then retry) → *Notifications* → *Battery: allow
background* (each is a row on the *Permissions* page, menu ☰ → Permissions: tap it). *Settings → Server & diagnostics* → *Engine* card must show
*Native engine* `murmur-ffi <version>+<commit>` (e.g. `murmur-ffi 0.2.0+1a2b3c4`; D26).

**3. Point it at the server.** Menu ☰ → *Settings* → *Engines* → *Murmur server*: host = the PC's
`100.x.y.z` (or its VPN DNS name), port `7313`, *Paste* the key, *Test connection* → `OK · median N ms … · parakeet`; Back saves it. *Settings → Functions →
Speech to text*: pick *Murmur server* (applies at once). Plain `ws://` works to any address. To
dictate on the phone instead, import a model (§2, §5) or tick *Settings → Server & diagnostics → Mock engine*, and pick
*This phone*.

**4. Smoke checklist (10 minutes).** Note the phone model, Android version and pass/fail per line.
- [ ] Notes app, **tap** the bubble, say a sentence, tap again: the preview says `via server` and
      the text is inserted. With *Settings → Timing & limits → Stop by itself after silence* on at 1.5 s
      (off by default on a fresh install since D104; an install from before keeps 1.5 s), stop talking
      instead: after ~1.5 s of silence the dictation ends by itself (hands-free endpointing).
- [ ] Long dictation (30 s+, with pauses; live transcription, always on): the text appears well
      under a second after you stop; the debug line shows `segments` ≥ 2 and `pre_asr_ms` > 0.
      *Settings → Speech to text* has no switch for it.
- [ ] **Hold** the bubble: nothing records; the mode wheel opens (D154). Release in the middle or
      outside it: cancelled, nothing recorded. The first hold ever shows *Holding now opens modes.
      Tap to dictate.* once.
- [ ] The *Developer settings* status card says *Last dictation* `Server · client N ms`
      (*Status & server info* → *Active engine* has the full `Server 100.x…:7313 · …` line).
- [ ] Start a long tap dictation, stop `murmur-server` (Ctrl+C) mid-sentence: the preview relabels to
      `via phone · server unreachable` while you are still talking, and the inserted text is
      complete (buffered audio replayed on the phone).
- [ ] Start the server again; the next dictation goes `via server` (after the 5 s circuit backoff,
      or *Developer settings → Status & server info → Reset circuit*).
- [ ] Start dictating in Notes, tap ✓, and switch to another app's text field before the text
      appears: nothing is inserted there; a toast says you switched fields and the bubble offers
      *Paste* (S12). In a banking app or a password field the bubble stays hidden and Paste refuses.
- [ ] Force a paste failure (e.g. dictate, then close the keyboard and leave the app): the toast
      says the text is on the clipboard **for 1 minute**; after a minute the clipboard holds your
      previous clip again, or is empty (S16; note the result, Android may refuse background
      clipboard access).
- [ ] Tap ✕ while "Transcribing…": nothing is inserted, no history row is added.
- [ ] Airplane mode on (VPN down): dictation still inserts from the phone engine, label
      `via phone · server unreachable`.
- [ ] **Never-fail fallback (D24)**: *Settings → Speech to text → Keep loaded while the server is used* **off**
      (applies at once), stop `murmur-server` (or airplane mode). Tap the bubble and talk right away: the preview
      shows `Loading phone model… · server unreachable` for a few seconds (Parakeet ≈ 1 GB), then
      `via phone · …`; nothing you said is lost and the text is inserted. The debug line has
      `connect_ms` (≈ the connect timeout), `local_cold: true` and `local_load_ms`. The next
      dictation starts on the phone at once (`circuit_open`, model already loaded). Tap ✕ while
      it is still loading: nothing is inserted.
- [ ] Same with no model imported: the error says "Server unreachable (…) — phone fallback
      unavailable: No speech model imported…".
- [ ] logcat (`MurmurService`, `MurmurEngine`, `MurmurA11y`): no `blocking native call on the main
      thread`, no crash; the Murmur key never appears.

Record the results (and the stop → text latency for server vs phone) in `PROJECT_CONTEXT.md`.

### Debug log (what you said and how long it took)

*Developer settings → Debug log & audio → Debug log* (includes transcripts) (off by default; unlock
Developer settings first, see below). While it is on, every dictation
writes **one JSON line** to logcat tag **`MurmurDebug`** and to the app-private file
`files/debug/dictations.jsonl` (newest 500 entries). Engine load failures, model import
failures, failed server / cloud probes and accessibility health changes are logged there too.
Nothing is uploaded: the file leaves the phone only when you tap *Share / Export*.

Read it on the PC (USB or wireless debugging, platform tools): `logcat -s MurmurDebug:I` (run it
through the platform tools' shell). On the phone: *View* lists the entries newest first;
*Share / Export* sends the `.jsonl` to an app you choose; *Clear* empties it. Turning the
toggle off asks whether to clear the file.

One line per dictation; the fields are the same in the Windows app:

| Field | Meaning |
|---|---|
| `ts` | dictation start, UTC (`2026-10-23T10:15:02.123Z`) |
| `mode` | `tap` (hands-free); `hold` only in rows from before the mode wheel (D154) and debug WAV runs |
| `route` / `fallback` | `local` / `remote` / `cloud`; why the first route was not used (`connect_failed`, `disconnected`, `circuit_open`, …) or why the start failed (`server_unavailable`, …) |
| `engine` | Android: what produced the text: `whisper` / `parakeet` (phone), `server`, `cloud`, `mock`; `null` when no engine ran |
| `model` | Android: the whisper file or Parakeet folder name, the server's ASR model from the last successful *Test connection* / save probe (`null` before one), or the cloud model |
| `language` | Android: the language sent to the engine (`auto` = whisper detects it) |
| `rtt_ms` | server round trip (server route only) |
| `audio_ms` | audio length |
| `endpoint_wait_ms` | from your last word to the stop (hands-free: the silence wait). Silence is measured against the room's noise floor (as the core's VAD), so it is no longer always 0 on a phone; a very loud room still reads 0 |
| `asr_ms` / `post_ms` / `total_ms` | speech recognition / cleanup (rules + AI) / whole commit |
| `perceived_ms` | stop or release → text inserted: what you waited |
| `client_ms` | release → result on the phone, network included (router; `null` without a result). The latency to compare between routes: a server's `total_ms` is only its own commit |
| `wait_ms` | how long the commit waited for a decode already running (live preview or a segment); part of `total_ms` |
| `segments` | pieces sent to speech recognition (live transcription: finished phrases + the tail); `0` on the cloud route or an older server |
| `pre_asr_ms` | recognition time spent while you were still speaking; not part of `asr_ms`, which is now only the tail |
| `target` | app package; `<redacted>` in password fields, banking and denylisted apps (text too) |
| `insert` | `{"outcome": inserted / paste_failed / target_changed / target_protected / empty / error / timeout / start_failed / cancelled, "steps": [insertion trail]}` |
| `raw` / `text` | recogniser output / text inserted |
| `error` (+ `stack`) | what went wrong |
| `audio` | Android: file name of the kept WAV in `files/debug/audio/` (*Keep last dictation audio*), else `null` |
| `source` | Android: where the audio came from: `mic`, or `wav` for a dictation fed from a WAV file (debug builds, *Feed a WAV file as the microphone* below); the viewer shows `source=wav` |
| `llm` | `formatted` (AI text used), `llm_skipped_clean` (nothing for the AI to do: a normal result), `llm_timeout`, `llm_error: <code>` (cloud cleanup refused up front: no consent / key / budget, open circuit, `no_private_route`), `null` = AI off |
| `llm_engine` / `llm_provider` / `llm_model` / `llm_cost_usd` | who ran the AI cleanup (`local`, `cloud`, `server`); with `cloud`, `llm_provider` says AI cleanup's cloud engine (`openrouter`, or `custom` = your LiteLLM proxy; the viewer shows "OpenRouter" / "LiteLLM"); its model; and the cost (OpenRouter's, or what your proxy reported, if anything) |
| `llm_ttft_ms` / `llm_generation_id` | cloud cleanup: time to the first token; OpenRouter's generation id (none with LiteLLM) |
| `stt_cost_usd` | what cloud speech-to-text cost for this dictation |

Android also writes an `engine_mismatch` event when the phone engine that loaded is not the
one selected, e.g. `selected parakeet, loaded whisper ggml-base-q5_1.bin: model load failed: …`
or `… no Parakeet model folder imported`, or `selected whisper, loaded none: …` when the phone
engine failed behind the server. (D21 schema additions on Android, 2026-10-23: `engine`,
`model`, `language`, `audio`, event `engine_mismatch`.)

**Keep last dictation audio (debug)** (*Developer settings → Debug log & audio*, off by default): saves
what the microphone heard for the last 30 dictations as 16 kHz mono WAV files in the app's
private storage, `files/debug/audio/<ts with - for :>.wav` (e.g. `2026-10-23T10-15-02.123Z.wav`
for `"ts":"2026-10-23T10:15:02.123Z"`), linked from the line's `audio` field. Never for password
fields, banking or excluded apps, nor for cancelled dictations; files older than 72 hours are
deleted; *Clear audio* deletes them all. Nothing is uploaded. To replay one on the PC: copy it
out with the platform tools' `exec-out run-as dev.murmur cat files/debug/audio/<name>.wav >
<name>.wav` (debug builds), then run it through `murmur-cli` with the same model and language.

**Feed a WAV file as the microphone** (debug builds only): run one real dictation from a
recording, without speaking. Focus a text field on the phone (the bubble shows), copy a WAV into the app's private
`files/debug/wav-in/` (through `run-as dev.murmur`), then send the broadcast
`dev.murmur.debug.PLAY_WAV` to `.debug.WavMicReceiver` from the platform tools' shell with
`--es path files/debug/wav-in/hello.wav` (add `--ez fast true` and/or `--ez tap true`; a kept
dictation under `files/debug/audio/` works as the path too). The app answers in the broadcast
result (`ok: hello.wav queued`, or the reason it refused).

The WAV must be 16 kHz mono 16-bit PCM (`ffmpeg -i in.m4a -ar 16000 -ac 1 -c:a pcm_s16le
hello.wav`); anything else is refused. The app then runs the normal pipeline on that audio
instead of the mic: same 100 ms frames, route order, AI cleanup, insert guard, insertion into the
focused field, History, and a debug log line with `"source":"wav"`. Without `fast` the audio plays
in real time as push-to-talk (the end of the WAV is the release); `fast` feeds it as fast as the
engine takes it (keep such WAVs under 30 s: the start of a slow server session holds at most
30 s). Refused while a dictation is running and in protected fields (password fields, banking and
excluded apps): nothing is inserted there. The receiver only exists in debug builds and only the
platform tools' shell can trigger it (it requires `android.permission.DUMP`, which no app can
hold); release builds have no receiver (checked by `verify<Variant>NoDebugWavReceiver` and the
release unit tests).

The Murmur key and the cloud keys are scrubbed from every line, and the clipboard is never read.
With the toggle off nothing is written; `MurmurService commit …` (timings only, never text) is
always logged and since D22 also carries `wait=…ms segments=… pre_asr=…ms client=…ms`
(`client=-` when the result did not come through the router).

**Live transcription** (always on since D114, no setting): the engine decodes each finished
phrase (cut in the middle of pauses ≥ 0.8 s) while you keep talking, so after you stop it only
decodes the last phrase. Same text, less waiting on long dictations. Used on the phone engine
and your own server; the cloud route never gets audio before you stop, so it is off there.
Live preview and ✕ behave as before.

### Release build

`tools/dist.sh` also builds `assembleRelease`. Signing comes only from outside git:
Gradle properties `murmur.release.storeFile`, `murmur.release.storePassword`, `murmur.release.keyAlias`,
`murmur.release.keyPassword` (e.g. in `~/.gradle/gradle.properties`) or the environment variables
`MURMUR_RELEASE_STORE_FILE`, `MURMUR_RELEASE_STORE_PASSWORD`, `MURMUR_RELEASE_KEY_ALIAS`,
`MURMUR_RELEASE_KEY_PASSWORD`. Without them the release APK comes out as
`*-release-unsigned.apk`, which Android will not install. To sign: create a key once with
`keytool -genkeypair -v -keystore <outside the repo>/murmur-release.jks -alias murmur -keyalg RSA
-keysize 4096 -validity 10000`, set the four properties and rerun `tools/dist.sh` (or sign an
unsigned APK with the SDK's `apksigner sign --ks …`). A release-signed APK and a debug one cannot
update each other: switching between them means uninstalling (and losing app data). The CI
workflow never signs release builds (no secrets in the repo or in Actions).

## 1. Build the APK (on the PC)

```sh
cd apps/murmur-android
tools/build-sherpa-android.sh ~/.cache/sherpa-android-no-tts               # once: Parakeet runtime, no TTS (D80)
export SHERPA_ANDROID_LIBS=~/.cache/sherpa-android-no-tts                    # Parakeet runtime
export BINDGEN_EXTRA_CLANG_ARGS="-I/usr/lib/gcc/x86_64-linux-gnu/13/include"  # this box's libclang
tools/build-native.sh                     # -> app/src/main/jniLibs/arm64-v8a/ (+ server, OpenRouter client)
./gradlew testDebugUnitTest assembleDebug # + the manifest gates
tools/check_native_so.sh app/build/outputs/apk/debug/app-debug.apk
```

`--no-parakeet` / `--no-llm` build smaller libraries. The output is
`app/build/outputs/apk/debug/app-debug.apk`, debug-signed. The build fails if the merged
manifest asks for any network permission but INTERNET and ACCESS_NETWORK_STATE
(`verifyDebugOnlyInternetPermission`).
`check_native_so.sh` also requires the cloud STT client in the native library (D18).

If you skip `build-native.sh`, the APK still installs, but the *Server & diagnostics* page's *Native engine* row
says "Unavailable". Only the mock engine works in that build. Without the LLM plugin
(`--no-llm`) dictation works, and turning on AI cleanup makes the *Server & diagnostics* page's *AI model on this phone* row
say "Failed to load … plugin missing". If the home screen says **"Native library mismatch"**, the
APK was packaged with a `libmurmur_ffi.so` that lacks the phone engine or the server route:
rebuild it with `tools/build-native.sh`.

The whisper code is compiled for `armv8.2-a+dotprod+fp16`, which covers any big core from
2018 on (Cortex-A75 and later, all recent Snapdragon, Tensor, Exynos and Dimensity chips).
If the app crashes with `SIGILL` the first time it transcribes, your phone has only older
cores, such as a Cortex-A53-only budget SoC. Rebuild for it:
`MURMUR_ARM_ARCH=armv8-a tools/build-native.sh`.

## 2. Get a speech model

**On the phone** (no Murmur server set, D238): install the app first (step 3), then *Settings →
Engines → This phone → Choose a model*. Every row shows its languages and size, one is
*Recommended*; tap *Download*. It asks first on mobile data. A stopped download goes on with
*Resume*, also after the app was closed, and the model is in use when it is done. Skip the rest of
this step and step 5.

**On the PC**, to import a file by hand:

Models are whisper.cpp **ggml** files (`ggml-*.bin`). They are not `.gguf`, `.pt` or
`.onnx` files. Download one in a browser from the whisper.cpp model repository on Hugging
Face, `https://huggingface.co/ggerganov/whisper.cpp/tree/main`:

| File | Size | Use |
|---|---|---|
| `ggml-base.en-q5_1.bin` | ~57 MB | **Recommended.** English only, good accuracy |
| `ggml-tiny.en-q5_1.bin` | ~31 MB | English only, fastest. Try this first on slow phones |
| `ggml-base-q5_1.bin` | ~57 MB | Multilingual. Language defaults to the phone's (see below) |
| `ggml-tiny.en.bin` / `ggml-base.en.bin` | 75 / 142 MB | Unquantised. The host tests use these, so they are the proven builds |

The `.en` models are English only. The multilingual ones (no `.en`) also auto-detect the
language, but detection is unreliable on short phone clips (a 2 s English dictation came out
as Bulgarian on `base-q5_1` + auto). So *Settings → Language* now defaults to **Phone
language**: with a multilingual whisper model loaded, the phone's language is used (if whisper
supports it); with an English-only file, Parakeet, or no phone engine it stays auto. Pick
*Auto-detect* or a language to override; an explicit choice is kept. A stored *Auto-detect*
from before this change is treated as the default once. The *Server & diagnostics* page shows the language the
next dictation uses ("Language: English (phone language)"). A direct link looks like
`https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en-q5_1.bin`.

Copy the file to the phone's `Download/` folder, over USB file transfer or any way you like.

## 3. Install the APK

Do one of these:

- **USB with platform-tools.** Turn on Developer options → USB debugging, then run the
  platform-tools `install` command on `app-debug.apk` (add `-r` to update in place).
- **No PC tools.** Copy `app-debug.apk` to the phone and open it in Files. Allow
  "Install unknown apps" for Files when Android asks.

Coming from a retired `local` or `remote` APK: install this one over it (same signature).
Settings, dictionary, history and the developer settings survive.

**Later versions** can come from your Murmur server, if its admin offers them
(`docs/server-setup.md` "Offer app updates"). Home then says "Update available" with the version
and what it adds; tap *Update*. The first time, Android opens the page where you turn on *Allow
from this source* for Murmur. Go back, and Android asks before it installs. Say yes, then open
Murmur again.

**Another signing key.** When Home says that this Murmur has another signing key, it was built
somewhere else than the release, and no release installs over it, by hand either. To change over:

1. *Settings → Back up & restore → Export all data*, and save the file outside Murmur's own
   folders, e.g. in Downloads.
2. Uninstall Murmur, and install the release's APK.
3. *Restore from a backup* in the same place. Your saved keys and the models aren't in the backup:
   enter and import those again.

Updating keeps your data. Uninstalling deletes the imported model, the dictionary and the
history.

## 4. Grant permissions (in order)

Open **Murmur**. A fresh install opens a short setup that asks for these one page at a time (D239);
after *Skip*, *Set up later* or an update, the **Permissions** page (menu ☰ → Permissions) lists each permission with its state on
the right (*Granted*, *Allowed*, *On*) or the action that fixes it (*Grant*, *Allow*, *Turn on*);
tap the row. While a required one is missing, a red banner at the top names it and *Setup* sits
above *Status*.

1. **Microphone**: tap the row (*Grant*), then *While using the app*.
2. **Display over other apps**: tap the row (*Allow*) and switch it on. The bubble needs it.
3. **Accessibility service**: tap the row (*Turn on*) → *Murmur* → on.
   - If you installed from Files or a browser (step 3, second option), Android 13+ greys
     the switch out as a **restricted setting**. Fix it in *Settings → Apps → Murmur →
     ⋮ (top right) → Allow restricted settings*, then try again. That line is there only after you
     tapped the greyed switch once. Android 15+ does the same to *Display over other apps*. USB
     installs aren't restricted.
4. **Battery optimisation**: tap the row (*Allow*) → *Allow*. Without it Android may stop the
   service and the bubble disappears.
5. **Notifications** (optional) show the status, the session-limit warning and the
   "Accessibility needs fixing" alert.
6. **Keep it running: <phone maker>** (Xiaomi, Samsung, Huawei/Honor, OPPO/realme/OnePlus, vivo):
   the last row of *Setup*; tap it to expand the phone-specific steps (Autostart, Never sleeping
   apps, App launch…) and the *Open phone settings* button.

**All files access** is not on this page: *Send to Samsung* on a call transcript (Samsung phones) opens
its screen on the first tap, and nothing else needs it (D245).

If the *Accessibility service* row later says **Not responding** (banner: "the Accessibility
service stopped responding"), the phone killed it without turning the switch off. Tap *Fix*,
turn Murmur off and on again in Accessibility settings, then redo steps 4 and 6. The bubble
shows a red **!** in that state; tapping it opens the Permissions page.

## 5. Import the model (SAF)

Menu ☰ → **Speech model** → **Import model file…**. The system file picker opens.
Choose `Download/ggml-base.en-q5_1.bin`, or the model you copied. With a server set, the
*Recommended* rows list whisper files with size / speed / quality; tapping one copies its download
link (for the PC).

The app copies the file into its private storage (`files/models/`) and loads it. The
original in `Download/` can be deleted afterwards. The import page's *Status* card shows it as
*Active model*; the *Server & diagnostics* page's *Engine* card shows *Native engine* `murmur-ffi <version>+<commit>`
(e.g. `murmur-ffi 0.2.0+1a2b3c4`; D26) and *Speech engine* `Loaded: ggml-base.en-q5_1.bin`. To switch
models, tap *Use* under another imported file. *Delete* (asks first) frees the space.

### Parakeet (optional)

English-only, more accurate engine (D12). Without a server its page downloads it (step 2). By hand:
on the PC, get the folder
`sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8` (`tools/fetch-models.sh --parakeet`; ~661 MB:
`encoder.int8.onnx`, `decoder.int8.onnx`, `joiner.int8.onnx`, `tokens.txt`) and copy the whole
folder to the phone. *Settings → Speech to text* → tap the model card (*Model on this phone*) → *Parakeet
model folder → Import model folder…* and pick the folder; the app copies the four files into
`files/parakeet/<name>/` and switches the engine. *Model on this phone → Whisper* switches back. If Parakeet fails to load (RAM, files), the
app loads the whisper model instead and the *Server & diagnostics* page says "Parakeet failed: …".
On the phone Parakeet decodes **greedy** (one recognizer; saves ≈ 0.6 GB RAM, dictionary words
are not used as hotwords). *Developer settings → Engine options → On-device decoding (Parakeet)* switches to *Auto* (beam
search with dictionary hotwords, plus a greedy recognizer) or *Beam only*; changing it reloads
the engine.

### Hebrew model (optional)

Hebrew dictation on whisper has 51–67 % word errors; a Hebrew model brings that to ~27 %
(`docs/proposals/hebrew-stt.md`). Without a server its page downloads it (step 2), with the
language-detection file for Automatic. By hand: on the PC, download the four
files from the pinned revision (`docs/findings/2026-10-30-hebrew-model-pins.md`):

- **zipformer-he** (default, 69 MiB): `ivrit-ai/zipformer2-66m-streaming-he`, folder `sherpa-onnx/`:
  `encoder.int8.onnx`, `decoder.int8.onnx`, `joiner.int8.onnx`, `tokens.txt`.
- **parakeet-v3-he** (alternative, 642 MiB, ~1 GB RAM): `krut42/voice-parakeet-he-int8`, the same four names.

Put them in one folder (or zip them; any folder depth inside the zip works), copy it to the phone
(over Wi-Fi rather than a metered connection), then *Settings → Speech to text → Model on this
phone → Hebrew model → Import model folder…* (or *Import .zip…*). The app copies the files into
`files/hebrew/zipformer-he/` or `files/hebrew/parakeet-v3-he/` and checks each file's size and
SHA-256 against the pins; anything else is refused with the file that differs.

Set *Settings → Language* to *Hebrew* (or leave *Phone language* on a Hebrew phone). The phone keeps
**one** speech model in RAM: while the language is Hebrew it loads only the Hebrew model, and
switching to another language reloads the default engine (a few seconds; the *Server & diagnostics* page shows
"Loading the Hebrew speech model…"). If the Hebrew model fails to load, whisper is used and the
debug log says "Hebrew model failed: …". Auto-detect stays English-first.

## 5b. Server mode

Given a server address and a key by an organization? **Set up with my organization** (in the first setup,
or *Settings → Engines → Murmur server*) does all of this and gets the speech model (D225). It asks first when the server or its AI server is on the
internet without encryption (D234): *Cancel* leaves the app as it was. By hand:

1. On the server box: run `murmur-server` (see `docs/protocol.md` / `crates/murmur-server`), bound
   to its VPN `100.x` address or the LAN; `murmur-server keys add <name>` prints the key to
   paste into the app as the Murmur key.
2. Phone: join the same VPN (or be on the same LAN). No extra permission is needed.
3. Menu ☰ → **Settings** → **Engines** → *Murmur server* (Developer settings' old *Server* page opens it too):
   host = the server's `100.x.y.z` or its VPN DNS name, port `7313`, *Paste* the key,
   *Test connection* → "OK · median N ms (…) · murmur-server … · parakeet"; leaving the page saves it.
4. Dictate: the hub's status card shows *Last dictation* `Server · client N ms`; *Status &
   server info → Active engine* shows `Server 100.x.y.z:7313 · …`.
5. **Engines → Murmur server · Timeouts → Connect timeout** (default **2500 ms** since D24; a stored 800, the old default, becomes 2500
   once). Over a VPN relay the handshake is 3+ round trips of 150-300 ms, which 800 ms
   could not fit. After a successful *Test connection* the router raises it further to
   `RTT × 6` (1.5-10 s) on slow paths; it never lowers what you set.
6. **The server being down never loses a dictation** (D24, D171): the phone records at once and the
   audio is kept; if the server can't be reached, the dictation stops with "Speech to text is set
   to your server, which can't be reached." and stays in History for Retry. Nothing else takes
   over: pick another engine in *Settings → Functions* (D178). With *Keep
   loaded while the server is used* off it is loaded on demand ("Loading phone model…") and then stays
   loaded. Dictation fails only when no route is possible (both engines off, or no phone model),
   and the error says which.

## 5c. Cloud (opt-in, third party)

The *OpenRouter* engine page holds the app's online models (D78). It has one *Provider* switch with two
choices, and only one is on at a time:

- **OpenRouter** (openrouter.ai, D28): **cloud speech-to-text** (your audio) and **text cleanup**
  (the dictated text, not your voice).
- **LiteLLM**, or any OpenAI-compatible server you run (vLLM, Ollama, …; D52): **text cleanup
  only**. While it is picked, cloud speech-to-text is off and its switch reads "Not available".

Each use is off by default and has its own consent; turning one on never turns the other on.
LiteLLM's consent is tied to the host you typed. No extra permission: it uses `INTERNET`.

The credentials live on *Settings → Engines*: the *OpenRouter* card (key) and the *Your own AI
server* card (*Address*, optional *API key*, *Test connection*, *Model*). The OpenRouter page's
*Set up in Engines →* row opens it and says what is set ("OpenRouter · key saved"). The steps
below are for OpenRouter. With LiteLLM picked, the page hides the *Privacy* card and, under
*Text cleanup*, the *Model*, *Provider choice* and *Time limit* rows.

Open it from *Settings → Engines → OpenRouter*:

1. **API key** (*Settings → Engines → OpenRouter*): paste a key from openrouter.ai/keys (*Paste*),
   *Save key*. It is stored only Keystore-encrypted; the card shows `••••` + the last 4 characters
   and other accessibility services only see "set (hidden)". *Test* → "Key OK · <label> · credit
   left $x of $y · this month $z" (and a warning if the key has no credit limit). One key serves both uses.
2. **Privacy**: *Zero-retention providers only* and *Deny data collection* are on; turning
   either off asks first ("Some providers may keep or train on your audio and text").
3. **Speech-to-text**: pick *OpenRouter* for *Speech to text* in *Settings → Functions* (D178). The
   dialog "Send your voice to OpenRouter?" says the audio leaves the phone; *Send audio to
   OpenRouter* records consent.
   *Model* opens the model picker (default `openai/whisper-large-v3-turbo`, about $0.012-0.04
   per hour of audio). *Test speech-to-text* uploads a 3 s public-domain clip → "OK · heard "And
   so, my fellow Americans" · N ms · $… · <model>".
4. **Text cleanup**: pick *OpenRouter* (or your own AI server) for *AI cleanup*, *Translate* or
   *Commands & plugins* in *Settings → Functions*. OpenRouter's own dialog ("Send dictated
   text to OpenRouter?") lists exactly what is sent: the dictated words, the kind of app, your
   style and your dictionary words; *What cleanup sends* adds text around the cursor, on-screen
   words or the app name, each off by default. Each function picks its own engine, so AI cleanup
   can use OpenRouter while Translate uses the AI server (D200); *Provider choice* (fastest by default); *Time limit* (2500 ms, 800-8000: after it the
   formatted text is pasted and the request is cancelled). It runs on phone and cloud dictations,
   never on your own server's. With it on, the cleanup step runs even when the local AI is off.
5. **Model picker**: every OpenRouter model that can do the job, from the list OpenRouter
   publishes (cached 24 h; an offline list is built in; refreshed only when the OpenRouter page
   or the picker opens, or a use is switched on). Search by name or id; chips *Transcription* /
   *Chat audio* (speech) or *Text* (cleanup), *Zero-retention only* (on), *Fast providers*,
   *Free*. Each row: name (★ = recommended), id, price (per hour of audio, or ≈ per dictation),
   context length, badges (`ZDR`, `fast`, `may paraphrase` for chat models used as speech-to-text,
   `blocked by account`). *Use custom model id…* takes any id (e.g. a `:nitro` variant), checked
   as you type.
6. **Usage**: "Speech $x · Cleanup $y · this month", one *Monthly budget* for both (they pause
   once it is reached), *Reset counters*.

Upgrading from 0.4.0 or older: on the first start the old provider list is converted once. An
OpenRouter entry keeps its key, model and consent; every other provider and its stored key is
deleted. If another provider was the active one, cloud speech-to-text is switched off (not moved
to OpenRouter). A banner on *Developer settings* and on the OpenRouter page says what changed
until you tap *Dismiss*.

## Settings layout

Menu ☰ → *Settings*: a top bar with back, a warning callout while something blocks dictation
(e.g. "AI cleanup is on but no GGUF model is imported"), then grouped rows that each show their
current value and open a page:

| Section · row | Page contents | Applies |
|---|---|---|
| General · *Language* | Dictation language (Phone language first) | at once |
| General · *Theme* | Dark, Light or System (follows the phone) | at once |
| General · *Style* | Formal / Casual / Very casual for Personal messages, Work messages, Email, Other, each with an example line (default: chats casual, email + other formal). Opens the *Style* tab | at once |
| Style tab · app icons → *Style per app* | One row per app moved to another group (icon, name, group dropdown, remove); *Add app* = searchable list of launcher apps, recently dictated-into first, then the group; overrides the built-in app list | at once |
| General · *Carousel* | What holding the bubble shows: Read aloud, Command Mode, Translate (with *Translate into*), Copy last and each plugin that is on, each with a switch; *Change order* (↑ / ↓; the wheel always uses this order); *Bubble* card: Show the bubble, Bubble size, Shrink, Shrink to a dot, Shake to restore, Live preview | at once |
| General · *Read aloud* | Reading speed (0.5–2×); *Engine* (which one reads: *Settings → Functions*); *Voice per language*: English, Hebrew, the Language page's and keyboard languages, any with a saved voice, each "Automatic" or a voice → that language's offline voices ("English (US) · Voice 3 · high quality"), Automatic first, ▶ plays a sample at the Reading speed | at once |
| General · *Excluded apps* | Built-in banking and payment apps (read-only), then a searchable list of launcher apps with a checkbox each; saved ones first, also when not installed | at once |
| General · *Timing & limits* | *Stop by itself after silence* switch, *After* slider (0.3–10 s) when on; *Longest dictation* stepper (1–20 min) | at once |
| Digital assistant | *Use Murmur as the digital assistant* (On / Off) opens the system's Digital assistant app choice; a note says what the side key's long press then does and how to switch back (D172) | system screen |
| Models · *Speech to text* | *Engine* (chosen on *Functions*). *On this phone*: the model in use → *Model on this phone* (Whisper or Parakeet, *Speech model (whisper)* / *Parakeet model folder* imports), *Import another model*, *Keep loaded while the server is used* (hybrid) | at once (reloads) |
| Models · *AI cleanup* | *Engine* (chosen on *Functions*); *AI cleanup model* import; strength; give up after. The row says e.g. "Medium · Murmur server, then rules" | at once (reloads) |
| Connections · *Functions* | One tile per function: *Speech to text*, *Hebrew speech*, *AI cleanup*, *Commands & plugins*, *Translate*, *Read aloud*, *Calls* (this phone only, shown for clarity). Each has one *Engine* dropdown (TalkBack: "<function> engine"): This phone, Murmur server, AI server, OpenRouter, as the function allows (Commands never your server, Read aloud never OpenRouter); one not set up is listed disabled with why ("Not set up", "No AI model"), and *Set up in Engines →* opens Engines. AI cleanup also has *Off*. Then the function's own options: its model (phone model, OpenRouter's model picker), *Translate into*, Read aloud's voice (your server's voice, your own AI server's speech model and voice, or the phone's voice per language). OpenRouter asks its consent first (every time a function moves onto it); a pick that moves another function (one cloud provider) names it in the same dialog, and Cancel changes nothing. This phone for a text function loads the AI model; none on it unloads it. One engine, no fallback: if it can't run, the function stops with a message naming it (D178). The row says "Speech to text: Murmur server · AI cleanup: This phone" | at once |
| Connections · *Engines* | One card per engine, each with a status badge (*Not set up* / *Not tested* / *Connected* / *Error* with the cause; TalkBack reads the card's name and status and announces a change): *This phone* (speech, Hebrew and AI models → their import pages), *Murmur server* (host, port, certificate pin, Murmur key, timeouts; *Test connection*; *Organization*: *Set up with my organization* or *Reset to organization defaults*; *Users & keys* with an admin key), *AI server* (address, optional key, *Test connection*, model), *OpenRouter* (key: *Save key*, *Test*; the consents given). Which engine each function uses is chosen on *Functions*. The row shows the server's last check ("Murmur server: connected · 41 ms") | on leaving the page (server), at once (keys) |
| Engines · *OpenRouter* | The OpenRouter page (§5c); the row shows this month's cost | at once |
| Data & privacy | *Keep history* (Keep / 24 hours / Never save, asks before deleting); *Learn from my edits*; *Debug log* | at once |
| Back up & restore | *Export all data*, *Restore from a backup* | – |
| Advanced | *Server & diagnostics* (holds the *Mock engine* switch) | at once |
| About | version | – |

The rule: every change applies at once and shows a short "Saved". Engines › *Murmur server* saves
valid edits when you leave the page or the app; invalid ones ask *Discard changes?*. The
*Server & diagnostics*' *Language* and *AI cleanup* lines open their pages.

## Developer settings layout

A hub with grouped cards; each row shows its current value and opens a focused page:

| Hub row | Page contents | Save |
|---|---|---|
| *Status* card | route in use, last dictation engine + `client_ms`, circuit; *Status & server info* → active engine, circuits, server info (last probe), native library; *Reset circuit* | – |
| *Speech to text* | Opens *Settings → Speech to text* (engines on/off and their order moved there) | at once |
| *Engine options* | Engine badge, Parakeet decoding (both apply at once); *Test session* | – |
| *Engines* | Opens *Settings → Engines* (your server's address and key moved there; an old link to the *Server* page lands there too) | – |
| *OpenRouter* | The OpenRouter page (§5c); the row says "Speech on/off · Cleanup on/off" (+ "no key", budget). A one-time migration notice sits on top of the hub until dismissed | at once |
| *Debug log & audio* | Debug log, Keep last dictation audio (apply at once); View / Share / Clear | – |
| *Build* | native library, *Reset to defaults* (asks first), *Lock* | – |

Changes apply at once; typed server fields are on *Settings → Engines › Murmur server*, which
saves valid edits on leaving and asks *Discard changes?* for invalid ones. Secrets never appear in the accessibility
tree (other accessibility services only see "set (hidden)").

## Unlocking Developer settings

Developer settings are hidden until you tap the version row (*Settings → About*) 7 times.

## 6. AI cleanup (optional)

Formatting always runs without it (D199): the phone already
handles spoken punctuation, "quote … unquote", "in parentheses", "dash", fillers, "scratch that",
numbers, lists and your *Style* (chats casual: no final period). A small local language
model can additionally polish each transcript: run-on sentences, leftover fillers, corrections.
It is **off by default** and never uses the network.

1. On the PC, download one GGUF file in a browser:

   | File | Size | Use |
   |---|---|---|
   | `qwen2.5-0.5b-instruct-q4_k_m.gguf` | ~490 MB | **Recommended.** Fast; fixes punctuation and casing, misses some backtracking |
   | `qwen2.5-1.5b-instruct-q4_k_m.gguf` | ~1.1 GB | Best quality, about 3× slower. Flagship phones with 8 GB+ RAM |

   From `https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF` (or `…1.5B…`), file
   *Files and versions* → the `q4_k_m` file.
2. Copy it to the phone's `Download/`.
3. *Settings → AI cleanup → AI cleanup model → Import model file…*. The import refuses non-GGUF files
   and checks free space; a 1 GB copy takes a minute.
4. *Settings → AI cleanup → Clean up with local AI* → on, pick the strength (both apply at once). The *Server & diagnostics* page's
   *AI model on this phone* row shows `qwen2.5-…gguf` once it has loaded (10–60 s; a little longer than in 0.2,
   because the model's instructions are prepared at load).

When the formatted text leaves nothing for the model to do, it is skipped: History and
Developer → *Active engine* show *AI not needed (already clean)*, a normal result. If cleanup
takes longer than 3 s, fails or answers with nothing, the formatted transcript is inserted
instead (History shows *AI too slow, formatted text used* / *AI result not used (llm_empty)*).
The AI's answer is otherwise used as it gave it (D59).

## 7. Use it

Menu ☰ → **Bubble** switch. Focus any text field and the bubble appears by the
keyboard:

- **tap** starts hands-free dictation; tap again to stop and insert;
- **hold** opens the mode wheel: slide to Command Mode, Translate or a plugin and let go to start
  listening in that mode (tap to stop); let go in the middle or outside to cancel. More than three
  plugins: your three most-used and *More* (rest on it for the next ones, let go on it for the list);
- drag the bubble to move it; drop it on the **zZ** target at the bottom to snooze it for
  10 minutes; **shake** the phone to bring it back (or tap the notification);
- after 5 s of no use it shrinks to a dot; a tap restores it;
- **Command Mode** is on the wheel while text is selected: hold, slide to ✎, let go, say what to do
  ("make it shorter", "translate to Spanish"); the selection is replaced by the rewrite, the rest of
  the text stays. It stops on a pause or ✓; ✕ cancels. Needs AI cleanup
  (the on-device model, or cloud text cleanup, OpenRouter or LiteLLM, with *Send text around the cursor* on). With
  *Settings → Bubble → Command mode → Always* it is always there and, without a selection, writes
  what you describe at the cursor. Refused in password / number / phone / URL fields, banking and
  excluded apps.

With *Settings → Bubble → Live preview* on (off by default), the line above the bubble shows
the live transcript while you speak. "Can't hear you" means 3 s of silence; "No speech detected"
means nothing was inserted. Menu ☰ → *History* lists dictations by day; tap one for the full text,
the raw transcript and per-stage timings. A dictation that never reached its field (you switched
fields, a protected field) says **Not inserted — tap to copy**: tap the row to copy it. Its detail
page says why (*You switched apps*, *Protected field*, *Couldn't paste*) and offers *Insert with
the bubble*: go back to the app, tap the field, then ✓ on the bubble. The badge names where it was
transcribed (*Phone*, *Murmur server*, *Cloud*) for dictations saved from 0.4.0 on.

### Dictate from a button (side key, Routines, Edge panel)

**Murmur › Dictate**, the shortcut on the Murmur icon (long-press it), starts a hands-free
dictation with no screen: the bubble shows it recording. Usually that is at once; the first press
after Murmur was stopped may wait a moment while the speech model loads. Use it again (or tap the bubble, or ✓) to stop. The text
goes where a bubble dictation goes: the focused field, or the tap-to-copy card when no field has
focus. On a locked phone it asks for the unlock first. If a permission is missing it says which,
as the *Run plugin* tile does. The app you were in stays in front (D195).

Dictate and Auto are published when Murmur runs: after a fresh install, open Murmur once before
mapping them. **Upgrading from 2.0.6 or older:** open Murmur once, then map the side key
(RegiStar), Routines or a home-screen shortcut to *Murmur › Dictate* or *Murmur › Auto* again;
the old ones stop working (D195).

There is no second icon (D175): pick the shortcut, or make Murmur the digital assistant (below).
**Upgrading:** a RegiStar or Routines "open app" mapping, or a home-screen icon, for the old
*Murmur: dictate* icon stops working. Map it again to *Murmur › Dictate* or *Murmur › Auto*, or
set Murmur as the digital assistant.

- **Good Lock → RegiStar → Side key → Press and hold → App shortcut** → *Murmur › Dictate*. (Or
  make Murmur the digital assistant and set the side button's Press and hold to it, below.)
- **Bixby Routines (Modes and Routines)**: a routine whose action is *Apps → App shortcut* (where
  offered) → *Murmur › Dictate*, or an intent action as below.
- **Home screen / Edge panel**: long-press the Murmur icon and drag *Dictate* out as its own
  shortcut, or add the Murmur icon and use its shortcut menu.
- **Automation apps** that send intents: activity intent, action `dev.murmur.action.DICTATE`,
  package `dev.murmur` (or component `dev.murmur/.ui.DictateAlias`).

**Murmur › Auto**, the icon's other shortcut, does the same but starts **Auto** (D170): what you
say goes to the plugin that fits, as with the digital assistant's long press (below). With fewer
than 2 plugins on, or no AI set up, it is a plain dictation. Same unlock and permission rules.

- **RegiStar / Routines / home screen**: as above, pick *Murmur › Auto*.
- **Automation apps**: the intent above plus the string extra `plugin_id` = `auto`. Any other
  `plugin_id` is ignored there (it dictates); to run a named plugin, use the automation intent of
  Menu › Plugins › *Allow automation apps* (D157).

### Read aloud or a plugin on selected text

Three ways in, for the apps that allow each (D160, D163, D183):

- **Selection menu → Murmur** (D163): select text, then *Murmur* in the menu (often under ⋮). Shown
  by apps that use Android's own selection menu (most text fields, Chrome, many apps). Apps with a
  menu of their own may leave it out.
- **Selection menu → Share → Murmur** (D183): works wherever the menu has *Share*, e.g. a chat
  app whose menu has only *Copy* and *Share*. The sheet lists *Read aloud* first, then every plugin that
  is on (D190; a Paste here plugin's answer replaces an editable selection, else shows in a card).
- **Hold the bubble** (D160): with text selected, the wheel offers *Read aloud* and the plugins.
  Needs accessibility to read the selection; some apps don't expose it ("Nothing to pick").

### Do not disturb through Tasker (D185)

Say "do not disturb until 3pm" or "silence my phone for 45 minutes": the **Do not disturb** plugin
turns the phone's Do Not Disturb on through Tasker and off again at that time. No root and no
wireless debugging; Tasker does the switching.

1. In Murmur: *Plugins › New plugin › Do not disturb*, then Save. It sends to Tasker with its own
   action, `dev.murmur.action.DND` (not the shared `PLUGIN_RESULT` of other Tasker plugins), and
   the extras `%until` (end time, `15:00`, or `2026-12-10T07:00` when not today), `%minutes`
   (whole minutes until then, rounded up) and `%mode` (`priority`, `alarms` or `silence`;
   `priority` when you don't say). The bubble says "Do not disturb until 15:00". A bare hour is
   the next one: "until 3" said at 11:20 is 15:00.
2. Give Tasker Do Not Disturb access: Android *Settings › Notifications › Do Not Disturb access*
   (Samsung: *Settings › Notifications › Advanced settings › Do not disturb permission*) › Tasker
   on. Tasker also asks for it the first time the task runs.
3. In Tasker, *Tasks › +*, name it `Murmur DND`. Tap the task's settings (cog) › *Collision
   Handling* › **Abort Existing Task**, so a new request replaces a waiting one. Add these actions:
   1. *Audio › Do Not Disturb*, Mode **Priority**, *If* `%mode` `~` `priority`.
   2. *Audio › Do Not Disturb*, Mode **Alarms**, *If* `%mode` `~` `alarms`.
   3. *Audio › Do Not Disturb*, Mode **None**, *If* `%mode` `~` `silence`.
   4. *Task › Wait*, Minutes `%minutes`.
   5. *Audio › Do Not Disturb*, Mode **Allow All**.
4. In Tasker, *Profiles › + › Event › System › Intent Received*, Action
   `dev.murmur.action.DND`, back, and pick the task `Murmur DND`.

The editor shows the same steps with *Copy setup*. Tasker must be allowed to run in the
background (battery: unrestricted) for the wait to finish; after a restart the wait is gone and Do
Not Disturb stays on until you turn it off.

### Play a song on Spotify through Tasker

Say "play Bohemian Rhapsody by Queen" or "put on some <song>" (any language; names stay as said):
the **Play a song** plugin asks Spotify to play the best match, with no tapping.

1. In Murmur: *Plugins › New plugin › Play a song*, then Save. It sends to Tasker with its own
   action, `dev.murmur.action.PLAY_SONG`, and the extras `%song`, `%artist` (empty when not said)
   and `%query` (the song and artist together). The bubble says "Playing “…”".
2. In Tasker, *Tasks › +*, name it `MurmurPlaySong`, and add *System › Send Intent*:
   - Action `android.media.action.MEDIA_PLAY_FROM_SEARCH`
   - Extra `query:%query`
   - Extra `android.intent.extra.focus:vnd.android.cursor.item/audio`
   - Extra `android.intent.extra.title:%song`
   - Package `com.spotify.music`, Target **Activity**
3. In Tasker, *Profiles › + › Event › System › Intent Received*, Action
   `dev.murmur.action.PLAY_SONG`, back, and pick the task `MurmurPlaySong`.

Caveats: Android blocks apps in the background from opening other apps unless they may *Display
over other apps*; give Tasker that permission (Android *Settings › Apps › Tasker*). Spotify must
be installed and logged in. With the screen off or locked, Spotify may open without playing;
unlock and say it again. The match is Spotify's own search, so an unclear title may play a cover;
saying the artist helps.

### Murmur as the digital assistant (side key, Auto)

Murmur can be the phone's digital assistant (D172). A long press on the side key (or the assist
gesture) then starts a hands-free dictation, and **Auto** sends what you said to the plugin that
fits. When Auto can't pick (fewer than 2 plugins on, or no AI set up), it is a normal dictation, as
*Murmur › Dictate* does. There is no assistant screen: the bubble shows the recording. A second long
press stops it. This replaces your current assistant.

**On the lock screen** (D176, D179) it works without the unlock, for everything: a dictation, or Auto and
the plugin it picks (Home Assistant included). A plugin's own shortcut works the same way, also when
an app such as RegiStar runs it from the side key. Murmur stays over the lock screen while it
records and while its card is up, so the bubble (with its ✓ to stop) and the result show there; with
no text field, the result card shows over the lock screen until you close it or the screen goes off.
To stop a recording: the side key's long press again, the bubble's ✓, or a short press on the
power key (the screen goes off and the dictation is kept, in History as usual). Copy works while
locked; pasting needs the unlock. Murmur's own screens (History,
Settings, Plugins) never show over the lock screen: a tap that opens one asks for the unlock first.
The Dictate and Auto shortcuts on the Murmur icon, the Quick Settings tile and the
`dev.murmur.action.DICTATE` intent still ask for the unlock first.

1. **Settings › Apps › Default apps › Digital assistant app** → *Device assistance app* → *Murmur*
   (or Murmur's Settings › Digital assistant › *Use Murmur as the digital assistant*, which opens
   that screen).
2. **Settings › Advanced features › Side button › Press and hold** → *Digital assistant*. Otherwise
   the long press opens the power menu (the power menu stays in the quick panel).
3. To switch back, pick your previous assistant on the same screen as step 1.

While Murmur is the assistant, Android also routes apps that ask the system for speech
recognition to Murmur; Murmur passes those requests on to the phone's own recognizer (Google's or
Samsung's), so they keep working.

## Screens

Every screen uses the app design (top bar, cards, light and dark):

| Screen | Contents |
|---|---|
| Shell | top bar with the menu ☰; bottom bar *Home* / *Dictionary* / *Style* / *Snippets*; drawer: words / wpm / day streak, *Engines* card (opens where routing is set), *Settings*, *Permissions* (badge "N to fix"), *Help*, *More* (Notes with the quick note pinned on top, Insights, History, Calls, a Bubble switch), version. Back closes the drawer first |
| Home | notices while dictation can't start (they open Permissions / Settings); a slim search field (filters all saved dictations, × clears); recent dictations as cards by day (text, time · app, route tag, *Copy*, ⋮ *Open details* / *Delete*) |
| Permissions | banner while a required permission is missing; *Setup* (5 permissions + *Keep it running*); footer: what leaves the phone, from Functions. The engine status moved to Server & diagnostics → *Engine* |
| Dictionary / Snippets tabs | search, cards (*heard → word*, *say → paste*), **+** to add, tap to edit, TalkBack action / long-press to delete; *Suggestions* card above the words while any wait; top-bar *Import or export* (JSON). Edit page: *Save* and *Delete* in the top bar (Save when changed + valid), Discard prompt, *Snippet* switch |
| Style tab | group pills (Personal / Work / Email / Other), the phone's apps in that group (**+** adds one), a card per style with its rule and an example; a tap saves it |
| History | *Keep dictations* (→ Settings · History), *Show the raw transcript*, search from 8 entries, cards grouped by day (text, time · app, route tag, result badge, *Copy*, ⋮ *Open details* / *Delete*); *Clear all* in the top bar. Detail: text, raw transcript, when / app / result / inserted / timings, *Copy*, *Delete dictation* |
| Insights | words / wpm / day streak with "N× your typing speed"; *Last 7 days* (words-per-day bars + total), *Totals* (Words dictated, Dictations, Average speed, Current / Longest streak, Time saved vs typing at 40 words/min), *Top apps* (bars by words, app names), *Reset stats* (asks first). Counts only, in `files/insights.json`; kept when History is cleared |
| Notes | **+** (*New note*), search (by content), notes as cards (first line, last changed · more text, *Pinned* badge) under *Pinned* and *Notes*; tap opens the note editor, ⋮ / long-press / TalkBack actions: *Pin* or *Unpin*, *Share*, *Delete* (asks). The *Quick note* (the old Scratchpad) is one of them, pinned by default |
| Note editor (Quick note, any note) | word count, *Copy all*, *Share*, *Clear* (asks), one big field; saves as you go; the only screen of ours with the bubble |
| Speech model / Parakeet model / AI cleanup model | *Status* (Active model, Size, Engine), *Import model file…* / *Import model folder…* with progress and errors under it, *Recommended* (tap = copy download link; without a server the speech pages have *Download* there instead), *Imported* (*Use*, *Delete* asks first) |
| Engines (Settings → Engines) | *This phone*, *Murmur server*, *AI server*, *OpenRouter* cards, each with its status badge and Test |
| OpenRouter (Settings → Engines → OpenRouter) | *Provider* (OpenRouter / LiteLLM) and *Set up in Engines →*, *Privacy*, *Speech-to-text* (opt-in + consent, Model, Language, Send dictionary words, *Test*), *Text cleanup* (opt-in + its own consent, Model, order, Provider choice, Time limit, Status), *What cleanup sends*, *Usage* (budget, Reset counters) |
| Model picker (Cloud → Model) | *In use*, list source + *Refresh*, search, filter chips, rows (name, id, price, context, badges), *Use custom model id…* |

## Device test checklist

**Developer settings (D17)**
- [ ] Over a retired `local` or `remote` install: dictionary/history kept. Developer settings
      visible in *Settings → Advanced*. Host validation (*Engines › Murmur server*): `http://x`, `10.0.0.1:7313`, `256.1.1.1`,
      `a_b.com` show inline errors, and Back asks *Discard changes?*.
- [ ] Server off: dictation works on the phone (Server & diagnostics `Loaded: client: …`); *Test
      session* (*Developer settings → Engine options*) says `OK: Client (on-device) · … EMPTY (no_speech)`.
- [ ] Server up (VPN): *Test connection* shows median RTT + server version;
      dictation → last engine `Server …`, optional badge `[S]` on the preview line; Server info
      shows "pipeline ✓".
- [ ] Airplane mode (or `systemctl stop murmur-server`): dictation still inserts, last
      engine `Client (on-device) · fallback: connect_failed`, no words lost; a second dictation
      within 5 s shows `circuit_open`; Circuit row "open until hh:mm:ss"; *Reset circuit* closes it.
- [ ] Wrong Murmur key: Test connection "auth_failed: Murmur key rejected"; dictation falls back
      to the client and the circuit stays open until the server settings change.
- [ ] Kill the server mid-dictation (long hands-free session): the text is complete
      (fallback `disconnected`, buffered audio replayed).
- [ ] Both engines off (*Settings → Speech to text*) → the red "Dictation disabled" banner (also on the hub's status card); tapping the bubble
      toasts "Dictation disabled — enable server or client in Developer settings".
- [ ] *Settings* hub: every row's grey line matches its page; toggling *Bubble → Live preview*
      changes the hub row on Back without *Save*; *Timing & limits* and *Excluded apps* save each
      change at once with a short "Saved" (minutes stop at 1 and 20); TalkBack reads
      each switch row as one switch and each choice as a radio button; dark mode follows the phone.
- [ ] Settings changes apply to the next dictation without reloading the model (Server & diagnostics
      keeps `Loaded:`; logcat `MurmurEngine` shows no reload) unless *Keep loaded while the server is used* changed.
- [ ] The Murmur key survives an app restart (Keystore); *Clear*, then Back, removes it. With TalkBack (or a
      UI dump) its field reads "set (hidden)", also after *Show*.
- [ ] Parakeet (6-8 GB phone): folder import, `Loaded: client: Parakeet …`, jfk-style
      dictation accuracy and latency; hotwords work (`TMPDIR` = cache dir); low-RAM phone falls back to whisper.
- [ ] core-p1: "comma"/"period" spoken → punctuation (always, no switch);
      "um uh" only → "Only filler words heard"; "… press enter" sends Enter once in a chat.
- [ ] Keyboard language (D58): the keyboard active when you stop decides. Start on English, switch to Hebrew,
      stop → Hebrew text (the bubble may say "Loading the Hebrew speech model…" first, then it inserts); the
      same keyboard throughout → no reload. With *Keep both languages loaded* there is never a load. Debug
      line: `start_language`, `stop_language`, `language`, `language_source`.

None of this can be checked on the build machine. Record the results in
`PROJECT_CONTEXT.md`.

Logcat tags: `MurmurA11y` (insertion step trail), `MurmurService`, `MurmurMic`, `MurmurEngine`.

**OpenRouter (D28)** — the APK and a real OpenRouter key; record model,
latency (stop → text) and the cost shown, in `docs/cloud-stt.md` / `PROJECT_CONTEXT.md`
- [ ] Upgrade over a 0.4.0 install that had a Groq provider active: the hub shows "Cloud speech-to-text now
      uses OpenRouter only. Groq was removed and its key deleted…"; cloud speech-to-text is off; *Dismiss* hides it.
- [ ] Fresh install: both opt-ins off, both privacy switches on. *Paste* + *Save key*: the field empties and
      `Stored key: ••••abcd`; *Check key* → "Key OK · … · credit left …"; a wrong key → "auth_failed: key rejected".
- [ ] *Settings → Functions → Speech to text* → *OpenRouter*: "Send your voice to OpenRouter?"; *Cancel* changes
      nothing; accept → the tile shows OpenRouter. Text cleanup stays as it was.
- [ ] *Test speech-to-text* → "OK · heard "And so, my fellow Americans…" · N ms · $…".
- [ ] Dictate 10 s in Notes: preview badge `[C]` even with *Engine badge* off; *Active engine* `cloud ·
      OpenRouter · openai/whisper-large-v3-turbo · $…`; Usage "Speech $… · Cleanup $0".
- [ ] *Functions → AI cleanup* → *OpenRouter*: its own dialog lists what is sent; turn *Send app name* on and
      reopen the dialog (off → on): it now names the app's name. Dictate a messy sentence ("um so like
      send it tomorrow comma ok"): History shows *AI cleaned*; the debug line has `llm_engine: cloud`,
      `llm_cost_usd`; Usage "Cleanup $…". A clean sentence logs `llm: llm_skipped_clean` and costs nothing.
- [ ] Model picker: list shows *Offline list (snapshot 2026-12-06)* until refreshed, then *Live list ·
      refreshed hh:mm*; *Chat audio* chip lists chat models with "may paraphrase" (picking one warns first);
      *Zero-retention only* off shows more; *Use custom model id…* rejects `Bad Id`, accepts
      `meta-llama/llama-3.1-8b-instruct:nitro`.
- [ ] Airplane mode, cloud speech first and on-device second: text from the phone model, toast "Cloud STT
      failed (no internet); used on-device"; cleanup falls back to the phone AI (or formatted text) within
      the time limit, no words lost.
- [ ] Pick a model without a zero-retention provider with ZDR on (custom id `openai/gpt-transcribe`): toast /
      status "no zero-retention provider serves this model".
- [ ] Monthly budget lower than this month's cost → "monthly budget reached"; *Reset counters* resumes.
- [ ] *Reset to defaults* (Developer) deletes the key (`no key`) and turns both uses off; usage survives.
- [ ] logcat (`MurmurEngine`, `MurmurService`, `MurmurDebug`) never shows the key (search for its last 8 characters).

**Native engine / packaging**
- [ ] The *Server & diagnostics* page's *Native engine* row shows `murmur-ffi <version>+<commit>` (e.g. `murmur-ffi 0.2.0+1a2b3c4`; D26), not "Unavailable". This is
      the first time `System.loadLibrary` runs on bionic: `libc++_shared.so` is resolved,
      and there is no `dlopen` error under `MurmurEngine`.
- [ ] Android 15 / 16 KB-page device (e.g. Pixel 8+ with the 16 KB developer option): the
      app installs and no "page size compatibility" dialog appears.
- [ ] Model import: progress under *Import model file…*, then *Active model* in the page's *Status* card. Note the model load time ("Loading
      model…" → "Loaded").
- [ ] Real ASR latency. Dictate about 10 s, then measure the time from stop to text
      appearing. Note the model, the phone and the SoC. On the host (x86, loaded) tiny.en
      takes about 5.5 s and base.en about 12–17 s for 11 s of audio; a modern phone should
      beat that.
- [ ] No `SIGILL`, i.e. the CPU supports dotprod/fp16 (see §1).
- [ ] A 60 s dictation transcribes completely, with no words missing in the middle, and
      the bubble waveform stays smooth. The shell doesn't surface the core's
      `dropped_samples` yet.

**AI cleanup** (`tools/build-native.sh --whisper --llm`; host-proven with Qwen2.5 0.5B/1.5B)
- [ ] The *Server & diagnostics* page's *AI model on this phone* row shows `qwen2.5-0.5b-instruct-q4_k_m.gguf`, not "Failed to
      load". This is the first `System.loadLibrary("murmur_llm")` plus the core's
      `dlopen("libmurmur_llm.so")` on bionic. Note the load time (switch on → line appears).
- [ ] Dictate "um so I think we should meet tomorrow at noon". History shows *AI cleaned*
      and its detail page (Technical details) `AI … ms`. Note the speech / AI ms, phone and SoC. Over 3 s → `llm_timeout` and the raw
      text (expected on slow phones; then try 0.5B or turn it off).
- [ ] Whisper and the LLM loaded together: no crash, no low-memory kill of the service
      while switching apps (both ggml copies coexist: `libmurmur_ffi.so` keeps whisper's, the
      plugin its own).
- [ ] No `SIGILL` in the LLM (same dotprod/fp16 arch flags as whisper).
- [ ] AI cleanup off → History shows *Transcript* and no `llm` time.
- [ ] AI cleanup off: "she said quote hello unquote" comes out with `"hello"` in quotation marks
  (formatting rules run without the model, D27).

**Style** (D27)
- [ ] *Settings* hub row *Style* reads `Chats casual · Email formal` on a fresh install.
- [ ] WhatsApp / Messages: "sounds good see you there" ends without a final period; Gmail: the same words keep it.
- [ ] *Style → Work messages → Formal* applies at once: the next Slack dictation keeps the period.
- [ ] *Style per app*: *Add app* → Keep → Personal; a Keep dictation now drops the final period. Recently dictated-into apps head the list; search finds an app by name; the group dropdown and remove apply at once.
- [ ] Developer debug log line shows `style` (`casual` in a chat app) and `llm` (`llm_skipped_clean` reads
  *AI not needed (already clean)* in the viewer).

**Robustness (P1)**
- [ ] Drag the Ready bubble: the zZ target appears at the bottom after ~¼ s and grows when
      the bubble is near; drop → toast "Snoozed for 10 min", bubble gone, notification
      "Dictation bubble snoozed". Tap the notification → it is back. Snooze again; shake twice → it is
      back with a click haptic. On the lock screen a shake does nothing.
- [ ] With no text field focused, shake → the bubble appears for 10 s, then hides.
- [ ] Ready bubble shrinks to a dot after 5 s; tap → full size and dictation starts.
- [ ] Battery step: the system "Allow app to always run in background?" dialog appears.
- [ ] OEM button opens the vendor's autostart / battery screen (record the phone model and
      which screen opened, or that it fell back to app info).
- [ ] Ghost check: with the service on, force-stop Murmur from App info, reopen it.
      Within ~15–60 s the Permissions page says "switched on but not responding" and the service
      notification shows the ghost text. Toggle off/on → "On".
- [ ] Reboot the phone: the bubble service comes back without opening the app (accessibility
      on), or a "Turn Murmur back on" notification appears (accessibility off).
- [ ] Update in place (reinstall with `-r`): the service restarts (MY_PACKAGE_REPLACED).
- [ ] *Bubble* switch off: the service stays stopped (the a11y watchdog and the boot receiver
      respect it); switching it on brings it back.

**Live preview / silence**
- [ ] Fresh install: *Live preview* is off and no transcript shows while speaking; turn it on.
- [ ] While speaking for 5+ s, the preview line fills with words (1.5 s cadence) and
      dims while processing; the final insert can differ from it.
- [ ] Note the extra CPU: with preview on, commit latency rises slightly (partial decode
      aborted). If it's bad on the phone, turn *Live preview* off.
- [ ] Mute the mic / cover it: after 3 s "Can't hear you. Check the microphone."; stop →
      "No speech detected. Nothing was inserted." and nothing is typed.

**Dictionary & history**
- [ ] *Dictionary* tab → **+**: "jason" → "JSON" (*Save* enables only once valid;
      a duplicate word shows its error under the field), dictate "jason file" → "JSON file". Edit it, delete it.
- [ ] *Snippets* tab → **+**: "my address" → multi-line text; say only "my address" → the text.
- [ ] Learn from my edits (real engine; the mock engine suggests nothing): dictate "mer mur" into
      Notes, change it to "Murmur" within 45 s and leave it → toast "Dictionary suggestion: Murmur"; the *Dictionary* tab's *Suggestions* card lists it. *Add* puts it in the dictionary; a second suggestion
      *Dismiss*ed and the same edit repeated is not suggested again. Switch the field or app mid-watch:
      nothing more is read (debug log `learn_edit end=focus_changed`). *Settings → Learn from my edits*
      off → no `learn_edit` event after a dictation. Never in a password field (no bubble there anyway).
- [ ] Quick note (long-press the app icon → *Note*; the Scratchpad before Notes): the keyboard
      opens and the bubble shows; dictate twice → each text appears **once** (`MurmurA11y` log `insert
      SUCCESS_TEXT_FOUND`, no `node_tier` step); swipe the app away from Recents and reopen → the text is
      still there. *Copy all* pastes elsewhere; *Share* opens the share sheet; *Clear* asks, then empties
      it (still empty after reopening). In *Settings* fields the bubble stays hidden. With *Learn from my
      edits* on, correcting a dictated word here behaves as in other apps (a suggestion, nothing else).
- [ ] Notes (*Menu ☰ → Notes*): on a phone that used the Scratchpad, its text is there as the
      pinned *Quick note*. *New note*, dictate with the bubble, back → the note is listed by its first
      line with the time; make three, swipe the app away from Recents, reopen → all three are there.
      The bubble shows in every note editor but not on the list (search box included). Search finds a
      word from the middle of a note. ⋮ → *Pin* moves it to *Pinned*; *Share* opens the share sheet;
      *Delete* asks, then the note is gone (still gone after reopening). Back out of an untouched *New
      note* → no empty note listed. Long-press the app icon → *New note*: a fresh note opens with the
      keyboard up (dictation starts on a bubble tap, not by itself).
- [ ] Insights (*Menu ☰ → Insights*): on an install that already has History, the first open
      shows those dictations counted (words, top apps by name, bars on their days). Dictate a 10-word
      sentence in Notes and come back: *Words dictated* +10, *Dictations* +1, today's bar grows, *Current
      streak* ≥ 1 day; *Time saved* says "Compared with typing at 40 words/min". *History → Clear all*,
      then reopen Insights: numbers unchanged. *Settings → Keep history → Never*, dictate: Insights still
      counts it. *Reset stats* asks first; *Reset* → all zero (and History is not re-added after an
      app restart). Next day without dictating: *Current streak* keeps yesterday's run.
- [ ] Back up & restore (*Settings → Back up & restore*): *Export all data* opens the system file
      picker with `murmur-backup-<date>.json`; save it to Downloads or Drive. Open the file: no
      `token`, `key_sealed` or `sk-or-` text in it. Uninstall the app (or *Clear storage*), reinstall,
      *Restore from a backup* → pick the file → the dialog lists notes, dictations, dictionary words,
      snippets, Insights days and settings; *Replace* → toast, Settings reopens with the old values.
      Notes (with pins), History, Dictionary, Insights and the Cloud / server choices are back;
      the OpenRouter key and Murmur key are empty (enter them again) and models need re-importing.
      Picking a dictionary export or a photo → "not a Murmur backup", nothing changed.
- [ ] Command Mode (needs AI cleanup: local model, or OpenRouter cleanup with *Send text around the
      cursor* on). In Notes type "Hi team. The meeting that we planned for tomorrow has been moved to
      Friday afternoon. Thanks!", select the middle sentence, hold the bubble: the wheel offers **✎** (not
      without a selection). Slide to ✎, let go, say "make it shorter": the line above the bubble reads
      *Command: make it shorter*, then *Command: rewriting…*; only the selected sentence changes, "Hi
      team." and "Thanks!" stay, the cursor sits after the new text (`MurmurA11y` log `command replace
      ok=true`). History: a *Command* row; its page shows *Instruction*, *Original selection*, *Result*;
      Insights unchanged. Gmail / WhatsApp / Chrome text box: same (a field without `ACTION_SET_TEXT`
      goes through the keyboard connection). Select text in a password field, a PIN field, a banking app:
      no ✎ there (no bubble) — and via *Always*, picking ✎ says "Command Mode is off in password,
      sensitive and banking fields", nothing recorded. Turn AI cleanup off (and OpenRouter cleanup off):
      pick ✎, speak → error tone, "Command Mode needs AI: …", the text is unchanged. With only OpenRouter
      cleanup and *Send text around the cursor* off → "Command Mode would send the selection to
      OpenRouter: …", unchanged. Change the selected text with the keyboard while it is rewriting →
      error tone, text unchanged, bubble offers ✓ / ⧉ for the answer. *Command mode → Always*, no
      selection, "write a two-line thank-you note" → written at the cursor. *Off* → no ✎ on the wheel ever.
- [ ] History: rows grouped under *Today*; search finds the row; *Show the raw transcript* shows the
      pre-cleanup text; a row's detail page has *Copy* and *Delete dictation* (asks first).
- [ ] Switch fields while a dictation is processing: its History row says *Not inserted — tap to copy*;
      tapping it copies the text (toast "Copied"). Its detail page says *You switched apps*; *Insert with
      the bubble* → open another app's field → ✓ on the bubble types it there. The notification's copy
      and History's copy give the same text (a list keeps its line breaks).
- [ ] TalkBack: Permissions page rows read as one item each ("Microphone, Granted…"); *Keep it running*
      announces expanded / collapsed; Dictionary rows offer *Delete* in the actions menu.

**Shell** (mock engine: *Settings → Server & diagnostics → Mock engine*, then the real engine)
- [ ] Tap dictation into Notes, WhatsApp, the Chrome URL bar and a notification reply.
- [ ] Mode wheel (D154): hold the bubble docked right, then left, high and low on the screen and just
      above the keyboard: the half circle opens away from the edge, every slice fully on screen. Slide
      over the slices: each grows, shows its name, and the phone ticks. Release on Translate / a plugin:
      listening starts in that mode, a tap stops it. With 6 plugins: the 3 most-used + *More*; rest on
      *More* → the next plugins + *Back*; release on *More* → the list; pick one there. TalkBack on: the
      bubble's actions menu lists *Command Mode*, *Translate*, *Run …*, *More modes*; each works with no
      drag; double-tap-and-hold opens the list.
- [ ] In a password field the bubble is hidden and nothing is inserted.
- [ ] The bubble is hidden in a banking app.
- [ ] Insertion fallbacks: commitText vs ACTION_SET_TEXT vs clipboard. `MurmurA11y` prints
      which step was taken.
- [ ] The FGS microphone promotion works on Android 14+, and dictation keeps going with the
      screen locked or the app in the background.
- [ ] Session cap: warning about 61 s before the cap (default 5 min), then auto-stop and
      insert.
- [ ] Check MIC-source audio quality. `MicRecorder` uses MIC; VOICE_RECOGNITION is untried
      and needs a code change.
- [ ] Airplane mode on and off makes no difference. The app has no network permission, and
      nothing in Settings mentions accounts or sync.
