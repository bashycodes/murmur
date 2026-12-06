# Plugins on Android: design

Status: proposal (2026-12-06). Nothing here is built yet. It follows the Windows Plugins (D124, D125, D127, D132, D133, D135, D139) and reuses their stored model.

## Goals and non-goals

Goals
- Speak, then the cleaned dictation goes somewhere other than the focused field: a webhook, a pop-up card, or the field. An AI step can first read fields out of it.
- Plugins made on Windows work on the phone unchanged, and the other way round.
- Starting a plugin is one or two taps from anywhere, and the bubble's hold-to-talk behaves exactly as today.

Non-goals (v1)
- Scripts. Android has no user-chosen interpreter. Running arbitrary code from the app would need a process sandbox and a file picker for executables, and it would break the platform's app model. Tasker covers the same need later through an intent (see Triggers).
- A graph editor. The phone gets a linear form, like the Windows editor before D139. Graph-shaped plugins open read-only.
- Custom HTTP headers or auth fields. Windows has none. A token goes in the URL's query, as it does today.
- An offline queue with automatic retry (see Run pipeline, point 7).

## Outputs

| Output | v1 | Android behaviour |
|---|---|---|
| `paste` | yes | The normal insert path (`InsertionCoordinator`). With no focused field (started from a tile or shortcut), the existing "Couldn't paste" card with Copy appears. |
| `webhook` | yes | POST of the envelope, same bytes as Windows (D105/D127). |
| `popup` | yes | The Command Mode answer card above the bubble (`ErrorKind.CommandAnswer`, Copy button), the same idea as D139. It shows the cleaned text or `name: value` lines (`popup_text`). |
| `interpret` (AI fields) | yes | An optional step before the output. The engine is the Command Mode choice (D128). |
| `script` | no | Loads and is saved back unchanged. The list marks it "Windows only", and it never runs on the phone. |
| unknown kind/trigger | no | Read-only, kept unchanged (D124's rule). |

## Data model: reuse `voice_actions` as is

- Stored as the exact Windows JSON `{v: 1, items: [...]}` in one string pref `voice_actions` in `murmur_settings` (app-private; already excluded from cloud backup and device transfer by `data_extraction_rules.xml`).
- Kotlin never parses the graph. It passes the string to Rust, which owns `serde`, `validate` and `split_sinks` (D133), so the two platforms cannot drift. Kotlin reads only a flat summary that Rust returns per plugin: `{id, name, enabled, sink_kind, host, has_ai, runnable_here, editable_here, problem}`.
- No new fields. Android ignores `trigger.chord` and `layout`. A phone-made plugin saves `trigger: {kind: "hold", chord: ""}`, so on Windows it loads and stays off until it gets a shortcut (D139's rule). Phone-only trigger choices are device state, not plugin data: the tile's plugin id goes in the `dev` prefs as `plugin_tile`, and pinned shortcuts live in the launcher. Adding an Android trigger kind would make every such plugin `Trigger::Unknown` on Windows and stop it running there, so we don't.
- `enabled` means the same on both platforms. An Android plugin is offered when it is enabled, its sink is `paste`, `webhook` or `popup`, and it has no unknown steps.

## Triggers

Platform facts that decide this:
- `MurmurService` is already a foreground service of type `microphone|specialUse`. Once it is promoted with the mic type (`micPromoted`), any trigger only has to send it an intent. No new foreground service is started from the background, which is the case Android 14+ restricts for while-in-use types ([background start limits](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start), [microphone type](https://developer.android.com/develop/background-work/services/fgs/service-types#microphone), [Android 14 FGS types](https://developer.android.com/about/versions/14/changes/fgs-types-required)). A tile click is not listed as a while-in-use exemption. So when the service is not running with the mic type (just after boot, or after the user stopped it), the trigger opens a visible trampoline activity, which is an allowed start, rather than starting the service from the tile.
- Today the same gap already exists after boot, and the bubble asks the user to open the app. Plugins reuse that state and add nothing new.

| Surface | UX | Feasibility and limits | Effort | v1? |
|---|---|---|---|---|
| **Bubble plugin button** | A ⚡ extra next to ✎ and ⇄ (D90). Tap: one plugin runs at once. With several, a chooser list opens above the bubble; tapping a row starts it. Hands-free: it ends on silence, ✓ or a second tap, like Command Mode. | Pure reuse: `Extras`, `BubbleButton`, `controller.toggleCommand()` as the pattern. Long-press is untouched, so hold-to-talk cannot regress. | M | **yes** |
| **Launcher shortcuts** | Long-press the icon: the first plugins appear next to New note (dynamic shortcuts). "Add to home screen" in the editor pins one per plugin. | Dynamic and static shortcuts together: most launchers show 4. Pinned shortcuts have no limit and need `isRequestPinShortcutSupported()` ([shortcuts](https://developer.android.com/develop/ui/views/launch/shortcuts/creating-shortcuts)). A shortcut opens an activity: a transparent, non-exported `PluginTrampolineActivity` sends `ACTION_RUN_PLUGIN(id)` to the service and finishes. The app is visible at that moment, so even a cold service start is allowed. | S | **yes** |
| **Quick Settings tile** | One "Murmur plugin" tile, labelled with the chosen plugin's name. Tap to start, tap again to stop. With none chosen, the tap opens the Plugins page. | `TileService.onClick` → intent to the running service; otherwise the trampoline through `startActivityAndCollapse(PendingIntent)` (the PendingIntent form is required from API 34; [tiles](https://developer.android.com/develop/ui/views/quicksettings-tiles), [API ref](https://developer.android.com/reference/android/service/quicksettings/TileService#startActivityAndCollapse(android.app.PendingIntent))). When the phone is locked, use `unlockAndRun`, so a locked phone never sends dictation out. Per-plugin tiles need one declared `TileService` per slot, so they come later. | S | **yes** |
| **Share target** | Share text from any app → "Murmur plugin" → pick one. No speech: the shared text is both `text` and `raw`. | `ACTION_SEND` `text/plain` on an exported activity; the user confirms first ([receive](https://developer.android.com/training/sharing/receive)). Useful, but it is a second pipeline entry with no audio. | S | later (v1.1) |
| **Tasker / intent** | Another app starts plugin X. | A different signer, so a `signature` permission locks Tasker out. A `normal` permission is granted to any app at install ([exported components](https://developer.android.com/privacy-and-security/risks/access-control-to-exported-components), [permission element](https://developer.android.com/guide/topics/manifest/permission-element)). That would make an exported "record and send" a remote trigger. It needs a per-plugin secret token and an opt-in switch. | M | later, owner call |
| **Voice prefix** ("plugin notes, …") | Say the name at the start. | Every dictation would need a parse before pasting, and normal speech would misfire. Rejected. | - | no |

## Run pipeline

1. **Start.** A trigger calls `controller.startPlugin(id)` (a hands-free session like Command Mode, `rawMode` as for dictation). The id is read at start and run by id at the end. A plugin that was deleted or changed meanwhile shows "Plugin was removed or changed" and runs nothing (D124).
2. **Record → STT → cleanup**: the normal dictation path, with the app's style and dictionary. `app` = the focused package from `captureContext()`, or `""` when started from a tile or shortcut with no field.
3. **AI fields** (if any): in Rust, `actions::run_interpret` with the D128 command route, 8 s. On failure no output runs: the card says "AI couldn't read fields: …", and the text stays in History with Copy.
4. **Output**, in Rust except for paste and pop-up:
   - webhook: shared `post` (10 s, no redirects, no retry, `murmur/<ver>` user agent). 2xx → bubble flash "Sent to <plugin>". Non-2xx → "Webhook failed (HTTP n)". No answer → "Webhook failed: could not connect" / "…no answer within 10 s".
   - paste: Rust returns the text and Kotlin inserts it as usual.
   - popup: Rust returns `popup_text` and Kotlin shows the answer card.
5. **Where it runs.** Kotlin owns the session. One new FFI call, `nativePluginRun(h, pluginJson, text, raw, app, nowMs) → {outcome, message, paste?, popup?, fields?, body}`, runs steps 3–4 on `Dispatchers.IO` inside `MurmurService`.

   **Recommendation: expose a murmur-core actions API on FFI instead of reimplementing it in Kotlin.** Model, validation, migration, envelope, interpret prompt and parse are already shared and tested. Reimplementing them would fork the byte-exact body and D133's migration.

   The POST moves from `apps/murmur-windows/src/webhook.rs` into a shared crate: `murmur-cloud`, behind a `webhook` feature, since it already links `reqwest` + rustls and the Android library already builds with `cloud`. Windows then calls the same code. `check_url`, `redact`, `outcome` text and `TIMEOUT` move with it.
6. **HTTP client and http:// policy.** It is Rust's reqwest, so no OkHttp or `HttpURLConnection` is added. Android's cleartext policy ([network security config](https://developer.android.com/privacy-and-security/security-config)) covers only platform HTTP stacks. Native sockets are not covered, which is already how `ws://` to the user's server works (D111, manifest comment). So `http://` behaves as on Windows (D116), and `usesCleartextTraffic=false` stays. The editor shows a one-line hint under an `http://` URL: "Sent unencrypted."
7. **Offline queue: no for v1.** The user is in front of the phone right after speaking: the screen is on, so Doze is not active. A failure is shown at once, and the card offers **Send again** (the same body, kept in memory) and **Copy**. A queue would need WorkManager with network constraints ([define work](https://developer.android.com/develop/background-work/background-tasks/persistent/getting-started/define-work)), and Doze defers it to maintenance windows ([Doze](https://developer.android.com/training/monitoring-device-state/doze-standby)). That means a dictation sent minutes later with a stale `time`, plus a stored-text store to secure. Windows has no queue either.
8. **History.** A plugin run writes a normal History row plus `plugin` (name) and `outcome`, so Retry and Copy keep working.
9. **Logs (D21).** Logcat and the debug log get only `mode=plugin`, sink kind, `redact(url)` (no query) and the status. Text goes into the debug log only when that opt-in is on, as today. URLs are never logged with their query.

## Privacy and secrets

- **Disclosure:** the first time a plugin with a webhook is saved or tested for a new host, a sheet says what leaves the phone: "Your cleaned text, the raw transcript, the app name and the time (and the AI fields) are sent to **host**." Accept is recorded per host. The editor always shows "Sends to: host".
- **Secrets:** the model has no secret field. A token in the URL query is treated as sensitive: it is redacted everywhere it is shown outside the URL field, and the field is masked after the `?` until tapped. The URL stays in the plugin JSON, the same as Windows, which is what lets plugins sync. Keystore sealing (`SecretVault`) is kept for real keys. If headers ever arrive, their values go into `SecretVault` under an id referenced from the step, never into the JSON.
- **Backup:** the in-app backup file includes `voice_actions` (URLs included), because that is how plugins move to a new phone. Owner question 2.

## Sync with Windows

- v1: **Export / Import a plugins file** (`murmur-plugins-<date>.json` = the `voice_actions` block) on both platforms. Android uses the system file picker or the share sheet. Windows gets two buttons on the Plugins page.
- Import merges by `id`: a new id is added, an existing id asks "Replace?", and nothing is deleted. A preview names how many plugins are new, replaced, and Windows only. It runs `split_sinks` and the size checks in Rust.
- QR: rejected. A full JSON with URLs is too big for a reliable code and puts a token on screen.
- Through murmur-server: later. It needs a per-user store and an API, and not every user has a server.

## Test plan

- **Rust (murmur-cloud, murmur-ffi):** the golden envelope fixture (`{text, raw, app, time}` and the same with `fields`) is shared by the Windows and FFI tests, byte-equal. `time` is `clock::iso8601_ms`. A mock server covers 2xx, 500 → "Webhook failed (HTTP 500)", 10 s timeout, no redirect follow, http and https. `check_url` cases move with the code. `redact` never leaks a query. `nativePluginRun` covers interpret failure (no sink runs), the popup text, paste passthrough, and a script plugin returning "not on this device".
- **Kotlin JVM:** the chooser (0/1/n plugins), the `startPlugin` state machine (removed meanwhile, cancel, second tap), the trampoline intent, the tile state, the import merge preview, and the debug log line carrying no URL query.
- **Device (LIVE-TESTING.md):** bubble long-press is still hold-to-talk; ⚡ with 1 and 3 plugins; a webhook to a local listener over `http://` on the LAN and `https://`; the pop-up card; paste into a field and from a tile with no field; tile on the lock screen asks to unlock; a pinned shortcut after a reboot (mic not promoted → app opens); a Windows file imports and its script plugin shows "Windows only".
- CHANGELOG and a DECISIONS row per slice.

## Slices

1. **Shared webhook client** (S). Move `post`, `check_url`, `redact`, `outcome`, `TIMEOUT` and the body into `murmur-cloud` (`webhook` feature). Windows uses them unchanged and adds the golden fixture test. Blocked by: none.
2. **Android Plugins page with paste, pop-up and webhook, run from the bubble** (L). FFI `nativePluginsSummary` / `nativePluginsSave` / `nativePluginRun`; the pref; the Plugins page with list, linear editor, templates, the privacy sheet and Test; the ⚡ bubble button and chooser; `startPlugin`; the result card, Send again, History, log scrubbing. Blocked by: 1.
3. **AI fields step on the phone** (M). The editor card (prompt, fields, Preview on sample text) and `run_interpret` through D128. Blocked by: 2.
4. **Launcher shortcuts** (S). Dynamic top-4, "Add to home screen", trampoline activity. Blocked by: 2.
5. **Quick Settings tile** (S). One tile, the plugin picker in Settings, `unlockAndRun`, a cold start through the trampoline. Blocked by: 4 (trampoline).
6. **Export / import between phone and PC** (M). File on both platforms, merge preview, backup inclusion. Blocked by: 2.
7. **Share-sheet target** (S, v1.1). Shared text runs a plugin without speech. Blocked by: 2.

## Open questions for the owner

1. **Tasker / intent trigger:** build it, with a per-plugin token and opt-in? *Recommend: not in v1. Revisit when someone asks.*
2. **Backup file includes plugin URLs (which may carry tokens)?** *Recommend: yes, with a line on the backup screen saying so. Otherwise a restore loses the plugins.*
3. **Share target in v1 or v1.1?** *Recommend: v1.1. It doesn't touch speech and can ship separately.*
4. **Tile: one tile for a chosen plugin, or 3 fixed slots?** *Recommend: one tile for v1.*
5. **Preset templates:** which ones ship? *Recommend: Blank webhook, Webhook with AI fields ("task": title, due date), Pop-up with AI fields. Hints in the URL field name n8n, Make, Zapier and Home Assistant webhook URL shapes. No per-vendor code.*
6. **Offline queue later?** *Recommend: only if Send again proves not enough in real use.*

## Screens

For the visual designer. Each item lists what the screen must show.

1. **Plugins list.** A drawer entry "Plugins". Rows: name, output icon (paste / webhook / pop-up), host for webhooks, an "AI" chip when there is an AI step, an On switch, and a "Windows only" or "Needs a newer version" badge (row greyed, switch disabled). Header actions: New plugin, Import, Export. **Empty state:** one line on what a plugin is, plus New plugin and Import from PC.
2. **Template picker.** A sheet with the presets (question 5), each with a one-line description and an output icon.
3. **Editor.** Name (≤ 40), On, Output selector (Paste here / Send to a webhook / Show in a card). For a webhook: URL field (query masked until tapped), "Sends to: host", and an http hint. The optional AI step card (prompt, fields `name: hint`, Preview). A "What is sent" line. Buttons: Test, Save ("Saved" for 3 s), Delete, Add to home screen. **Read-only state** for script, graph-shaped or unknown plugins: a banner saying why, and every field disabled.
4. **Privacy sheet.** The host name in bold, the list of what is sent (text, raw, app, time, fields), Send / Cancel, "Shown once per address".
5. **Test result sheet.** The JSON body as sent (with fields), the status ("HTTP 200 in 340 ms" or the error sentence), Copy body.
6. **Bubble, resting:** a ⚡ button beside ✎ and ⇄ (shown only when at least one plugin can run).
7. **Bubble chooser:** a short list above the bubble (name and output icon; scrolls past 5) with a close affordance.
8. **Bubble, recording / processing for a plugin:** the plugin's name as a chip on the preview line ("Notes ▸ recording", "Sending to Notes…", "Reading fields…").
9. **Bubble outcomes:** a success flash ("Sent to Notes"); the pop-up card (text or `name: value` lines, Copy, Close); the error card ("Webhook failed (HTTP 500)" / "…could not connect" / "AI couldn't read fields: …" / "Plugin was removed or changed") with Send again, Copy, Dismiss.
10. **Quick Settings tile:** states for a plugin chosen (its name, inactive), recording (active), no plugin chosen (subtitle "Choose a plugin"), and mic not ready (opens the app).
11. **Tile setting:** Settings › Plugins tile, a picker of runnable plugins.
12. **Launcher:** the shortcut icon style for plugins (one generic glyph with the name), and the "Add to home screen" system dialog trigger.
13. **Import preview:** counts (new / replace / Windows only), per-row Replace toggles, Import / Cancel. **Export:** file name, a "Contains webhook addresses" note, Save / Share.
14. **History row:** a plugin badge with name and outcome (sent / failed / shown), and Send again on a failed one.
15. **Mic not ready** (trigger fired after a reboot): the existing open-the-app prompt, worded for plugins.
