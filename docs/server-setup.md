# Your own server (murmur-server)

One Linux machine does the dictation for your PCs and phones and hands the
models to the apps. Anyone who reaches its port and has a key can use it,
from any address (see Safety). It never stores audio or text.

## What you need

* Docker on a Linux machine (x86_64 with AVX2: Haswell-class or newer;
  4 GB RAM free).
* Only to build the image yourself: the Murmur source (`git clone` of the
  repo, or the source archive of a release, GitHub → Releases → *Source
  code*, unpacked). The ready-made image and a Murmur bundle need no build
  (below).
* A **models folder**: one folder per model, each with a small
  `model.toml` label. Either
  * the `library/` folder of a Murmur bundle's speech-models zip (and
    its cleanup zip unzipped into the same place), as it is, or
  * the folder the download loop in [`air-gapped.md`](air-gapped.md)
    ("Download the models") makes.

  The server uses Parakeet (English), `zipformer-he-int8` (Hebrew),
  `whisper-tiny-lid` (language detection) and Qwen2.5 1.5B (AI cleanup)
  when they are there; only a speech model is required.

## Quick start (Docker)

Each release publishes the image as `ghcr.io/bashycodes/murmur-server:<version>`
(the newest release is also `:latest`; the NVIDIA CUDA image is `:<version>-cuda` and
`:latest-cuda`, [`container.md`](container.md) §7):

```sh
docker volume create murmur_data
docker run -d --name murmur-server --restart unless-stopped -p 0.0.0.0:7313:7313 \
  -v /path/to/models:/models:ro -v murmur_data:/data ghcr.io/bashycodes/murmur-server:<version>
docker exec murmur-server cat /data/admin.token
```

Replace `<version>` with the release you want, such as the newest under
GitHub → Releases without its `v` (or use `latest`). The last
command shows the admin key: treat it like a password. The log
(`docker logs -f murmur-server`) names the models it picked, then, about a
minute later, says `ready`.

**Build it yourself** instead, from the source folder (10-15 minutes the
first time), then the same `docker volume create` and `docker run` with
`murmur-server` as the image:

```sh
docker build -t murmur-server -f deploy/docker/Dockerfile .
```

**With a Murmur bundle:** its `docker/` folder has the image, so
there is nothing to download or build: `docker load -i docker/murmur-server-image-<version>.tar`,
then the same `docker volume create` and `docker run` (the image is called
`murmur-server`). Or unpack `docker/murmur-server-source-<version>.tar.gz` and
run the `docker build` above in it.

Docker Compose does the same with the published image:
`MURMUR_MODELS_PATH=/path/to/models docker compose -f deploy/docker-compose.yml up -d`
(from the source folder; it uses `:latest`, pin a release with
`MURMUR_IMAGE=ghcr.io/bashycodes/murmur-server:<version>`). To build it
instead, add the build file:
`docker compose -f deploy/docker-compose.yml -f deploy/docker-compose.build.yml up -d --build`
(local tag `murmur-server:local`, [`deploy/docker-compose.yml`](../deploy/docker-compose.yml)).

## Connect your app

Find this machine's address: `hostname -I` lists it (the LAN one looks
like `192.168.1.20`, a VPN one like `100.x.y.z`).

* **Windows:** Settings → Engines → Murmur server. **Address**: `192.168.1.20` (no
  `ws://`, no port), and `7313` in the port box next to it. **Murmur
  key**: the key. **Save**, then **Test connection**: it says
  `Connected.`
* **Android:** Settings → Speech to text → Murmur server. **Address**:
  `192.168.1.20` (port 7313 is used unless you type another, as in
  `192.168.1.20:7400`); **Key**: the key. Press **Connect**.

A wrong key is refused (Windows says `auth_failed`); a wrong address, a stopped server or
a firewall fails to connect.

## Everyday commands

```sh
docker exec murmur-server murmur-server keys add alice-phone   # a new key, shown once
docker exec murmur-server murmur-server keys list
docker exec murmur-server murmur-server keys revoke alice-phone
docker exec murmur-server murmur-server library list           # models the apps can download
docker logs murmur-server                                    # what it is doing
```

Update: `docker pull` the newer release's image (or get the newer source
and run the `docker build` again), then `docker rm -f murmur-server` and
the same `docker run` with the new version. With Compose:
`docker compose -f deploy/docker-compose.yml pull`, then the same `up -d`
(with a pinned `MURMUR_IMAGE`, change the version first). Keys stay in
`murmur_data`; models stay in your folder.

## Recommend an AI server

