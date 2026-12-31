# Installing Murmur on an Android phone

Murmur for Android is one APK (D123; application id `dev.murmur`). It dictates with the speech
model on the phone, with your own `murmur-server` (your LAN or a VPN), or, opt-in, with a cloud
provider. It uses the internet only for the server address you
enter, a cloud provider you turn on yourself, a plugin you add that sends to a web address and,
without a server, the models you tap to download (from huggingface.co). A plugin can also hand your
text to another app, such as Tasker or your email app. *Settings → Privacy & backup* lists what
leaves the phone. It can also see whether the phone is on mobile data, to ask before
an app update or a model uses it.

Older releases also had `local` (no network) and `remote` (server only) APKs; they are retired.
Installing this APK over either one is an in-place update that keeps settings, dictionary and
history.

No internet at all (a home network with only your own server): see `docs/air-gapped.md`.
The app then downloads its models from the server's library (*Get a model*, §2), and an admin key
manages the other devices' keys (*Users & keys* on the Murmur server's page, §5b).

Requirements: Android 13 or newer (minSdk 33), an arm64 phone, and about 200 MB free with
a small speech model (30–190 MB) or 1 GB with the one the app recommends for English on a phone with
4 GB of memory or more (661 MB). Optional AI cleanup needs another 0.5–1.1 GB of storage
and roughly as much free RAM. Android 15 phones with 16 KB pages are supported: every
`.so` is 16 KB aligned (checked by `tools/check_native_so.sh`).

## Live test on phone (VPN, ~10 minutes)

The fastest end-to-end test of the whole system: phone → your `murmur-server` over a VPN, then the
phone's own model.

**Which APK.** `dist/murmur-debug.apk` (or `murmur-android-<version>-debug.apk` from a release):
it dictates with your server or with a model on the phone, and the mock engine works without any
model.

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
unknown apps" for Files), or use the platform-tools install command over USB. Open Murmur. Setup
asks for the microphone, the bubble and Accessibility one page at a time (§4); *Finish setup* on
Home opens what is still missing. *Settings → About Murmur → Copy report* must say
`Library: murmur-ffi <version>+<commit>` (e.g. `murmur-ffi 0.2.0+1a2b3c4`; D26).

**3. Point it at the server.** *Settings → Speech to text → Murmur server*: its page opens. Enter the
PC's `100.x.y.z` (or its VPN DNS name) as *Server address* and the *Murmur key*, then tap *Connect*. The port is
7313 unless you type another one (`100.x.y.z:7400`). Once it answered, both are saved and Speech to
text runs there. Plain `ws://` works to any address. To dictate on the phone instead, get a model
(§2) and pick *This phone*.

**4. Smoke checklist (10 minutes).** Note the phone model, Android version and pass/fail per line.
- [ ] Notes app, **tap** the bubble, say a sentence, tap again: the text is inserted. Its page
      (Home, the arrow beside it) says under *Details* that the Murmur server made it.
- [ ] With *Settings → Bubble → Stop when I go quiet* on at 1.5 s (off by default on a fresh install
      since D104), stop talking instead: after about 1.5 s the dictation ends by itself.
- [ ] Long dictation (30 s+, with pauses): the text appears well under a second after you stop; the
      debug line shows `segments` ≥ 2 and `pre_asr_ms` > 0.
- [ ] **Hold** the bubble: nothing records; the half circle of modes opens (D154). Let go in the
      middle or outside it: cancelled, nothing recorded.
- [ ] Start a long dictation, stop `murmur-server` (Ctrl+C) mid-sentence: the dictation fails with
      "Speech to text is set to the Murmur server, which can't be reached." and is kept on Home (D171).
      Tap the bubble: *Try again*, *Use this phone* (with a speech model on the phone) and *Open Murmur
      server settings*.
- [ ] Start the server again and tap the failed dictation on Home: its text appears.
- [ ] Start dictating in Notes, tap the bubble to stop, and switch to another app's text field before
      the text appears: nothing is inserted there; a toast says you switched fields and the bubble
      shows ✓ (tap a text field, then ✓ puts the text in), copy and ✕ (S12). In a banking app or a
      password field the bubble is hidden.
- [ ] Force a paste failure (e.g. dictate, then close the keyboard and leave the app): the toast
      says the text is on the clipboard **for 1 minute**; after a minute the clipboard holds your
      previous clip again, or is empty (S16; note the result, Android may refuse background
      clipboard access).
