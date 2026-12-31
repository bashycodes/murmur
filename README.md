<p align="center"><img src="docs/brand/murmur-mark.svg" width="112" alt="Murmur logo: five purple bars forming an M"></p>

# Murmur

Murmur is a privacy-first push-to-talk dictation app that runs on your device
or your own server. It transcribes your speech with whisper.cpp or
Parakeet-TDT, cleans up the text with deterministic post-processing and an
optional AI model, and pastes the result into the focused field. Cloud speech
and cloud cleanup are opt-in. The Windows app is built with Tauri 2 and the
Android app with Kotlin; both share one Rust core.

## Layout

```
crates/      Rust workspace: murmur-core (session engine, ASR/LLM seams, VAD,
             post-processing), murmur-ffi (C ABI + JNI), murmur-cli (dev harness),
             murmur-llm (llama.cpp cleanup plugin), murmur-asr-sherpa (Parakeet)
apps/        murmur-windows (Tauri 2 shell), murmur-android (Kotlin shell)
docs/        decisions, core and hybrid architecture, model benchmarks
tools/       fetch-models.sh, build-android-parakeet.sh, checks/, replay/
```

## Build and test

* Core: `cargo test --workspace`.
  Full (all engines):
  `BINDGEN_EXTRA_CLANG_ARGS="-I/usr/lib/gcc/x86_64-linux-gnu/13/include" SHERPA_ONNX_LIB_DIR=<sherpa-onnx lib dir> cargo test --workspace --all-features`
  and `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
* Windows shell: `cd apps/murmur-windows && cargo test`, plus the MSVC clippy
  cross-check described in its README.
* Android shell:
  `cd apps/murmur-android && ANDROID_HOME=~/Android/Sdk ./gradlew testDebugUnitTest assembleDebug`
  (JDK 21). Install guide: `apps/murmur-android/INSTALL.md`.

Tests that need real models skip when `models/` is missing.

## Models

Models are not in git (`models/`, `*.bin` and `*.gguf` are ignored). Download
them explicitly:

```
tools/fetch-models.sh                 # whisper ggml-tiny.en.bin (default)
tools/fetch-models.sh --llm 0.5b      # Qwen2.5-Instruct Q4_K_M GGUF for LLM cleanup
tools/fetch-models.sh --parakeet      # Parakeet-TDT-0.6B-v2 int8 (sherpa-onnx)
```

The apps download a model only when you ask for it. With a server set it
comes from that server's model library; on Windows you can pick Hugging Face
instead.

## Your own server

`murmur-server` does the dictation for your PCs and phones over your LAN or
VPN. With Docker, from this repo and a models folder (one folder per model
with its `model.toml`, e.g. a bundle's unzipped `library/`):

```sh
docker build -t murmur-server -f deploy/docker/Dockerfile .
docker volume create murmur_data
docker run -d --name murmur-server --restart unless-stopped -p 0.0.0.0:7313:7313 \
  -v /path/to/models:/models:ro -v murmur_data:/data murmur-server
docker exec murmur-server cat /data/admin.token     # the admin key
```

Then connect each app to this machine's address (`hostname -I`), port 7313, with the key.
Windows: Settings → Engines → Murmur server. Android: Settings → Speech to text → Murmur server. Guide: [`docs/server-setup.md`](docs/server-setup.md)
(without Docker: [`docs/server-advanced.md`](docs/server-advanced.md)).

## Other apps

On Windows, other apps on the PC can use Murmur for speech to text through
an OpenAI-compatible endpoint on `127.0.0.1` (off by default; Settings ›
Apps). Guide: [`docs/local-api.md`](docs/local-api.md).

## No internet

Murmur runs on a network with no internet at all: one `murmur-server`
does the dictation, serves the models and hands out one key per device.
Owner guide: [`docs/air-gapped.md`](docs/air-gapped.md).

## Privacy

* Audio and text stay on your devices and on a server you run yourself. They
  go to an online service only if you connect one and choose it for a job
  (OpenRouter, or an AI server that isn't yours), or if you add a plugin that
  sends what you say to a web address or another app. The app asks before
  anything goes to OpenRouter. No telemetry, no Murmur account.
* The Android app may use the internet, for the user's own server, an opt-in
  cloud provider, plugins the user adds that send to a web address and, on a
  phone without a server, the models the user taps to download (from
  huggingface.co). It may see whether it is on mobile data, to
  ask before a download uses it. A build gate enforces that no other network
  permission sneaks in.
* The optional hybrid mode (`docs/hybrid-architecture.md`) streams to a
  `murmur-server` that the user hosts on their own machine. The server stores no
  audio or text.
* The Windows *Insights* tab (words dictated, speaking speed, streaks,
  estimated time saved, top apps) is computed on the PC from a local
  per-day count file (`%APPDATA%\Murmur\insights.json`, no text). It is
  never sent anywhere and survives deleting History.
