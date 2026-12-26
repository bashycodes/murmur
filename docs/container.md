# murmur-server in a container: Advanced (Docker, Compose, Helm)

The quick start is in [`docs/server-setup.md`](server-setup.md): pull the
published image (or build it from the source), mount a models folder and
one volume, one `docker run`. This page has the settings and everything else about the
image. The server inside is the same as the host install
([`docs/server-advanced.md`](server-advanced.md)).

| file | what |
|---|---|
| `deploy/docker/Dockerfile` | CPU image (default target `runtime`) and NVIDIA CUDA image (`--target cuda`: cleanup and whisper on the GPU) |
| `deploy/docker/entrypoint.sh` | the config from the models folder, the admin key, bind rewrite, CLI commands; also `/usr/local/bin/murmur-server` |
| `deploy/docker/healthcheck.sh` | TCP liveness check (`murmur-healthcheck`) |
| `deploy/docker-compose.yml` | Compose: the quick start as a file (published image), `gpu` profile |
| `deploy/docker-compose.build.yml` | Compose override: build from the source under local tags |
| `deploy/helm/murmur-server/` | Helm chart |
| `.github/workflows/server-image.yml` | CI: builds the CPU image and checks that it starts; on a release tag, publishes it to ghcr.io |
| `.github/workflows/server-image-cuda.yml` | CI: the same for the CUDA image (`-cuda` tags) |
| `tools/container/entrypoint_test.sh` | entrypoint unit test (no Docker; CI repo-checks) |
| `tools/container/smoke.sh` | the quick start end to end: key, dictation, `keys add`, restart |
| `tools/container/stage-prebuilt.sh` | stages host-built binaries for an offline image build |

What the image contains: `murmur-server` built with the production features
(`whisper,whisper-plugin,parakeet,tls,llm`), the llama.cpp plugin `libmurmur_llm.so`, the
sherpa-onnx and onnxruntime shared libraries and `libgomp`. **No models**,
and nothing in it downloads any: you mount them.

**Published images.** Each release tag `vX.Y.Z` publishes, after CI's
checks pass:

| image | what |
|---|---|
| `ghcr.io/bashycodes/murmur-server:X.Y.Z`, `:latest` | CPU image (target `runtime`) |
| `ghcr.io/bashycodes/murmur-server:X.Y.Z-cuda`, `:latest-cuda` | CUDA image (§7), GPU architectures 75, 86, 89 and 120 (Turing, Ampere, Ada, Blackwell); A100 (80) and H100 (90) should run the embedded PTX (CMake embeds it for each architecture), which the driver compiles on first use (not tested: CI has no GPU). For another set, build it yourself (§8) |

**CPU baseline.** Both images need an x86-64 CPU with AVX2, FMA, F16C and
BMI2 (Haswell-class or newer); they use no AVX-512 (D118).

`latest` / `latest-cuda` go only to the highest `vX.Y.Z` tag, so they move
with each new release; pin a version in production. The images carry OCI
labels (`org.opencontainers.image.source`, `.version`, `.revision`: the
commit). Pull requests and `main` only build and check the images: their
job has `contents: read` only, no registry login, nothing pushed. On a
tag, the build job hands the tested image to a separate `publish` job,
the only one with `packages: write`. An older release can be published by
hand: Actions → server-image (and server-image-cuda) → Run workflow, with
the tag (e.g. `v1.7.1`); it checks out that tag and does not move `latest`
unless it is the highest tag. The CUDA release build always uses those
four architectures; a `cudaarchs` override is refused with a tag.

Owner action, once: GitHub creates the `murmur-server` package as private
on its first push. Set it to Public in the package's settings (Package
settings → Danger Zone → Change visibility), so `docker pull` works
without a login.

## 1. Mounts: `/models` and `/data`

| mount | what |
|---|---|
| `/models` (read-only) | the models folder: `<id>/` per model with its `model.toml` (D40; `docs/server-advanced.md` §10). The server uses them, and the apps download them from it (the library). A bundle's unzipped `library/` folder, or the `air-gapped.md` download loop's folder, as they are |
| `/data` (volume) | `admin.token` (the first admin key, `token_file`, the key `owner` in `keys list`, mode 0600), `keys.json`, `key-usage.json`, `library-hashes.json`; optionally your own `config.toml` (§3) |