- [ ] Tap ✕ while "Transcribing…": nothing is inserted, no dictation is added to Home.
- [ ] *Speech to text* on *This phone*, airplane mode on: dictation works.
- [ ] logcat (`MurmurService`, `MurmurEngine`, `MurmurA11y`): no `blocking native call on the main
      thread`, no crash; the Murmur key never appears.

Record the results (and the stop → text latency for server vs phone) in `PROJECT_CONTEXT.md`.

### Debug log (what you said and how long it took)

*Settings → About Murmur → Debug log* (it contains your text; off by default). While it is on, every
dictation writes **one JSON line** to logcat tag **`MurmurDebug`** and to the app-private file
`files/debug/dictations.jsonl` (newest 500 entries). Engine load failures, model import
failures, failed server / cloud probes and accessibility health changes are logged there too.
Nothing is uploaded: the file leaves the phone only when you tap *Share*.

Read it on the PC (USB or wireless debugging, platform tools): `logcat -s MurmurDebug:I` (run it
through the platform tools' shell). On the phone: *View* lists the entries newest first;
*Share* sends the `.jsonl` to an app you choose; *Clear* empties it. Turning the
toggle off asks whether to clear the file.

One line per dictation; the fields are the same in the Windows app:

| Field | Meaning |
|---|---|
| `ts` | dictation start, UTC (`2026-10-23T10:15:02.123Z`) |
| `mode` | `tap` (hands-free); `hold` only in rows from before the mode wheel (D154) and debug WAV runs |
| `route` / `fallback` | `local` / `remote` / `cloud`; why the first route was not used (`connect_failed`, `disconnected`, `circuit_open`, …) or why the start failed (`server_unavailable`, …) |
| `engine` | Android: what produced the text: `whisper` / `parakeet` (phone), `server`, `cloud`, `mock`; `null` when no engine ran |
| `model` | Android: the whisper file or Parakeet folder name, the server's ASR model from the last good answer (`null` before one), or the cloud model |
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
| `audio` | Android: file name of the kept WAV in `files/debug/audio/` (*Debug audio*), else `null` |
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

**Debug audio** (*Settings → About Murmur*; debug builds, or while it is on; off by default): saves
what the microphone heard for the last 30 dictations as 16 kHz mono WAV files in the app's
private storage, `files/debug/audio/<ts with - for :>.wav` (e.g. `2026-10-23T10-15-02.123Z.wav`
for `"ts":"2026-10-23T10:15:02.123Z"`), linked from the line's `audio` field. Never for password
fields, banking or excluded apps, nor for cancelled dictations; files older than 72 hours are
deleted; *Clear* below it deletes them all. Nothing is uploaded. To replay one on the PC: copy it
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
focused field, Home, and a debug log line with `"source":"wav"`. Without `fast` the audio plays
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
The words on screen and ✕ behave as before.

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

If you skip `build-native.sh`, the APK still installs, but the report of *Settings → About Murmur*
(*Copy report*) says `Library: unavailable`. Only the mock engine (*Settings → Advanced*, debug builds)
works in that build. Without the LLM plugin (`--no-llm`) dictation works, and About Murmur says of
AI cleanup on this phone "The AI model didn't load". If the report says **native library mismatch**,
the APK was packaged with a `libmurmur_ffi.so` that lacks the phone engine or the server route:
rebuild it with `tools/build-native.sh`.

The whisper code is compiled for `armv8.2-a+dotprod+fp16`, which covers any big core from
2018 on (Cortex-A75 and later, all recent Snapdragon, Tensor, Exynos and Dimensity chips).
If the app crashes with `SIGILL` the first time it transcribes, your phone has only older
cores, such as a Cortex-A53-only budget SoC. Rebuild for it:
`MURMUR_ARM_ARCH=armv8-a tools/build-native.sh`.

## 2. Get a speech model

**On the phone** (D238): install the app first (step 3). *Use this phone* in setup downloads the model
that fits the phone and its language. Later: *Settings → Speech to text*, the gear beside *This
phone*, *Get a model* (*Get another model* once there is one). The page lists what the phone can run,
speech and AI cleanup, each with its languages and size; the recommended one is first. Tap *Get*. It
asks first on mobile data, and says so when the model would replace the one in use. A stopped download
goes on where it was, also after the app was closed. Once it is there, it is the model this phone uses.
Without a Murmur server the models come from huggingface.co. With one, the list is that server's, and nothing
comes from the internet, also when the server doesn't answer. Skip the rest of this step and step 5.

**On the PC**, to import a file by hand:

Models are whisper.cpp **ggml** files (`ggml-*.bin`). They are not `.pt` or `.onnx` files. Download
one in a browser from the whisper.cpp model repository on Hugging Face,
`https://huggingface.co/ggerganov/whisper.cpp/tree/main`:

| File | Size | Use |
|---|---|---|
| `ggml-base.en-q5_1.bin` | ~57 MB | **Recommended** of these. English only, good accuracy |
| `ggml-tiny.en-q5_1.bin` | ~31 MB | English only, fastest. Try this first on slow phones |
| `ggml-base-q5_1.bin` | ~57 MB | Many languages. The app calls it "Whisper base, smaller" |
| `ggml-tiny.en.bin` / `ggml-base.en.bin` | 75 / 142 MB | Unquantised. The host tests use these, so they are the proven builds |

*Settings → Language* is *Automatic* unless you pick a language. Whisper finds the language of a
short clip only roughly, so pick yours if the text comes out in another one.

Copy the file to the phone's `Download/` folder, over USB file transfer or any way you like.

## 3. Install the APK

Do one of these:

- **USB with platform-tools.** Turn on Developer options → USB debugging, then run the
  platform-tools `install` command on `app-debug.apk` (add `-r` to update in place).
- **No PC tools.** Copy `app-debug.apk` to the phone and open it in Files. Allow
  "Install unknown apps" for Files when Android asks.

Coming from a retired `local` or `remote` APK: install this one over it (same signature).
Settings, dictionary and dictations survive.

**Later versions** can come from your Murmur server, if its admin offers them
(`docs/server-setup.md` "Offer app updates"). Home then says "Update available" with the version
and what it adds; tap *Update*. The first time, Android opens the page where you turn on *Allow
from this source* for Murmur. Go back, and Android asks before it installs. Say yes, then open
Murmur again.

**Another signing key.** When Home says that this Murmur has another signing key, it was built
somewhere else than the release, and no release installs over it, by hand either. To change over:

1. *Settings → Privacy & backup → Back up*, and save the file outside Murmur's own folders, e.g. in
   Downloads.
2. Uninstall Murmur, and install the release's APK.
3. *Restore a backup* on the first page of setup, or *Restore* in the same place later. Your saved keys
   and the models aren't in the backup: enter and get those again.

Updating keeps your data. Uninstalling deletes the imported model, the dictionary and the
history.

## 4. Grant permissions (in order)

Open **Murmur**. A fresh install opens a short setup that asks for these one page at a time (D239,
D264). After *Skip*, *Later* or an update, *Finish setup* on Home opens the pages of what is still
missing.

1. **Microphone**: *Allow the microphone*, then *While using the app*.
2. **Display over other apps**: *Open settings* and switch Murmur on. The bubble needs it.
3. **Accessibility service**: *Open settings* → *Murmur* → on.
   - If you installed from Files or a browser (step 3, second option), Android 13+ greys
     the switch out as a **restricted setting**. Fix it in *Settings → Apps → Murmur →
     ⋮ (top right) → Allow restricted settings*, then try again. That line is there only after you
     tapped the greyed switch once. Android 15+ does the same to *Display over other apps*. USB
     installs aren't restricted.
4. **Battery**: Android asks after *Done* on the last page; say *Allow*. Without it Android may stop
   Murmur and the bubble disappears. Later: *Settings → Bubble* says so, with *Fix*.
5. **Notifications** (optional): Android asks after the microphone. They show the status, the warning
   before a dictation gets too long, and when Accessibility needs fixing. Later: *Settings → Bubble*.
6. **Keep Murmur running** (Xiaomi, Samsung, Huawei/Honor, OPPO/realme/OnePlus, vivo): *Settings →
   About Murmur → Keep Murmur running* has the steps for your phone (Autostart, Never sleeping apps,
   App launch…).

**All files access** is not part of setup: *Send to Samsung* on a call transcript (Samsung phones) opens
its screen on the first tap, and nothing else needs it (D245).

If Accessibility stops answering, the phone killed it without turning the switch off. *Finish setup*
then says **Murmur stopped responding**: tap *Open settings*, turn Murmur off and on again, then redo
steps 4 and 6. The bubble shows a red **!** in that state; tapping it opens the same page.

## 5. Import a model by hand

*Settings → Speech to text*, the gear beside *This phone*, *Get a model* (or *Get another model*), and at the
end of that list *Import a file*. Choose *A file* and pick `Download/ggml-base.en-q5_1.bin`, or the model you
copied. The app copies it into its private storage and uses it; the original in `Download/` can be
deleted afterwards.

*Models on this phone* lists what is there: tap one to use it, the bin deletes it (it asks first, and
names what stops without it). *Settings → About Murmur → Copy report* says which one is loaded
(`Speech engine: loaded: …`).

### Parakeet (optional)

English-only, more accurate engine (D12), 661 MB. *Get a model* offers it on phones with enough
memory. By hand: on the PC, get the folder `sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8`
(`tools/fetch-models.sh --parakeet`: `encoder.int8.onnx`, `decoder.int8.onnx`, `joiner.int8.onnx`,
`tokens.txt`), copy the whole folder to the phone, and pick it with *Import a file → A folder*. If
Parakeet fails to load, the app uses the whisper model. On the phone Parakeet uses your dictionary's
words as hints (beam search) once there is one, and decodes greedily while there is none (D68).

### Hebrew model (optional)

Hebrew dictation on whisper has 51–67 % word errors; a Hebrew model brings that to ~27 %
(`docs/proposals/hebrew-stt.md`). *Get a model* offers it to who has a Hebrew
keyboard or picked Hebrew as the language, with the language-detection file that
Automatic needs. By hand: on the PC, download the four files from the pinned revision
(`docs/findings/2026-10-30-hebrew-model-pins.md`):

- **zipformer-he** (default, 69 MiB): `ivrit-ai/zipformer2-66m-streaming-he`, folder `sherpa-onnx/`:
  `encoder.int8.onnx`, `decoder.int8.onnx`, `joiner.int8.onnx`, `tokens.txt`.
- **parakeet-v3-he** (alternative, 642 MiB, ~1 GB RAM): `krut42/voice-parakeet-he-int8`, the same four names.

Put them in one folder (or zip them; any folder depth inside the zip works), copy it to the phone
(over Wi-Fi rather than a metered connection), then *Import a file → A folder* (or *A file* for the
zip). The app checks each file's size and SHA-256 against the pins; anything else is refused with the
file that differs.

Set *Settings → Language* to *Hebrew*, or leave it on *Automatic*. The phone keeps **one** speech model
in memory: switching between Hebrew and another language loads the other model (a few seconds). With
two models there, *Settings → Advanced → Keep both languages loaded* avoids that. If the Hebrew model
fails to load, whisper is used and the debug log says "Hebrew model failed: …".

## 5b. Murmur server

Given a server address and a key by an organization? **Set up with my organization** (in setup, or on
the Murmur server's page) does all of this and gets the speech model (D225). It asks first when the
server or its AI server is on the internet without encryption (D234): *Cancel* leaves the app as it
was. By hand:

1. On the server box: run `murmur-server` (see `docs/protocol.md` / `crates/murmur-server`), bound
   to its VPN `100.x` address or the LAN; `murmur-server keys add <name>` prints the key to
   paste into the app as the Murmur key.
2. Phone: join the same VPN (or be on the same LAN). No extra permission is needed.
3. *Settings → Speech to text → Murmur server* opens its page: *Server address* (`100.x.y.z` or the VPN DNS
   name; port 7313 unless you type another), *Murmur key*, *Connect*. Both are saved once the server
   answered. If it didn't, *Save anyway* keeps them, but the job stays where it was. Later
   the button says *Check connection*, until you change something. Changes you never sent with *Connect*
   are saved when you leave the page, if they are valid.
4. AI cleanup and Read aloud each have their own page under *Settings* and can run there too. After
   AI cleanup moved, *Move them too* takes Translate along.
5. Under *More* on the server's page: the speech and AI model in use, the certificate pin (a server
   with its own certificate), and the time limits, in seconds. The one to connect is **2.5** by default (D24);
   on a slow path the app raises it by itself, up to 10 s.
6. With an admin key the page has *Users & keys*, to add and revoke other people's keys.
7. **The server being down never loses a dictation** (D24, D171): the audio is recorded and kept. The
   dictation stops with "Speech to text is set to the Murmur server, which can't be reached." and waits on
   Home for another try. Nothing else takes over by itself: *Use this phone* on Home or on the bubble
   moves Speech to text to the phone.

## 5c. OpenRouter and your own AI server (opt-in)

Two more places a job can run on. Both are off until you connect them and pick them for a job. No extra
permission: they use `INTERNET`.

- **OpenRouter** (openrouter.ai, D28) is an online service: speech to text (your audio), AI cleanup,
  Translate, and Commands & plugins (text, not your voice).
- **AI server** is LiteLLM or any OpenAI-compatible server you run (vLLM, Ollama, …; D52): AI cleanup,
  Translate, Commands & plugins, and Read aloud if it has a model that speaks.

**OpenRouter**

1. *Settings → Speech to text* (or *AI cleanup*) → *OpenRouter* opens its page. Paste a key from
   openrouter.ai/keys and tap *Connect*. It is stored encrypted with the phone's key store, and shown
   only by its last four characters.
2. Before the first job moves there, a dialog says what that job sends. Each job asks by itself; after a
   restored backup, one OK covers every job that ran there.
3. The page shows what this month cost, your *Monthly budget* (OpenRouter pauses once it is reached;
   empty = no limit), the *Speech model* and the *AI model*. *Only providers that keep nothing* is on by
   default; turning it off asks first.
4. The model list has a search, which also takes a model id that isn't listed. The filter icon narrows
   it (transcription, fast, free, keeps nothing).
5. *More* has *Provider choice* and *Send dictionary words*.

**AI server**: *Address*, *Key* if it needs one, *Connect*, then its *Model*, from the server's own list.

If AI cleanup takes too long, the formatted text is typed without it. The limit is *Settings →
Advanced → Give up on AI cleanup after*.

## Where things are

Four tabs: *Home*, *Dictionary*, *Plugins*, *Settings*. Every change in Settings applies at once; an
address or a key is checked with *Connect* first.

| Settings row | What is there |
|---|---|
| Speech to text | *Runs on*: This phone, Murmur server, OpenRouter. Tap one to use it; the gear beside it opens its settings and models. A row for Hebrew speech when that runs somewhere else |
| AI cleanup | *Runs on* (also Off and AI server), model, strength, *Translate into*; Translate and Commands & plugins, which can run elsewhere |
| Read aloud | *Runs on*, speed, a voice for each language you use |
| Language | Automatic or one language, with a search. Offers the speech model a language needs |
| Style | One row for each group of apps, and the apps you moved to another group |
| Bubble | Show it, hide it for 15 minutes, its size, words as you speak, stop when you go quiet, *Hold the bubble*, *Start with the side button*, *Hidden in apps* |
| Call recordings | Transcripts of recorded calls, *Transcribe new calls* |
| Theme | System (like the phone), light or dark |
| Privacy & backup | What leaves this phone, each line opening the page where you change it; how long dictations and recordings are kept; back up, restore, delete |
| Advanced | Longest dictation, the time limit for AI cleanup, how the resting bubble looks, shaking, what stays loaded |
| About Murmur | Version, whether everything works, *Copy report*, Insights, *Keep Murmur running* (some phones), help, debug log, *Reset servers and keys* |

## 6. AI cleanup (optional)

Formatting always runs without it (D199): the phone already
handles spoken punctuation, "quote … unquote", "in parentheses", "dash", fillers, "scratch that",
numbers, lists and your *Style* (chats casual: no final period). A small local language
model can additionally polish each transcript: run-on sentences, leftover fillers, corrections.
It is **off by default**, and on this phone it never uses the network.

*Get a model* (§2) has them under *AI cleanup*, the recommended one for your phone first; then choose
*Settings → AI cleanup → This phone*. By hand:

1. On the PC, download one GGUF file in a browser:

   | File | Size | Use |
   |---|---|---|
   | `qwen2.5-0.5b-instruct-q4_k_m.gguf` | ~490 MB | Fast; fixes punctuation and casing, misses some corrections |
   | `qwen2.5-1.5b-instruct-q4_k_m.gguf` | ~1.1 GB | Best quality, about 3× slower. Flagship phones with 8 GB+ RAM |

   From `https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF` (or `…1.5B…`), file
   *Files and versions* → the `q4_k_m` file.
2. Copy it to the phone's `Download/`.
3. *Import a file* (§5), *A file*, and pick it. Then *Settings → AI cleanup → This phone*. The app
   checks the file and the free space; a 1 GB copy takes a minute.
4. Pick the *Strength*. Loading the model takes 10–60 s the first time.

When the formatted text leaves nothing for the model to do, it is skipped. If cleanup takes longer than
3 s, fails or answers with nothing, the formatted text is typed instead. A dictation's page (Home, the
arrow beside it) says which under *Details*. The AI's answer is otherwise used as it gave it (D59).

