# murmur-android: Android shell of Murmur (self-hosted voice dictation)

This is a Kotlin shell around the shared Rust core (`crates/murmur-core` via `crates/murmur-ffi`).
It's single-process with no AndroidX. minSdk 33 (it needs `AccessibilityService.InputMethod`),
targetSdk 35, arm64-v8a. One build (D123): on-device engines, your own murmur-server, and
opt-in cloud speech-to-text.
Every session goes through the native `murmur_router::Router` (`nativeOpenRouter`).

Core API: [`docs/core-architecture.md`](../../docs/core-architecture.md). The JNI surface is in
[`JNI_CONTRACT.md`](JNI_CONTRACT.md).

## Build

```sh
cd apps/murmur-android
./gradlew testDebugUnitTest assembleDebug     # APK: app/build/outputs/apk/debug/app-debug.apk
tools/unit.sh                                  # same tests, compact summary
tools/screens.sh [name-filter] [--out DIR]     # every screen as PNGs + index.html, no phone needed (below)
tools/jni_stub/run.sh                   # link-test NativeMurmurCore against a host C stub of the JNI contract
tools/build-native.sh                          # arm64 native libs into app/src/main/jniLibs/ (see INSTALL.md)
tools/check_native_so.sh [apk]          # contract symbols, 16 KB alignment, NEEDED libs, plugin exports, cloud client (+ APK zipalign -P 16)
tools/check_native_so_test.sh [runs]    # that gate on a stub toolchain: no SIGPIPE flake, failures name their check (CI repo-checks)
tools/dist.sh [--debug-only]                   # clean debug (+ release) APK into dist/ + SHA256SUMS, native gates
tools/host_native/run.sh [model.bin]    # real host murmur-ffi under the real NativeMurmurCore: whisper on jfk.wav, + LLM cleanup if a GGUF is in models/
tools/host_cloud/run.sh                 # D18: real host murmur-ffi (jni,cloud) under the shipped Kotlin cloud path vs a JVM mock provider
tools/org_setup_e2e/run.sh              # D225: "Set up with my organization" from a fresh install to a dictation, against a real local murmur-server
```

`tools/screens.sh` draws every screen with made-up data in light, dark and dark at the largest font, a long
page to its end; `tools/screens.sh settings` only those with "settings" in their name. Run it before and after
a UI change with two `--out` folders. A new screen needs a line in `ScreensTest`, which in a normal test run
only opens each screen once.

Install on a phone (sideload, permissions, model import, device checklist): [`INSTALL.md`](INSTALL.md).

- The Gradle daemon is pinned to JDK 21 (`gradle/gradle-daemon-jvm.properties`). This host's
  default `java` is a JDK-25 JRE without `javac`. Gradle picks up the JDK 21 already
  provisioned at `~/.gradle/jdks/`; on other machines the foojay resolver provisions it.
- `local.properties` (git-ignored) holds `sdk.dir=~/Android/Sdk`.
- Without `app/src/main/jniLibs/arm64-v8a/libmurmur_ffi.so` the APK still builds and runs. The
  Permissions page then says the native engine is unavailable, and dictation shows an
  "engine unavailable" bubble error instead of crashing. **Settings → Server & diagnostics → Mock engine** swaps in
  `FakeMurmurCore`, which inserts a fixed sentence, so the shell can be tested on a device
  without the .so or a model.

### Toolchain installed for this (2026-10-20)
- `sdkmanager "platforms;android-35" "build-tools;35.0.0" "build-tools;36.0.0" "platform-tools" "ndk;27.2.12479018"`
- Gradle 9.3.1 wrapper (generated from the cached distribution); AGP 9.1.1 (built-in Kotlin).
- `cargo-ndk` 4.1.2 was already installed; the `aarch64-linux-android` rustup target was
  already present.

## Privacy gates
- D18 cloud STT (`docs/cloud-stt.md`): the native library links the provider client (murmur-ffi
  feature `cloud`). Off by default; per-provider consent naming the host; API keys only in the
  Keystore (`SecretVault("murmur_cloud_<id>")`) and native memory.