The server runs as uid/gid 10001. A Docker named volume gets that owner by
itself. A host folder for `/data` (`-v /srv/murmur:/data`) must be owned by
it: `sudo chown -R 10001:10001 /srv/murmur`; the entrypoint says so when it
cannot write. The models folder only needs to be readable by everyone.

Backup: the `/data` volume (`docker run --rm -v murmur_data:/data -v "$PWD":/b
ubuntu tar czf /b/murmur_data.tgz -C /data .`); the models are your folder.

## 2. Settings (environment variables)

| variable | default | |
|---|---|---|
| `MURMUR_STT`, `MURMUR_HEBREW`, `MURMUR_LID`, `MURMUR_LLM` | (picked) | a model folder id to use instead of the default pick, or `none` (§3) |
| `MURMUR_TTS` | `supertonic-3-int8` | the Read aloud voice folder (`[tts] path`, D137), or `none`. The default is downloaded on first start (139 MB, SHA-pinned) when `/models` is writable. With a read-only `/models`, fetch it on the host: `MURMUR_MODELS_DIR=<models folder> tools/fetch-models.sh --supertonic` |
| `MURMUR_AI_URL` | none | `ai_url`: an AI server the apps offer for AI cleanup (D121, see `docs/server-setup.md` §"Recommend an AI server") |
| `MURMUR_AI_SIGN_IN` | off | `ai_sign_in`: `1` lets people sign in with their own key for `MURMUR_AI_URL` (D220, see `docs/server-setup.md` §"Sign in with an AI key") |
| `MURMUR_AI_SIGN_IN_PLAIN_HTTP` | off | `ai_sign_in_plain_http`: `1` lets that sign-in use an `http://` AI server on the internet too; people's AI keys then travel to it unencrypted, before the app can ask them (D234) |
| `MURMUR_ORG_SETUP` | none | `org_setup`: the path in the container of the organization setup file, e.g. `/models/org-setup.toml` (D214, see `docs/server-setup.md` §"Hand new apps their settings") |
| `MURMUR_PLUGINS` | none | `plugins`: the path in the container of the plugins file, e.g. `/models/plugins.json` (D224, see `docs/server-setup.md` §"Offer plugins") |
| `MURMUR_UPDATES` | none | `updates`: the path in the container of the folder with a release's `update.json`, installer and APK, e.g. `/models/updates` (D232, D233, see `docs/server-setup.md` §"Offer app updates") |
| `MURMUR_THREADS` | CPUs, at most 4 | `[model] threads` |
| `MURMUR_PORT` | `7313` | port inside the container |
| `MURMUR_CONTAINER_NAME` | `murmur-server` | the container name in the hints the log prints |
| `MURMUR_BIND_CONTAINER_IP` | `1` | see Binding |
| `MURMUR_START_GRACE_S` | `600` | healthcheck grace while the models load |
| `MURMUR_WHISPER_LIB` | CUDA image: its `libmurmur_whisper_cuda.so`; CPU image: unset | the whisper GPU plugin (`[model] whisper_lib` when the config sets none); empty = built-in CPU whisper (§7) |
| `MURMUR_CONFIG` | (unset) | a config file elsewhere, used as is (Helm): no generated config, no admin key; the entrypoint waits for the first `keys add` |

## 3. The config

Without `/data/config.toml` the entrypoint writes the config on every start
from the folders in `/models` and their `model.toml` (`kind`, `engine`):

| role | config | picked |
|---|---|---|
| speech (`kind = "stt"`, required) | `[model] asr_engine`, `asr_path` | `parakeet-tdt-0.6b-v2-int8`, else `parakeet-unified-en-0.6b-int8`, else the first `stt` folder by name |
| language detection (`lid`) | `lid_path` | `whisper-tiny-lid`, else the first `lid` |
| AI cleanup (`llm`) | `llm_path` | `qwen2.5-1.5b-instruct-q4_k_m`, else the first `llm` |
| Hebrew (`hebrew`) | `[model.languages.he]` | `zipformer-he-int8`, else the first `hebrew` |

Whisper and GGUF models are the `.bin` / `.gguf` file in their folder;
sherpa-onnx models (Parakeet, zipformer) the folder. `MURMUR_STT=<id>` (and
the others) overrides a pick; `none` leaves that role out. The log's first
line says which models it took. Adding a model is copying its folder into
your models folder: the apps see it within a minute, and the server uses it
after a restart if it is the pick.