## 7. Use it

The bubble is on the screen's edge (*Settings → Bubble → Show the bubble*; off also frees the speech
model's memory):

- **tap** starts a dictation; tap again to stop and type. ✕ throws it away;
- **hold** opens a half circle: slide to Command Mode, Translate or a plugin and let go to start
  listening in that mode (tap to stop); let go in the middle or outside to cancel. What it shows and in
  which order: *Settings → Bubble → Hold the bubble*. What doesn't fit is behind *More*;
- **drag** it to move it, or onto **Hide 15 min** at the bottom to hide it for 15 minutes. **Shake** the
  phone or tap *Show now* to bring it back sooner. *Never in <app>* hides it in that app for good;
- after 5 s of no use it shrinks; a tap starts a dictation as always;
- after a **failure** a tap lists what helps: try again, use this phone, or open the settings;
- **Command Mode** (hold, slide to ✎): with text selected, say what to do with it ("make it shorter",
  "translate to Spanish") and the selection is replaced; without a selection it writes what you
  describe at the cursor. It stops on a tap, or on a pause with *Settings → Bubble → Stop when
  I go quiet* on; ✕ cancels. It needs AI for *Commands & plugins*
  (*Settings → AI cleanup*). Refused in password / number / phone / URL fields, banking and hidden apps.

