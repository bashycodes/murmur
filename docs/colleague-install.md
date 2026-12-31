# Murmur {{VERSION}}: install notes

Murmur is a dictation app: you press a shortcut, speak, and the text
is typed into whatever app you are in. Speech is turned into text on your
own PC or phone, or on a small server you run yourself. What you say goes
to the internet only if you connect an online service and choose it for a job,
or add a plugin that sends to a web address.

This bundle: version {{VERSION}}, build `{{COMMIT}}`, variant `{{VARIANT}}`.

## What is in the bundle

| File | What it is |
|---|---|
| `windows/{{WIN_EXE}}` | Windows 10/11 installer (64-bit). Works on its own and with a server. |
| `android/{{APK}}` | Android app (Android 13 or newer). Works on its own and with a server. |
<!-- image -->
| `docker/{{IMAGE_TAR}}` | The `murmur-server` Docker image, ready for `docker load` (see [The server](#the-server-optional-for-a-team)). |
<!-- /image -->
| `docker/{{SOURCE_TGZ}}` | The server's source code, to build the Docker image yourself. |
| `server/` | `murmur-server` for Linux x86_64 without Docker: the program, its libraries, a config and a systemd service. With Docker you do not need it. |
| `{{MODELS_ZIP}}` | The speech models (English, many languages, Hebrew, language detection, speaker labels in meetings). |
| `{{CLEANUP_ZIP}}` | The AI cleanup model (fixes punctuation, fillers, "scratch that"). Optional. |
<!-- gemma -->
| `{{GEMMA_ZIP}}` | Gemma 3 12B, the larger AI cleanup model for a server with an NVIDIA GPU of more than 10 GB, under Google's Gemma Terms of Use (see [With a GPU](#with-a-gpu-a-larger-cleanup-model)). Optional. |
<!-- /gemma -->
| `SHA256SUMS.txt` | Fingerprints of the files in this folder; each models zip has its own inside. Check with `sha256sum -c SHA256SUMS.txt`. |

You do not need everything. One person on one PC needs only the Windows
installer and two or three models. A team shares one server and installs
the apps.

## Windows

1. Run `{{WIN_EXE}}`. For a silent install (no questions, e.g. from a
   script or software deployment): `{{WIN_EXE}} /S`.
2. Windows SmartScreen may warn that the publisher is unknown (the
   installer is not code-signed): *More info* → *Run anyway*.

   **Were you given a server address?** In setup, click **Set up with my
   organization**, type the address and the Murmur key you
   were given, and press **Connect**. It sets everything up and gets the
   speech model; the next step is not needed. If the model comes from a
   folder, Murmur shows its name before opening it. Already set up? The same
   is under Settings → Engines → Murmur server → *Organization*, and later
   **Reset to organization defaults**; both ask first.
3. The app starts in the tray and opens setup. At *Add a speech model*,
   press **Use model files on this PC…** and choose the unzipped
   `library/` folder (see [Models](#models)). Setup lists the English
   speech model, the Hebrew speech model and the language auto-detect
   model it found, with each one's size; press **Use these**. Each file is
   copied and checked against a fingerprint built into the app, and with
   all three the language becomes *Detect automatically*. A model that
   isn't in the folder can be downloaded there or skipped. Models are
   recognised by their files, so renamed folders, or all the files in one
   folder, work too; files the app doesn't know are listed, not ignored.
   After setup the same checklist is in Settings → Functions →
   Speech to text → Advanced → **Import from folder…**, and **Import from
   file…** next to a model imports just that one.
4. Hold **Right Alt** (the default push-to-talk key; change it in
   Settings → Shortcuts), speak, let go.

Windows 10 PCs without WebView2 download it during install; Windows 11
always has it.

Updates install over the old version and keep your settings, history and
models. To start fresh, uninstall and tick *Delete the application data*:
that removes `%APPDATA%\Murmur` (settings, history, notes, downloaded
models). Left unticked, everything stays for the next install.

### Meetings (Notetaker)

This build records and transcribes meetings in any call app (it records
your microphone and what the PC plays): Meetings page → *Start meeting
recording*. To tell the other people on a call apart (*Speaker 1*,
*Speaker 2*, …), import the speaker model: Settings → Functions →
Speech to text → Advanced → *Speaker labels* → **Import from file…** → the
`nemotron-3-diarization-q8_0` folder in `library/`. It runs on this PC after
the call; up to 8 voices. Without it, and in meetings transcribed before
you got it, the transcript only says "Me" and "Others". Recording a call may
need the other participants' consent where you are; ask them.

## Android

1. Copy `{{APK}}` to the phone and open it in Files. Allow *Install
   unknown apps* for Files when Android asks.
2. Open Murmur. **Were you given a server address?** On the first page of
   the setup, tap **Set up with my organization**, type the address and the
   Murmur key you were given, and press **Connect**, then **Download** for
   the speech model. Step 4 is not needed. Later it is on the Murmur
   server's page (Settings → Speech to text → Murmur server). No address?
   **Use this phone** downloads a model; to import one of the files below
   instead, tap *Later* there.
3. The setup then asks for one permission at a time: microphone, display
   over other apps (the bubble), accessibility service. Android itself asks
   about notifications and battery; say *Allow* to both. If a switch is greyed out ("restricted
   setting"): tap it once, go back to Murmur, tap **Open App info**, then
   ⋮ → *Allow restricted settings*, and turn it on. What you skipped is
   behind **Finish setup** on Home.
4. Import a speech model: Settings → **Speech to text**, the gear beside
   *This phone*, **Get a model**, and at the end of the list
   **Import a file**: *A folder* (Parakeet, Hebrew) or *A file* (whisper),
   from the unzipped models. With a server set (below) that list has the
   server's models instead: tap *Get*.

Updates: every Murmur APK is signed with the same key, so a newer APK
installs over this one and keeps your settings, dictionary and models.
Uninstalling deletes them.

## Models

Unzip `{{MODELS_ZIP}}` (and `{{CLEANUP_ZIP}}` if you want AI cleanup).
Both unpack into one `library/` folder with one subfolder per model; each
folder's name is the model's id, and its `model.toml` labels it for the
server.

| You want | Model folder | Size |
|---|---|---|
| English on a PC or the server | `parakeet-tdt-0.6b-v2-int8` | 661 MB |
| English on a phone | `parakeet-unified-en-0.6b-int8` (or `whisper-base-en-q5_1`, 60 MB, on older phones) | 663 MB |
| Other languages | `whisper-base-q5_1` (light) or `whisper-small-q5_1` (more accurate) | 60 / 190 MB |
| Hebrew | `zipformer-he-int8`, plus `whisper-tiny-lid` to detect Hebrew automatically | 72 + 32 MB |
| Hebrew, PC or server with a graphics card | `ivrit-whisper-large-v3-turbo-q5_0` (most accurate Hebrew) | 574 MB |
<!-- gpumodels -->
| Any language, PC or server with a graphics card | `whisper-large-v3-turbo-q5_0` (stock Whisper turbo, most accurate multilingual) | 574 MB |
<!-- /gpumodels -->
<!-- nogpumodels -->
| Any language, PC or server with a graphics card | `whisper-large-v3-turbo-q5_0` (stock Whisper turbo, most accurate multilingual): **not in this bundle**, see [With an NVIDIA graphics card](#with-an-nvidia-graphics-card) | 574 MB |
<!-- /nogpumodels -->
| AI cleanup | `qwen2.5-1.5b-instruct-q4_k_m` (from the cleanup zip) | 1117 MB |
| Speaker labels in meetings (Windows) | `nemotron-3-diarization-q8_0` | 107 MB |

The other folders are alternatives (smaller, faster or English-only
whisper models, a second Hebrew model). Each zip's `SHA256SUMS.txt` lists
its files with their fingerprints: `sha256sum -c SHA256SUMS.txt` in the
unzipped folder checks them.

## The server (optional, for a team)

One Linux machine (x86_64; 4 cores and 8 GB RAM are plenty) does the
dictation for everyone and hands the models to the apps. It only listens
on your network; it connects nowhere.

### With Docker (recommended)

First get the `murmur-server` image, from this folder:

<!-- image -->
```sh
docker load -i docker/{{IMAGE_TAR}}
```

Or build it yourself from the source next to it (10-15 minutes; needs
internet for the build):

<!-- /image -->
<!-- noimage -->
This bundle has no prebuilt image: build it from the source in `docker/`
(10-15 minutes; needs internet for the build):

<!-- /noimage -->
```sh
tar -xzf docker/{{SOURCE_TGZ}}
docker build -t murmur-server -f murmur-server-source-{{VERSION}}/deploy/docker/Dockerfile murmur-server-source-{{VERSION}}
```

Then unzip the models and start it:

```sh
unzip -q /path/to/{{MODELS_ZIP}} 'library/*' -d ~/murmur-models
unzip -q /path/to/{{CLEANUP_ZIP}} 'library/*' -d ~/murmur-models   # optional: AI cleanup
docker volume create murmur_data
docker run -d --name murmur-server --restart unless-stopped -p 0.0.0.0:7313:7313 \
  -v ~/murmur-models/library:/models:ro -v murmur_data:/data murmur-server
docker exec murmur-server cat /data/admin.token
```

The server uses the bundle's `library/` folder as it is: it picks
Parakeet, Hebrew, language detection and (with the cleanup zip) AI cleanup
from it, and offers every model in it to the apps. The last command shows
the admin key (treat it like a password); about a minute later
`docker logs murmur-server` says `ready`. On the Murmur server's page of
each app (below): this machine's address (`hostname -I` shows it), port 7313, the
key. Keys, one per person or device (shown once):

```sh
docker exec murmur-server murmur-server keys add alice-laptop --admin   # admin keys can manage keys from the apps
docker exec murmur-server murmur-server keys add alice-phone
docker exec murmur-server murmur-server keys list
docker exec murmur-server murmur-server keys revoke alice-phone
```

#### With an NVIDIA graphics card

The server can run Whisper on the graphics card: build the CUDA image
instead (needs internet and the NVIDIA container toolkit on the machine;
20-40 minutes):

```sh
docker build -t murmur-server:cuda --target cuda \
  -f murmur-server-source-{{VERSION}}/deploy/docker/Dockerfile murmur-server-source-{{VERSION}}
```

<!-- gpumodels -->
Then start it as above with `--gpus all` and `murmur-server:cuda`, and
pick one or both turbo models (both are in the models zip):
<!-- /gpumodels -->
<!-- nogpumodels -->
The models zip has ivrit.ai's Hebrew turbo but not stock Whisper turbo
(`whisper-large-v3-turbo-q5_0`), which is only worth it on a graphics card.
To use it, download it into the library first (574 MB; skip this if you
keep Parakeet for English):

```sh
d=~/murmur-models/library/whisper-large-v3-turbo-q5_0; mkdir -p $d
curl -L -o $d/ggml-large-v3-turbo-q5_0.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin
echo "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2  $d/ggml-large-v3-turbo-q5_0.bin" | sha256sum -c
printf 'kind = "stt"\ntitle = "Whisper large-v3 turbo"\nengine = "whisper"\ncatalogue_id = "whisper-large-v3-turbo-q5_0"\n' > $d/model.toml
```

Then start it as above with `--gpus all` and `murmur-server:cuda`, and
pick one or both turbo models (without the download, leave out the
`MURMUR_STT` line: when it names a folder that is not there, the container
stops with an error):
<!-- /nogpumodels -->

```sh
docker run -d --name murmur-server --restart unless-stopped --gpus all -p 0.0.0.0:7313:7313 \
  -e MURMUR_HEBREW=ivrit-whisper-large-v3-turbo-q5_0 \
  -e MURMUR_STT=whisper-large-v3-turbo-q5_0 \
  -v ~/murmur-models/library:/models:ro -v murmur_data:/data murmur-server:cuda
```

* `MURMUR_HEBREW=ivrit-whisper-large-v3-turbo-q5_0`: Hebrew on ivrit.ai's
  Whisper turbo (the most accurate Hebrew model) instead of the zipformer.
* `MURMUR_STT=whisper-large-v3-turbo-q5_0`: stock Whisper turbo as the
  speech model for English and every other language, instead of Parakeet.
  Leave this line out to keep Parakeet for English (fast on any machine);
  keep it in if you dictate in several languages.

`docker logs murmur-server` says where each Whisper model runs
(`whisper runs on the GPU (CUDA: ...)`). Without a usable graphics card it
says why and runs on the processor, which works but takes about 13 s per
dictation with turbo: then drop both lines. More: `docs/container.md` §7.

Ports published by Docker bypass `ufw`, and the server lets in anyone with
a key, from any address. On a machine with a public address, publish on its
LAN address only
(`-p 192.168.1.20:7313:7313`). More: `docs/server-setup.md` and
`docs/container.md` in the source archive.

### With a GPU: a larger cleanup model

If the server has an NVIDIA GPU with more than 10 GB of memory, use
**Gemma 3 12B** for AI cleanup. It is the most careful model for Hebrew,
and close to the default in English (`docs/model-benchmarks.md`, "GPU
cleanup model"). On a CPU it is far too slow, at about 6 s per dictation.

These steps are for NVIDIA GPUs with CUDA only. AMD and other GPUs (Vulkan)
are not covered yet. The host needs the NVIDIA driver and the NVIDIA
container toolkit.

<!-- gemma -->
1. **Unzip Gemma.** Gemma is Google's model, under Google's
   [Gemma Terms of Use](https://ai.google.dev/gemma/terms) and its
   [Prohibited Use Policy](https://ai.google.dev/gemma/prohibited_use_policy).
   Using it means you accept them, so read them first. Both texts are in
   the zip's `MODEL-LICENSES.txt`, and `GEMMA-NOTICE.txt` says what they ask.
   If you hand Gemma on, give the notice and the Terms with it. The model is
   7.3 GB; `SHA256SUMS.txt` in the zip checks it:

   ```sh
   unzip -q /path/to/{{GEMMA_ZIP}} -d ~/murmur-models
   (cd ~/murmur-models && sha256sum -c SHA256SUMS.txt)
   ```
<!-- /gemma -->
<!-- nogemma -->
1. **Download Gemma.** Downloading it means you accept Google's
   [Gemma Terms of Use](https://ai.google.dev/gemma/terms) and its
   [Prohibited Use Policy](https://ai.google.dev/gemma/prohibited_use_policy),
   so read them first. The model is 7.3 GB, pinned to one Hugging Face
   commit and checked by its SHA-256:

   ```sh
   d=~/murmur-models/library/gemma-3-12b-it-q4_k_m; mkdir -p $d
   curl -L -o $d/google_gemma-3-12b-it-Q4_K_M.gguf \
     https://huggingface.co/bartowski/google_gemma-3-12b-it-GGUF/resolve/648e3a36a77c8a9f12d86e741f9dcb9089c769c4/google_gemma-3-12b-it-Q4_K_M.gguf
   echo "fc57f67efa46d711c346e587cbef7d049e95f3df8db2eb2271153343ef0acc7b  $d/google_gemma-3-12b-it-Q4_K_M.gguf" | sha256sum -c
   printf 'kind = "llm"\ntitle = "Gemma 3 12B (cleanup)"\nengine = "gguf"\ncatalogue_id = "gemma-3-12b-it-q4_k_m"\n' > $d/model.toml
   ```
<!-- /nogemma -->

2. **Build the CUDA image** from the source. Set `CUDAARCHS` to your GPU's
   compute capability, for example 86 for an RTX 30xx.

   ```sh
   docker build --target cuda --build-arg CUDAARCHS="86" -t murmur-server:cuda \
     -f murmur-server-source-{{VERSION}}/deploy/docker/Dockerfile murmur-server-source-{{VERSION}}
   ```

3. **Replace the running server.** Remove the existing container first.
   The keys stay safe in the `murmur_data` volume.

   ```sh
   docker rm -f murmur-server
   docker run -d --name murmur-server --restart unless-stopped --gpus all -p 0.0.0.0:7313:7313 \
     -e MURMUR_LLM=gemma-3-12b-it-q4_k_m \
     -v ~/murmur-models/library:/models:ro -v murmur_data:/data murmur-server:cuda
   ```

The first start loads the model, which takes a few minutes. Then
`docker logs murmur-server` names `AI cleanup gemma-3-12b-it-q4_k_m`.

If you have saved your own `/data/config.toml`, the server ignores
`MURMUR_LLM`. In that case, set the model in the file instead
(`llm_path = "/models/gemma-3-12b-it-q4_k_m/google_gemma-3-12b-it-Q4_K_M.gguf"`)
and run `docker restart murmur-server`.

The apps list Gemma from your server as a custom model, because they have
no pin for it, and they never fetch it from Hugging Face. If a teammate
downloads it from your server, you are the one handing it on, so the
Gemma terms apply to that copy too.

Choose by GPU memory. The memory each model needs was measured on one GPU
(an Intel iGPU, Vulkan, `docs/findings/2026-11-14-gpu-cleanup-bench.md`).
A CUDA card may need a little more for its runtime; that was not measured.

* More than 10 GB: Gemma 3 12B, as above. It needs 9.8 GB.
* 6–10 GB: use `MURMUR_LLM=llama-3.2-3b-instruct-q4_k_m`. It needs
  2.9 GB and is in the cleanup zip of a bundle made with `--llm all`.
  Gemma does not fit on 8–10 GB: the server would run part of it on the
  CPU, and how fast that is has not been measured. Llama 3.2 3B is good in
  English. In Hebrew and in long spoken numbers (codes, booking references)
  it sometimes changes the meaning, so a team that dictates mostly in
  Hebrew should try it before switching.
* Less than 6 GB, or no GPU: keep the default. (Llama 3.2 3B itself needs
  only 2.9 GB, but a 4 GB card with a desktop on it has not been tried.)

### Without Docker

For a server without Docker ({{GLIBC}} or newer, e.g. Ubuntu 24.04):
{{SERVER_NOTE}}

Install (as root, from the bundle's `server/` folder):

```sh
sudo mkdir -p /opt/murmur-server /etc/murmur-server /var/lib/murmur-server/library
sudo cp -r bin lib /opt/murmur-server/
sudo install -m 0755 murmur-server.sh /usr/local/bin/murmur-server
sudo install -m 0644 config.toml /etc/murmur-server/config.toml
sudo install -m 0644 murmur-server.service /etc/systemd/system/murmur-server.service
sudo unzip -q <path>/{{MODELS_ZIP}} 'library/*' -d /var/lib/murmur-server/
sudo unzip -q <path>/{{CLEANUP_ZIP}} 'library/*' -d /var/lib/murmur-server/   # optional: AI cleanup
sudo murmur-server gen-token --out /etc/murmur-server/token
```

The token in `/etc/murmur-server/token` is the server's first admin key,
named `owner` in `murmur-server keys list`. Keep it for yourself; give
everyone else their own key.

Then edit `/etc/murmur-server/config.toml`:

* `bind`: add the server's LAN or VPN address, e.g.
  `bind = ["127.0.0.1:7313", "10.1.2.3:7313"]`. Anyone who reaches the port
  and has a key can use the server, from any address; never expose the port
  to the internet.
* Without the cleanup zip, delete the `llm_path` line.

Check and start it:

```sh
sudo murmur-server check-config --config /etc/murmur-server/config.toml
sudo systemctl daemon-reload && sudo systemctl enable --now murmur-server
sudo journalctl -u murmur-server -f      # wait for the "ready" line
sudo murmur-server library list          # the models the apps can download
```

Keys: the same `keys` commands as above, as `sudo murmur-server keys …`.
Allow TCP port 7313 from your LAN/VPN in the server's firewall.

## Connect the apps to the server

Windows: Settings → **Engines** → *Murmur server*. Android: Settings →
**Speech to text** → *Murmur server*. Enter the server's address (`hostname -I`
on the server shows it; no `http://`), port `7313` (Android uses it by itself)
and the key. Press **Test connection** (Windows) or **Connect** (Android).
Where each job runs is chosen under Settings → Functions (Windows) or on the
job's page (Android). When the server can't be reached, the app says so and
keeps the recording; nothing else takes over by itself. The server's library
is in *Models on your server* on the same page (Windows) or in *Get a
model* (Android: the gear beside *This phone*).

* `auth_failed`: wrong or revoked key.
* `connect_failed`: server not running, wrong address, or the firewall.

## Known limits

* Test builds: the Windows installer is not code-signed, the Android APK
  is a debug build. Expect rough edges and report them.
* The apps never download models from the internet by themselves, only when
  you press Download (Windows: in Settings; Android: while no server is
  set); import them or use the server.
* The server has no web page; manage it with the commands above or, with an
  admin key, from either app: *Users & keys* on the Murmur server's page.
* Plain `ws://` is unencrypted: use it on a VPN or a trusted LAN only.
  For a shared LAN, see the TLS section of the project's server docs.
* Speech models are English, Hebrew and whisper's languages; accuracy
  for other languages is whisper's.
* Meetings (Notetaker) is a preview: Windows only, and it records only
  while the app runs.