Your own config (tuning, TLS, other languages): copy the generated one into
the volume and edit it; from then on it is used as is (restart to apply):

```sh
docker exec murmur-server cp /tmp/murmur-server.generated.toml /data/config.toml
docker exec -it murmur-server vi /data/config.toml   # or docker cp it out and back
docker restart murmur-server
```

Every key: `crates/murmur-server/dist/config.example.toml`. Keep
`token_file = "/data/admin.token"` and `[library] dir = "/models"`.

## 4. Keys

The first start writes `/data/admin.token`. It never goes to the log; read
it with `docker exec murmur-server cat /data/admin.token`. One key per
person or device: `docker exec murmur-server murmur-server keys add phone`
(`keys list`, `keys revoke <name>`); details in `docs/server-advanced.md`
§4.

Keys people already have for another system can be imported
(`docs/server-advanced.md` §4 "Import keys people already have"). Send the list
through a pipe, with `-i`, so it needs no place in the container:

```sh
docker exec -i murmur-server murmur-server keys import - < keys.csv
# Helm, for a release named murmur in the namespace murmur
kubectl -n murmur exec -i deploy/murmur-murmur-server -- murmur-server keys import - < keys.csv
```

With `--prune` add `--yes`, because a pipe leaves nobody to ask. In the LiteLLM
script there, put the same `docker exec -i …` or `kubectl … exec -i … --` before
`murmur-server` in the last line; the script itself runs outside the container,
which has no `jq`.

## 5. Docker Compose

`deploy/docker-compose.yml` is the quick start as a file, with a restart
policy, a read-only root filesystem, no capabilities and an 8 GB memory
cap. From the source folder:

```sh
MURMUR_MODELS_PATH=/path/to/models docker compose -f deploy/docker-compose.yml up -d
docker exec murmur-server cat /data/admin.token
```

It runs the published image (`MURMUR_IMAGE`, default
`ghcr.io/bashycodes/murmur-server:latest`; pin a release with
`ghcr.io/bashycodes/murmur-server:<version>`); update with
`docker compose -f deploy/docker-compose.yml pull`, then `up -d`. The
compose file has no `build:`, so a failed pull is an error, never a local
build under the published name. To build from the source, add
`deploy/docker-compose.build.yml`, which tags the build
`murmur-server:local` (`:local-cuda` for the GPU service):
`docker compose -f deploy/docker-compose.yml -f deploy/docker-compose.build.yml up -d --build`.

Settings from the environment or a `.env` file next to the compose file:
`MURMUR_MODELS_PATH` (required), `MURMUR_STT` / `MURMUR_LLM` / `MURMUR_HEBREW` /
`MURMUR_LID`, `MURMUR_PUBLISH_ADDR` (default `0.0.0.0`; set the host's LAN or
VPN address on a host with a public address), `MURMUR_HOST_PORT`.

## 6. TLS (`wss://`)

Off by default: a VPN already encrypts, and without TLS any peer with a
valid key may connect (D111). On a machine reachable from the internet,
set up TLS or firewall the port. For a shared LAN without a VPN: make the certificate
as in `docs/server-advanced.md` §5, put it in the volume
(`docker exec murmur-server mkdir -p /data/tls`, then `docker cp`), add the
`[tls]` block to your own config (§3) with `/data/tls/...` paths, restart,
and paste the pin into the apps.

## 7. GPU (NVIDIA)

What runs where (D84):

| | CPU image | CUDA image, NVIDIA runtime (`--gpus all`) | CUDA image, no GPU or no driver |
|---|---|---|---|
| whisper speech models (`asr_engine = "whisper"`, `[model.languages.*]` whisper entries: stock or ivrit.ai turbo) | CPU | **GPU** (CUDA plugin) | CPU, with a warning in the log saying why |
| AI cleanup (llama.cpp) | CPU | **GPU** | CPU |
| Parakeet, zipformer (sherpa-onnx) | CPU | CPU | CPU |
| language detection (whisper tiny, `lid_path`) | CPU | CPU | CPU |