With *Settings → Bubble → Show words as I speak* on (off by default), the line above the bubble shows
the words while you speak. "Can't hear you" means 3 s of silence; "No speech detected" means nothing was
typed.

**Home** lists every dictation, newest first, with a search. Tap one to copy it. One that never reached
its field says *Not typed in. Tap to copy.* One that failed says why; tap it to try again. The arrow
opens its page: *Edit* the text, use an earlier version again, see what was heard and how long it took.

### Dictate from a button (side key, Routines, Edge panel)

**Murmur › Dictate**, the shortcut on the Murmur icon (long-press it), starts a hands-free
dictation with no screen: the bubble shows it recording. Usually that is at once; the first press
after Murmur was stopped may wait a moment while the speech model loads. Use it again (or tap the bubble) to stop. The text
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
  *Plugins → ⋮ → Automation apps* (D157).

### Read aloud or a plugin on selected text

Three ways in, for the apps that allow each (D160, D163, D183):

- **Selection menu → Murmur** (D163): select text, then *Murmur* in the menu (often under ⋮). Shown
  by apps that use Android's own selection menu (most text fields, Chrome, many apps). Apps with a
  menu of their own may leave it out.
- **Selection menu → Share → Murmur** (D183): works wherever the menu has *Share*, e.g. a chat
  app whose menu has only *Copy* and *Share*. The sheet lists *Read aloud* first, then every plugin that
  is on (D190; a Paste here plugin's answer replaces an editable selection, else shows in a card).
  It works with the bubble off too: a plugin then waits a moment for the speech engine, and *Cancel* during
  that wait sends nothing (D265).
- **Hold the bubble** (D160): with text selected, the wheel offers *Read aloud* and the plugins.
  Needs accessibility to read the selection; some apps don't expose it ("Nothing to pick").

### Do not disturb through Tasker (D185)

Say "do not disturb until 3pm" or "silence my phone for 45 minutes": the **Do not disturb** plugin
turns the phone's Do Not Disturb on through Tasker and off again at that time. No root and no
wireless debugging; Tasker does the switching.

1. In Murmur: *Plugins › + › Do not disturb* (listed once Tasker is installed), then Save. It sends to Tasker with its own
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

1. In Murmur: *Plugins › + › Play a song* (listed once Tasker is installed), then Save. It sends to Tasker with its own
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
records and while its card is up, so the bubble and the result show there; with
no text field, the result card shows over the lock screen until you close it or the screen goes off.
To stop a recording: the side key's long press again, a tap on the bubble, or a short press on the
power key (the screen goes off and the dictation is kept on Home as usual). Copy works while
locked; pasting needs the unlock. Murmur's own screens (Home,
Settings, Plugins) never show over the lock screen: a tap that opens one asks for the unlock first.
The Dictate and Auto shortcuts on the Murmur icon, the Quick Settings tile and the
`dev.murmur.action.DICTATE` intent still ask for the unlock first.