- On a phone without a Murmur server the app downloads the speech model the user taps from
  huggingface.co (D238): only the files listed in `crates/murmur-core/src/catalogue.rs`, each checked
  against its SHA-256. It sends no key, name or version there. With a server set it never does.
- `src/main/AndroidManifest.xml` adds `INTERNET` and `ACCESS_NETWORK_STATE` (is this mobile data,
  asked only before an app update, D233, or such a model downloads) and strips every other network permission with
  `tools:node="remove"`.
- `verify{Debug,Release}OnlyInternetPermission` read the **merged** manifest and fail assemble /
  test / check.
- `ManifestPrivacyTest` checks the merged manifest from the unit suite.
- Backups and device transfer are disabled (`allowBackup=false` plus data-extraction rules).

## Layout (`app/src/main/java/dev/murmur/`)
| Package | What | Tested on JVM |
|---|---|---|
| `core/` | `MurmurCore` (mirror of the Rust core API), `CoreJson` (wire format), `RouterJson` + `DevText` (router JSON, D17), `NativeMurmurCore` (JNI, core + router handles), `FakeMurmurCore` | yes, plus the stub link test and `RouterJsonTest` on `crates/murmur-router/fixtures` |
| `insert/` | `V3Inserter`, `InsertionCoordinator` (mutex, 3500 ms budget, sensitive clipboard), `ImeKeepAlive`, `TextMatching`, `Ports` (injectable editor abstraction) | yes |
| `policy/` | `EditorInputType`, `BubbleVisibilityPolicy` (sensitive + restricted (banking) apps + user denylist + extra hiding rules), `AppCategorizer`, `OwnAppGate` (our own screens: no bubble except the Scratchpad), `PolicyLists` (app groups and naming rules) | yes |
| `session/` | `DictationController` (state machine, debounce, cap 239/299 s, 20 s timeout), `LevelMeter`, `AudioBatcher`, `SessionCap` | yes |
| `bubble/` | `BubbleGesture` (tap / hold / drag), `BubblePositioner` (anchors + persistence), `Waveform`, `BubblePresence` (minimise 5 s, snooze 10 min, shake reveal), `ShakeDetector`, `SnoozeTarget`, `PreviewContent`/`PreviewPlacement` (live preview line); `BubbleView`/`BubbleOverlay` (Android: bubble + preview + snooze-target windows) | logic yes |
| `data/` | `Retention`, `DictionaryMerge`, `Settings`, `FieldContextBuilder`, `EnginePlan` (ASR + optional LLM, ASR-only fallback), `ModelFiles` (ggml/GGUF sniffing, LLM recommendations), `DictionaryEdit`, `HistoryView`; `Stores` (SharedPreferences, JSON dictionary file, SQLite history v2); D17: `DevSettings` (+ `HostRules`, `DevSettingsForm`), `DevStore` + `SecretVault` (Keystore AES-GCM: server token, cloud keys), `EngineRoute` (local engine → router), `ParakeetFiles`; D18: `CloudSettings` (`CloudProvider`, presets, consent, `CloudRules`, `CloudText`, `CloudUsage`), `CloudKeyStore` | logic yes |
| `notes/` | Scratchpad: `DocumentStore` (load / save by id; `FileDocumentStore` = `files/notes/<id>.txt`, atomic replace), `Autosaver` (debounced, flush on pause), `TextStats` (word count) | yes |
| `learn/` | Learn from my edits: `EditWatch` (anchor region, end reasons, stabilise, `boundEdit`), `Suggestions` (pending / dismissed, add / accept / dismiss, JSON), `EditLearning` | yes |
| `health/` | `A11ySetting` (enabled-services parse), `AccessibilityHealth` (ghost binding), `ServiceWatchdog` (≥ 5 s respawn), `OemGuidance` (autostart steps + deep links) | yes |
| `service/` | `MurmurAccessibilityService` (+ 15 s heartbeat / MurmurService watchdog), `ShellInputMethod`/node adapters, `MurmurService` (FGS, shake sensor, health tick, unlock re-check) | device only |
| `receiver/` | `BootReceiver` (BOOT_COMPLETED, MY_PACKAGE_REPLACED, USER_UNLOCKED → start FGS or "re-enable" notification) | device only |
| `audio/` | `MicRecorder` (MIC 16 k mono PCM16, 100 ms frames → `push_audio`) | device only |
| `ui/` | Main/onboarding (mic → overlay → a11y + ghost fix → battery → notifications → OEM), model import (SAF; speech ggml, Parakeet folder, LLM GGUF), settings, Developer settings (D17 §5; D18 cloud section + `CloudProviderActivity`), dictionary editor (search, tabs, edit, shared JSON import/export), history (search, copy, delete, raw vs formatted), Scratchpad (`NoteEditorActivity`: one document to dictate into, Copy all / Share / Clear) | device only |