If you also run an OpenAI-compatible AI server (a LiteLLM proxy, for
example), the server can name it to the apps: Windows' setup and Settings →
Engines, and the AI server's page on Android, then fill in its address for you. Only
the address travels; each user still types their own key in the app, and
the app calls the AI server directly, never through murmur-server (D121).
One key can do for both: import your AI server's keys with `--ai`
([server-advanced.md](server-advanced.md#import-keys-people-already-have)).

```sh
docker run … -e MURMUR_AI_URL=http://ai.example.lan:4000 …
```

With Compose, set `MURMUR_AI_URL` in the environment or `.env`. Without
Docker, put `ai_url = "http://ai.example.lan:4000"` at the top of
`config.toml` (it wins over the environment). The address must start with
`http://` or `https://` and must not carry a user name or password. An
address the user already typed or saved is not replaced, except by *Set up
with my organization* and *Reset to organization defaults*
([below](#hand-new-apps-their-settings)), which ask first in an app that is
already set up.

## Hand new apps their settings

One organization setup file on the server holds the settings a new person's
app starts with, so nobody has to type them (D214). Any app with a Murmur
key can fetch it. The settings are defaults the person can change, not rules.
The Windows (D222) and Android (D225) apps use it.

Every entry is optional; leave out what you don't want to set. A complete
file:

```toml
# org-setup.toml
name = "Example Org"
languages = ["en", "he"]        # dictation; [] = Automatic
cleanup_level = "light"         # none (no AI), light, medium or high
# At most 1500 characters.
summary_prompt = """
Start with the decisions, then who does what by when.
Keep it under one page.
"""

# Where each function runs: device, server (this server), own_ai (your AI
# server), openrouter or off. commands can't run on server; it also covers
# plugins. hebrew_speech is Android's; on Windows Hebrew runs where speech does.
[engines]
speech = "device"
hebrew_speech = "device"
meetings = "server"
cleanup = "own_ai"
commands = "own_ai"
translate = "own_ai"
read_aloud = "device"
summaries = "own_ai"

# Model names as your AI server lists them. Its address is ai_url /
# MURMUR_AI_URL (above), not an entry here.
[ai]
chat_model = "example/chat-8b"
speech_model = "example-stt"
voice_model = "example-tts"
timeout_ms = 15000              # 800-30000: how long AI cleanup waits

# For functions on openrouter. Not a yes: the app still asks each person.
[openrouter]
cleanup_model = "meta-llama/llama-3.3-70b-instruct"   # AI cleanup's model, author/model as openrouter.ai shows it

# The device's own speech model: this server's library or a folder on the PC,
# not both. With "he" in languages, a Hebrew model comes from the same place by
# itself (below): for ["en", "he"] the library needs an English model, a Hebrew
# one such as zipformer-he-int8, and whisper-tiny-lid, which tells them apart.
[speech_model_source]
library = "parakeet-tdt-0.6b-v2-int8"   # an id from `murmur-server library list`
# folder = 'C:\Models\parakeet'          # single quotes; a \\server\share works too

# The Android app's own settings; Windows skips them.
[android]
bubble_size = 100               # percent, 75-150 in steps of 5
shrink_to_dot = true            # the idle bubble is a dot, not a smaller bubble
theme = "dark"                  # system (follows the phone), light or dark
keep_both_languages = false     # Hebrew and the other speech model stay loaded: faster, more memory
max_dictation_minutes = 5       # 1-20: the longest dictation
keep_recordings = 20            # 0, 5, 10, 20, 50 or 100: the newest dictations that keep their recording, for Retry
```

Entries outside a `[table]` go first, as above. Save the file as
`org-setup.toml` in your models folder, which the container already mounts at
`/models`, and name it:

```sh
docker run … -e MURMUR_ORG_SETUP=/models/org-setup.toml …
docker exec murmur-server murmur-server check-config     # says ok, or what is wrong
```

With Compose, set `MURMUR_ORG_SETUP` in the environment or `.env`. Without
Docker, put `org_setup = "/etc/murmur-server/org-setup.toml"` at the top of
`config.toml` (it wins over the environment). If you keep the file elsewhere,
mount its folder, not the file: Docker keeps showing the old file when an
editor replaces it.

* An edit is served at the next fetch, no restart.
* An unknown entry or a bad value refuses the whole edit: the server's log
  and `check-config` name the first such entry and the line it starts on
  (where the text isn't TOML at all, only the line), never its value. Apps
  keep getting the last good version. After a restart there is none until
  the file is fixed; dictation is not affected.
* A server older than this version doesn't know `[openrouter]` and `[android]`
  (D251) and refuses a file that has one: update the server first. Older apps
  skip the two tables and apply the rest.
* A file that sets nothing, empty or only comments, counts as broken too. To
  stop handing out a setup, delete the file.
* A `library` id that isn't a speech model of this server is only a warning
  in the log and `check-config`: the setup is still served.
* With `he` in `languages` and Hebrew on the device, the apps also get a Hebrew
  model, in the same step (D242). There is no entry for it: with a `library` id
  it is the first model of this server's library with `kind = "hebrew"` that the
  device can run, in the order `zipformer-he-int8`,
  `parakeet-tdt-0.6b-v3-he-int8`, `ivrit-whisper-large-v3-turbo-q5_0` (Windows
  only, wants a GPU), then your own by id. To choose, keep one in the library. A
  device that has a Hebrew model keeps it, and `library` may name the Hebrew one
  itself.
  * Hebrew is on the device unless `hebrew_speech` (Android) or `speech`
    (Windows) says another engine. `languages = []` gets none.
  * With several languages the library needs `whisper-tiny-lid` too, with the
    file `ggml-tiny-q5_1.bin`: a phone takes no other. It comes in the same
    step. Without it a PC takes everything for the main model's language until
    the person picks one, and a phone follows its keyboard; the apps say so at
    the end.
  * `check-config` and the log warn when Hebrew is to run on the device and the
    library lacks the Hebrew model or `whisper-tiny-lid`. The other settings
    still work.
* With a `folder`, a PC takes every speech model in it, one per kind: put the
  Hebrew model (and the language detection one) next to the main one.
* The name and the folder can't hold invisible characters (direction marks,
  zero-width ones): they could make one folder look like another.
* The file never carries keys, the server's or AI server's address, a
  certificate pin, scripts, plugins or cloud consent; such an entry is
  refused like any unknown one. Every key can read the file, so put nothing
  secret in it.

**What a person does:** *Set up with my organization* (in the app's first
setup), the server's address and their Murmur key, *Connect*. That is a key you
made, or one they already have and you imported. Imported with `--ai`, it sets up
your AI server too, and the app says so when that one doesn't take it. Otherwise
the app never sends it there, and says when a function needs that server's own
key. Someone who is already set up finds the same on the
Murmur server's page (Windows: Settings → Engines; Android: Settings → Speech to
text).

* Give out the address with `https://` (a plain name or IP means an
  unencrypted connection: on a LAN or VPN the app only notes it, at a public
  address it asks before it sends the key). If its certificate isn't one that
  devices already trust, the app asks for its fingerprint, so give that out too.
* The AI server's address comes from `ai_url`, and people's devices call it
  directly, so the app shows its name. Before it uses a plain `http://` one on
  the internet it asks each person, as their key and text then travel
  unencrypted; *Cancel* leaves their app as it was. The app doesn't use one like
  `http://localhost:4000`, which only works on the server itself; the page then
  says so. A key someone saved for another AI server isn't sent to yours:
  they type the one for yours.
* If you add `--ai` after people connected, *Reset to organization defaults* uses
  their saved key for the AI server too, unless they saved another one for it.
* The setup is applied once. A later edit reaches new people, and those who
  set up again or press *Reset to organization defaults*; nobody else's
  settings change. An entry you removed from the file stays as it is in their
  app, also after a Reset.
* If the speech model can't be fetched, correct the file: *Try again* asks for
  it anew.
* Someone who types a plain key on a PC that has an admin key for this server
  saved keeps the admin key, unless the address changed from `https://` to
  `http://`.
* The app shows a `folder`'s name and opens it only after a click. Models from
  the `library` are one question with the size of what is missing and one
  download, checked. If one fails, those before it stay and *Try again* gets
  the rest.
* `openrouter` as an engine still asks each person, and needs their own
  OpenRouter key.
* An app from before this feature is set up by hand as before.
* On Android:
  * `meetings`, `summaries`, `summary_prompt` and `ai.speech_model` do
    nothing.
  * There is one language setting: several `languages` are Automatic.
  * A lower `keep_recordings` deletes the recordings over that number, as in
    Settings; the dictations' text stays.
  * `cleanup_level = "none"` turns AI cleanup off, and `timeout_ms` is
    *Give up on AI cleanup after*, under Advanced.
  * A `folder` is on a PC, so a phone without a speech model takes one of
    this server's library that it can run, and a Hebrew one as above; without
    one the page says so.

## Offer plugins

One plugins file on the server is a list people can add plugins from: the
Plugins page of both apps then has "From your Murmur server" (D224). Nobody
gets a plugin by itself. Each person picks one, sees what it does and where it
sends, and adds it switched off.

> Everyone with a key can read this file, web addresses included. If an
> address has a token in it, everyone has that token. Never put a key in
> it.

1. Make the plugins in an app and test them.
2. Plugins page: Export. The file has all your plugins, so take out the ones
   you don't want to offer (each is one `{…}` in `items`).
3. Save it as `plugins.json` in your models folder and name it:

```sh
docker run … -e MURMUR_PLUGINS=/models/plugins.json …
docker exec murmur-server murmur-server check-config     # says ok, or what is wrong
```

With Compose, set `MURMUR_PLUGINS`. Without Docker, put
`plugins = "/etc/murmur-server/plugins.json"` at the top of `config.toml` (it
wins over the environment). As with the setup file, mount the folder, not the
file.

* An edit is served at the next fetch, no restart. To change a plugin people
  have, keep its `id`: the apps then offer the change as an update. After it
  the plugin is off until the person switches it on again. Only a new icon
  keeps their switch, and not for a plugin that starts after meetings. An
  update says so before it replaces a person's own changes.
* The server refuses the whole edit when the file has an entry a plugin
  doesn't have (cloud consent, say), something that looks like an AI key,
  direction marks, zero-width or control characters, or a plugin that can't be
  read. The log and `check-config` name the plugin by its place in the file,
  never what is in it, and apps keep getting the last good version. After a
  restart there is none until the file is fixed.
* A script plugin holds only the script's path: put the script on each PC
  yourself. A plugin that can't run on a device is shown there as such.
* A plugin somebody added is theirs. It keeps working without the server, and
  stays when you take it out of the file.

## Offer app updates

People's Windows and Android apps can update themselves from your server,
without internet (D232, D233). You copy a release into a folder; the app then
shows "Update available" with the version and what it adds. On Windows one
click downloads it, checks it, installs it and starts Murmur again. On Android
one tap downloads and checks it, and Android asks before it installs.

1. From the release on GitHub take `update.json`,
   `Murmur_X.Y.Z_x64-setup_hybrid.exe` and `murmur-android-X.Y.Z-debug.apk`,
   and put them in one folder, e.g. `updates` in your models folder. Keep the
   names. All of them, also when your people use only one of the two apps: a
   folder without a file that `update.json` names isn't offered to anybody.
2. Name the folder:

```sh
docker run … -e MURMUR_UPDATES=/models/updates …
docker exec murmur-server murmur-server check-config     # says the version and for which apps, or what is wrong
```

With Compose, set `MURMUR_UPDATES`. Without Docker, put
`updates = "/srv/murmur-updates"` at the top of `config.toml` (it wins over
the environment). For the next release, copy the installer and the APK first and
`update.json` last, so that nobody is offered half a release; no restart.

* **Who checks what.** The server checks only the form: `update.json` can be
  read, and each file it names is there with the right size. It doesn't check
  the signature, and `check-config` says so. The app does, against the key
  built into it, and it checks the file's hash as well. A folder that
  isn't right is skipped with one log line, and apps keep getting the last
  good release until the server restarts.
* Apps look at start (Android: when Murmur is opened) and once a day. A server
  that is away, too old, or refuses the key shows nothing; one that is away or
  answers with an error is asked again each hour.
* **During a dictation or a meeting** the click downloads and then waits: it
  installs after the dictation, or when the meeting is recorded, transcribed
  and summarised and its plugins have run. Until then Cancel takes the click
  back. Settings, history, models and saved keys stay.
* The installer shows its progress and asks nothing. Windows apps installed
  from the `.msi`, or copied by hand, don't look for updates.
* **On a phone** the first tap opens Android's page for apps that may install
  other apps; turn Murmur on there. On mobile data or a limited Wi-Fi Murmur asks
  first and says the size. It waits for a running dictation, call
  transcription, model download or backup, and Android's question opens only
  while Murmur's main screen is open. An APK that wasn't installed is deleted
  after a day, when Murmur starts or is opened.
* `murmur-server keys list` shows which version each key's app last had.
* A release without an `update.json` can't be offered (`docs/versioning.md`
  §8).

## Safety

* `-p 0.0.0.0:7313:7313` opens the port on every IPv4 address of the
  machine. Any peer with a valid key may then connect (D111), and the keys
  are the only guard, because **ports published by Docker bypass `ufw`**
  and most host firewalls. On a machine reachable from the internet, set up
  `[tls]` or publish on its LAN or VPN address only:
  `-p 192.168.1.20:7313:7313`.
  Or run it on the host network with a fixed list of addresses, where the
  host firewall applies: `docs/container.md` §10 "Host network".
* Plain `ws://` is not encrypted: use the server over a VPN or a LAN you
  trust, or turn on TLS (Advanced).

## Advanced

* [`docs/container.md`](container.md): all container settings (choosing
  other models, your own config, ports), TLS, a GPU for AI cleanup,
  machines without internet, Kubernetes (Helm).
* [`docs/server-advanced.md`](server-advanced.md): without Docker (binary
  and systemd, `tools/server/install.sh`), keys in detail, TLS, firewall,
  app settings, Hebrew and AI cleanup tuning, the model library, debug
  capture.
* [`docs/air-gapped.md`](air-gapped.md): a network with no internet at all.
