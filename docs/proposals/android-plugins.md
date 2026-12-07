# Plugins on Android: design

Status: proposal (2026-12-06). Nothing here is built yet. It follows the Windows Plugins (D124, D125, D127, D132, D133, D135, D139) and reuses their stored model.

## Goals and non-goals

Goals
- Speak, then the cleaned dictation goes somewhere other than the focused field: a webhook, a pop-up card, or the field. An AI step can first read fields out of it.
- Plugins made on Windows work on the phone unchanged, and the other way round.
- Starting a plugin takes one gesture from anywhere. The bubble's tap-to-dictate behaves exactly as today. Hold-to-talk is replaced by the mode wheel (owner 2026-12-07, below).

Non-goals (v1)
- Scripts. Android has no user-chosen interpreter. Running arbitrary code from the app would need a process sandbox and a file picker for executables, and it would break the platform's app model. Automation apps such as Tasker cover the same need through the automation intent (see Triggers).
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
| **Bubble mode wheel** (W1, "Pick, then speak") | Hold the bubble: a semicircle of slices opens (Command Mode, Translate, plugins). Slide to one and let go: listening starts for that mode. See [Bubble mode wheel](#bubble-mode-wheel). | Reuses `BubbleGesture`'s long-press. It **replaces hold-to-talk** and the separate ✎ / ⇄ extras. | L | **yes** (owner 2026-12-07) |
| **Launcher shortcuts** | Long-press the icon: the first plugins appear next to New note (dynamic shortcuts). "Add to home screen" in the editor pins one per plugin. | Dynamic and static shortcuts together: most launchers show 4. Pinned shortcuts have no limit and need `isRequestPinShortcutSupported()` ([shortcuts](https://developer.android.com/develop/ui/views/launch/shortcuts/creating-shortcuts)). A shortcut opens an activity: a transparent, non-exported `PluginTrampolineActivity` sends `ACTION_RUN_PLUGIN(id)` to the service and finishes. The app is visible at that moment, so even a cold service start is allowed. | S | **yes** |
| **Quick Settings tile** | One "Murmur plugin" tile, labelled with the chosen plugin's name. Tap to start, tap again to stop. With none chosen, the tap opens the Plugins page. | `TileService.onClick` → intent to the running service; otherwise the trampoline through `startActivityAndCollapse(PendingIntent)` (the PendingIntent form is required from API 34; [tiles](https://developer.android.com/develop/ui/views/quicksettings-tiles), [API ref](https://developer.android.com/reference/android/service/quicksettings/TileService#startActivityAndCollapse(android.app.PendingIntent))). When the phone is locked, use `unlockAndRun`, so a locked phone never sends dictation out. Per-plugin tiles need one declared `TileService` per slot, so they come later. | S | **yes** |
| **Share target** | Share text from any app: either pick "Murmur plugin" then a plugin, or pick a plugin directly from the share sheet's top row. No speech. | See [Share target](#share-target) below. | M | **yes** (owner 2026-12-07) |
| **Automation intent (Tasker and similar)** | Another app starts plugin X, either to speak or with text it supplies. | See [Automation intent](#automation-intent) below: an explicit broadcast, protected by an opt-in switch and a key. | M | **yes** (owner 2026-12-07) |
| **Voice prefix** ("plugin notes, …") | Say the name at the start. | Every dictation would need a parse before pasting, and normal speech would misfire. Rejected. | - | no |

## Bubble mode wheel

**Decision (owner 2026-12-07, after trying the demo; DECISIONS-worthy):** *Android bubble: holding the bubble opens a mode wheel (Command Mode, Translate, plugins); slide to a slice and let go to start listening in that mode. Hold-to-talk is removed; tap still dictates. The wheel replaces the ✎ / ⇄ extras and any separate plugin button.*

**Gesture** (`BubbleGesture`: the long-press that today gives `HoldStart` / `HoldEnd`):
- **Press past the long-press timeout:** the wheel opens. Moving past touch slop *before* the timeout is still a drag that moves the bubble, as today.
- **Slide:** the slice under the finger grows, shows its label, and gives a short haptic tick (`EFFECT_TICK`) each time the hovered slice changes.
- **Release on a slice:** that mode is selected and listening starts hands-free, the way Command Mode does today (`toggleCommand`, `toggleTranslate`, and `startPlugin(id)` for plugins). It ends on silence, on ✓, or on a tap on the bubble.
- **Release on the centre or outside the wheel:** cancel. Nothing records.
- **Tap (no hold):** dictation exactly as today.

**Geometry:**
- A semicircle that opens away from the docked edge (`BubblePositioner.Side`): to the right when docked left, and the reverse.
- Near the top or bottom of the screen the arc turns toward the screen's middle, so every slice stays fully on screen. The wheel is drawn in the bubble's overlay window.

**Slices:**
- Command Mode and Translate appear under the same conditions as today's extras (the `command_button` / `translate_button` settings and a focused field for Command Mode).
- **1–3 plugins:** one slice each.
- **4 or more:** the 3 most-used plugins, then **More**. Most-used is a per-device run count, `plugin_usage` in the `dev` prefs; ties go to list order.
  - Dwelling on More for about 0.4 s swaps in the next plugins plus a **Back** slice.
  - Releasing on More opens the list chooser (all runnable plugins). The list chooser exists only behind More.
- No plugins and no extras: holding does nothing beyond a short "Nothing to pick" hint. Tap still dictates.

**Removing hold-to-talk:**
- A one-time notice on the first hold after the update: "Holding now opens modes. Tap to dictate."
- CHANGELOG entry under *Changed*: "Holding the bubble opens the mode wheel; hold-to-talk is gone."
- LIVE-TESTING and INSTALL wording updated.
- There is no setting to bring it back (owner decision). The debug log's `mode` loses `hold` for new rows; old rows keep it.
- Windows is unaffected, since its plugins keep their hold chords (D124).

**Accessibility:**
- With TalkBack on, a slide gesture is not usable. The bubble exposes custom accessibility actions, one per wheel slice ("Command Mode", "Translate", "Run Notes", …, "More modes"), in TalkBack's actions menu ([accessibility actions](https://developer.android.com/guide/topics/ui/accessibility/principles#accessibility-actions)).
- TalkBack's double-tap-and-hold (a long click) opens the list chooser as a normal focusable list, not the wheel.
- Each slice has a content description, and the wheel announces "Modes, N options" when it opens.

## Bubble everywhere, selected text, read aloud

Owner requirement (2026-12-07): the bubble must be there even when no text box is focused, so the user can
- (a) select text in any app and send it to a plugin (for example, make a task in a to-do app),
- (b) select text and have it read aloud,
- (c) with nothing selected, run a plugin by speaking, with no paste target.

### Visibility today

The accessibility service listens only to `typeWindowsChanged`. `BubbleVisibilityPolicy.evaluate` shows the bubble when the keyboard window is at least 30 % visible over a focused editable field that is not sensitive (password, number, phone) or data-sensitive. It is also hidden:
- in restricted apps (banking and payment, `PolicyLists`) and the user's denylist;
- over our own screens, except the note editor (`OwnScreens`);
- on the lock screen.

The bubble overlay and `MurmurService` already run all the time. Only the drawing is gated.

### New rule

- Setting **"Show the bubble": In text fields / Everywhere**, default **Everywhere** for every user, existing installs included (owner 2026-12-07).
- With Everywhere, the bubble shows over any app window, except:
  - restricted apps and the user's denylist (as today);
  - our own screens (as today);
  - the lock screen and keyguard;
  - while the notification shade or the recents screen is open.
  - Fullscreen apps (video, games) are **not** excluded: the bubble always shows there (owner 2026-12-07), and the hide list is the opt-out per app.
- A sensitive focused field still hides it, as today.
- **With no field,** the bubble rests in the existing small dot look ("Shrink to a dot") until touched. When a field gets the keyboard, it lifts above the keyboard, as today.
- **Tap with no field:** dictation runs as usual, but the result goes to the answer card (the Command Mode card) with **Copy** and a dismiss, because there is nowhere to paste. History keeps it as usual. With a field focused, tap behaves exactly as today.
- **Battery and performance:**
  - No new sensors, wake locks or polling.
  - The overlay window already exists, and the only new cost is one small view drawn over more apps.
  - No new accessibility event types are subscribed. The selection is read only when the user holds the bubble (next section).
  - Device check: compare battery use over a day before and after, and check for scroll jank in a long list with the dot showing.

### Getting the selected text

One route: select text in any app, then hold the Murmur bubble (owner 2026-12-07: no entry in the text selection toolbar).

1. **Bubble, read on hold.** When the wheel opens, the service reads the selection once:
   - the focused editable node's `textSelectionStart/End` (as Command Mode does today);
   - else the IME's `getSelectedText` (as today);
   - else a bounded walk of the active window for a node whose text has a non-empty selection. Non-editable `TextView`s with selectable text report one ([AccessibilityNodeInfo](https://developer.android.com/reference/android/view/accessibility/AccessibilityNodeInfo#getTextSelectionStart())).

   The walk is capped at 500 nodes, 50 ms, and never descends into sensitive nodes. **Risk:** selections in web content (Chrome, WebView) and custom-drawn text are often not exposed through accessibility nodes, and with no toolbar entry there is no fallback for them. Slice 11 must test this on the phone (Chrome, a WebView app, a messaging app, a reader app) and report which apps work, before the feature is announced.

   **Expected per source (slice 11, from the platform docs and code; to be checked on the phone, D160):**
   - *Native `EditText`:* yes. The focused node reports `textSelectionStart/End`; the keyboard connection's selected text covers apps whose node hides it.
   - *Non-editable `TextView` with `textIsSelectable`:* yes, through the window walk (the platform `TextView` fills in the node's selection). A plain `TextView` with no selectable text has none.
   - *Jetpack Compose:* text fields yes (their semantics carry the selection range); static text in a `SelectionContainer` likely not.
   - *Chrome and WebView:* editable fields (inputs, text areas, content-editable) yes, through the node or the keyboard connection; a selection in page text likely not, since Chromium's accessibility tree reports a selection only on editable nodes. With no text-toolbar entry, the share sheet ("Share" in the selection menu → Murmur plugin) is the route there.
   - *Custom-drawn text (some readers, PDF viewers, games):* no.

**Selection-aware wheel.** When the hold finds a selection, the wheel shows:
- **Read aloud**: reads the selection.
- **Plugins**: webhook and pop-up plugins get the selection as their text and skip speaking: `text` = `raw` = selection, no cleanup, `app` = the package. An AI step runs as usual. Paste plugins are left out.
- **Command Mode**, only when the selection is in an editable field (as today).

Translate is left out because it is a speech mode. With no selection, the wheel is the one in the previous section. Plugins run by speaking, and a paste plugin with no field falls back to the answer card with Copy.

Same limits as the share sheet: 10,000 characters, blank refused, nothing read from sensitive fields.

### Read aloud on Android

Today, Command Mode's "read this" answer and Settings › Read aloud already play the selection:
- first through the user's **own AI server**'s speech model (`nativeOwnServerSpeech`, OpenAI shape);
- else through the **phone's voice** (`TextToSpeech`, `SpeechPlayer`).

The bubble shows a Speaking card with pause and stop (`ErrorKind.Speaking`).

**Recommendation:** add **murmur-server's voice** as the first source when the connected server advertises `tts` (D137). It uses the server connection and key the phone already has, with Windows' curated list (D148: F4 American female as the default, F5, M3, M5) in Settings › Read aloud. Order:
1. murmur-server voice;
2. own AI server speech model;
3. phone voice.

The phone voice stays the offline fallback, and also covers languages the server voice doesn't have. **Stop control:** the existing Speaking card on the bubble (pause, stop). With the bubble shown everywhere it is always reachable. The server call is the same `POST /v1/audio/speech`, made through a new FFI function on the existing remote client, not a second HTTP stack.

## Automation intent

The owner wants this in v1. Tasker is the main client, but any app that can send an intent works.

**Component.** An exported, manifest-declared `BroadcastReceiver`, `dev.murmur.automation.PluginIntentReceiver`, filtering one action: `dev.murmur.action.RUN_PLUGIN`.
- We use a broadcast and not an activity. A background app may start another app's activity only under an exemption, such as holding `SYSTEM_ALERT_WINDOW` ([background activity starts](https://developer.android.com/guide/components/activities/background-starts)). An activity would also flash a window over what the user is doing.
- An explicit broadcast (package and class set) is still delivered to a manifest receiver on Android 8+; only implicit ones are cut ([broadcasts](https://developer.android.com/develop/background-work/background-tasks/broadcasts), [exceptions](https://developer.android.com/develop/background-work/background-tasks/broadcasts/broadcast-exceptions)). The docs say a broadcast must be "sent specifically to them", so callers set the class, not only the package.

**Extras** (all strings):

| Extra | Required | Meaning |
|---|---|---|
| `key` | yes | The automation key (below). |
| `plugin` | yes | The plugin's `id`, or else its name (exact match after trim, ignoring case). If two plugins share the name, the call fails with "Two plugins are called X". |
| `text` | no | When present and non-blank, there is no recording: `text` and `raw` are both this value, cleanup is skipped, and the AI step and the output run as usual. When absent, the bubble starts a hands-free recording for that plugin, as picking it on the mode wheel does. |
| `app` | no | The envelope's `app` (default `""`), so a flow can label where it came from. Cut to 100 chars. |

**Protection.** Android cannot tell us who sent an ordinary broadcast. `getSentFromPackage()` returns null unless the sender shares its identity ([reference](https://developer.android.com/reference/android/content/BroadcastReceiver#getSentFromPackage())). A `signature` permission locks Tasker out because it has a different signer. A `normal` permission is granted to every app at install, so it protects nothing ([exported components](https://developer.android.com/privacy-and-security/risks/access-control-to-exported-components), [permission element](https://developer.android.com/guide/topics/manifest/permission-element)). So the guard is ours:
- **"Allow automation apps"** in Settings › Plugins, off by default. While it is off the receiver drops everything.
- **Automation key:** 32 random characters, made when the switch first goes on, sealed in `SecretVault` (never in backup or export), shown with Copy and Regenerate. It is compared in constant time.
- A wrong or missing key runs nothing. At most one notification per hour says "An app tried to run a plugin with a wrong key". The key and extras are never logged.
- Without the key, an installed app could make the phone record or post text the user didn't send to their own webhook. Recording through this path is never silent: the bubble shows the plugin chip and plays the start cue.

**Starting the run.**
- The receiver hands the intent to `MurmurService` with `startService`. An app with a foreground service counts as in the foreground for service starts ([background limits](https://developer.android.com/about/versions/oreo/background#services)). The service is already promoted with the mic type, so no new foreground service starts from the background (see Triggers).
- If the service is not running with the mic type (after a reboot, or stopped), a notification "Tap to run <plugin>" is posted instead. A notification tap is an allowed start.
- **Locked phone:** a `text` call runs. A speaking call is refused while the keyguard is up (it posts the same tap-to-run notification), so automation never opens the mic on a locked phone.

**What a Tasker user sets up** (Tasker's Send Intent action; field names as Tasker shows them, not checked against its docs):
- Action: `dev.murmur.action.RUN_PLUGIN`
- Package: `dev.murmur`
- Class: `dev.murmur.automation.PluginIntentReceiver`
- Target: Broadcast Receiver
- Extras: `key:<pasted key>`, `plugin:Notes`, and optionally `text:%SMSRB` to send a variable without speaking.

The Plugins settings screen shows this block ready to copy, with the key filled in.

**Result.** v1 sends no reply broadcast. The outcome shows on the bubble and in History, the same as any run. A reply carrying status (for Tasker flows that branch on success) is later.

## Share target

**Component.** `PluginShareActivity`: exported, translucent, shown as a bottom sheet over the sharing app. Its intent filter is `ACTION_SEND` + `DEFAULT` + `text/plain` only ([receive](https://developer.android.com/training/sharing/receive)). Files, images and `SEND_MULTIPLE` are not accepted. It reads `EXTRA_TEXT` and ignores `EXTRA_SUBJECT`.

**Picking the plugin: both ways, one activity.**
- **One "Murmur plugin" target, then a chooser.** It always works and lists every runnable webhook or pop-up plugin.
- **Direct share per plugin.** The dynamic shortcuts from slice 4 also get a share-target category, so the share sheet's top row can offer up to 4 plugins by name. Tapping one opens the same sheet with that plugin already picked and the run started ([direct share targets](https://developer.android.com/training/sharing/direct-share-targets)). The shortcut carries the plugin id, and a removed or changed plugin falls back to the chooser.
- Which plugins the top row shows is the launcher's choice. Ranking comes from our usage reports (`pushDynamicShortcut` after each run), so it cannot be relied on, and the chooser stays the main path.

**Which plugins are offered.** Plugins with a `webhook` or `popup` output. A `paste` plugin is hidden: a share has no field to paste into, and the sharing app already holds the text. If none qualify, the sheet says so and links to Plugins.

**What runs.**
- `text` = `raw` = the shared text, trimmed. Cleanup is **skipped** because the text is not speech. `app` = `""`, since Android does not reliably name the sharing app.
- **No AI step:** the output runs at once. A webhook gets the envelope; a pop-up shows the text in the sheet itself (the app is visible, so no bubble is needed).
- **With an AI step:** `run_interpret` on the shared text through the D128 route, 8 s, with "Reading fields…" in the sheet. On failure nothing is sent; the sheet shows the error with Copy.
- First use for a host shows the privacy sheet, as in the editor. That also serves as the "let users confirm" step the docs ask for. After that, tapping a plugin is the confirmation and nothing more is asked.

**Size limit.** 10,000 characters after trim (a few pages of text, under any webhook body limit, and enough for the AI step's prompt). Longer text is refused before anything runs: "Too long to send (10,000 characters max)". It is not cut silently. Empty or blank text: "Nothing to send". For a plugin with an AI step, `run_interpret`'s own limits apply on top.

**Feedback.** In the sheet, not the bubble: "Sending…" → "Sent to Notes" (the sheet closes after 1.5 s) or the error with Send again / Copy / Close. History records the run with source `share`.

## Run pipeline

1. **Start.** A trigger calls `controller.startPlugin(id)` (a hands-free session like Command Mode, `rawMode` as for dictation). The id is read at start and run by id at the end. A plugin that was deleted or changed meanwhile shows "Plugin was removed or changed" and runs nothing (D124).
2. **Record → STT → cleanup**: the normal dictation path, with the app's style and dictionary. `app` = the focused package from `captureContext()`, or `""` when started from a tile or shortcut with no field (the automation intent may set it).
3. **AI fields** (if any): in Rust, `actions::run_interpret` with the D128 command route, 8 s. On failure no output runs: the card says "AI couldn't read fields: …", and the text stays in History with Copy.
4. **Output**, in Rust except for paste and pop-up:
   - webhook: shared `post` (10 s, no redirects, no retry, `murmur/<ver>` user agent). 2xx → bubble flash "Sent to <plugin>". Non-2xx → "Webhook failed (HTTP n)". No answer → "Webhook failed: could not connect" / "…no answer within 10 s".
   - paste: Rust returns the text and Kotlin inserts it as usual.
   - popup: Rust returns `popup_text` and Kotlin shows the answer card.
5. **Where it runs.** Kotlin owns the session. One new FFI call, `nativePluginRun(h, pluginJson, text, raw, app, nowMs) → {outcome, message, paste?, popup?, fields?, body}`, runs steps 3–4 on `Dispatchers.IO` inside `MurmurService`.

   **Recommendation: expose a murmur-core actions API on FFI instead of reimplementing it in Kotlin.** Model, validation, migration, envelope, interpret prompt and parse are already shared and tested. Reimplementing them would fork the byte-exact body and D133's migration.

   The POST moves from `apps/murmur-windows/src/webhook.rs` into a shared crate: `murmur-cloud`, behind a `webhook` feature, since it already links `reqwest` + rustls and the Android library already builds with `cloud`. Windows then calls the same code. `check_url`, `redact`, `outcome` text and `TIMEOUT` move with it.
6. **HTTP client and http:// policy.** It is Rust's reqwest, so no OkHttp or `HttpURLConnection` is added. Android's cleartext policy ([network security config](https://developer.android.com/privacy-and-security/security-config)) covers only platform HTTP stacks. Native sockets are not covered, which is already how `ws://` to the user's server works (D111, manifest comment). So `http://` behaves as on Windows (D116), and `usesCleartextTraffic=false` stays. The editor shows a one-line hint under an `http://` URL: "Sent unencrypted."
7. **Offline queue: no for v1.** The user is in front of the phone right after speaking: the screen is on, so Doze is not active. A failure is shown at once with **Send again** (the same body, kept in memory), **Copy** and **Dismiss**: on the bubble these are round buttons, the same as today's paste-error state (owner 2026-12-07, variant A). A queue would need WorkManager with network constraints ([define work](https://developer.android.com/develop/background-work/background-tasks/persistent/getting-started/define-work)), and Doze defers it to maintenance windows ([Doze](https://developer.android.com/training/monitoring-device-state/doze-standby)). That means a dictation sent minutes later with a stale `time`, plus a stored-text store to secure. Windows has no queue either.
8. **History.** A plugin run writes a normal History row plus `plugin` (name) and `outcome`, so Retry and Copy keep working.
9. **Logs (D21).** Logcat and the debug log get only `mode=plugin`, sink kind, `redact(url)` (no query) and the status. Text goes into the debug log only when that opt-in is on, as today. URLs are never logged with their query.

## Privacy and secrets

- **Disclosure:** the first time a plugin with a webhook is saved or tested for a new host, a sheet says what leaves the phone: "Your cleaned text, the raw transcript, the app name and the time (and the AI fields) are sent to **host**." Accept is recorded per host. The editor always shows "Sends to: host".
- **Secrets:** the model has no secret field. A token in the URL query is treated as sensitive: it is redacted everywhere it is shown outside the URL field, and the field is masked after the `?` until tapped. The URL stays in the plugin JSON, the same as Windows, which is what lets plugins sync. Keystore sealing (`SecretVault`) is kept for real keys. If headers ever arrive, their values go into `SecretVault` under an id referenced from the step, never into the JSON.
- **Backup and export** include `voice_actions` with the full webhook URLs, with no warning (owner 2026-12-07). The automation key is never included.

## Sync with Windows

- v1: **Export / Import a plugins file** (`murmur-plugins-<date>.json` = the `voice_actions` block) on both platforms. Android uses the system file picker or the share sheet. Windows gets two buttons on the Plugins page.
- Import merges by `id`: a new id is added, an existing id asks "Replace?", and nothing is deleted. A preview names how many plugins are new, replaced, and Windows only. It runs `split_sinks` and the size checks in Rust.
- QR: rejected. A full JSON with URLs is too big for a reliable code and puts a token on screen.
- Through murmur-server: later. It needs a per-user store and an API, and not every user has a server.

## Test plan

- **Rust (murmur-cloud, murmur-ffi):** the golden envelope fixture (`{text, raw, app, time}` and the same with `fields`) is shared by the Windows and FFI tests, byte-equal. `time` is `clock::iso8601_ms`. A mock server covers 2xx, 500 → "Webhook failed (HTTP 500)", 10 s timeout, no redirect follow, http and https. `check_url` cases move with the code. `redact` never leaks a query. `nativePluginRun` covers interpret failure (no sink runs), the popup text, paste passthrough, and a script plugin returning "not on this device".
- **Kotlin JVM:** the chooser (0/1/n plugins), the `startPlugin` state machine (removed meanwhile, cancel, second tap), the trampoline intent, the tile state, the import merge preview, and the debug log line carrying no URL query.
- **Kotlin JVM, wheel:** slice layout for each docked side and near the top and bottom edges; 1, 3, 4 and 8 plugins (More, dwell paging, Back); release on centre or outside cancels; a drag before the timeout still moves the bubble; slice choice by most-used.
- **Device (LIVE-TESTING.md):** tap still dictates; hold opens the wheel, release on a slice starts that mode, release outside cancels; the wheel at each edge; TalkBack actions and the double-tap-and-hold list; a webhook to a local listener over `http://` on the LAN and `https://`; the pop-up card; paste into a field and from a tile with no field; tile on the lock screen asks to unlock; a pinned shortcut after a reboot (mic not promoted → app opens); a Windows file imports and its script plugin shows "Windows only".
- CHANGELOG and a DECISIONS row per slice.

## Slices

| # | Title | Delivers | Size | Blocked by |
|---|---|---|---|---|
| 1 | Shared webhook client | `post`, `check_url`, `redact`, `outcome`, `TIMEOUT` and the body move into `murmur-cloud` (`webhook` feature). Windows uses them unchanged, plus the golden fixture test. | S | none |
| 2 | Android Plugins page and run pipeline | FFI `nativePluginsSummary` / `nativePluginsSave` / `nativePluginRun`; the pref; list, linear editor, templates, privacy sheet; Test run; `startPlugin`; paste / pop-up / webhook outputs; the round Send again / Copy / Dismiss failure buttons; History; log scrubbing. | L | 1 |
| 3 | Bubble mode wheel | The W1 wheel replaces hold-to-talk and the ✎ / ⇄ extras: Command Mode, Translate, plugins, More with dwell paging and the list chooser; geometry per edge; haptics; TalkBack actions; the one-time notice; CHANGELOG and DECISIONS row. | L | 2 |
| 4 | AI fields step on the phone | The editor card (prompt, fields, Preview) and `run_interpret` through the D128 route. | M | 2 |
| 5 | Launcher shortcuts | Dynamic top-4, "Add to home screen", the trampoline activity. | S | 2 |
| 6 | Quick Settings tile | One tile, the plugin picker in Settings, `unlockAndRun`, a cold start through the trampoline. | S | 5 |
| 7 | Export / import phone ⇄ PC | A plugins file on both platforms, the merge preview, inclusion in the backup. | M | 2 |
| 8 | Automation intent | The exported receiver, "Allow automation apps", the key in `SecretVault`, `plugin` / `text` / `app` extras, the tap-to-run fallback, the locked-phone rule, the copyable Tasker block. | M | 2 (an AI step needs 4) |
| 9 | Share target | `PluginShareActivity` for `ACTION_SEND` `text/plain`: sheet, chooser, paste plugins hidden, 10,000-character limit, result in the sheet; direct share on the per-plugin shortcuts. No text-toolbar entry, no Read aloud here. | M | 2; direct share needs 5 (an AI step needs 4) |
| 10 | Bubble everywhere | "Show the bubble: In text fields / Everywhere", default Everywhere for all users including upgraders; visibility rule (lock screen, shade, restricted, hide list, own screens; fullscreen apps still show it); dot look with no field; tap with no field → answer card with Copy; battery and jank check. | M | none |
| 11 | Selected text on the wheel | The only selection route: read the selection when the wheel opens (focused node, IME, bounded walk for non-editable nodes); selection-aware slices (Read aloud, plugins fed the selection without speaking, Command Mode in fields); limits and sensitive-node guard. **Must test Chrome / WebView selection on the phone and report per app.** | M | 3, 10 |
| 12 | Read aloud with murmur-server's voice | murmur-server's `tts` voice as the first source (curated D148 list, F4 default) through a new FFI call on the remote client; own AI server, then phone voice as fallbacks; voice picker in Settings › Read aloud; Speaking card stop and pause unchanged. | M | none |

Slices 3–9 can run in parallel once 2 lands, except 6 (after 5). Slices 10 and 12 need no plugin work and can start at once. Slice 11 needs the wheel (3) and the bubble everywhere (10).

## Open questions for the owner

Answered 2026-12-07: the bubble shows everywhere by default for all users, fullscreen apps included; there is no text-toolbar entry, so the bubble is the only selection route; the bubble trigger is the W1 mode wheel and hold-to-talk is removed; the automation intent and the share target are in v1; a failure on the bubble shows round Send again / Copy / Dismiss buttons like the paste error (variant A); backup and export include webhook URLs with no warning; a failure offers Send again and Copy, with no queue.

1. **Tile slots (later).** Android's pull-down Quick Settings panel can hold Murmur tiles. v1 has one tile that runs the plugin chosen in Settings. "3 slots" would mean three separate tiles, each tied to its own plugin, so three plugins are each one tap away. *Recommend: one tile for v1, slots later if the one tile gets used.*
2. **Preset templates:** which ones ship? *Recommend: Blank webhook, Webhook with AI fields ("task": title, due date), Pop-up with AI fields. Hints in the URL field name n8n, Make, Zapier and Home Assistant webhook URL shapes. No per-vendor code.*
3. **Offline queue later?** *Recommend: only if Send again proves not enough in real use.*

## Screens

For the visual designer. Each item lists what the screen must show.

1. **Plugins list.** A drawer entry "Plugins". Rows: name, output icon (paste / webhook / pop-up), host for webhooks, an "AI" chip when there is an AI step, an On switch, and a "Windows only" or "Needs a newer version" badge (row greyed, switch disabled). Header actions: New plugin, Import, Export. **Empty state:** one line on what a plugin is, plus New plugin and Import from PC.
2. **Template picker.** A sheet with the presets (question 2), each with a one-line description and an output icon.
3. **Editor.** Name (≤ 40), On, Output selector (Paste here / Send to a webhook / Show in a card). For a webhook: URL field (query masked until tapped), "Sends to: host", and an http hint. The optional AI step card (prompt, fields `name: hint`, Preview). A "What is sent" line. Buttons: Test, Save ("Saved" for 3 s), Delete, Add to home screen. **Read-only state** for script, graph-shaped or unknown plugins: a banner saying why, and every field disabled.
4. **Privacy sheet.** The host name in bold, the list of what is sent (text, raw, app, time, fields), Send / Cancel, "Shown once per address".
5. **Test result sheet.** The JSON body as sent (with fields), the status ("HTTP 200 in 340 ms" or the error sentence), Copy body.
6. **Bubble mode wheel:** the semicircle for a bubble docked left and right, and near the top and bottom edges. Show the idle and hovered slice (grown, label), Command Mode, Translate, 1–3 plugin slices, the More slice and its dwell-paged state with Back, the centre cancel zone, and the "Modes, N options" announcement. Also the one-time "Holding now opens modes. Tap to dictate." notice.
7. **List chooser (behind More, and TalkBack's double-tap-and-hold):** every runnable plugin with its name and output icon, scrollable, with a close control.
8. **Bubble, recording / processing for a plugin:** the plugin's name as a chip on the preview line ("Notes ▸ recording", "Sending to Notes…", "Reading fields…").
9. **Bubble outcomes:** a success flash ("Sent to Notes"); the pop-up card (text or `name: value` lines, Copy, Close); the error card ("Webhook failed (HTTP 500)" / "…could not connect" / "AI couldn't read fields: …" / "Plugin was removed or changed") as round Send again / Copy / Dismiss buttons on the bubble, styled like today's paste-error state (variant A).
10. **Quick Settings tile:** states for a plugin chosen (its name, inactive), recording (active), no plugin chosen (subtitle "Choose a plugin"), and mic not ready (opens the app).
11. **Tile setting:** Settings › Plugins tile, a picker of runnable plugins.
12. **Launcher:** the shortcut icon style for plugins (one generic glyph with the name), and the "Add to home screen" system dialog trigger.
13. **Import preview:** counts (new / replace / Windows only), per-row Replace toggles, Import / Cancel. **Export:** file name, Save / Share.
14. **History row:** a plugin badge with name and outcome (sent / failed / shown), and Send again on a failed one.
15. **Share sheet:** a bottom sheet over the sharing app. It shows the first lines of the shared text and its length, the plugin list (name, output icon, host), and "Sends to: host" for the picked plugin. States: running ("Reading fields…", "Sending…"), sent (auto-closes), pop-up result (text or fields, Copy, Close), error (Send again / Copy / Close), too long, nothing to send, and no plugins (link to Plugins).
16. **Direct-share targets:** the per-plugin icon and label in the share sheet's top row (the same glyph as the launcher shortcut).
17. **Automation settings** (Settings › Plugins): the "Allow automation apps" switch with one line on the risk; when on, the key (masked, Copy, Regenerate with a confirm saying old flows stop working) and the copyable Tasker block (action, package, class, extras).
18. **Automation notifications:** "Tap to run <plugin>" (service not ready or phone locked); "An app tried to run a plugin with a wrong key" (at most hourly).
19. **Mic not ready** (trigger fired after a reboot): the existing open-the-app prompt, worded for plugins.
20. **Bubble with no field:** the dot look resting over any app (both docked sides), its lift above the keyboard when a field opens, and the "Show the bubble" setting (In text fields / Everywhere).
21. **No-field dictation result:** the answer card with the dictated text, Copy and dismiss.
22. **Selection-aware wheel:** the wheel with Read aloud first, plugin slices marked as "send selection" (no mic glyph), and Command Mode only in a field. Also a short hint when the selection is too long or comes from a sensitive field.
23. **Read aloud voice picker:** server voices (curated labels), own AI server, phone voices per language, and the Speaking card (pause, stop, notice line) on the bubble.
