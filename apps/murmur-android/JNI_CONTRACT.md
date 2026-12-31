# JNI contract: `dev.murmur.core.NativeMurmurCore` ↔ `crates/murmur-ffi`

The Kotlin side is `app/src/main/java/dev/murmur/core/NativeMurmurCore.kt`.
The Rust side must export exactly these symbols from `libmurmur_ffi.so`
(`crate-type = cdylib`, feature `jni`, built for `arm64-v8a` by `tools/build-native.sh`,
which wraps `cargo ndk -t arm64-v8a --platform 33 --link-libcxx-shared … --features jni,whisper[,remote,cloud]` and adds
the NDK CMake toolchain and 16 KB page-size link flags). `libc++_shared.so` (needed by whisper.cpp)
ships next to it. Implemented in `crates/murmur-ffi/src/jni_api.rs`; `tools/check_native_so.sh`
checks the exported set against this table.

The library is loaded with `System.loadLibrary("murmur_ffi")`. If it's missing, the app
still runs and shows an in-app message (`NativeMurmurCore.loadLibrary()` returns
`Unavailable`).

## Conventions

- All methods are **static** natives on class `dev.murmur.core.NativeMurmurCore`.
  The second C parameter is therefore a `jclass` (`JClass` in jni-rs 0.21).
- The **handle** is an opaque `jlong`: `Box::into_raw(Box<MurmurHandle>) as jlong`, where
  `MurmurHandle` is a bare `MurmurCore` (`nativeLoadModels`) or a `murmur_router::Router`
  (`nativeOpenRouter`, D17). Every session function works on both kinds. `0` means
  "no handle / failure". After `nativeUnload(h)` Kotlin never uses `h` again, and
  `nativeUnload(h)` never runs while another call on `h` is in flight: every call holds a
  `HandleLease` (review C1), `unload()` only marks the handle dead, and the native free runs
  on a background thread once the last running call (push, poll, commit…) has returned.
  Other calls may come from several threads:
  `pushAudio` comes from the AudioRecord thread, `commit` from a worker coroutine,
  `setContext` from main. `MurmurCore`'s methods are `&self` and internally synchronised.
- **Strings** are UTF-8 JSON. The schemas are the serde types in `murmur-core::config`
  (`ModelConfig`, `SessionConfig`, `FieldContext`) and `murmur-core::engine`
  (`CommitResult`), plus `learn::Candidate`. Kotlin always sends every field. Rust
  should still use `#[serde(default)]` (it already does).
- **Errors.** Functions that can fail return a sentinel (`0` / `false`) and store a message
  in a thread-local that `nativeLastError()` returns (and leaves in place). `commit`
  never fails at the JNI level: errors are reported as `{"status":"ERROR","error":"…"}`.
- **No panics across the boundary.** Wrap each body in `std::panic::catch_unwind`. On a
  panic, return the sentinel and set the last error. An unwound panic aborts the app process.
- **No Java exceptions are thrown from Rust.** Kotlin doesn't catch them on these paths.

## Functions

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Rust (jni 0.21) | Semantics |
|---|---|---|---|---|
| `nativeVersion(): String` | `()Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeVersion` | `(env: JNIEnv, _: JClass) -> jstring` | product version + commit (D26, `murmur_build_info::FULL`), e.g. `"murmur-ffi 0.2.0+1a2b3c4"` (`.dirty` suffix for a build from uncommitted changes). Called once right after `loadLibrary` as a link check |
| `nativeLastError(): String?` | `()Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeLastError` | `(env, _: JClass) -> jstring` | Last error on this thread, or `null` |
| `nativeLoadModels(modelConfigJson: String): Long` | `(Ljava/lang/String;)J` | `Java_dev_murmur_core_NativeMurmurCore_nativeLoadModels` | `(env, _: JClass, cfg: JString) -> jlong` | `MurmurCore::load_models(&ModelConfig)`; with the shell-only field `"load_language": "he"` (D33/H5) `MurmurCore::load_models_for(&cfg, Some(lang))`, which loads only the model that language routes to (the `languages` entry, else the default). Returns the handle, or `0` with the last error set. Slow (model load) and called off the main thread |
| `nativeUnload(handle: Long)` | `(J)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeUnload` | `(env, _: JClass, h: jlong)` | Drop the box. `h == 0` is a no-op |
| `nativeStartSession(handle: Long, sessionConfigJson: String): Boolean` | `(JLjava/lang/String;)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeStartSession` | `(env, _: JClass, h: jlong, cfg: JString) -> jboolean` | `start_session(SessionConfig)`. Any previous session is cancelled. `false` comes with the last error set |
| `nativePushAudio(handle: Long, pcm: ShortArray, length: Int): Boolean` | `(J[SI)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativePushAudio` | `(env, _: JClass, h: jlong, pcm: JShortArray, len: jint) -> jboolean` | `push_audio(&pcm[..len])`: 16 kHz mono PCM16, about 1600 samples (100 ms) per call. **Must not block**: copy with `get_short_array_region` into a stack/reused buffer, then push to the ring. Returns the core's bool (false = no session / samples dropped) |
| `nativeSetContext(handle: Long, fieldContextJson: String)` | `(JLjava/lang/String;)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeSetContext` | `(env, _: JClass, h: jlong, ctx: JString)` | `set_context(FieldContext)`. May arrive after audio started. Bad JSON is ignored (last error set) |
| `nativePartial(handle: Long): String?` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePartial` | `(env, _: JClass, h: jlong) -> jstring` | `partial()`, or `null` |
| `nativeCommit(handle: Long): String` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCommit` | `(env, _: JClass, h: jlong) -> jstring` | `commit()` serialised as `CommitResult` JSON. Blocks until ASR finishes. Kotlin calls it on `Dispatchers.Default` with a 20 s UI timeout, and then calls `nativeCancel` |
| `nativeCancel(handle: Long)` | `(J)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeCancel` | `(env, _: JClass, h: jlong)` | `cancel()`. Idempotent |
| `nativeLearnEdit(handle: Long, pasted: String, edited: String): String` | `(JLjava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeLearnEdit` | `(env, _: JClass, h: jlong, pasted: JString, edited: JString) -> jstring` | JSON array `[{"original":…,"corrected":…}]`. Return `"[]"` on error |
| `nativeDictionaryUsedIn(dictionaryJson: String, text: String): String` | `(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeDictionaryUsedIn` | `(env, _: JClass, dict: JString, text: JString) -> jstring` | D213: `Dictionary::used_in` on the shared dictionary JSON: a JSON array of the indices of the entries whose term `text` holds (whole words, case ignored; no snippets). No handle. Return `"[]"` on error |

## Router (D17, docs/hybrid-architecture.md §6.2) — additive

