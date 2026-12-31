# Versioning (D26)

One product version for the whole repo: the Windows app, the Android app,
murmur-server and every crate share it. A build also carries the
git commit it was made from, so a bug report, a debug-log line or a server
log pins the exact code.

## 1. Version scheme

* **SemVer `MAJOR.MINOR.PATCH`, pre-1.0.** While MAJOR is 0, a MINOR bump
  may break things (settings, wire protocol, file formats); PATCH is fixes
  only. `1.0.0` is a product decision, not a date.
* No pre-release suffixes (`-rc.1`): Android's versionCode cannot order them
  and the release flow does not need them. Commits between releases are told
  apart by their build metadata (§3).
* Ranges: MINOR and PATCH ≤ 99, MAJOR ≤ 209999 (the versionCode ceiling).
* **Starting version: 0.2.0.** `0.1.0` was never tagged but is baked into
  every build shipped so far (APKs with versionCode 1, `<old name>_0.1.0_*`
  installers, `murmur-server 0.1.0`). Tagging `v0.1.0` now would give one name
  to many different builds; `0.2.0` is the first version that means exactly
  one commit. Until it is cut, the tree says `0.1.0` (+ commit, see §3).

## 2. Single source of truth

The top-level **`VERSION`** file (one line, `0.2.0`). Everything else derives
from it or is a stamped copy that `tools/check-version.sh` verifies:

| Where | How it gets the version |
|---|---|
| every crate in `crates/` | `version.workspace = true` → root `Cargo.toml` `[workspace.package] version` (stamped copy) |
| root `Cargo.lock`, `apps/murmur-windows/Cargo.lock` | the `murmur-*` path packages' entries (stamped copies; CI builds `--locked`) |
| `apps/murmur-windows/Cargo.toml` (own workspace) | `[package] version` (stamped copy) |
| Windows installers (Tauri) | `tauri.conf.json` has **no** `version`, so Tauri 2 takes Cargo.toml's → `Murmur_0.8.0_x64-setup_hybrid.exe` (older names up to 0.7.1) |
| `apps/murmur-windows/ui/package.json` + `package-lock.json` | stamped copies (kept so `npm ci` sees a consistent lock) |
| Android `versionName` / `versionCode` | read from `VERSION` by `app/build.gradle.kts` at build time; a literal fails the check |
| `murmur_core::VERSION`, `murmur_build_info::VERSION` | `CARGO_PKG_VERSION` |

Guards: `crates/murmur-build-info/build.rs` and `apps/murmur-windows/build.rs`
fail the Rust build when their package version ≠ `VERSION`;
`AppVersionTest` fails when BuildConfig ≠ `VERSION`; `tools/check-version.sh`
lists every copy and fails on any difference. Never edit a copy by hand:
`tools/release.sh` stamps all of them.

## 3. Build metadata

`build` = the 7-hex git short sha, `-dirty` appended when tracked files
differed from that commit at build time, `unknown` without git. `full` =
SemVer with build metadata: `0.2.0+1a2b3c4` / `0.2.0+1a2b3c4.dirty` /
`0.2.0+unknown`. `MURMUR_GIT_SHA` / `MURMUR_GIT_DIRTY=1` override git (e.g. a
build from a source tarball). Untracked files do not count as dirty.

* **Rust:** crate `murmur-build-info` (no deps) bakes `VERSION`, `GIT_SHA`,
  `GIT_DIRTY`, `BUILD`, `FULL` at compile time. Its build script re-runs when
  HEAD, the index, `VERSION` or any source under `crates/` /
  `apps/murmur-windows/{src,ui/src}` changes, so the dirty flag follows edits.
  Only leaf crates depend on it (murmur-server, murmur-ffi, murmur-windows), so a
  new commit does not rebuild murmur-core.
* **Android:** Gradle stamps `BuildConfig.GIT_SHA`, `GIT_DIRTY`, `BUILD`;
  `dev.murmur.data.AppVersion.current` is the app-side view. The native
  `.so` reports its own build (`Native engine: murmur-ffi 0.2.0+1a2b3c4`),
  which is how an APK packaged with a stale `.so` shows up.

Where it is shown:

| Surface | Text |
|---|---|
| Android main screen | `Version 0.2.0 · 1a2b3c4` + `Native engine: murmur-ffi 0.2.0+1a2b3c4` |
| Android Developer → Build (hub and Status page) | `Version: 0.2.0 (200) · build 1a2b3c4` |
| Android Settings → About row | `Version 0.2.0 · 1a2b3c4` (`AppVersion.current.label()`, same as the main screen) |
| Windows Settings About row (`version_row`) | `Murmur 0.2.0 · 1a2b3c4` |
| Windows Developer build line | `Murmur 0.2.0+1a2b3c4 · client + server · ASR … · proto 1 · core 0.2.0` |
| murmur-server | `ready` log line `version=0.2.0+1a2b3c4`; `hello_ok.server` / `/v1/health` `murmur-server 0.2.0+1a2b3c4` (shown by every client's Test connection) |
| `hello.client` (both shells → server log `connected client=…`) | `murmur-ffi 0.2.0+1a2b3c4` / `murmur-windows 0.2.0+1a2b3c4` |
| D21 debug log, both platforms | every line (dictation and event): `"app_version":"0.2.0","build":"1a2b3c4"` right after `ts` (additive) |
| CI artifacts | `murmur-android-debug-apks-<label>`, `murmur-windows-<flavour>-<label>`; label = tag on tag builds, else `<version>+<sha>` |

## 4. Android versionCode

`versionCode = MAJOR × 10000 + MINOR × 100 + PATCH` (0.2.0 → 200, 1.2.3 →
10203). Monotonic in the version and deterministic. (The retired `local` /
`remote` flavours shared it with hybrid and one applicationId, so installing
the one remaining APK over any of them is an in-place update, D123.) The
first versioned build (200, or 100 for the untagged 0.1.0 tree) is above the
old literal 1, so it installs over existing APKs. If per-ABI APKs ever ship,
the scheme becomes `(…) × 10 + abi` (still larger than every earlier code).
The formula lives in `app/build.gradle.kts` and `AppVersion.code`; shared
vectors (`tools/versioning/fixtures/version_vectors.json`) pin both and the
Python rules.

## 5. What stays independent

* **Wire protocol** (`murmur_protocol::PROTO_MIN/MAX`, path `/v1/`): negotiated
  between any client and server version (`docs/protocol.md` §5). A product
  release does not imply a protocol change and vice versa; tying them would
  either force protocol bumps on every release or make mixed-version
  client/server pairs look incompatible when they are not. The hello `core`
  field stays the plain product version and is informational.
* **`POSTPROCESS_REV`** (date-based, compared for the Developer warning):
  tracks post-processing behaviour, which changes far less often than the
  product.
* Model files and the D21 log schema are
  versioned separately.

## 6. Tags and releases

* Annotated tags **`vX.Y.Z`** on `main`, created only by
  `tools/release.sh`, never moved or deleted once pushed.
* `CHANGELOG.md` ([Keep a Changelog](https://keepachangelog.com/en/1.1.0/)):
  notes go under `## [Unreleased]` as work lands (Added / Changed / Fixed /
  Removed / Security); the release turns that section into
  `## [X.Y.Z] - YYYY-MM-DD`.

Before tagging, look at the repo's open Dependabot alerts (GitHub, Security tab).

Cutting a release:

```sh
tools/release.sh 0.2.0            # dry run: refusals, the full diff, the notes; changes nothing
tools/release.sh 0.2.0 --apply    # stamp VERSION + copies, date CHANGELOG, check, commit "Release 0.2.0", tag v0.2.0
git push origin main v0.2.0
```

`--apply` refuses a version not newer than `VERSION`, an existing tag, an
empty `[Unreleased]`, uncommitted changes to tracked files, a branch other
than `main` (`MURMUR_RELEASE_ANY_BRANCH=1` overrides) and lockfiles cargo
would rewrite. It never pushes. `MURMUR_RELEASE_DATE` / `MURMUR_REPO_URL` set the
date and add compare links.

On the pushed tag both workflows run `tools/check-version.sh --tag vX.Y.Z`
(tag = `v` + `VERSION`, CHANGELOG section present), refuse a dirty tree, build
as usual, and a `release` job (tags only, `contents: write`) attaches
`murmur-android-X.Y.Z-debug.apk` and the Windows MSI/NSIS
installers to the GitHub release `vX.Y.Z` (GitHub shows each file's sha256; D206), creating it
from the CHANGELOG section if the other workflow has not yet. The APKs are
debug-signed and the installers unsigned, as in every CI build. The Windows
workflow adds `update.json`, for both apps, once there is a release key (§8).

The same tag makes `server-image.yml` and `server-image-cuda.yml` run the
same version gate, build and check the server images, and push them (a
separate `publish` job, the only one with `packages: write`, using
`GITHUB_TOKEN`) to `ghcr.io/bashycodes/murmur-server` as `X.Y.Z` and
`X.Y.Z-cuda`, plus `latest` / `latest-cuda` when it is the highest tag; see
`docs/container.md` "Published images".

## 7. Checks

* `tools/check-version.sh [--tag vX.Y.Z]`: runs the rules' unit tests
  (`tools/versioning/test_versioning.py`), then lists every copy and fails on
  a mismatch. Run by both CI workflows, by `tools/check-build-matrix.sh`
  (the local gate) and by `tools/release.sh`.
* `python3 -m unittest discover -s tools/versioning`: version parsing,
  versionCode, build metadata, copy discovery, stamping, CHANGELOG rotation.
* `cargo test -p murmur-build-info` (shared `describe` vectors, baked constants
  = `VERSION`), `murmur-server` `ws_protocol::hello_ok_describes_the_server`,
  Android `AppVersionTest` + `DebugLogTest.everyLineNamesTheBuild`, Windows
  `debug_log` schema tests.

## 8. App updates through the server

An installed app offers a newer release when its Murmur server has one
(Windows D232, Android D233; the admin's side is `docs/server-setup.md` "Offer
app updates"). The release proves itself with a signature, not with where it
came from:

* `update.json` = `{"manifest": "<JSON text>", "signature": "<base64>"}`. The
  manifest has the version, its CHANGELOG section, and each file's platform,
  name, size and SHA-256. The signature is Ed25519 over the exact bytes of
  that text. Format: `crates/murmur-protocol/src/updates.rs`.
* An app takes only the file of its own platform and skips names it doesn't
  know: `windows-x64` = `Murmur_X.Y.Z_x64-setup_hybrid.exe`, `android-arm64` =
  `murmur-android-X.Y.Z-debug.apk`, the one APK a release has (D123). Another
  APK, for other processors say, needs a platform name of its own.
* The public key is `crates/murmur-remote/update-key.pem`, built into the app.
  No setting, variable or build option names another one. Tests make their own
  keys as they run; the repo has none.
* On a release tag the job `sign` of `windows-build.yml` runs
  `tools/update-manifest.py`, which signs with the secret `MURMUR_UPDATE_KEY`,
  and attaches `update.json` to the release. The secret belongs to the GitHub
  environment `release`, not to the repo: a workflow on any pushed branch can
  read a repo secret. Without the secret or the environment the release goes on
  and the log says so in one line. A secret that isn't the other half of the
  built-in key fails that job, after the installers are up.
* The job takes the APK from the `android-build.yml` run of the same tag and
  commit, not from the release, and waits up to 90 minutes for it. If that run
  failed, is late, or signed with another debug key than D56's, the job says
  so and `update.json` offers Windows only. Get the run green, then run the
  job `sign` again. Do that after every new run of `android-build.yml` for the
  tag, too: it uploads another APK than the one that was signed.

The key was made on 2026-12-25, after v2.6.3: the first release from then on is
the first that can update itself. In a build whose `update-key.pem` holds no
key, updates are off: no check, no message. To make a key, on a machine you
trust, in the repo's folder:

```sh
openssl genpkey -algorithm ed25519 -out ~/murmur-update.key && openssl pkey -in ~/murmur-update.key -pubout -out crates/murmur-remote/update-key.pem
```

Then:

1. Make the environment, open to `v*` tags only, and then its secret:

```sh
gh api -X PUT 'repos/{owner}/{repo}/environments/release' -F 'deployment_branch_policy[protected_branches]=false' -F 'deployment_branch_policy[custom_branch_policies]=true'
gh api -X POST 'repos/{owner}/{repo}/environments/release/deployment-branch-policies' -f 'name=v*' -f type=tag
gh secret set MURMUR_UPDATE_KEY --env release < ~/murmur-update.key
```

2. Commit `crates/murmur-remote/update-key.pem` (the public half).
3. Keep `~/murmur-update.key` somewhere safe and offline, and delete it here.
   Nothing below needs it.

The first release built with the key, X, can't be offered to older apps, which
have no key: install that one by hand. Later ones come by themselves.

Each Windows CI build installs its own installer over a running Murmur, with
the flags the app uses, and checks that the data stays and that Murmur starts
again. CI has no server, no key and no person in it, so try the next release,
Y, on one Windows PC before you offer it to everybody. Don't sign a test build
with the real key for this: its signature would never expire.

1. Install X, change a setting, dictate once, save an AI server key.
2. Put Y's installer and then its `update.json` in the server's folder, start
   X, and click Update during a dictation. The card says "Installs after your
   dictation", then the installer's progress shows, and Murmur starts as Y.
3. The setting, the history, the models and the AI server key are still there, and
   Windows lists one Murmur under Installed apps.

And on one Android phone, as CI installs no APK over another:

1. Install X, turn the Accessibility service on, dictate once.
2. Put Y's APK and `update.json` in the server's folder and open Murmur. Home
   says "Update available". Tap Update, allow it in Android's page, go back.
3. It downloads, and Android asks to update. Say yes and open Murmur again.
4. The menu's last line says Y. The history, the models, the server's key and
   the Accessibility service are still there, and the notice is gone.
5. Once more with a later release: on mobile data (it asks first, with the
   size), with Wi-Fi turned off during the download (it stops and asks, then
   goes on where it was), and with a dictation started after the tap (it
   waits).
6. When Android asks, press Home and tap Murmur's icon. The question is gone;
   after about five seconds Murmur's Home says "Update is ready", and Update
   brings the question back without a download. After a yes this must not show
   before Murmur is replaced.

A new key, because the old one was lost or got out: run the same command, set
the secret again and release. Apps take only the key they were built with, so
everybody installs that release by hand once. If the key got out, do it at
once: whoever has it can make apps run their file from a Murmur server, or
from the network in between when the address is plain `http://`.