1. **Settings › Apps › Default apps › Digital assistant app** → *Device assistance app* → *Murmur*
   (or Murmur's *Settings › Bubble › Start with the side button*, which opens that screen).
2. **Settings › Advanced features › Side button › Press and hold** → *Digital assistant*. Otherwise
   the long press opens the power menu (the power menu stays in the quick panel).
3. To switch back, pick your previous assistant on the same screen as step 1.

While Murmur is the assistant, Android also routes apps that ask the system for speech
recognition to Murmur; Murmur passes those requests on to the phone's own recognizer (Google's or
Samsung's), so they keep working.

## Device test checklist

None of this can be checked on the build machine. Record the results in `PROJECT_CONTEXT.md`.
Logcat tags: `MurmurA11y` (insertion step trail), `MurmurService`, `MurmurMic`, `MurmurEngine`.

**Install and setup**
- [ ] Over a retired `local` or `remote` install: dictionary and dictations are kept.
- [ ] Fresh install: the five pages; *Use this phone* downloads while you go on; *Later* leads to Home,
      where *Finish setup* opens only what is missing. The battery question comes after *Done*.
- [ ] *Keep Murmur running* (*Settings → About Murmur*) opens the vendor's autostart / battery screen
      (record the phone model and which screen opened, or that it fell back to app info).
- [ ] Ghost check: with the service on, force-stop Murmur from App info, reopen it. Within ~15–60 s
      *Finish setup* says *Murmur stopped responding*. Toggle Accessibility off/on → it is gone.
- [ ] Reboot the phone: the bubble comes back without opening the app (accessibility on), or a "Turn
      Murmur back on" notification appears (accessibility off).
- [ ] *Settings → Bubble → Show the bubble* off, then reboot: the bubble stays off.
- [ ] Update in place (reinstall with `-r`): the service restarts (MY_PACKAGE_REPLACED).

**Places**
- [ ] Murmur server: an address like `http://x/y`, `256.1.1.1` or `a_b.com` shows an error under the field,
      and Back asks *Discard changes?*. *Connect* with a wrong key says so and saves nothing; Back then asks
      *Not connected. Save anyway?*. A valid address typed without *Connect* is saved on Back.
- [ ] Server up (VPN): *Connect* works, the page says so, and *Speech to text* runs there. Server off:
      Settings says *Can't reach it* on the row, and a dictation fails with the reason and is kept.
- [ ] Kill the server mid-dictation (long session): the recording is complete and *Try again* gives the
      whole text.
- [ ] The Murmur key survives an app restart. A UI dump of its field never shows it.
- [ ] Changing a setting applies to the next dictation without loading the model again (logcat
      `MurmurEngine`).

**OpenRouter (D28)**, with a real key; record model, latency (stop → text) and cost in
`docs/cloud-stt.md` / `PROJECT_CONTEXT.md`
- [ ] A wrong key: *Connect* says it was refused and nothing is saved. The right one: connected.
- [ ] *Speech to text → OpenRouter*: "Send your voice to OpenRouter?"; *Cancel* changes nothing; accept →
      it runs there. AI cleanup stays as it was and asks by itself.
- [ ] Dictate 10 s: the text comes, and the page's cost of this month goes up.
- [ ] Model list: search finds a model; an id that isn't listed is offered; a chat model for speech warns
      that it may paraphrase.
- [ ] A model without a provider that keeps nothing, with that switch on: the dictation says so.
- [ ] Monthly budget lower than this month's cost: the page and the next dictation say it is reached.
- [ ] *Reset servers and keys* (*About Murmur*) deletes the key.
- [ ] logcat (`MurmurEngine`, `MurmurService`, `MurmurDebug`) never shows the key (search for its last 8
      characters).

**Native engine / packaging**
- [ ] *Copy report* says `Library: murmur-ffi <version>+<commit>`, not "unavailable", and there is no
      `dlopen` error under `MurmurEngine`.
- [ ] Android 15 / 16 KB-page device (e.g. Pixel 8+ with the 16 KB developer option): the
      app installs and no "page size compatibility" dialog appears.
- [ ] Get a model, and import one by hand: progress shows, then the model is in use.
- [ ] Real latency. Dictate about 10 s, then measure the time from stop to text. Note the model, the
      phone and the SoC.
- [ ] Parakeet (6–8 GB phone): accuracy and latency; a phone with little memory falls back to whisper.
- [ ] No `SIGILL`, i.e. the CPU supports dotprod/fp16 (see §1).
- [ ] A 60 s dictation transcribes completely, with no words missing in the middle.

**AI cleanup**
- [ ] A model on this phone loads (note the time). Dictate "um so I think we should meet tomorrow at
      noon": the dictation's page shows *What was heard* and the cleaned text.
- [ ] Whisper and the AI model loaded together: no crash, no low-memory kill while switching apps.
- [ ] AI cleanup off: "she said quote hello unquote" comes out with `"hello"` in quotation marks (D27).

**Style (D27)**
- [ ] WhatsApp / Messages: "sounds good see you there" ends without a final period; Gmail: the same words
      keep it. *Settings → Style → Work → Formal*: the next Slack dictation keeps the period.
- [ ] An app moved to another group follows that group's style at the next dictation.

**Bubble**
- [ ] Tap dictation into Notes, WhatsApp, the Chrome URL bar and a notification reply.
- [ ] Drag the resting bubble in an app without a text field: *Hide 15 min* appears at the bottom and
      grows when the bubble is near; drop → "Hidden for 15 minutes", and a notification with *Show now*.
      Shake → it is back. On the lock screen a shake does nothing.
- [ ] With the bubble shown only in text fields and none focused, shake → it appears for 10 s.
- [ ] Hold the bubble docked right, then left, high and low on the screen and just above the keyboard: the
      half circle opens away from the edge, every slice fully on screen. Let go on Translate / a plugin:
      listening starts in that mode, a tap stops it. TalkBack on: the bubble's actions menu lists the same,
      each works with no drag.
- [ ] Six or more plugins on: *More* is on the half circle; stay on it for the next ones, on *Back* for the
      first ones, or let go on *More* for a list of all.
- [ ] In a password field and a banking app the bubble is hidden and nothing is inserted.
- [ ] Insertion fallbacks: commitText vs ACTION_SET_TEXT vs clipboard. `MurmurA11y` prints which step was
      taken.
- [ ] Dictation keeps going with the screen locked or the app in the background (Android 14+).
- [ ] Longest dictation: a warning about 61 s before the end (default 5 min), then it stops and types.
- [ ] *Show words as I speak* on: words appear while you speak and the final text can differ.
- [ ] Mute the mic / cover it: after 3 s "Can't hear you. Check the microphone."; stop → "No speech
      detected", nothing is typed.
- [ ] Keyboard language (D58), only where *Keyboard language* is set: the keyboard active when you stop
      decides. Start on English, switch to Hebrew, stop → Hebrew text.
- [ ] Command Mode: select the middle one of three sentences, hold the bubble, slide to ✎, say "make it
      shorter": only that sentence changes. Without a selection, "write a two-line thank-you note" writes at
      the cursor. Change the selection while it rewrites → error, text unchanged.
- [ ] Command Mode in Chrome's address bar: "Command Mode is off in password, sensitive and banking fields".

**Dictionary, dictations, notes**
- [ ] *Dictionary* → **+**: "jason" → "JSON", dictate "jason file" → "JSON file". Edit it, delete it.
- [ ] A snippet: "my address" → several lines, *Insert exactly as written* on (the switch shows once
      *When I say* is filled); say only "my address" → the
      text.
- [ ] Learn from my edits (real engine): dictate "mer mur" into Notes, change it to "Murmur" within 45 s and
      leave it → it is under *Suggested* in Dictionary. ✓ adds it. One you dismissed is not suggested again.
      Switched off (*Dictionary*) → no `learn_edit` event after a dictation.
- [ ] Switch fields while a dictation is processing: on Home it says *Not typed in. Tap to copy.*; tapping
      it copies the text, and its page says why.
- [ ] Quick note (long-press the app icon → *Note*): the keyboard opens and the bubble shows; dictate twice
      → each text appears **once**; swipe the app away from Recents and reopen → the text is still there.
- [ ] Notes (the icon on Home): make three, swipe the app away, reopen → all there. Search finds a word from
      the middle of a note. ⋮ → *Pin* moves one under *Pinned*, at the top. *Delete* asks, then the note is gone. Back out of an untouched new note → no empty
      note listed.
- [ ] Insights: a 10-word dictation counts +10 words; *Delete all dictations* leaves the numbers; its own
      reset asks first.
- [ ] *Privacy & backup → Back up*: no `token`, `key_sealed` or `sk-or-` in the file. Reinstall, *Restore* →
      notes, dictations, dictionary, Insights and settings are back; keys and models are not. A photo or a
      dictionary export as the file → refused, nothing changed.