`policy/PolicyLists.kt` reads its app groups from `crates/murmur-core/data/app-groups.json`
(packed as a Java resource), the file murmur-core and the Windows app use too (D81; the JSON and
the PolicyLists header document the method and sources).

## Design choices
- One insertion path (`V3Inserter`) with every step always on.
- Single process, so no AIDL bridge and no JobScheduler recovery job. The watchdog lives in
  the a11y service's 15 s health tick (respawns MurmurService ≥ 5 s apart); `BootReceiver`
  covers boot/update/unlock; MurmurService re-checks on `USER_PRESENT`.
- Shake, snooze target and minimise have no gravity pull on the target.
  Minimise and shake are settings (default on). The accelerometer is only registered while
  the screen is on. Start, stop and error sounds are the "Pop soft" cues, synthesised in-app
  (`CueSound`) and played on the notification stream (`CuePlayer`); no bundled samples.
- The bubble position is persisted; a snooze puts it back on its saved anchor.
- Live preview (off by default, `Settings.DEFAULT_LIVE_PREVIEW`): a click-through window above the bubble shows the core's partial
  (`partial_interval_ms` 1500, polled every 250 ms) plus "can't hear you" after 3 s of
  leading silence and "no speech detected" on EMPTY.
- LLM cleanup is opt-in (default off), with a 3 s budget on Android (desktop 1.5 s). If the
  plugin or GGUF fails to load, dictation keeps working ASR-only and the Permissions page says why.
- Snippet expansions may be up to 2000 characters (long enough for signatures).
- The cap is configurable (1–20 min, default 5) and warns 61 s / stops 1 s before the cap.
- A blank transcript is treated as empty. Browser+GO never un-hides a password field.
  `isAccessibilityDataSensitive` hides the bubble. A user app denylist sits next to the
  137 banking packages.
- History stores text only, never audio.
- Command Mode is a second bubble button (✎, shown while the focused field has a selection;
  *Settings → Bubble → Command mode*), not a gesture on the mic: tap / hold / drag keep their
  meaning. The instruction is transcribed raw and rewritten by the shared Rust Command Mode
  (`nativeCommand` → `murmur_core::command`, same prompt, sanitiser and privacy gate as Windows).
  Only the captured selection is replaced (`command/SelectionSplice`: `ACTION_SET_TEXT` with the
  text around it kept, read back; else `commitText` while the same text is still selected).

## Look and fonts
Screens follow the Murmur design (`docs/design/app-design`, Android artboards): tokens in
`ui/Tokens.kt` (light from `.lw-android`, dark from `.lw-dark`), helpers in `ui/DevUi.kt`.
Text uses Figtree and stat numbers EB Garamond, both variable-weight fonts bundled in
`app/src/main/assets/fonts/` under the SIL Open Font License 1.1; the licence texts ship in the
APK at `assets/licenses/figtree-OFL.txt` and `assets/licenses/ebgaramond-OFL.txt`
(EB Garamond is a Latin subset). If a font fails to load, the system sans / serif is used.

## Needs a device
See the checklist in [`INSTALL.md`](INSTALL.md) and `PROJECT_CONTEXT.md` §Android.