So on a GPU box the whisper turbo models become usable: stock
`whisper-large-v3-turbo-q5_0` as the main speech engine for English or any
language (`MURMUR_STT=whisper-large-v3-turbo-q5_0`, instead of Parakeet),
and `ivrit-whisper-large-v3-turbo-q5_0` for Hebrew
(`MURMUR_HEBREW=ivrit-whisper-large-v3-turbo-q5_0`, instead of the
zipformer). Without the variables the picks stay Parakeet and the zipformer
(§3), in both images. On a CPU, turbo takes about 13 s per dictation
(measured: 13.2 s for an 11 s clip at 4 threads, `docs/findings/2026-11-12-server-whisper-turbo-smoke.md`), so keep Parakeet
there.

The log says where each whisper speech model runs, once at start:

```text
speech model: whisper runs on the GPU (CUDA: NVIDIA RTX A4000)
speech model (he): whisper runs on the CPU, the GPU is not used: whisper GPU plugin not found (/opt/murmur-server/lib/libmurmur_whisper_cuda.so: libcuda.so.1: cannot open shared object file ...)
```

Turbo latency on a CUDA GPU: **estimate**, not measured (no CUDA GPU was
available): the encoder ≈ 0.2-0.4 s per 30 s window, ≈ 0.3-0.6 s per
dictation on an RTX 3060-class card (`docs/model-benchmarks.md` "Desktop GPU"),
against ≈ 1 s measured for ivrit turbo through Vulkan on a laptop iGPU
(D42).

See "NVIDIA CUDA image" below, then
`docker compose -f deploy/docker-compose.yml --profile gpu up -d murmur-server-gpu`
(the published `:latest-cuda` image; `MURMUR_IMAGE_GPU` pins a release;
`-f deploy/docker-compose.build.yml` with `--build` builds it here; it
needs the NVIDIA container toolkit). Both services use the
`murmur_data` volume: run one at a time.

## 8. Build the image yourself

```sh
# CPU image, compiled inside Docker. Needs network: crates.io, and GitHub
# for the sherpa-onnx shared libraries (unless staged, see below).
docker build -f deploy/docker/Dockerfile -t murmur-server .
```

The build compiles whisper.cpp and llama.cpp: about 10 minutes on a 4-core box and 3-4 GB of
RAM with the default `CARGO_BUILD_JOBS=2` (raise it with `--build-arg` on a
bigger machine). Cargo's registry and `target/` live in BuildKit cache
mounts, so a rebuild after a code change is incremental; `docker builder
prune` frees them. `--build-arg MURMUR_GIT_SHA=<sha>` puts the commit into
`murmur-server --version`.

### Offline build from host binaries

On a machine without network, or to reuse a host build: build on the host,
stage the files, and build the image with `SOURCE=prebuilt`. That image
build compiles nothing and downloads nothing beyond the base image
(`docker load` can provide it).

```sh
# sherpa-onnx 1.13.8 shared libs (libsherpa-onnx-c-api.so, libonnxruntime.so)
export SHERPA_ONNX_LIB_DIR=/path/to/sherpa-onnx/lib
tools/container/stage-prebuilt.sh --build     # or without --build after your own
                                              # cargo build --release (features
                                              # whisper,parakeet,tls,llm) + -p murmur-llm
docker build -f deploy/docker/Dockerfile --build-arg SOURCE=prebuilt -t murmur-server .
```

The image is Ubuntu 24.04 (glibc 2.39): build the binaries on a host with
that glibc or older.

### NVIDIA CUDA image

```sh
docker build -f deploy/docker/Dockerfile --target cuda -t murmur-server:local-cuda \
    --build-arg CUDAARCHS="86" .      # your GPU's compute capability; default: 75-120
```

What runs on the GPU: **AI cleanup and the whisper speech models** (§7).
The image carries two CUDA plugins next to the CPU server:

* `libmurmur_llm_cuda.so`, the llama.cpp plugin (`murmur-llm --features
  cuda`; cuBLAS linked statically), selected through `MURMUR_LLM_LIB`. It
  picks the GPU and falls back to the CPU when the model does not fit
  (murmur-llm `backend::choose`).