Since the hybrid work the app opens **one router handle** and sends every session call to it:
`nativeLoadModels` (local engine, when the client route needs it) →
`nativeOpenRouter(cfg, localHandle)` → `nativeStartSession(router, …)` etc. `nativeUnload(router)`
frees the router and the local engine it owns.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Semantics |
|---|---|---|---|
| `nativeLastErrorKind(): String?` | `()Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeLastErrorKind` | Stable kind of the last error on this thread (`model_not_found`, `llm_lib_not_found`, `load`, `bad_config`, `no_engine_enabled`, `local_not_ready`, `server_not_configured`, `server_unavailable`, `throttled` (D112: the server locked this address out; the message is the sentence to show), `error`), or `null`. C: `murmur_last_error_kind` |
| `nativeCapabilities(): String` | `()Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCapabilities` | `Capabilities` JSON of this build (`local` = an ASR feature is built in, `remote` = feature `remote`). The app needs both, plus `cloudCapabilities().cloud` (D123; main screen and Developer "Native library mismatch" otherwise) |
| `nativeOpenRouter(routerConfigJson: String, localHandle: Long): Long` | `(Ljava/lang/String;J)J` | `Java_dev_murmur_core_NativeMurmurCore_nativeOpenRouter` | Takes ownership of `localHandle` (0 = none) **whatever the outcome**; Kotlin calls `NativeMurmurCore.release()` first and never unloads it. Validates the config (`RouterConfig::validate`). `0` + kind `no_engine_enabled` (both routes off) / `bad_config` |
| `nativeUpdateRouter(h: Long, routerConfigJson: String): Boolean` | `(JLjava/lang/String;)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeUpdateRouter` | `Router::update_config` (validated), applies from the next `start_session`; models are not reloaded. `false` + `bad_config` |
| `nativeProbeServer(serverConfigJson: String): String` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeProbeServer` | Blocking `HealthReport` JSON for an unsaved `ServerConfig` (Test connection; connect + hello + 3 pings). Never throws; without `remote`: `ok:false, error:"server_not_configured"`. `error:"throttled"` (D112: too many wrong keys from this address) adds `retry_after_s` when the server sent a wait |
| `nativeProbeRouter(h: Long): String` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeProbeRouter` | Blocking probe of the router's saved server; updates its circuit and `RouteStatus.health` (run after Save) |
| `nativeProbeRouterServer(h: Long, serverConfigJson: String): String` | `(JLjava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeProbeRouterServer` | `nativeProbeServer` through the router: a probe of its own server (same host, port, TLS, pin and key, whatever the timeouts) also updates its circuit and `RouteStatus.health` (D254) |
| `nativeRouteStatus(h: Long): String` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeRouteStatus` | `RouteStatus` JSON `{last: RouteInfo?, circuit: {open, reason, retry_in_ms, until_config_change}, health: HealthReport?}`; `{}` for a core handle. A `throttled` failure (D112) keeps the circuit open (`reason:"throttled"`) for at least the server's wait, with or without a fallback: no start or pre-warm reconnects inside it |
| `nativeResetCircuit(h: Long)` | `(J)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeResetCircuit` | Close the circuit breaker (Developer "Reset circuit"); no-op for a core handle |
| `nativeSetLocalLoader(h: Long, modelConfigsJson: String): Boolean` | `(JLjava/lang/String;)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeSetLocalLoader` | D24 on-demand local engine: a JSON array of `ModelConfig`s (each may carry `load_language`, as `nativeLoadModels`) tried in order (`EnginePlan.attempts`); the router loads the first that works on its failover thread when a session needs the client route and none is warm (`keep_local_warm` off, server unreachable / circuit open). `[]` removes it. `false` + `bad_config` for bad JSON or a core handle. No network |
| `nativePrewarm(h: Long): Boolean` | `(J)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativePrewarm` | D24: open the server connection ahead of a dictation (**blocking** up to the connect timeout: off Main). Does nothing with the server route off / unconfigured / circuit open / a live session; a failure opens the circuit. `false` for a core handle |

Router errors: `nativeStartSession(router)` returns `false` with kind `no_engine_enabled` /
`local_not_ready` / `server_not_configured` / `server_unavailable` (server-only and
unreachable); `nativeCommit` then returns `ERROR` whose `error` starts with the kind.
Every started router session's `CommitResult` carries `route`
(`{"engine":"local"|"remote","fallback","server","rtt_ms","queue_ms","server_core"}`).
JSON shapes are pinned by `crates/murmur-router/fixtures/*.json` (Kotlin: `RouterJsonTest`).
Libraries: `--features jni,remote` adds the WebSocket client (`murmur-remote`, rustls for
`wss://`); `tools/build-native.sh` always enables it (D123).

## Cloud STT (D18, docs/cloud-stt.md) — additive

Third-party speech-to-text, opt-in on the OpenRouter page. The app's library is
built with feature `cloud` (`murmur-cloud`: reqwest + rustls, webpki roots; `check_native_so.sh`
requires it). **Every library exports these symbols**; without `cloud` they answer "not in this build". API keys enter native
code only through `nativeSetCloudKey` / `nativeSetCloudKeyFor` / `nativeProbeCloud` (never in router JSON); Rust keeps them
in a wiped-on-drop `SecretString` and never logs or returns them (C3).

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativeSetCloudKey(h: Long, providerId: String, key: String?): Boolean` | `(JLjava/lang/String;Ljava/lang/String;)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeSetCloudKey` | `murmur_set_cloud_key` | `Router::set_cloud_key`; `null` / `""` forgets it. D28: `providerId` = `"openrouter"` (the migrated legacy OpenRouter id is accepted as an alias; any other id is ignored and returns `true`). Call after `nativeOpenRouter` and on Save / Delete. `false` + kind `error` for a core handle |
| `nativeSetCloudKeyFor(h: Long, providerJson: String, key: String?): Boolean` | `(JLjava/lang/String;Ljava/lang/String;)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeSetCloudKeyFor` | `murmur_set_cloud_key_for` | The AI server's key (D228): `{"adapter":"custom","base_url":…}`, the address the key was saved for; the router lends it to no other server, whatever its settings say, and an empty address is no server. Else D28 (kept for ABI): `providerJson` = an `OpenRouterConfig` (or a legacy OpenRouter `CloudProviderConfig`) → sets the OpenRouter key; a legacy entry of another adapter is ignored (`true`). Prefer `nativeSetCloudKey(h,"openrouter",key)`. `false` + `bad_config` (bad JSON) / `error` (core handle) |
| `nativeProbeCloud(h: Long, providerJson: String, key: String?): String` | `(JLjava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeProbeCloud` | `murmur_probe_cloud` | Blocking "Test provider": `HealthReport` (`engine:"cloud"`, `provider`, `model`, `transcript`, `latency_ms`, `cost_usd`) for an unsaved `OpenRouterConfig` (D28; the STT part is used; a legacy OpenRouter `CloudProviderConfig` is converted, any other adapter → `cloud_not_configured`, nothing sent); uploads the bundled 3 s JFK clip to openrouter.ai. `key` null = the stored key. `h = 0` = temporary router (key required). Without `cloud`: `ok:false, error:"cloud_not_configured"` |
| `nativeCloudUsage(h: Long): String` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCloudUsage` | `murmur_cloud_usage` | `CloudUsage` JSON `{month:"YYYY-MM", providers:[{provider_id, purpose?, requests, billed_audio_ms, cost_usd, cost_estimated}]}` (D28: `purpose` `"stt"` (also absent) / `"cleanup"`; one budget covers both); Kotlin persists it after each commit |
| `nativeSetCloudUsage(h: Long, usageJson: String): Boolean` | `(JLjava/lang/String;)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeSetCloudUsage` | `murmur_set_cloud_usage` | Restore persisted counters after `nativeOpenRouter` (another month's are dropped). `false` + `bad_config` on bad JSON |
| `nativeResetCloudUsage(h: Long)` | `(J)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeResetCloudUsage` | `murmur_reset_cloud_usage` | not called by the app any more |
| `nativeCloudCapabilities(): String` | `()Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCloudCapabilities` | `murmur_cloud_capabilities` | `{cloud, adapters}` of this build; the app expects `cloud:true` (Developer page warns otherwise) |
| `nativeCloudPresets(): String` | `()Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCloudPresets` | `murmur_cloud_presets` | D28: exactly one entry (OpenRouter, id `openrouter`, default model); `[]` without `cloud`. Kept for ABI; the model list comes from `nativeCloudCatalog`, `nativeCustomCleanupAddress` |

Existing natives are unchanged: `nativeOpenRouter` / `nativeUpdateRouter` accept `allow_cloud`,
`order` and `cloud` (a cloud-only config counts as an engine in a `cloud` build);
`nativeRouteStatus` adds `cloud_circuit`; `nativeCommit`'s `route` may be `engine:"cloud"` with
`provider`, `model`, `billed_audio_ms`, `cost_usd`, `cost_estimated`. New `route.fallback` values:
`cloud_not_configured`, `budget_exceeded`, `quota_exceeded`, `provider_error`. Host test:
`cargo test -p murmur-ffi --features jni,cloud --test jni_cloud` (real JVM, real router; D28: offline, see
"OpenRouter" below).

## OpenRouter (D28, docs/proposals/openrouter-only-cloud.md) — additive symbols

Kotlin uses all of them since branch `feat/or-android` (`NativeMurmurCore`: `migrateCloud` at
startup via `MurmurApp.migrateCloud` / `CloudMigration`, `setCloudCacheDir` before the router opens
and on the OpenRouter / picker pages, `cloudCatalog` + `refreshCloudCatalog` in
`ui/ModelPickerActivity`, `cloudKeyInfo` / `cleanupStatus` / `cloudNotice` / `ackCloudNotice` /
`setCloudModel` on the Cloud page and Developer status). Settings changes still go through
`nativeUpdateRouter` with the whole schema-2 config (the shell's prefs stay the source of truth),
so `nativeSetCleanup` is used only by the host test.

OpenRouter is the only cloud provider, for STT and for the opt-in text cleanup. The router
config's `cloud` is schema 2 (`cloud.openrouter.{privacy,stt,cleanup}`, plus `allow_cloud_cleanup`
and `cleanup_order` at the top level; `crates/murmur-router/fixtures/router_config_cloud.json`). A
schema-1 config given to `nativeOpenRouter` / `nativeUpdateRouter` is migrated in memory, so a
removed provider is never used. The shell still runs `nativeMigrateCloud` once to persist the
result and fix its key store. Every library exports these symbols. Without `cloud`, catalogue /
key info answer `[]` / `{"error":"cloud_not_configured"}` and `nativeCleanupStatus` says
`supported:false`.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativeMigrateCloud(devJson: String): String?` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeMigrateCloud` | `murmur_migrate_cloud` | Pure, no handle. `{"config": RouterConfig, "report": {migrated, key_from, key_to, delete_keys[], removed[{id,name,preset,adapter}], cloud_disabled, model_from, model_to, notice}}`. Persist `config`, move `murmur_cloud_<key_from>` → `murmur_cloud_<key_to>`, delete `murmur_cloud_<id>` for each `delete_keys`, show `notice` once. Idempotent (`migrated:false` for schema 2). `null` + `bad_config` on bad JSON. Fixtures: `crates/murmur-router/fixtures/migration/` |
| `nativeSetCleanup(h: Long, cleanupJson: String): Boolean` | `(JLjava/lang/String;)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeSetCleanup` | `murmur_set_cleanup` | Merge `{"allow_cloud_cleanup"?: bool, "cleanup_order"?: ["cloud","local"], "cleanup"?: CleanupConfig}` (missing = unchanged) and apply like `nativeUpdateRouter`. The consent dialog writes `cleanup.consent_host:"openrouter.ai"` + `consent_at_ms`. It is separate from STT consent. `false` + `bad_config` (bad JSON, timeout outside 800-8000, invalid model id, …) / `error` (core handle) |
| `nativeCleanupStatus(h: Long): String` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCleanupStatus` | `murmur_cleanup_status` | `CleanupStatus` `{supported, enabled, order, consent, blocked?, circuit?, model, timeout_ms, last?: {engine, model, cost_usd, cost_estimated, generation_id, ttft_ms, latency_ms}, month_cost_usd}` (`fixtures/cleanup_status.json`). `blocked` = why a call now would be refused (`cloud_cleanup_not_configured`, `circuit_open`, `auth_failed`, `quota_exceeded`, `no_private_route`). The budget is checked per call, not here |
| `nativeCloudNotice(h: Long): String?` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCloudNotice` | `murmur_cloud_notice` | The one-time migration notice of a legacy config this router migrated, else `null` |
| `nativeAckCloudNotice(h: Long)` | `(J)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeAckCloudNotice` | `murmur_ack_cloud_notice` | The notice was shown; `nativeCloudNotice` returns `null` afterwards |
| `nativeSetCloudModel(h: Long, use: String, model: String): Boolean` | `(JLjava/lang/String;Ljava/lang/String;)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeSetCloudModel` | `murmur_set_cloud_model` | `use` = `"stt"` / `"cleanup"`. Any id matching `^[a-z0-9._~/-]+(:[a-z]+)*$`, ≤ 128 chars (free text allowed, e.g. `:nitro`). Changing the model resets that use's sticky circuit. `false` + `bad_config` on an invalid id / use |
| `nativeAddTrustedRoots(certs: Array<ByteArray>)` | `([[B)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeAddTrustedRoots` | `murmur_tls::add_roots` | D162 (features `cloud` / `remote`): the DER certificates of `AndroidCAStore` (system + user-installed CAs), trusted by every native TLS client built afterwards. Sent once from a background thread right after `loadLibrary`, always (an empty array if the store can't be read): on Android a client build waits for it, up to 3 s. No network |
| `nativeSetCloudCacheDir(dir: String)` | `(Ljava/lang/String;)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeSetCloudCacheDir` | `murmur_set_cloud_cache_dir` | Call once at start with `cacheDir`. The catalogue cache is `<dir>/openrouter-catalog.json` (24 h TTL). No network |
| `nativeCloudCatalog(h: Long, use: String, query: String, filtersJson: String): String` | `(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCloudCatalog` | `murmur_cloud_catalog` (no `h`) | Picker rows (JSON array: id, name, price label, badges, …; murmur-cloud `PickerRow`) for `use`, searched by id/name. `filtersJson` `{zdr_only (default true), fast_only, free_only, stt_path}`. Served from memory, the cache or the baked snapshot; **no network**. `h` is unused (0 ok). `[]` for an unknown use / without `cloud` |
| `nativeRefreshCloudCatalog(h: Long, force: Boolean): String` | `(JZ)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeRefreshCloudCatalog` | `murmur_refresh_cloud_catalog` | **Blocking** (≤ 10 s, off Main). Fetches `/models` + `/endpoints/zdr` (+ `/models/user` with the stored key) unless the cache is fresh or `force`. Returns `{source, fetched_at_ms, snapshot_date, models, stt, cleanup, error?}`; on `error` the previous catalogue stays. Sends no user data. Call it only from the Cloud page or while a cloud use is on |
| `nativeCloudKeyInfo(h: Long): String` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCloudKeyInfo` | `murmur_cloud_key_info` | **Blocking** "Check key": `GET /api/v1/key` with the stored key → `{label, limit, limit_remaining, limit_reset, usage, usage_daily, usage_weekly, usage_monthly, is_free_tier, free_requests_remaining, checked_at_ms, warn_no_limit}` (never the key), or `{"error": code}` (`cloud_not_configured` without a key / cloud, `auth_failed`, …) |
| `nativeCustomCleanupModels(h: Long, baseUrl: String, key: String?): String` | `(JLjava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCustomCleanupModels` | — | D52 **Blocking** (≤ 8 s) "Load models" / "Test connection": `GET {baseUrl}/models` on the user's custom cleanup server with `key` (typed); else the router lends the stored `custom` key **only** when `baseUrl` is the server that key was saved for (`nativeSetCloudKeyFor`, D228; `Router::with_custom_cleanup_key`); else none. The shell never passes the stored key itself; `h` = 0 without a router (typed key only). `{"models": [ids]}` or `{"error": code, "message": text}` (never the key or URL); sends no user data |
| `nativeCustomCleanupAddress(baseUrl: String, model: String): String` | `(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCustomCleanupAddress` | — | D52, pure, no handle: the router's reading of a custom server address (`custom_server_address` + `valid_custom_model_id`): `{"url": normalised API root, "host": canonical host, "model_ok": bool}` or `{"error": "bad_base_url", "message": why, "model_ok": bool}`. The shell takes the normalised URL, the consent host and model-id validity from it and parses no URLs itself. A library without it: every address reads as unusable (rebuild the native libs) |
| `nativeOwnServerSpeech(h: Long, text: String, model: String, voice: String, speed: Float): ByteArray?` | `(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;F)[B` | `Java_dev_murmur_core_NativeMurmurCore_nativeOwnServerSpeech` | — | Read aloud, **Blocking** (connect ≤ 1 s): `POST {base}/audio/speech` (OpenAI shape: `model`, `input`, `voice` unless empty, `response_format: mp3`, `speed`) on the user's own AI server only, where `Router::own_server_speech` allows (D121: no consent; a saved key only to the host it was tested on; never OpenRouter). The MP3 bytes, or null (no router, no own server, or any failure: the shell reads with the system voice). A library without it: always the system voice |
| `nativeReadAloudChunks(text: String): String` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeReadAloudChunks` | — | Read aloud, pure, no handle: `text` as the sentence chunks the shell sends to `nativeOwnServerSpeech` one by one (`murmur_core::read_aloud::chunks`: split after `.` `!` `?` `…` and at line breaks, each ≤ 300 chars, a longer sentence cut at a comma or space), one per line (no chunk holds a line break); `""` for blank text. A library without it: the whole text as one chunk |
| `nativeServerVoices(): String` | `()Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeServerVoices` | — | Read aloud, pure, no handle: murmur-server's curated voices (`murmur_core::read_aloud::SERVER_VOICES`, D148, D151), one `id\tlabel` per line, the default first. A library without it: none (the Read aloud page shows no server voice picker) |

Behaviour (router, with `cloud`):
* Cloud cleanup runs only when the build supports it, `allow_cloud_cleanup` is on, `cloud` is
  in `cleanup_order`, cleanup consent and a key exist, its circuit is closed, and the budget
  allows the catalogue estimate. This is re-checked on **every** call, so revoking consent
  mid-dictation sends nothing. A refusal falls back to the on-device LLM (`["cloud","local"]`)
  or to the deterministic text; `fallback_reason` is then `llm_error: <code>`.
* Hard timeout `cleanup.timeout_ms` (default 2500): the commit returns the deterministic text
  (`llm_timeout`) and the stream is cancelled. The **server route never uses cloud cleanup**.
* Cloud cleanup gets the transcript, the app category, the style, the dictionary, the text
  around the cursor and the words on screen; never the app name (D138: fixed, no switches).
* `nativeCommit`'s `route` gains `llm_engine` (`local`/`cloud`/`server`), `llm_model`,
  `llm_cost_usd`. The result gains `llm` (`CleanUsage`). `nativeRouteStatus` gains
  `cleanup_circuit`. New `route.fallback` / `blocked` values: `no_private_route`,
  `cloud_cleanup_not_configured`.
* Host test: `cargo test -p murmur-ffi --features jni,cloud --test jni_cloud` (real JVM, offline:
  migration, aliasing, catalogue, cleanup gate). The network paths are tested in
  `murmur-contract-tests` against the OpenRouter mock.

## Live route + hands-free endpointing (2026-10-22) — additive

Lets the shell show "Transcribing via <route>…" **while recording** and run hands-free
endpointing (D19). Kotlin uses both since branch `android-final`: `NativeMurmurCore.startSessionInfo` / `poll`
(`DictationController` polls every 250 ms while recording; the bubble preview shows
`RouteLabel` "via phone | server | <provider> (model)" and relabels on failover; a tap
(hands-free) session sends the user's "stop after silence" pref, default 2000 ms, push-to-talk never). Every library exports both; they work on core and router handles, but only
a router handle reports `route`. Existing natives are unchanged (`nativeStartSession` still
returns a `Boolean`; Kotlin may keep using it for push-to-talk).

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativeStartSessionInfo(handle: Long, sessionConfigJson: String): String?` | `(JLjava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeStartSessionInfo` | `murmur_start_session_info` | Same as `nativeStartSession`, but returns `StartInfo` JSON `{"queued":bool,"route"?:SessionRoute}` (fixture `start_info_remote.json`), or `null` with the same last error / kind as `nativeStartSession`'s `false`. `queued` = the server accepted but has no free worker yet |
| `nativePoll(handle: Long): String` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePoll` | `murmur_poll` | Non-blocking `RouterPoll` JSON `{"partial":str\|null,"endpoint_reached":bool,"speech_ms":n,"trailing_silence_ms":n,"route"?:SessionRoute}` (fixtures `poll_*.json`). Never `null` (handle `0` = idle poll). Call it on the partial timer instead of `nativePartial`. `route` is present while a session is live and **changes** when a mid-session failure switches route (server dies → local replay; cloud error → next route); absent with no session or when every route failed (the commit will be `ERROR`) |

`SessionRoute` = `{"engine":"local"|"remote"|"cloud","provider"?,"model"?,"server"?,"fallback"?}`:
`provider` / `model` only for `cloud` (`CloudProviderConfig.id` / `.model`), `server`
(`"host:port"`) only for `remote`, `fallback` = why the first route is not the one in use (the
`route.fallback` strings). Absent fields are omitted. After the commit,
`CommitResult.route` projected the same way equals the last polled `route`.

Hands-free: send `"endpoint_silence_ms": <pref, 300-10000, default 2000>` in `SessionConfig`
**only** for hands-free sessions (omit / `null` for push-to-talk), poll with `nativePoll` on the
partial timer, and when `endpoint_reached` is `true` run the normal finish path (stop sound,
`nativeCommit`, paste) exactly as if the user had ended the session. `endpoint_reached` latches;
it is always `false` without `endpoint_silence_ms`.

## Command Mode (2026-10-28) — additive

Selected-text transforms (Windows Command Mode, `crates/murmur-core/src/command.rs`): the shell
records a raw (`raw_mode: true`) instruction with the normal session calls, then asks the
router to apply it to the selection. The prompt, the answer sanitiser and the privacy gate are
the shared Rust ones, so Android and Windows behave alike. Every library exports it.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativeCommand(h: Long, instruction: String, selected: String?): String` | `(JLjava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeCommand` | `murmur_command` | **Blocking** (LLM call, ≤ `command::DEFAULT_TIMEOUT` 25 s, plus a D24 on-demand model load when nothing else can answer). `Router::command`: the warm local engine's on-device LLM and/or OpenRouter cleanup per `cleanup_order`, consent, key, budget. A **selection** may go to OpenRouter (D138). `selected` null / blank = write at the cursor. Never null: `{"ok":true,"text":…}` (sanitised, ready to replace the selection), `{"ok":true,"answer":…}` (D86: the instruction asked a question; the answer is shown and nothing is written; no `text` key) or `{"ok":false,"kind":…,"error":…}` with `kind` ∈ `no_instruction`, `selection_too_long` (> 4000 chars), `no_llm`, `timeout`, `empty`, `backend`; `error` is user-facing text. A core handle uses its own LLM only |

## Translation (D90, 2026-11-13) — additive

Dictate in one language, paste in another (`crates/murmur-core/src/translate.rs`): the shell
records a raw (`raw_mode: true`) dictation with the normal session calls, then asks the router to
clean and translate its text in one LLM call. The prompt, the route order and the checks are the
shared Rust ones, so Android and Windows behave alike. Every library exports it. A library built
before it throws `UnsatisfiedLinkError`; Kotlin treats that as `no_llm`.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativeTranslate(h: Long, requestJson: String): String` | `(JLjava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeTranslate` | — | **Blocking** (LLM calls, ≤ `translate::DEFAULT_TIMEOUT` 25 s, plus a D24 on-demand model load when nothing else can answer). The request is `{"text","source"?,"target"?,"installed"?,"dictionary"?}`: the dictation's text, its language when known (ISO 639-1), the target language (missing or empty = automatic: the first of `installed`, the keyboard languages, that is not the dictation's language, or with no known language the first one written in another script than the text, D58; none = `no_target`, never a guess) and the user's `Dictionary`. `Router::translate`: the dictation cleanup route (`cleanup_order`, server included), with the server and cloud hops tried **before** the on-device LLM; each hop keeps its own consent, key, budget and circuit checks (the cloud gate, D52/D78). A server gets it only when it lists `"translate"`. D65's script check is off for this task. Never null: `{"ok":true,"text":…,"target":…,"on_device":…}` (ready to paste; `target` = the language it is in, `on_device` = only the on-device LLM could answer, which the shells flag as lower quality) or `{"ok":false,"kind":…,"error":…}` with `kind` ∈ `no_text`, `text_too_long` (> 4000 chars), `no_target`, `no_llm`, `timeout`, `empty`, `not_translated` (no hop's answer was in the target's script; a refused answer falls through to the next hop, and this object also has `"target"`, the language asked for, and `"target_name"`, its English name as the core says it), `backend`; `error` is user-facing text. Wire vectors: `crates/murmur-core/fixtures/translate/translate_results.json`. A core handle uses its own LLM only |

## Plugins (2026-12-07) — additive

Plugins (voice actions, D124–D139; docs/proposals/android-plugins.md): the shell keeps the PC's
`voice_actions` block as one opaque string (pref `voice_actions` in `murmur_settings`) and never
parses the graph. The model, validation, D133 migration, envelope and webhook POST are the shared
Rust ones (`crates/murmur-ffi/src/plugins_api.rs` over `murmur_core::actions`,
`murmur_router::webhook` and `murmur_cloud::webhook`), so a plugin made on either platform loads
and saves byte for byte on the other. Every library exports them; the POST needs `cloud`.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativePluginsSummary(actionsJson: String): String` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePluginsSummary` | — | Pure, no handle. `""` = none. `{"ok":true,"items":[{"id","name","enabled","sink_kind","system","skip_ui","url","body","key_header","confirm","host","has_ai","template","use_when","ai","runnable_here","editable_here","problem","json"}]}` in list order after the D133 split (`sink_kind` ∈ `paste`, `webhook`, `popup`, `tasker`, `system`, `script`, `""`; `system` = a `system` output's app, `calendar\|timer\|alarm\|contact\|email\|sms`, else `""` (D169); `skip_ui` = it sets an alarm without opening the clock app (D182); `body` = a webhook's JSON body template, `""` = the envelope, and `confirm` = ask before sending (D210); `key_header` = the header a webhook sends its key in, `""` = none (D256; the key is never in the block); `use_when` = the one-line "Use when…" Auto reads (D170), `""` = none; `runs_on` = `""` (what I say) or `selection` (the selected text, D187); `ai` = `{prompt, fields:[{name, hint?, contact?}]}` as a string, `""` = none; `problem` = the badge, `""` when it runs here; `json` = the plugin as saved, for `nativePluginRun`), or `{"ok":false,"error"}` |
| `nativePluginsSave(actionsJson: String, editJson: String): String` | `(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePluginsSave` | — | Pure, no handle. One edit: `{"op":"put","id"?,"name","enabled","sink":"paste\|webhook\|popup\|tasker\|system","system"?,"skip_ui"?,"url"?,"body"?,"key_header"?,"key"?,"confirm"?,"template"?,"use_when"?,"ai"?}` (D210: `body` = a webhook's JSON body template, refused unless it is JSON with known placeholders; `confirm` = ask before sending, absent = unchanged) (D190: a `runs_on` is ignored; an edited plugin keeps the one an older build saved) (`skip_ui` = true to set without opening the clock, D182) (`use_when` = the "Use when…" line; absent = cleared) (`ai` = `{prompt, fields}`, at least one field, or absent = no AI step) (no or unknown `id` = new, `va_xxxx`, trigger `hold` with no chord), `{"op":"delete","id"}`, `{"op":"enable","id","enabled"}`. Only a linear plugin (one paste / webhook / pop-up / Tasker / phone-app output, optionally after one AI step) can be `put`. URL checked by `webhook::check_url_with_key` (`https://` only with a `key_header`; `key`, as typed, is only checked and never in the result; D256). `{"ok":true,"json":<new block>,"id"}` or `{"ok":false,"error"}` (never the URL's query) |
| `nativePluginsExport(actionsJson: String): String` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePluginsExport` | — | Pure, no handle (D155). The saved block as a plugins file: `{"ok":true,"file"}` (`{"format":"murmur-plugins","version":1,"voice_actions":{…}}`, `murmur_core::plugins_file`, webhook URLs included) or `{"ok":false,"error"}` |
| `nativePluginsImportPreview(actionsJson: String, fileText: String, server: Boolean): String` | `(Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePluginsImportPreview` | — | Pure, no handle. `server` = `fileText` is the server's plugins file (`nativeServerPlugins`, D224), not one the person opened: every plugin arrives off, and one saved here without an update has only `skip`. `{"ok":true,"rows":[{"id","name","match","existing_id","existing_name","choice","choices","switches_off","undoes_edits",…}]}` in file order, each with the entries of a `nativePluginsSummary` item (`switches_off` = a replace turns off the saved one, which is on: its script or address changed; `undoes_edits` = a replace undoes changes made here to a plugin from the server) (`match` ∈ `new`, `same_id`, `same_name`; `choice` = the default, first of `choices` ⊂ `add`, `replace`, `keep_both`, `skip`; `problem` = the list badge, imported anyway) or `{"ok":false,"error"}` (a newer file: "…Update Murmur to import it.") |
| `nativePluginsImportApply(actionsJson: String, fileText: String, choicesJson: String, server: Boolean): String` | `(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePluginsImportApply` | — | Pure, no handle. Merges by `{"<id>":"<choice>"}` (missing = default, or `skip` with `server`, as in the preview); never deletes a saved plugin except one a `replace` takes the place of. `{"ok":true,"json":<new block>,"imported":n}` or `{"ok":false,"error"}` (nothing changed) |
| `nativePluginRun(pluginJson: String, text: String, raw: String, app: String, nowMs: Long, fieldsJson: String, sendJson: String): String` | `(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePluginRun` | — | **Blocking** for a webhook (one POST, ≤ 10 s, no redirects, no retry; http:// allowed, D116). `fieldsJson` = the `fields` object `nativePluginInterpret` read (`""` = none; a plugin with an AI step fails without them). `sendJson` = `{"id","timezone","key"?,"key_address"?}` (D256): the capture's UUID and the phone's IANA time zone for a body template (`{{id}}`, `{{timezone}}`; `{{source}}` is `android`), and the plugin's saved key with the address it was entered for; a `key_header` without a key for this address sends nothing ("Add the key for <name>"). `{"outcome":"paste"\|"popup","text"}` (the shell pastes / shows it; a pop-up after an AI step gets `name: value` lines), `{"outcome":"tasker","body"}` (the shell broadcasts envelope `body` to Tasker, D165), `{"outcome":"system","action","skip_ui","body"}` (the shell opens phone app `action` pre-filled from `body`'s fields, D169; `skip_ui`: sets it without opening the app where it can, D182), `{"outcome":"sent","message":"Sent to <name>"}` or `{"outcome":"failed","message"}` (`Webhook failed (HTTP 500)`, `… can't run on this phone: Windows only`, `Plugin was removed or changed`). The body is the D105 envelope (with `fields` after an AI step, the PC's bytes); the same arguments send the same bytes (Send again) |
| `nativePluginInterpret(handle: Long, aiJson: String, text: String, nowMs: Long, offsetMin: Int): String` | `(JLjava/lang/String;Ljava/lang/String;JI)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePluginInterpret` | — | **Blocking** (one LLM call, ≤ 8 s, plus a possible model load). The AI step `aiJson` (`{prompt, fields}`: a summary item's `ai`, or the editor's unsaved one for Preview) reads its fields out of `text` on Command Mode's engine (D128, `Router::interpret`; "today" = `nowMs` in a zone `offsetMin` ahead of UTC). `{"ok":true,"fields":{…}}` or `{"ok":false,"error":"AI couldn't read fields: …"}` (never the text or the answer) |
| `nativePluginRoute(handle: Long, actionsJson: String, text: String, nowMs: Long, offsetMin: Int): String` | `(JLjava/lang/String;Ljava/lang/String;JI)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativePluginRoute` | — | **Blocking** (as `nativePluginInterpret`: one AI step on Command Mode's engine). Auto (D170): which plugin of the saved block `actionsJson` that runs on the phone (on, runnable, not a selected-text plugin, D187) `text` is for, given each plugin's name, "Use when…" line and AI fields. `{"ok":true,"id":<id>\|null,"fields":{…}\|null}` (`id` null = none fits: a normal dictation; `fields` = the picked plugin's AI step fields, passed to `nativePluginRun` as `fieldsJson` so its own AI step is skipped) or `{"ok":false,"error":"AI couldn't read fields: …"}` (never the text or the answer) |

## Benchmark (2026-10-31) — additive

On-device benchmark hook for the debug-only `BenchActivity`. Every
library exports it; only debug builds call it. No network, and no text but the
request's own.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativeBenchClean(h: Long, requestJson: String): String` | `(JLjava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeBenchClean` | — | **Blocking** (one LLM call). The request is `{"mode":"prod"\|"v4c","input","context":FieldContext,"session":SessionConfig}`, run on a **core** handle's on-device LLM. `prod` runs `murmur_core::refinish` on `input` (the product's text path) and returns `output`, `status` and `fallback_reason`. `v4c` sends the raw transcript with prompt v4c to the LLM once, with no guard. Both return `llm_raw`, `llm_error`, `llm_ms`, `llm_calls`, `wall_ms` and `llm_info`. Never null; on failure, or for a router handle, it returns `{"error":…}` |

## Load timings and LLM keep (Load 3, 2026-11-05) — additive

A language switch reloads the speech model (D33 decision 4, D37) but not the on-device LLM, and
each load reports how long it took. Every library exports them. A library built before them
throws `UnsatisfiedLinkError`; Kotlin treats that as "no timings" / "nothing kept".

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativeLastLoadTimings(): String?` | `()Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeLastLoadTimings` | — | This thread's last successful `nativeLoadModels`: `{"total_ms","models":[{"kind":"asr"\|"lid"\|"llm","language"?,"backend","ms","phases"?:[{"name","ms"}],"reused"?:true}]}` (`murmur_core::load_timings`); sherpa phases `files`, `model_type`, `vocab`, `beam_sessions`, `greedy_sessions` (each on its own thread), `sessions` (wall); LLM phases `model`, `warm`. Null before the first load. No paths, no text |
| `nativeKeepLlm(h: Long): Boolean` | `(J)Z` | `Java_dev_murmur_core_NativeMurmurCore_nativeKeepLlm` | — | Hold handle `h`'s own on-device LLM (a core's, or a router's warm local engine's: `MurmurCore::keep_llm`) so the next load with the same `llm_path`, `threads` and `llm_lib` (`nativeLoadModels` or the router's on-demand loader) reuses it instead of loading it again (its timing says `"reused":true`); returns whether `h` had one. Call it **before** `nativeUnload(h)`. A load takes a kept LLM out first (one that does not match is freed at once); a load whose speech model fails puts it back for the retry. False for a null handle |
| `nativeReleaseKeptLlm()` | `()V` | `Java_dev_murmur_core_NativeMurmurCore_nativeReleaseKeptLlm` | — | Free a kept LLM now (low-memory unload, or a load that did not take it). Blocking: may free a model |

## Start on the phone only (D55, 2026-11-05) — additive

A dictation recorded while the phone's speech model was loading is transcribed on the phone once
it is loaded, never by the server or the cloud (owner decision 2026-11-05, D55). Every library
exports it. A library built before it throws `UnsatisfiedLinkError`; Kotlin then refuses the
start on a router handle (`local_not_ready`) rather than letting the route order pick the server.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | C ABI | Semantics |
|---|---|---|---|---|
| `nativeStartSessionLocal(handle: Long, sessionConfigJson: String): String?` | `(JLjava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeStartSessionLocal` | — | `nativeStartSessionInfo` on the client route alone (`Router::start_session_local`), whatever the route order: no server or cloud session, no fallback hop. A cold local engine with an on-demand loader loads and replays as in D24 (`loading`); without a local engine (or with the client route off) it returns `null` with kind `local_not_ready`. Cleanup follows the cleanup order. A core handle starts as `nativeStartSessionInfo` |

## Meeting transcription (D44, D46, 2026-11-02) — additive

A recording of any length (Calls page: a call recording) through `murmur_core::meeting`
(`crates/murmur-ffi/src/meeting_api.rs`). A **job** owns its own engine handle:
`nativeMeetingOpen` takes over a handle from `nativeLoadModels` (Calls: on-device only) or
`nativeOpenRouter`, so the job never shares a session with the dictation engine. Each chunk
(8-30 s, cut at pauses) is one ordinary dictation with the job's `SessionConfig`. Audio is
16 kHz mono PCM16, pushed in order in blocks of any size. Every library exports these symbols.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Semantics |
|---|---|---|---|
| `nativeMeetingOpen(engine: Long, sessionConfigJson: String, paramsJson: String?): Long` | `(JLjava/lang/String;Ljava/lang/String;)J` | `Java_dev_murmur_core_NativeMurmurCore_nativeMeetingOpen` | Takes ownership of `engine` **whatever the outcome** (Kotlin calls `NativeMurmurCore.release()` first). `paramsJson` = `MeetingParams` (`null` / `{}` = defaults: pause 800 ms, chunks 8-30 s, 3 failed chunks in a row abort). Returns the job handle, or `0` + kind `bad_config` |
| `nativeMeetingSetTotal(m: Long, samples: Long)` | `(JJ)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeMeetingSetTotal` | Length of the recording in 16 kHz samples, for `total_ms` in the progress |
| `nativeMeetingPush(m: Long, pcm: ShortArray, length: Int): String?` | `(J[SI)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeMeetingPush` | **Blocking** while a chunk transcribes. JSON array of the `Segment`s the push closed (`[{start_ms,end_ms,text,language?,engine?,error?}]`, often `[]`), or `null` + kind `cancelled` / `failed` (`max_consecutive_errors` chunks failed) |
| `nativeMeetingFinish(m: Long): String?` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeMeetingFinish` | **Blocking.** End of the recording: the last segments, as `nativeMeetingPush` |
| `nativeMeetingProgress(m: Long): String` | `(J)Ljava/lang/String;` | `Java_dev_murmur_core_NativeMurmurCore_nativeMeetingProgress` | Non-blocking `Progress` `{done_ms, received_ms, total_ms?, segments}` as of the last push; `{}` for `0` |
| `nativeMeetingCancel(m: Long)` | `(J)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeMeetingCancel` | Non-blocking, any thread: no new chunk starts and the chunk in flight is aborted; the running push / finish returns `null` + `cancelled` |
| `nativeMeetingClose(m: Long)` | `(J)V` | `Java_dev_murmur_core_NativeMurmurCore_nativeMeetingClose` | Frees the job and its engine. Never while another call on `m` runs (Kotlin: `NativeMeeting` closes on the job thread after the last push and serialises `cancel` against it). `0` is a no-op |

Host test: `cargo test -p murmur-ffi --features jni --test jni_meeting` (real JVM, mock ASR).

## Admin API (D39, "Users & keys") — additive

The owner manages the server's named keys from Settings → Your server → Users & keys. A
separate class, **`dev.murmur.admin.NativeAdmin`** (Kotlin `object` + `@JvmStatic external`,
`app/src/main/java/dev/murmur/admin/NativeAdmin.kt`), so the second C parameter is again a
`jclass`. Rust: `crates/murmur-ffi/src/jni_admin.rs` over `admin_api.rs` (feature **`admin`** =
`remote` + `murmur_remote::admin::AdminClient`); `tools/build-native.sh` enables it; a library built without it has none of these symbols (Kotlin treats
`UnsatisfiedLinkError` as "not in this build"). `serverConfigJson` is the saved
`ServerConfig` (as for `nativeProbeServer`). The four key calls are **blocking** (one HTTP request,
≤ 15 s) and never return null. Answer: `{"ok":true,"value":…}` or
`{"ok":false,"code":…,"message":…}` with `code` from `murmur_protocol::admin::code`
(`forbidden` = not an admin key: Kotlin hides the page; `throttled` = the server locked this
address out after wrong keys (D112), with `"retry_after_s":N` when it sent a wait). Nothing is logged; the Rust copy of
an answer is wiped after it is handed to Java.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Semantics |
|---|---|---|---|
| `nativeAdminWhoami(serverConfigJson: String): String` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeAdminWhoami` | `GET /v1/whoami` → `value` = `{id, name, admin}` |
| `nativeAdminListKeys(serverConfigJson: String): String` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeAdminListKeys` | `GET /v1/admin/keys` → `value` = `{keys:[KeyView]}` (usage incl. `downloads`, `download_bytes`; `current` = this key) |
| `nativeAdminCreateKey(serverConfigJson: String, name: String, admin: Boolean): String` | `(Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeAdminCreateKey` | `POST /v1/admin/keys` → `value` = `{key, secret}`. The **secret** is shown once and never stored or logged by the app |
| `nativeAdminRevokeKey(serverConfigJson: String, id: String): String` | `(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeAdminRevokeKey` | `DELETE /v1/admin/keys/{id}` → `value` = `{key}`; `last_admin` for the last admin key |

**Team dictionary** (same class and envelope; `murmur_protocol::dictionary`, client side
`murmur_remote::team_dict`). The server's shared word list: any key reads it, admin keys edit it.
`cachePath` is the app's cache file (`filesDir/team-dictionary.json`), which holds the last list
with its server (`host:port`) and ETag, never the key; another server's cache reads as empty.
Entries are `{word, replacement?}` (a personal `DictEntry` without `isSnippet`), already
filtered to term-like words (≤ 64 characters, ≤ 6 words, no control or markup characters). The
app merges them under the personal dictionary with `TeamDictionary.merge` (vectors:
`crates/murmur-core/fixtures/team-dictionary/merge.json`). `nativeTeamDictionaryCached` is
local file I/O only; the other three are **blocking** (one HTTP request, ≤ 15 s).

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Semantics |
|---|---|---|---|
| `nativeTeamDictionaryCached(serverConfigJson: String, cachePath: String): String` | `(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeTeamDictionaryCached` | No network → `value` = `{entries}` cached for this server (empty when none) |
| `nativeTeamDictionaryRefresh(serverConfigJson: String, cachePath: String): String` | `(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeTeamDictionaryRefresh` | `GET /v1/dictionary` with `If-None-Match` → always `ok` with `value` = `{entries, changed, error?:{code,message}}`: `entries` is the list to use (fresh; the cache on 304 or when the server can't be reached; empty and the cache deleted for `auth_off` / `unsupported`). Only a bad config is `ok:false` |
| `nativeTeamDictionaryAdd(serverConfigJson: String, cachePath: String, word: String, replacement: String): String` | `(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeTeamDictionaryAdd` | `POST /v1/admin/dictionary` (empty `replacement` = a plain word; the same word, case and spacing ignored, is replaced) → `value` = `{entries}`, also cached; `forbidden`, `bad_request` (message says why), `too_many` |
| `nativeTeamDictionaryRemove(serverConfigJson: String, cachePath: String, word: String): String` | `(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeTeamDictionaryRemove` | `DELETE /v1/admin/dictionary` → `value` = `{entries}`, also cached; `forbidden`, `not_found` |
| `nativeServerSpeech(serverConfigJson: String, text: String, voice: String, lang: String, speed: Float): ByteArray?` | `(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;F)[B` | `Java_dev_murmur_admin_NativeAdmin_nativeServerSpeech` | D151 Read aloud, **blocking**: `POST /v1/audio/speech` (`input`, `voice` and `language` unless empty, `response_format: wav`, `speed`) → the WAV bytes, or null (no host or token saved: nothing sent; any failure). Not the JSON envelope |

**Plugins from the server** (D224, same class and envelope; `murmur_protocol::plugins`): the plugins
file the server's admin offers. `cachePath` = one app-private file, never backed up.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Semantics |
|---|---|---|---|
| `nativeServerPlugins(serverConfigJson: String, cachePath: String, fetch: Boolean): String` | `(Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeServerPlugins` | `fetch` = true: **blocking**, `GET /v1/plugins` with `If-None-Match`; false: the cached copy, no network. `value` = `{file, error?:{code,message}}`: `file` = the text for `nativePluginsImportPreview` / `Apply` with `server` = true, holding no plugins when the server has none. When the server can't be reached or its file can't be read: the last good copy and the `error`. `unauthorized` drops the cache. Only a bad config is `ok:false` |

**Set up with my organization** (D225, same class and envelope; `crates/murmur-ffi/src/org_api.rs`
over `murmur_remote::org_connect` / `org_setup`, the decisions the Windows app uses too, D222).

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Semantics |
|---|---|---|---|
| `nativeOrg(request: String): String` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_admin_NativeAdmin_nativeOrg` | One call, named by `do` (below). An error's `message` is the line to show as it is; `code` is one of `murmur_protocol::admin::code`, `plaintext` (a public address without TLS: nothing was sent, ask, then `plain_ok`), `ai_plaintext` (the AI server is at one and got nothing: `message` is its address, not a line; ask, then `ai_plain_ok`), `no_setup`, or empty |

`state` is the path of a private file (`filesDir/organization.json`: the server whose setup was
applied, its name, whether the speech model is still missing).
`server` and `saved` are the saved `ServerConfig`, `to` the typed one.

| `do` | Other fields | `value` |
|---|---|---|
| `split` | `address` | `{host, port}` for the app's own fields; port 0 = not a port |
| `view` | `server`, `host` (as stored, with its scheme), `state` | `{address, applied, name, model_pending}`; no network. `applied` and `model_pending` are about this server only |
| `connect` | `form` = `{address, key, fingerprint, plain_ok, ai_plain_ok}`, `to`, `saved`, `saved_ai` (the address of the app's AI server, empty = none), `ai_key_saved` (the app has a key for an AI server) | **Blocking.** `{token, tls_pin_sha256, ai_key, ai_line, ai_url}`. `key` empty = the saved one, only for the same server. `plain_ok` counts only while it equals `address`, `ai_plain_ok` only for that AI server's address; `saved_ai` isn't asked about. `token` = the Murmur key to save. `ai_key` = the key to save for `ai_url` (as the app saves it): the one that connected, when the server says that it is for that one too, else null. With `ai_key_saved` only a typed one |
| `test_ai` | `url`, `key` = `connect`'s `ai_url` and `ai_key`, once they are saved | **Blocking**, 8 s at most. `{note}`: the line to show when the AI server doesn't work with that key, else empty. Needs feature `cloud` |
| `move_ai` | `custom` = the saved `custom_cleanup`, `url` | `custom_cleanup` at the new address; the saved key's consent stays with its host |
| `next` | `server`, `state`, `again`, `now` (`{function: engine}`), `runs` (`{function: [engine]}` this app has) | **Blocking.** `{applies, setup, engines}`: `engines` = only the choices to change; `applies` false = applied before, only say what is still to do |
| `applied` | `server`, `state`, `setup` | `{}`. After the app saved the settings, never without a `setup` |
| `model` | `server`, `state` | **Blocking.** `{}` = nothing to install, else `{id, hebrew, models}`; `id` null = the setup names a folder on a PC, so pick from `models`. `hebrew` = ids of `models` for Hebrew on this phone, empty = none wanted: take the first the phone can run too, unless the first model is for Hebrew (D242). Needs feature `library` |
| `installed` | `state` | `{}`. The models are in use |
| `forget` | `state` | `{}`. The app's settings are back to its defaults: no setup is applied |

## Model library (D41, 2026-10-31) — additive

Model downloads from the set server's library (D40), wrapping `murmur_remote::library` like the
Windows app. A null `server` means the app's own list (`murmur_core::catalogue`, D238), whose files
come from huggingface.co. The natives live on their own class, **`dev.murmur.server.ServerLibraryNative`**
(`object` + `@JvmStatic external`); the
library exports them only with cargo feature `library` (`tools/build-native.sh`).
Both calls are
**blocking** (worker thread). Results are never null; a failure is
`{"ok":false,"error":<kind>,"message":…}` with `kind` ∈ `bad_config`, `not_configured`,
`network`, `auth`, `not_found`, `unavailable`, `protocol`, `mismatch`, `io`, `cancelled`,
`throttled` (D112 lockout; adds `"retry_after_s":N` when the server sent a wait, and a download
keeps its `part`). The key never appears in a result.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Semantics |
|---|---|---|---|
| `nativeList(server: String?): String` | `(Ljava/lang/String;)Ljava/lang/String;` | `Java_dev_murmur_server_ServerLibraryNative_nativeList` | `server` = `ServerConfig` JSON (`DevSettings.toServerConfigJson`). `GET /v1/models` → `{"ok":true,"models":[{id,title,kind,language?,catalogue_id?,engine?,files:[{name,size,sha256}]}]}` (`murmur_protocol::library`; entries with unsafe ids / names / hashes dropped). Null: the own list's speech models that need no graphics chip, in the same shape plus `about` ("English · fast and accurate") and `fit` (the machine-class row, D117), without any network |
| `nativeDownload(server: String?, modelId: String, file: String, dest: String, part: String, listener: Any?): String` | `(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;` | `Java_dev_murmur_server_ServerLibraryNative_nativeDownload` | One file (`file` = `{name,size,sha256}` JSON: the built-in pin for a catalogue copy, the listing for a custom model) into `dest` through `part` → `{"ok":true}`. Resumable: a network error / stall / short body keeps `part` and the next call sends `Range` + `If-Range`; `cancelled` and `mismatch` delete it; `dest` appears only verified, and a `dest` already holding the expected bytes is kept without a request. `listener` (nullable): `onProgress(Long)` = bytes of this file on disk (≤ 4/s), `isCancelled(): Boolean` polled between chunks; a listener method that throws is cleared (a throwing `isCancelled` counts as false). Null `server`: `modelId` and `file` must be of the own list (else `bad_config`), and `cancelled` keeps `part` too |

## App updates (D233) — additive

A newer APK from the set server (`murmur_remote::updates`, the Windows app's own code), on class
**`dev.murmur.server.AppUpdateNative`** (`object` + `@JvmStatic external`), with cargo feature
`library`. All three are **blocking** and never return null. A failure is the model library's
`{"ok":false,"error":<kind>,"message":…}`, except that `message` is one line to show as it is and
`detail` has the raw words for the log. The
public key is built in; there is no argument for one, and without a key `nativeCheck` asks nobody.

| Kotlin (`@JvmStatic external`) | JNI descriptor | C symbol | Semantics |
|---|---|---|---|
| `nativeCheck(server: String, cache: String, current: String, fetch: Boolean): String` | `(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;` | `Java_dev_murmur_server_AppUpdateNative_nativeCheck` | `fetch` = true: `GET /v1/updates`, and the answer is kept in the private file `cache`; false: only what is kept, no network. Either way it is verified now. `{"ok":true}` = nothing for this app; with `"update":{version,notes:[…],file:{name,size,sha256}}` = a signed release newer than `current` with an `android-arm64` file. `"refused":<why>` = there is a release, but not one of ours. A server that gave no answer, or anything but one or a 404, is `ok:false`, with what was kept still in `update` |
| `nativeDownload(server: String, file: String, dest: String, part: String, listener: Any?): String` | `(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;` | `Java_dev_murmur_server_AppUpdateNative_nativeDownload` | `file` as `nativeCheck` gave it, into `dest` through `part`, with the resume, checks and `listener` of the library's `nativeDownload`; a cancelled one keeps `part` |
| `nativeCopy(file: String, src: String, to: OutputStream): String` | `(Ljava/lang/String;Ljava/lang/String;Ljava/io/OutputStream;)Ljava/lang/String;` | `Java_dev_murmur_server_AppUpdateNative_nativeCopy` | Writes `src` to `to` (Android's install session) and hashes the same bytes. Anything but `{"ok":true}`: throw the session away |

## Threading: blocking vs non-blocking (review C2)

Kotlin must never call a **blocking** native on the main thread.

| Blocking (worker thread / `Dispatchers.IO`) | Non-blocking (any thread, incl. main and the AudioRecord thread) |
|---|---|
| `nativeLoadModels` (model load), `nativeReleaseKeptLlm` (may free a model) | `nativePushAudio` (never waits; a mid-session failover connects on a native helper thread) |
| `nativeStartSession`, `nativeStartSessionInfo` (server route: TCP + TLS + WebSocket hello, up to `connect_timeout_ms`; local: may wait for the previous commit's worker) | `nativePoll`, `nativePartial`, `nativeSetContext` |
| `nativeCommit` (ASR + LLM; server/cloud round trip) | `nativeCancel` (also aborts a commit running on another thread, see below) |
| `nativeProbeServer`, `nativeProbeRouter`, `nativeProbeRouterServer`, `nativeProbeCloud`, `nativePrewarm` (D24) | `nativeRouteStatus`, `nativeCapabilities`, `nativeCloudCapabilities`, `nativeCloudPresets`, `nativeLastError*`, `nativeLastLoadTimings`, `nativeKeepLlm` |
| `nativeUnload` (joins the engine worker; waits for a running commit) | `nativeOpenRouter`, `nativeUpdateRouter`, `nativeResetCircuit`, `nativeSetLocalLoader` (no network; the load itself runs later on a router thread) |
| `nativeRefreshCloudCatalog`, `nativeCloudKeyInfo` (D28, network), `nativeCustomCleanupModels` (D52, network), `nativeOwnServerSpeech` (network), `nativeCommand` (LLM), `nativeBenchClean` (LLM), `nativeMeetingPush`, `nativeMeetingFinish` (ASR per chunk), `nativeMeetingClose` (frees the engine), all of `AppUpdateNative` | `nativeMeetingOpen`, `nativeMeetingSetTotal`, `nativeMeetingProgress`, `nativeMeetingCancel`, `nativeSetCloudKey`, `nativeSetCloudKeyFor`, `nativeCloudUsage`, `nativeSetCloudUsage`, `nativeResetCloudUsage`, `nativeMigrateCloud`, `nativeSetCleanup`, `nativeCleanupStatus`, `nativeCloudNotice`, `nativeAckCloudNotice`, `nativeSetCloudModel`, `nativeSetCloudCacheDir`, `nativeCloudCatalog` |

Session semantics (2026-10-22, review fixes):

* `nativeCancel(h)` with no open session aborts a `nativeCommit` running on another thread:
  that commit returns at once with `{"status":"ERROR","error":"cancelled"…}`, the engine is
  told to stop (local ASR aborted, server sent `cancel`), and no fallback route is tried.
  `nativeStartSession*` only cancels the open session, never a commit still running for the
  previous dictation (hands-free back-to-back).
* A mid-session failover (server dies → next route) runs off the calling thread: while it
  connects, `nativePoll`'s `route` already names the route being switched to and `partial`
  is `null`; all audio pushed meanwhile reaches the new route.
* `nativeUpdateRouter` / `nativeSetCloudKey*` re-check the live session: fallback hops the new
  config no longer allows (toggle off, cloud not in `order`, consent revoked, key removed or
  re-bound) are dropped, and a live **cloud** session that is no longer allowed switches to the
  next allowed route immediately (a running server session keeps its route until the next
  session).
* Cloud keys are bound to the provider's base-URL host + adapter: a config that changes either
  (or removes the provider) drops the key in native code. Kotlin must also delete the stored
  key in that case and ask for it again; it must not re-send the old key for the new host.
* Base URLs are parsed with the `url` crate (reqwest's parser): `\`, whitespace, control
  characters and any userinfo are refused (`bad_config`). `CloudSettings.kt`'s mirror must
  give the same answers as `crates/murmur-router/tests/url_parse.rs`.
* `ws://` to the user's own server is allowed at any address, public ones included (D111).
* `http://` (cloud) to a **name** is decided by its resolved addresses: every
  address must be loopback / private / link-local, or a VPN address (100.64/10, fd7a:115c:a1e0::/48)
  reached through a VPN interface; otherwise `connect_failed` "plaintext refused" (use TLS).

## JSON payloads Kotlin sends (see `CoreJson.kt`, pinned by `CoreJsonTest`)

```jsonc
// ModelConfig
{"asr_backend":"whisper" /* or "parakeet" (asr_path = model dir) or {"mock":{"text":"…"}} */, "asr_path":"/data/user/0/dev.murmur/files/models/ggml-base-q5_1.bin",
 "llm_path":null /* or ".../files/llm/qwen2.5-0.5b-instruct-q4_k_m.gguf" when AI cleanup is on */,
 "llm_lib":null /* default lookup; host tests pass a path */, "threads":4}
// ModelConfig while the dictation language routes to a Hebrew model (H5): only that model loads
{"asr_backend":"whisper", "asr_path":"…/ggml-base-q5_1.bin", "llm_path":null, "llm_lib":null, "threads":4,
 "languages":{"he":{"asr_backend":"sherpa_online" /* or "parakeet" */, "asr_path":"…/files/hebrew/zipformer-he"}},
 "load_language":"he"}
// SessionConfig
{"languages":["en"], "dictionary":[{"word":"tailscail","replacement":"Tailscale","isSnippet":false}],
 "styles":{"personal":"formal","work":"formal","email":"formal","other":"formal"},
 "cleanup_level":"none", "raw_mode":false, "max_samples":4800000, "platform":"android",
 "partial_interval_ms":null, "llm_timeout_ms":1500,
 "vad":true, "hallucination_guard":true, "spoken_cleanup":true /* user pref */, "llm_prefill":true}
// FieldContext
{"app_id":"com.Slack","url_host":"","app_category":"work_chat","before":"…≤500","selected":"","after":"…≤500","screen_words":[]}
```

`CommitResult` as Kotlin parses it:
`{"status":"FORMATTED|RAW_TRANSCRIPT|EMPTY|ERROR","asr_text","final_text","language"?,
"timings":{"audio_ms","asr_ms","llm_ms","postprocess_ms","total_ms","dropped_samples"},
"press_enter","fallback_reason"?,"truncated","error"?, "segments":[{"text"}|{"key":"Enter|Tab|Break"}],
"plain_text","empty_reason"?, "route"?}`. Kotlin pastes `segments` (not `final_text` +
`press_enter`), stores `plain_text` in history, and shows `empty_reason`. If the status is
unknown or the JSON is malformed, Kotlin treats the result as `ERROR`.

## Rust skeleton

```rust
#[cfg(feature = "jni")]
mod jni_api {
    use jni::{JNIEnv, objects::{JClass, JString, JShortArray}, sys::{jlong, jboolean, jint, jstring}};
    #[no_mangle]
    pub extern "system" fn Java_dev_murmur_core_NativeMurmurCore_nativeLoadModels(
        mut env: JNIEnv, _c: JClass, cfg: JString) -> jlong { /* catch_unwind, serde_json::from_str, Box::into_raw */ }
    // … one fn per row above
}
```

Android-specific notes for the Rust side:
- `threads`: the shell sends `min(4, availableProcessors/2)`. Don't call
  `default_threads()` on Android, because big.LITTLE makes `available_parallelism` misleading.
- The model path always points to app-private storage (`filesDir/models/`, which the
  SAF import screen copies into). The core needs no Android storage APIs.
- LLM plugin: with `llm_path` set, `libmurmur_ffi.so` must be built with feature `llm`
  (`tools/build-native.sh --whisper --llm`), and `libmurmur_llm.so` ships next to it. Kotlin
  calls `System.loadLibrary("murmur_llm")` before `nativeLoadModels`, so the core's bare-name
  `dlopen("libmurmur_llm.so")` resolves to the already-loaded library (jniLibs aren't
  extracted to disk, so there is no path to pass). A missing plugin fails `load_models`;
  the shell then reloads ASR-only.
- Network (D17/D18/D123/D233): the APK has `INTERNET`, and `ACCESS_NETWORK_STATE` to know mobile data
  before an app update; no other network permission
  (`verify<BT>OnlyInternetPermission`); its library is built with `remote` and `cloud`.
- Parakeet (`asr_backend:"parakeet"`): Kotlin sets `TMPDIR` to `cacheDir` before
  `nativeLoadModels` (hotword `bpe.vocab`); `libsherpa-onnx-c-api.so` + `libonnxruntime.so`
  ship next to `libmurmur_ffi.so` and resolve from the app's lib dir.