* `libmurmur_whisper_cuda.so`, the whisper.cpp plugin (`murmur-whisper
  --features cuda`, D84) with the `libcudart`, `libcublas` and
  `libcublasLt` it links (measured, CUDA 12.8.1: `libcublasLt` 752 MB,
  `libcublas` 116 MB, `libcudart` 0.7 MB, the plugin itself 55 MB for one
  GPU architecture; the bulk of the image's growth),
  selected through `MURMUR_WHISPER_LIB`. Every whisper speech model loads
  through it: on the best NVIDIA GPU (most free memory), or on the CPU when
  the GPU fails to load the model. `MURMUR_WHISPER_DEVICE=cpu` forces the
  CPU (A/B runs). It is built with `GGML_NATIVE=OFF`, so its CPU fallback
  runs on any x86-64 CPU with AVX2.

Both need the driver's `libcuda.so.1`, which the NVIDIA container toolkit
injects (`--gpus all`, the Compose `gpu` profile, the chart's
`gpu.enabled`). Without it the whisper plugin does not load and whisper
runs on the server's built-in CPU whisper.cpp (the warning above); for the
LLM, set `MURMUR_LLM_LIB=/opt/murmur-server/lib/libmurmur_llm.so` (the CPU
plugin is in the image too). Parakeet and the zipformer (sherpa-onnx) use
its CPU provider and the language-ID whisper stays on the built-in CPU
whisper: they are fast enough on a CPU (ASR ~0.03-0.1x real time,
`docs/findings/2026-10-31-server-model-setup.md`).

`CUDAARCHS` sets the GPU architectures for both plugins (the whisper build
gets it as `CMAKE_CUDA_ARCHITECTURES`). Not sure of your GPU? Keep the
default list; `nvidia-smi --query-gpu=compute_cap --format=csv` on the
host tells you the one number to pass for a faster build.

For an offline CUDA image, build the plugins on a CUDA host
(`cargo build --release -p murmur-llm --features cuda`, then
`GGML_NATIVE=OFF cargo build --release -p murmur-whisper --features cuda`)
and stage them with `tools/container/stage-prebuilt.sh --cuda-llm
target/release/libmurmur_llm.so --cuda-whisper target/release/libmurmur_whisper.so
--cuda-lib /usr/local/cuda/lib64` (they go to `deploy/docker/prebuilt/cuda/`,
which only the CUDA image copies). D84 moved `libmurmur_llm_cuda.so` there
from `prebuilt/lib/`: restage an older staging before building
`--target cuda`. Staged without `--cuda-whisper`, the image's
`MURMUR_WHISPER_LIB` names a missing file and whisper runs on the CPU (the
script warns).

## 9. Air-gapped hosts: move the image

```sh
# on the build machine
docker save murmur-server:local | gzip > murmur-server-local.tar.gz
# copy the file (scp, USB), then on the target host
gunzip -c murmur-server-local.tar.gz | docker load
```

Kubernetes nodes read images from their own runtime, not from Docker:

```sh
k3s ctr images import murmur-server-local.tar               # k3s (gunzip first)
sudo ctr -n k8s.io images import murmur-server-local.tar    # containerd
kind load image-archive murmur-server-local.tar             # kind
k3d image import murmur-server-local.tar -c <cluster>       # k3d
```

The chart uses `imagePullPolicy: Never`, so a missing image shows as
`ErrImageNeverPull` instead of a pull from a registry.

## 10. Binding

murmur-server serves plain `ws://` on any bind, a wildcard (`0.0.0.0`) or
public address included, and accepts any peer that has a valid key (D111).
Without `[tls]`, audio, text and the key cross the network unencrypted, so
who can reach the port is up to where you publish it and your firewall.

* **Default (`MURMUR_BIND_CONTAINER_IP=1`):** the entrypoint replaces the
  config's `bind` with `127.0.0.1` and the container's own address, on
  port `MURMUR_PORT` (7313). Published ports and Services reach that
  address. Who can reach the port is set by the publish address
  (`-p ADDR:7313:7313`, Compose `MURMUR_PUBLISH_ADDR`); the quick start
  publishes on `0.0.0.0`.
* **Host network (`--network host`):** the container shares the host's
  addresses, so there is no `-p` (Docker ignores it). Run with
  `MURMUR_BIND_CONTAINER_IP=0`: the generated config's `0.0.0.0` bind is
  then used as written and the server listens on every host address. To
  listen on fewer, put an explicit `bind` list in `/data/config.toml`,
  e.g. `bind = ["127.0.0.1:7313", "192.168.1.20:7313"]` (copy the
  generated config first, §3: once `/data/config.toml` exists the models
  are no longer picked from `/models`). Docker adds no forwarding rules
  here, so the host firewall (`ufw`) applies as for any host service.
* **TLS (`wss://`):** §6.
* **`MURMUR_INSECURE_BIND_ANY`** is no longer needed and is ignored; an
  old `docker run` line that sets it keeps working.

## 11. Health checks

`/v1/health` needs a key, and the server's auth is unchanged, so the image
checks only that the port accepts a TCP connection (`murmur-healthcheck`,
used by the Docker `HEALTHCHECK` and the chart's liveness probe). It also
reports healthy while the entrypoint waits for the first key (Helm), and for
`MURMUR_START_GRACE_S` (600 s) after the server process starts, because the
models load before the listener binds (84 s for Parakeet + Hebrew + LID +
Qwen on a loaded 4-core box). The chart's readiness probe is a plain TCP
check, so the Service sends traffic only once the server listens.

## 12. Helm

```sh
helm install murmur deploy/helm/murmur-server -n murmur --create-namespace
# models: copy into the models PVC (murmur-murmur-server-models), e.g. through a
# temporary pod that mounts it, or use your own PVC: --set persistence.models.existingClaim=NAME
kubectl -n murmur exec deploy/murmur-murmur-server -- murmur-server keys add owner --admin
kubectl -n murmur logs -f deploy/murmur-murmur-server
```

The chart keeps its own layout instead of `/models` + `/data`: it sets
`MURMUR_CONFIG=/etc/murmur-server/config.toml` (its ConfigMap), so the
entrypoint writes no config and no admin key, and waits for the first key
(`keys add` above).

What the chart creates: a Deployment (one replica, `Recreate`: one writer
per state volume), PVCs for the models (mounted read-only) and the state
(both kept on `helm uninstall`), a ConfigMap with `config.toml`
(`values.config`; a change rolls the pod), a Service, and optionally an
Ingress.

| value | default | |
|---|---|---|
| `image.repository` / `image.tag` | `murmur-server` / `local` | locally loaded image, `pullPolicy: Never`. The published image: `ghcr.io/bashycodes/murmur-server` / `<version>` with `image.pullPolicy=IfNotPresent` |
| `gpu.enabled` | `false` | CUDA image (`gpu.image`, tag `local-cuda`; published: `<version>-cuda`) + `nvidia.com/gpu: 1`; `gpu.runtimeClassName` if needed |
| `bindPodIP` | `true` | bind 127.0.0.1 + the pod IP (Binding above) |
| `serverTls.enabled` / `secretName` | off | `wss://` by murmur-server from a `kubernetes.io/tls` Secret; the chart adds `[tls]` |
| `service.type` | `ClusterIP` | `LoadBalancer` on a LAN |
| `ingress.enabled` | `false` | Ingress for `/v1` (WebSocket `/v1/stream`, `/v1/health`, `/v1/models`), TLS at the controller |
| `persistence.models` / `.state` | 10Gi / 256Mi | `existingClaim`, `storageClass`, `size`, `accessModes` |
| `resources` | 1 CPU, 2-8 GiB | Parakeet ~1 GB RSS, + ~1.5 GB with Qwen2.5-1.5B |

Ingress notes: the hop from the controller to the pod is plain `ws://`
inside the cluster.
Sessions last up to 20 minutes, so raise the controller's WebSocket
timeouts (the nginx annotations are in `values.yaml`). With
`serverTls.enabled` and an Ingress, the controller must speak TLS to the
backend (nginx: `nginx.ingress.kubernetes.io/backend-protocol: HTTPS`).

## 13. Smoke test

```sh
tools/container/smoke.sh --image murmur-server --wav /path/to/jfk.wav:en --models /path/to/models
```

Runs the quick start's `docker run` (container `murmur-smoke`, volume
`murmur-smoke-data`, host port 17313) with the models folder: the admin key
read with `docker exec` and checked to be absent from the log, one
dictation through the WebSocket protocol with it, `keys add` through
`docker exec` and a dictation with that key, then a restart (the same key
still works, still not logged). It removes the container and the volume at
the end.
