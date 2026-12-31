# Changelog

All notable changes to Murmur (Windows app, Android app, murmur-server and
the shared Rust crates) are recorded here. One product version covers the
whole repo; see `docs/versioning.md` (decision D26). The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/) (pre-1.0: a MINOR bump may break).

Write notes under `[Unreleased]` as changes land; `tools/release.sh X.Y.Z`
turns that section into the dated release.

Builds made before the first tag report `0.1.0` (never tagged), plus the
commit (`0.1.0+<sha>`) once versioning landed. The first tagged release is
`0.2.0` and covers everything from the start of the project
(2026-10-17) to that tag.

## [Unreleased]

### Added

- Windows and Android: the Murmur server's page (on Android under More) shows which speech model the server uses, for each language, and its AI cleanup model when it runs one. Every page shows the same status, from the last time the server was asked: by you, or by a dictation that worked or failed. A server that is only busy doesn't show as an error.
- Android: the Murmur server's speech models are named with the language's name for every language (French, not fr).
- Windows: back up your settings, dictionary, snippets, plugins, notes, History, meetings and Insights to a file, and restore them from it, also on another PC (Settings › Data and privacy › Back up & restore). Keys, speech models, audio and plugins' scripts aren't in the file; after a restore Murmur says which keys to type again and which plugins it switched off.
- Windows: "Set up with my organization" in setup. Type your organization's server address and your Murmur key, and Murmur applies the organization's settings and gets the speech model. When the server says that the key is your AI server's key too, that server is set up with it, and Murmur says when it doesn't work. Later: Settings › Engines › Murmur server › Organization, which also has "Reset to organization defaults".
- Android: a fresh install opens a setup of five short pages. Pick this phone, your organization or a backup, allow what dictation needs one page at a time (with the way out when Android blocks Accessibility), and try it. The speech model downloads meanwhile, and the last page shows how far it is. Every page can be skipped, and "Later" goes to Home, where "Finish setup" opens only what is still missing. An update never shows it.
- Android: "Set up with my organization" in the first setup and on the Murmur server's page. Type your organization's server address and your Murmur key, and Murmur applies the organization's settings and gets the speech model from the server. When the server says that the key is your AI server's key too, that server is set up with it, and Murmur says when it doesn't work. Later that page has "Reset to organization defaults".
- Android: without a Murmur server, download a speech model on the phone (Settings › Speech to text, the gear beside This phone, Get a model): English, Hebrew and many languages, each with its size, one of them recommended. It asks first on mobile data, goes on after a break, and the model is in use once it is checked.
- Windows: a language menu on a meeting's page (Automatic, Hebrew, English, Mixed, and your own dictation languages) transcribes the meeting again, while its audio is kept.
- murmur-server: an organization setup file (`org_setup` / `MURMUR_ORG_SETUP`) with the settings new apps start with: engines, AI server models, cleanup level, languages, summary prompt and speech model source. The server hands it to every signed-in app; Windows and Android use it (see Set up with my organization).
- murmur-server: the organization setup file can also set the AI cleanup model on OpenRouter (`[openrouter]`, Windows and Android) and the Android app's bubble size, shrink to a dot, theme, keep both languages loaded, longest dictation and kept recordings (`[android]`). Update the server before you add them: an older one refuses the file.
- Windows and Android: "Set up with my organization" asks "Connect anyway" when the organization's AI server is on the internet without encryption, instead of leaving it out. Cancel leaves the app as it was.
- Windows: the other people on a call are told apart as Speaker 1, Speaker 2 and so on in a meeting's transcript, copied text and summary, once you get the speaker model (Settings › Speech to text › Advanced › Speaker labels, 107 MB). It runs on this PC after the meeting; a voice it isn't sure of stays Others, and meetings already transcribed stay as they are.
- Windows: click a speaker's label in a meeting's transcript to give them a name. All their lines, the copied text and the search use it, and so does the next summary or Regenerate. Two labels can share a name, and an empty one brings the number back.
- Windows: ask a question about a meeting on its new Ask tab. The engine you chose for Summaries answers from that meeting's transcript and Context, in the question's language, and says so when the meeting doesn't cover it. Questions and answers stay with the meeting, the search finds them, and each can be copied or deleted. A Murmur server from before this version can't answer; the page says so.
- Windows: a search box on the Meetings page finds meetings by their title, transcript or summary; in an open meeting the matches are marked, and Enter and Shift+Enter move between them.
- Windows, Meetings: edit the prompt your meeting summaries are written with (Settings › Functions › Summaries › Summary prompt). The next summary or Regenerate uses it on every engine, and Reset brings Murmur's prompt back. A Murmur server from before this version keeps its own prompt and the summary says so.
- Windows, Meetings: a Context box on a meeting's Summary tab for what it was about and who was there. The next summary or Regenerate gets it, to help it spell names and give tasks to the right people; a bigger AI model makes better use of it. When it lists several people, such a model gives a task in a Hebrew summary to one of them only if somebody in the meeting says the name; in a long meeting, one with Speaker 1, 2, 3, or with a summary prompt of your own, it can still guess. A Murmur server from before this version ignores it and the summary says so.
- Windows Plugins: a plugin can start by itself when a meeting ends, once its summary is ready, and send the title, start time, summary, action items and send time to a webhook or a script; its card says how the last meeting's run went.
- Windows Plugins: a webhook step has a Body box for a custom JSON body (it can add the meeting's transcript) when the plugin starts after a meeting, or already has a Body, such as one made on the phone.
- Plugins from your Murmur server, on Windows and Android: an admin puts a plugins file on the server (`plugins` / `MURMUR_PLUGINS`), and the Plugins page has "From your Murmur server" to pick one, see what it does and add it, switched off. When the server's copy changes, the page offers the update.
- Windows and Android: the import preview says what each plugin does, and on Windows which address or program it uses.
- Windows: when your Murmur server has a newer Murmur, the sidebar shows its version and what it adds. One click downloads, checks and installs it and starts Murmur again. It waits for a running dictation or meeting, and you can cancel until it installs. It starts to work with the first release signed with Murmur's release key.
- Android: when your Murmur server has a newer Murmur, Home shows its version and what it adds. One tap downloads and checks it, and Android asks before it installs. It asks before using mobile data or a limited connection, and waits for a running dictation, call transcription, model download or backup. It starts to work with the first release signed with Murmur's release key.
- murmur-server: a folder with a release's files (`updates` / `MURMUR_UPDATES`) offers that release to the apps, with no internet needed.
- murmur-server: `keys import` adds the keys people already have for another system, such as LiteLLM, as Murmur keys, from a list of keys or of their SHA-256. Run it again to add new ones; `--prune` also revokes those no longer listed, and `--ai` says that they are your AI server's keys too.
- Android: call recordings are transcribed in your dictation language, whichever it is, and Automatic works too. With the language detection model a call may switch between Hebrew and English. A language you had chosen for calls stays until you change it. Everything stays on the phone.
- Android Calls, Samsung phones (try-out): "Send to Samsung" on a call transcript writes it into the call's recording and opens it in Samsung Voice Recorder. The sound isn't touched. If writing fails, Murmur puts the recording back, and tries again later when it can't at once; if only opening it fails, the transcript stays in it. The first tap asks for All files access.
- Windows and Android Plugins: a webhook can send a key in a header you name (https:// only). The key stays on this device, for that address, and is in no export or backup. After an import or a restore Murmur says which plugins need their key. A Body can also use {{id}}, {{timezone}} and {{source}}; on Windows only a plugin that has a Body, or starts after a meeting, shows its box.

### Changed

- Windows and Android: "Set up with my organization" also gets a Hebrew speech model from the server when Hebrew is among the organization's languages.
- Windows and Android: setup asks once, with the size of all the speech models it is about to download.
- Windows and Android: if one of setup's speech models fails, the finished ones stay and Try again gets the rest.
- Windows and Android: setup says when Automatic can't tell Hebrew from your other languages, because the server lacks the language-detection model.
- Windows: setup says when there is no Hebrew speech model for an organization that uses Hebrew.
- Android: setup says when only a Hebrew speech model is there and your other languages have none.
- Windows: setup checks for enough free space before it downloads speech models.
- murmur-server: `check-config` and the log warn when the organization setup runs Hebrew on the device but the library lacks a Hebrew speech model or the language-detection model.
- Windows: setup's first screen offers "Use this PC only" and "Set up with my organization" as two equal choices. It also fits when Windows' text size is turned up.
- Windows and Android: the key for your Murmur server is called "Murmur key" everywhere. Its field was "Access token" on Windows and "Token" on Android.
- Android: four tabs at the bottom, Home, Dictionary, Plugins and Settings, replace the menu. Snippets are in Dictionary, Style is in Settings, and notes open from the icon on Home.
- Android: Home lists and searches every dictation, and shows one problem at a time with the button that solves it. Tap a failed dictation to try again. The arrow opens a dictation, to correct its text or use an earlier version again.
- Android: Dictionary is one list of words, fixes and snippets, with one form. A tick adds a suggested word. Style is one page too: a row for each group of apps, and below them the apps you moved to another group.
- Android: Settings fits on one screen. Each row shows its value, or that its place can't be reached.
- Android: Speech to text, AI cleanup and Read aloud each have one page, where you choose where they run. A place that isn't set up yet opens its own page, and the job moves there once Connect worked. When AI cleanup moves, one button moves Translate and Commands & plugins too.
- Android: the Murmur server, the AI server and OpenRouter each have one Connect button. A new address or key is saved once it worked, or when you say to save it anyway. The Murmur server's address and port are one field.
- Android: OpenRouter is one short page with your budget, both models and one switch, "Only providers that keep nothing". It says when the budget is reached or the key's credit is low.
- Android: the speech and AI models on this phone are one list with languages and sizes. Tap one to use it. "Get a model" shows what fits your phone, and says first when a download would replace the model in use.
- Android: Language has a search, and offers the speech model a language still needs. Read aloud shows voices only for the languages you use.
- Android: drag the bubble to "Hide 15 min" in any app to hide it for 15 minutes. Shake the phone or tap "Show now" to bring it back sooner. Before, it hid for 10 minutes, and only over a text field.
- Android: after a failed dictation, tap the bubble to try again, use this phone, or open the right settings. While you dictate, a tap anywhere on the bubble except ✕ stops and types.
- Android: Privacy & backup shows what leaves the phone and what is kept on it. Keep recordings can be Off, and everything that deletes asks first.
- Android: About Murmur replaces Server & diagnostics: whether each part works, a report to copy, Insights, the debug log, and the reset.
- Android: add a plugin with one tap, with Undo. The plugin's page shows only what most plugins need; the rest is under More.
- Android: Delete removes a note, after asking. The Quick note is emptied instead.

### Removed

- Android: the Permissions, History, Functions, Engines and "What's new" pages. What they did is on Home, in Settings, or in "Finish setup".
- Android: OpenRouter's test clip, usage details and "Reset counters", a note's word count, and "Insert with the bubble" for an old dictation (copy it instead).

### Fixed

- Windows: setup keeps speech to text on the engine it is on when you press Continue without a change. With speech on your AI server it could ask for an OpenRouter key, and going on would have sent your audio to OpenRouter.
- Windows: running setup again says so when speech to text moves between your AI server and OpenRouter, and "Keep my old setup" puts it back.
- Windows: "Keep my old setup" no longer stops half way, which could leave your audio going to OpenRouter. When speech to text can't go back to its old engine, it stays on this PC if you moved it there, else it is turned off, and setup says why.
- Windows: when you run setup again and change your AI server, the last step names its new address, and "Keep my old setup" puts back the old address, key and models. When an address can't be put back, speech to text and AI cleanup don't stay on the new one: they are turned off, or stay on this PC, and setup says why.
- Windows: "Keep my old setup" isn't offered when your old servers couldn't be read as setup opened, or after you closed the window during setup, and the last step says why.
- Windows: setup's AI cleanup step saves a second change of mind, such as Murmur server, then Rules only, then Murmur server again, and shows cleanup as off when it is off in Functions.
- Windows: setup's "Also use it for speech to text" moves speech when you tick it, also after Back, and only then: going through setup's steps again leaves speech where you put it.
- Windows, Meetings: with speaker labels, a quick reply of half a second or more no longer goes to the person who spoke before it.
- Windows, Meetings: with speaker labels and the language on Automatic, parts of a call that came back without text are transcribed once more in the meeting's main language, unless that is English. It takes a little longer, and on OpenRouter these extra requests are billed.
- Windows, Meetings: without headphones, a bit of what your PC plays that the microphone heard wrong shows up less often as something you said. When Murmur can't be sure that you were silent, such as over music, the line usually stays.
- Windows: when "Set up with my organization" can't save a key or a setting, your old server, Murmur key and AI server key stay as they were, or setup says so. Before, it said that connecting failed but had already replaced the Murmur key.
- Windows: when an AI server key typed in Settings › Engines can't be saved, the key you had stays, or the page says so. Before, the new key could stay stored though the page showed an error.
- Windows: when removing the AI server key, or saving an AI server in setup's AI cleanup step, fails, the key, address and model you had stay, or the page says so. Before, the key could be gone, or the new one stored, though the page showed an error.
- Windows: each save of your settings, dictionary, plugins, notes, Insights and meetings now waits until it is on the disk, so a power cut right after it doesn't leave an empty file.
- Windows: a settings file that isn't readable text is kept as `prefs.json.corrupt` before Murmur starts with fresh settings. Before, it was overwritten.
- Windows: a change in Settings and a model import that finish at the same moment are both kept. Before, one could undo the other.
- Windows: quitting, updating or restoring right after a dictation keeps its Insights and dictionary counts. An update also keeps what was just typed in a note.
- Windows: changing another setting no longer clears a chosen microphone that isn't plugged in, and quick changes in a row are all kept.
- Windows: a dictation that fails after you spoke is now in History as "Not transcribed" with the reason, and you can retry it while its recording is kept. Before, it was lost.
- Windows: quitting Murmur, updating it or shutting down Windows in the middle of a dictation keeps that dictation in History. If you had finished speaking, you can retry it while its recording is kept. Before, it was lost.
- Windows: a dictation that runs out of time when its words are already there, such as in a slow translation, is now kept in History as "Not pasted".
- Windows: retrying a failed dictation adds its length to Insights too, so the words per minute stay right.
- Windows: downloading a Hebrew speech model in Settings no longer fails when your Murmur server lacks the language-detection model.
- Windows: when setup takes speech models from a folder and one fails, those that worked are used.
- Windows and Android: after your Murmur server got its first AI model, a dictation at the moment Murmur checked the server again could still go to the next AI cleanup engine in your order.
- Android: Home says that a dictation failed and why, such as a key the server refused or an OpenRouter model without a zero-retention provider. Before, it said "(no speech)".
- Android: a dictation that took too long is now kept on Home, and you can retry it while its recording is kept. Before, it was lost.
- Android: on a phone without one of Android's permission pages, its button opens App info. Before, Murmur closed; also when no app could pick a backup file to restore, which it now says.
- Android: with a Hebrew speech model as the only one, Automatic dictates in Hebrew whatever the keyboard. Before, it said no speech model was there unless the keyboard was Hebrew.
- Windows, Meetings: a summary by a small AI model could list a task nobody was given, such as telling a client by Tuesday. It came from the example in Murmur's own prompt, which no longer has one. On a Murmur server this needs its update.
- Windows, Meetings: a summary no longer shows up twice, or with a task called "assistant", when a small AI model starts its answer over.
- Windows, Meetings: with a larger AI model on a Murmur server, a long meeting's notes are shortened as often as needed, instead of failing as "the meeting is too long" after three rounds.
- Plugins: importing a file over a plugin that is on now switches it off, unless only its icon, shortcut or layout changed. One that starts after meetings always goes off, and no longer stays an after-meeting plugin when the file's copy isn't one.
- Windows Plugins: saving a plugin in the editor keeps an AI field's contact mark from the phone, unless you rename the field.
- Windows, Meetings: when a meeting is too long for a summary on your own AI server, the message no longer names OpenRouter.
- Windows: a meeting held mostly in one language no longer comes out with some lines in another; those parts are transcribed again in the meeting's main language.
- Windows: a meeting no longer opens again by itself just after you go back to the list.
- AI on OpenRouter or your own AI server: a call Murmur stops itself, such as a meeting summary that makes way for a dictation, no longer turns AI cleanup off for the next 5 to 60 seconds.
- AI on OpenRouter or your own AI server: an answer cut off by the time limit is no longer taken for a complete one, or reported as unreadable.
- Windows: a meeting summary on your Murmur server that takes longer than a minute no longer fails with a lost connection.
- murmur-server: revoking a key now also closes the connections it has open, within a few seconds and without a restart. A dictation that is running still gets its text; a model download stops.
- Android: a speech model whose download or import ends while you dictate no longer breaks that dictation; the next one uses it.
- Windows and Android: a dictation the Murmur server cuts off now says why, such as a refused key, instead of a lost connection.
- murmur-server: a request without any key no longer counts as a wrong key, so it can't lock an address out.
- murmur-server: when the key list can't be saved (a full or read-only disk), a failed add or revoke no longer takes effect until the next restart.
- murmur-server: a slow disk no longer holds up running dictations while the server saves its keys or usage counts and new connections come in.
- murmur-server: a slow disk no longer holds up dictations while an admin's edit of the team dictionary is saved and apps ask for the list.
- murmur-server: with `state_dir` set, debug recordings (`[debug] capture`) now go to `<state dir>/debug`, as documented, not to the default state folder. Recordings already there are still deleted after `max_age_h` while capture is on; when you turn it off, delete them yourself.
- murmur-server: a dictation cancelled just as it started to wait for a free worker no longer takes up a place in the queue until the next restart. After two of them, a busy server refused every new dictation.
- murmur-server: a long dictionary, such as a full team dictionary in Hebrew, no longer breaks the connection when a dictation starts. The apps need no update for it.
- Automatic language: noisy speech that was taken for English and came back empty is now transcribed in the other language heard in it, in meetings and dictation.
- Meetings, calls and dictation: a few quiet words after a long silence are no longer dropped; they are transcribed with the speech after them.
- Windows, Meetings: typing just before you speak no longer moves the start time of what you say, unless it is as loud as speech.
- Android: picking your AI server for a job no longer allows a saved AI server key at an address it wasn't typed for; the job's page then asks for that server's key.
- Android: with Automatic language, a dictation transcribed again with the other speech model no longer skips AI cleanup.
- Android: at the largest font size, the names of the tabs at the bottom are no longer cut off.
- Android: restoring a backup no longer sends your saved AI server key or Murmur key to a server it wasn't saved for. After a restore, the app names the keys to enter again.
- Android: changing your AI server and its key while a model loads no longer sends the new key to the old server.
- Windows: changing your AI server and its key just as a meeting or a Local API request starts no longer sends the new key to the old server.
- Your own AI server: when the saved key is for another address, AI cleanup, Translate and commands now say that the server has no key saved.
- Windows: an AI server key that can't be saved for a new AI server address leaves the old address and its key as they were.
- Windows: when you change your AI server's address from https:// to http://, the saved key is no longer sent there; the app asks for the key.
- Windows: after you remove an AI server key that was saved for another address, an AI server that needs no key works at once, not only after a restart.
- Windows, Android and murmur-server: when Murmur's speech engine hits an internal error, only that dictation fails. Before, every dictation after it failed too, until a restart.
- Android: trying a dictation again keeps the language you spoke, also after you switched keyboards. Correcting or retrying a translated dictation keeps the translation.
- Android: the resting bubble no longer stays invisible after a start, and a double tap no longer ends the dictation it starts.
- Android: editing a dictionary entry no longer resets how often it was used, and what you typed there stays when the phone turns.
- Android: tapping a Whisper model while Parakeet was in use now switches to it, and the Do not disturb plugin can be saved.
- Android: Back on the page of a server or OpenRouter asks before typed text is lost, and turning the phone keeps it.
- Android: "Can't reach" is said only when nothing answered. A bad certificate, an old version, a busy server or no credit has its own words.
- Android: changing a setting while a speech model loads no longer keeps the old settings in use or holds a second copy of the model in memory, and turning the bubble off frees the model's memory.
- Android: changing a setting while you dictate no longer breaks that dictation; the next one uses it.
- Android: with the bubble turned off, your AI server's saved key is checked as with it on, and text shared to a plugin with AI fields waits for the engine instead of failing. Cancel, or closing the sheet, while it waits sends nothing.
- Android: the share sheet stays as it is when dark mode, the text size or the language changes, so it can't offer a share again that is being sent.
- Android: a plugin's Test run with the bubble turned off turns it on. Before, the bubble showed but Murmur took it for off.

### Security

- Windows, Android and murmur-server: updated libraries with known security problems. On Windows this includes a memory error in the connection to a Murmur server.
- Windows: updated SQLite, the library that stores History, which had a known security problem. The History you have stays.

## [2.6.3] - 2026-12-20

### Fixed

- AI cleanup: every cleanup now lists up to 20 dictionary terms, even when speech-to-text heard a term as an ordinary word nothing matches. Terms near the dictation come first, then the ones you dictate most (both apps count each term's uses), then the newest; a term travels with its sound-alikes. A tidy dictation now also reaches the on-device AI when the dictionary has a short term or one with a digit (ordinary terms still skip it).
- Android: a speech model load that ends during a dictation no longer frees that dictation's engine when the dictionary or language changed at the same moment; the switch waits for the dictation to end.

## [2.6.2] - 2026-12-19

### Fixed

- AI cleanup: dictionary entries now reach the AI when the dictation comes near them, short terms (like `k9x`) and exact spellings included, and a replacement is listed as `sound-alike → term`, so the AI can fix spellings it hasn't seen before.

## [2.6.1] - 2026-12-19

### Added

- Android: a plugin's AI field can be a **Contact field**. Say "tell Dana I'm 10 minutes late"; the phone finds Dana in its contacts and a body template can use `{{fields.to.phone}}` (digits with the country code, no `+`) and `{{fields.to.name}}`. Two matches show a short list to tap one; no match shows "No contact named Dana" and nothing is sent. Such a plugin runs by voice only, not from the share sheet. Contacts are asked for on the first run of such a plugin and never leave the phone, except the picked number and name in that send.

### Fixed

- Windows: a realtime transcription commit that takes longer than the idle limit no longer
  ends the socket with `idle_timeout` before its transcript is sent.

## [2.6.0] - 2026-12-19

### Added

- Android: a **Play a song** plugin template. Say "play Bohemian Rhapsody by Queen" or "put on
  Yellow by Coldplay"; the AI reads the song and artist and Tasker asks Spotify to play the best
  match. The editor's Tasker setup gives the exact Send Intent steps.
- Android: a plugin can ask before sending. With "Ask before sending" on, the bubble shows the AI's fields (or the cleaned text) with Send and Cancel, and the output runs only on Send.
- Plugins: a webhook output can post a custom JSON body. Placeholders `{{text}}`, `{{raw}}`, `{{app}}`, `{{time}}` and `{{fields.<name>}}` are filled in and escaped; a body that isn't valid JSON can't be saved. Set on Android; the PC sends it too.

### Fixed

- Android: the New plugin template list scrolls, so every template is reachable on smaller screens and at large font sizes.

## [2.5.1] - 2026-12-18

### Changed

- Android: a plugin send's Live Update chip now reads "Sending" and its card shows a moving bar.
- Android: all notifications show Murmur's mark instead of a generic microphone; plugin-run and call-transcription Live Updates also use the brand violet.
- Android: an Auto plugin run's Live Update names the plugin Auto picked ("✓ Sent to <plugin>", "via Auto"), and says "Choosing a plugin…" until then.

## [2.5.0] - 2026-12-18

### Added

- Android 16: plugin runs and call transcriptions show as Live Updates (status-bar chip, lock screen, Now Bar) with progress, time left, Cancel and Retry; no text is shown.

### Changed

- Android: Engines checks your engines quietly when it opens, so working ones show "Connected", not "Not tested".

### Fixed

- Windows: the plugin editor's "Saved" no longer pushes the Delete and Save buttons around.
- Android: buttons in a row no longer wrap their label, split a word or get their bottom cut off (Settings › Plugins › Automation and elsewhere). With a large font they stack full width instead. "Copy Tasker setup" is now "Copy setup".

## [2.4.0] - 2026-12-14

### Added

- Windows: Settings › Apps turns on a local OpenAI-compatible API, so other apps on the PC can transcribe a WAV with your engine and cleanup (docs/local-api.md).
- Windows: the local API also takes MP3, M4A, WebM and Ogg uploads, decoded by Windows itself (Ogg needs Web Media Extensions).
- Windows: the local API streams the text as it is ready (`stream=true`), returns segments with times (`verbose_json`) and cuts long files at pauses, waiting while you dictate.
- Windows: apps can ask Murmur to listen (`POST /v1/murmur/dictate`): the bar shows which app the text goes to, your dictation key or silence ends it, Esc cancels, and the text goes to the app instead of being pasted.
- Windows: the local API transcribes live over a WebSocket (`/v1/realtime`, OpenAI's realtime transcription events): text while you send audio, then the cleaned text when the app commits. Your own dictation always ends it.

### Fixed

- Windows: meeting transcription's OpenRouter spend now counts in the monthly budget, and stops at it like dictation.

### Changed

- Releases no longer carry `SHA256SUMS-*.txt` files; check a download against the sha256 GitHub shows next to it.

## [2.3.1] - 2026-12-14

### Changed

- Android: the Plugins list drops the grey preview line; names get the row and wrap to two lines.
- Android: Settings › Digital assistant is just the one row; the "How to set up" steps are gone.
- Dictionary suggestions list the most often fixed words first, then the newest (both apps).

## [2.3.0] - 2026-12-14

### Changed

- Android: Insights titles the 7-day chart *Words per day*, and its total reads "8,725 words".
- Android: Settings opens with Engines & functions; Theme is a General row; Plugins moved to the menu; one Style row (Style per app opens from the Style tab).
- OpenRouter and the AI server are separate engines: the Cloud provider switch is gone from Engines, and each function picks either on Functions (e.g. AI cleanup on OpenRouter, Commands on the AI server). Upgrades keep every function on the engine it used (D200).

### Fixed

- Android: Back from the Style tab opened from Settings returns to Settings, also after several round trips or a visit to Style per app, instead of leaving the app.
- Android: no more "Ready to dictate" notification while Murmur is idle. It shows only during a long dictation ("Listening…"), or when accessibility needs fixing. A voice run from an automation app now asks for a tap while Murmur is idle.

## [2.2.1] - 2026-12-13

### Changed

- Both apps: the formatting rules (spoken punctuation, fillers, "scratch that") now always run. Android drops the *Auto-format* switch from Language, Windows drops *Formatting rules first* from AI cleanup; a saved "off" is ignored.
- Android: Home has a slim search field above the cards; it filters all saved dictations as you type, with a × to clear.
- Windows: a saved setting shows a tiny green check in its row's corner for a moment, instead of "Saved" at the bottom of Settings.

## [2.2.0] - 2026-12-13

### Changed

- Both apps: one name per thing. "Murmur server" (murmur-server) and "AI server (OpenAI-compatible)" replace "Your server" / "Your own AI server"; the OpenRouter page, Notes, Style and "Show in a card" are named the same on Windows and Android.
- Windows: Scratchpad is out of Beta, notes can be deleted and empty ones are discarded; meetings can be renamed; Style chips show app names; What's new shows the newest release, with links to the pages it names.
- Both apps: dictionary suggestions skip phrases, number words and common words, and add "Dismiss all"; Android uses compact ✓ / ✕ buttons, Windows explains export in plain words.
- Windows: Home and Insights fit the smallest window, deleting a dictation can be undone for 6 s, Hebrew previews and transcripts read right to left, and Insights names apps (leaving Murmur out).
- Windows: Data and privacy, the Home banner, OpenRouter's "Used for", spend labels and the sidebar card follow Functions; each function page shows what runs it now and its unencrypted warning.
- Windows plugin editor: Test run says what it would paste (with Copy) under the toolbar and opens the last step's output; the AI step is "Ask AI" with a growing Instructions box; a new plugin asks for a name only on Save.
- Android: quieter Plugins page and editor. Rows say what a plugin does (no host, no AI badge), the tile choice is one row, Tasker details fold away, and the editor pins Save with Add to home screen and Delete in a ⋮ menu.
- Android: the drawer, Settings, Permissions and Server & diagnostics all show what Functions chose (no more "Cloud, then rules"); Permissions says where audio goes and what leaves the phone, and keeps only permissions (engine status moved to Server & diagnostics).
- Android: compact Home cards (tap to copy) with an "Older dictations" row, a summary line on dictation details, a clearer Calls language toggle.
- Windows Settings: keyboard focus stays inside it, a failed server test says what to fix, Shortcuts lists plugin keys, the sidebar card shows models and opens Functions, and each settings item has its own icon.
- Windows plugin templates: the TickTick token, the agent's folder and the notes file are set on the plugin (the token in Credential Manager), and each template says what it does in plain words.
- Both apps: each plugin template has its own "Use when…" example and test sample, an empty "Use when…" asks to be filled in, placeholders are italic, and the Windows shortcut field says "Press keys…".
- Android: settings pages save each change at once ("Saved"), Excluded apps is a searchable app list with checkboxes, and Timing uses a switch, a seconds slider and a minutes stepper.
- Android: shorter drawer (one Bubble switch; the quick note sits in Notes), "Bubble & Carousel" page, digital assistant setup steps, Writing style opens the Style tab, Mock engine moved to Server & diagnostics, version without the build hash until tapped.

## [2.1.1] - 2026-12-12

### Changed

- Windows: every page, dialog and setup step has short help texts, one short line per setting at most.
- Android: shorter text throughout the app. Each setting has at most one short line under it, page intros are one sentence or gone, and the long explanations are removed (consent wording kept, shortened).

## [2.1.0] - 2026-12-12

### Changed

- Android Settings, Functions: a compact list, one row per function with its engine on the right ("Off" or "Set up" when it has none). A row opens that function's own page with its engine choice, its options and the rest of its settings: AI cleanup's strength and time limit and Read aloud's speed and voices now live there, and their separate pages are gone (D193).
- Android Settings, Engines: a compact list with each engine's status. A row opens that engine's page with everything it needs: This phone holds the speech model, Whisper / Parakeet and the AI model; Your server holds the server form and Users & keys; OpenRouter holds the key, with the former Cloud page under Models & limits. The cloud provider switch sits at the top of Engines. The Settings home has one "Engines & functions" group, and the home's engine lines open their function's page (D193).
- Windows: Settings is simpler. One "Engines & functions" group replaces Models and Connections: Engines and Functions are compact lists, one row per engine (with its status) or function (with its engine). A row opens its own page, such as "Engines › Your server" or "Functions › Read aloud", with everything it needs: Speech to text and AI cleanup now live under Functions, and Your server, Users & keys and the AI provider settings under Engines. The breadcrumb or Esc goes back, and the help texts on these pages are one short line at most (D194).

### Fixed

- Android: running Dictate or Auto from a shortcut (for example the side key through RegiStar) no longer closes the app you were in and shows the home screen; the bubble and card show over that app and a paste lands in it (D195). After updating, open Murmur once, then pick *Murmur › Dictate* or *Murmur › Auto* again in RegiStar, Routines or wherever a shortcut was mapped or pinned (the old ones stop working). In the icon's long-press menu they now come after New note and Quick note.
- Plugins: a field hint may now contain `;`. The AI fields box reads one field per line (a `;` no longer starts a new field), so saving a plugin made from the Do not disturb template no longer adds three junk fields and cuts the `until` hint short. A Do not disturb plugin saved before this fix keeps its junk fields: re-create it from its template.
- Android: Calls no longer fails a new call recording with "no audio track" right after the call. It waits until the phone has finished writing the recording (D196).

## [2.0.6] - 2026-12-11

### Added

- Plugins: pick an icon for a plugin (Icon in the editor, a searchable grid of 109 Material Symbols, or None). It shows on the Plugins list on both apps, and on Android on the bubble's wheel, the Run plugin tile, launcher shortcuts and the selection menu. Templates start with one. A plugin without an icon looks as before.

### Changed

- Meeting summaries now open with a short gist, then key points, decisions and open questions (each only when there are any), in the meeting's language; action items name an owner and a due date only when one was said (D192).
- Plugins: every plugin now works both ways, and "Runs on" is gone from the editor. With text selected it runs on that text (Android: the Carousel, the selection menu and Share list every plugin; Windows: tap the plugin's shortcut, or hold it over a selection), and a Paste here output replaces the selection; with nothing selected it records what you say, as before. A plugin with no AI step gets the selected text as what you said. Auto still works only on what you say.

## [2.0.5] - 2026-12-10

### Fixed

- Windows: Read aloud on a server without its voice model now says "Read aloud is set to your server, which failed (it has no Read aloud voice yet: add its voice model, see the server's setup guide)" instead of a key-management error.

## [2.0.4] - 2026-12-09

### Added

- Windows: plugins can run on selected text too. Set "Runs on: Selected text" in the plugin editor, then select text in any app and press the plugin's shortcut: it runs at once with no speaking, and a Paste here output replaces the selection. Polish and Prompt Builder are new templates in the New plugin list (D189).

### Changed

- Windows: Transforms are now plugins. On update each transform becomes a selected-text plugin with the same name, instruction and shortcut (switched off if Transforms was off; a shortcut another one already uses is dropped and the Plugins page says so once), and the Transforms page is gone. Auto apply (a transform on every dictation) and the "view changes" shortcut (Win+Alt+O) are dropped: plugins have no equivalent (D189).

## [2.0.3] - 2026-12-09

### Added

- Android: plugins can run on selected text. Set "Runs on: Selected text" in the plugin editor; select text, hold the bubble and pick the plugin (or choose Murmur in the selection menu or Share). It runs at once with no speaking, and a Paste here output replaces the selection with the AI's text; read-only text shows the result in a card. New templates: "Arabic letters" (Arabic typed in Latin letters, rewritten in Arabic script), "Fix grammar" and "Make it shorter". The setting travels in the plugins file (D187).

### Removed

- Android: the note template for Send to Tasker is gone from the New plugin list; Send to Tasker keeps its generic setup, and plugins already made from it keep working (D188).

## [2.0.2] - 2026-12-09

### Fixed

- Android: on a locked phone a plugin's shortcut starts at once again, as up to 1.15.7, and the icon's Dictate and Auto shortcuts now start at once like it, instead of asking for the unlock or holding a cover over the lock screen. Only the digital assistant runs over the lock screen; another app's dictate intent starts nothing while the phone is locked (D186).

## [2.0.1] - 2026-12-09

### Fixed

- Read aloud set to Off on the Functions page no longer speaks: every Read aloud (bubble wheel, selection menu, Share, Windows Command Mode) now says "Read aloud has no engine chosen. Pick one in Settings › Functions." On Android, Read aloud with no choice saved while other functions have one counts as Off too, as the page shows it (D178).

## [2.0.0] - 2026-12-09

### Highlights

Murmur 2.0: every engine is set up in one place and every function runs on the one engine you pick.

- **Engines**: set up each engine once (this device, your server, your own AI server, OpenRouter), each with a Test and a status.
- **Functions**: one engine per function, chosen on one page. Nothing moves to another engine without you, and when an engine fails, Murmur says which one instead of quietly trying another.
- **Plugins and Auto**: plugins turn what you say into actions; Auto picks the plugin that fits.
- **Android**: the Carousel decides what holding the bubble shows and in what order, and Murmur can be your digital assistant (hold the side key, even on the lock screen).
- **Upgrading from 1.x** keeps your setup: each function stays on the engine it ran on, and nothing is sent to OpenRouter that wasn't before. Plugins files from 1.x import as they are.

### Changes

- Android: a new **Do not disturb** plugin template: say "do not disturb until 3pm" or "for 45 minutes" and Tasker turns Do Not Disturb on (priority, alarms only or total silence) and off again at that time; the bubble says "Do not disturb until 15:00". INSTALL.md has the Tasker setup. Existing plugins are unchanged.
- Android: on the lock screen, a plugin's shortcut (also when RegiStar runs it from the side key) starts at once, as the digital assistant does, instead of asking for an unlock that some phones cancelled right away. Pressing the side key again while Murmur is up now runs again (stops a recording) instead of doing nothing. Over the lock screen the bubble and its ✓ now show while recording, the result card stays until you close it or the screen goes off, and a short press on the power key stops the recording and keeps the dictation (D179).
- Android: a plugin run's History details now show what it did: the plugin, which one Auto picked (or that it typed a plain dictation), the AI engine, the fields the AI read and their values, and each output with OK or the error and the time it took. Addresses and keys are never saved there.
- Android plugins: a new **Wake-up alarm** template. Say a time ("wake me up at half past six") and the alarm is set without opening the clock app; the bubble says "Alarm set for 06:30". If the phone's clock app won't do that, it opens filled in instead. Auto picks it when you ask to be woken up. Any alarm plugin can turn on "Set without opening Clock"; existing plugins are unchanged. The alarm's time also accepts "7", "6 pm" and "6.30". On the lock screen, a phone-app plugin that needs the unlock now says "Unlock to finish" instead of claiming it opened.
- Webhook plugins: when the server refuses a send, the error shows its short reason, e.g. "No matching device (HTTP 422)", instead of only "Webhook failed (HTTP 422)". Taken from a short plain-text body or a JSON `message`/`error`/`detail`; HTML pages, long bodies and anything that looks like a link or a key are not shown (D184).
- Windows and Android: a one-time **What's new in Murmur 2.0** page, shown after upgrading from 1.x (not on a new install). It names what changed and opens it: Engines, Functions, Plugins and Auto, and on Android the Carousel and the digital assistant. See it again under Settings → Appearance and app (Windows) or Settings → About (Android).
- Windows: a new Settings → **Functions** page picks the one engine each function runs on: speech to text, meetings, AI cleanup, commands and plugins, translate, read aloud and summaries. Engines that aren't set up are listed greyed out with a link to Engines. Translate's language and Read aloud's voice moved there too. The engine lists on Speech to text and AI cleanup, "Commands and transforms use" and Read aloud's mixed voice list are gone; those pages link to Functions. On upgrade each function keeps the engine it runs on today. A pick that would move other functions with the one cloud provider asks first, naming each one and what OpenRouter would receive. A function nothing ran shows as Off and stays off until you choose an engine for it. Choosing OpenRouter always asks for consent, and setup or other settings pages never change a function's engine behind your back. This PC's AI model now loads only while a function runs on it.
- Android: a new Settings → **Functions** page picks the engine of each function in one place: Speech to text, Hebrew speech, AI cleanup, Commands & plugins, Translate, Read aloud, and Calls (this phone only, shown for clarity). Each tile has one Engine dropdown and that function's own options (model, voice, Translate into); an engine not set up is shown disabled, with a link to Engines. There is no fallback list: if the chosen engine can't run, the function stops with a message naming it. Every function but Calls can be Off; one with no engine says so when used. On first start each function keeps the engine it runs on today, or Off (OpenRouter only if its key and consent are there; never when restoring an older backup). Importing a phone AI model or testing your own AI server no longer turns any engine on. Picking an engine that moves another function (AI cleanup and Translate share one cloud provider) asks first, naming each one and asking for OpenRouter's consent; Cancel changes nothing. The phone's AI model is loaded only while a function uses This phone. Speech to text's and AI cleanup's engine lists, the Commands engine picker, Read aloud's server and own-AI-server voices and the Cloud page's "use the cloud" switches moved here; those pages, the drawer and error notices now link to Functions.
- Android: **Share → Murmur** now offers **Read aloud** first, then the plugins, for apps whose text selection menu has Share but no Murmur entry (the share sheet lists it as "Murmur", no longer "Murmur plugin"). With no plugin that takes text, the sheet still opens with Read aloud.

## [1.16.9] - 2026-12-09

- Android: Auto now has its own icon, a lightning bolt: on its Carousel slice (always in the warm accent) and on the Murmur icon's "Auto" shortcut (the bolt on the purple tile).

## [1.16.8] - 2026-12-09

- Android: with Murmur as the digital assistant, the side key's long press now works on the lock screen without unlocking: dictate, or let Auto run any plugin. A result with nowhere to go shows its card over the lock screen; Murmur's own screens still ask for the unlock. The shortcuts, the Quick Settings tile and the Dictate intent still ask for the unlock first.

## [1.16.7] - 2026-12-09

- Windows: a new Settings → **Engines** page sets up every engine in one place: This PC (whether its speech and AI models are installed or loaded, with a link to manage them), your server (address, access token, certificate fingerprint), your own AI server (address, API key) and OpenRouter (key). Each card has a Test button and a status: Connected, Not set up, or Error with the cause. Your server, AI provider and Read aloud now link there instead of repeating those fields; saved addresses, keys and tokens are kept as they are. Which engine each function uses is still chosen on its own page.
- Android: a new Settings → **Engines** page sets up every engine in one place: This phone (its speech, Hebrew and AI models, with links to manage them), your server (address, port, certificate pin, access token, timeouts), your own AI server (address, API key, model) and OpenRouter (key, and the consents you gave). Each card has a Test and a status: Not set up, Not tested, Connected, or Error with the cause; TalkBack reads and announces it. The Server page under Server & diagnostics and the key and address fields on the Cloud page moved here; every link that opened them (Speech to text, Permissions, the Home card, model downloads) now opens Engines. Saved addresses, keys and tokens are kept as they are. Which engine each function uses is still chosen on its own page. Testing your own AI server here no longer switches the cloud away from OpenRouter while an OpenRouter use is on.
- An OpenRouter key check that fails on a certificate now names the host and the cause, and a failed test of your own AI server no longer uses OpenRouter's wording.

## [1.16.6] - 2026-12-09

- Android: the second app icon "Murmur: dictate" is gone; long-press the Murmur icon and pick Dictate instead (RegiStar, Routines and the home screen can use that shortcut too). The `dev.murmur.action.DICTATE` intent and the digital assistant work as before.
- Android: a new "Auto" shortcut on the Murmur icon starts Auto, which sends what you say to the plugin that fits (a normal dictation with fewer than two plugins or no AI), so RegiStar can put Auto on the side key. Automation apps can start it with the `dev.murmur.action.DICTATE` intent and the extra `plugin_id` = `auto`.
- Android, action needed: a RegiStar or Routines "open app" mapping, or a home-screen icon, for "Murmur: dictate" stops working. Map it again to the Murmur › Dictate or Murmur › Auto app shortcut, or set Murmur as the digital assistant.

## [1.16.5] - 2026-12-09

- Read aloud now uses one voice engine: your server's voice, your own AI server's speech model or this device's voices, whichever it used first before. If that server fails, the reading stops with a sentence naming it, such as "Read aloud is set to your server, which failed.", instead of switching to another voice. Text in a language the server's voice can't read is still read by this device.
- Windows meeting failures now say "Meetings is set to …" instead of "Speech to text is set to …", and Android names Hebrew speech when a Hebrew dictation fails.
- Translate, Commands and Summaries failures now name the engine that failed, such as "Translate is set to your server, which can't be reached. Typed as said.", instead of a bare error code.

## [1.16.4] - 2026-12-09

- Speech to text now runs on one engine: the first one switched on and set up in your list (on Windows, meetings use the first in their own list). If it fails, the dictation stops with a sentence naming it, such as "Speech to text is set to your server, which can't be reached." This device no longer takes over silently when your server is down: switch to another engine in Settings → Speech to text to keep dictating. A dictation that fails this way is kept in History with its recording, so Retry can transcribe it once the engine is back.

## [1.16.3] - 2026-12-09

- Android: Murmur can be your **digital assistant**. Choose it under Settings › Apps › Default apps › Digital assistant app (Murmur's Settings has a shortcut there), and set the side button's press and hold to Digital assistant: a long press then starts a dictation that Auto sends to the plugin that fits, or types it as a normal dictation when Auto can't pick. There is no assistant screen; the bubble shows the recording, and a locked phone asks for the unlock first.

## [1.16.2] - 2026-12-09

- Plugins (Windows and Android): **Auto** picks the plugin for you. Say what you want ("remind me to call the dentist tomorrow") and one AI call chooses the plugin that fits and fills in its AI fields, then runs it; when nothing fits, what you said is typed as a normal dictation. Each plugin has a new optional "Use when…" line in its editor that tells Auto what it is for. Windows: set the Auto plugin shortcut under Shortcuts; a plugin can now be on without a shortcut of its own, and then only Auto runs it. Android: Auto is on the Carousel once you have two or more plugins. It uses the Commands engine.

## [1.16.1] - 2026-12-09

- AI cleanup, translation, meeting summaries and commands now run on one engine: the first one switched on and set up in your list. If it fails (server unreachable, timeout, no key), you get the text with formatting rules only and a short note says which engine failed ("AI cleanup: your server failed — rules only"); another engine is no longer tried behind your back. Your existing order picks the engine, so nothing changes when your first choice works.

## [1.16.0] - 2026-12-09

- Plugins (Android): new "Open a phone app" output: the AI fills in a calendar event, timer, alarm, contact, email draft or text message draft and the phone's own app opens with it: you confirm the event, contact, email or text there; a timer starts and an alarm is set right away, and the clock app opens to show it. One template per app. Windows keeps these plugins and labels them phone only.
- Android: **Settings → Carousel** (was "Bubble & commands") lists everything holding the bubble can show (Read aloud, Command Mode, Translate, Copy last and each plugin that is on), each with its own switch and a place in "Change order". The Carousel always keeps that order: plugins no longer move up as you use them (your current order is kept on upgrade; new plugins go last). A plugin can now be on but kept off the Carousel. The "Command Mode: When text is selected / Always / Off" choice and the "Translate button" switch are gone: Command Mode and Translate show in any text field (Command Mode rewrites the selection, or writes at the cursor with none). "Translate into" is on the Translate row, and the bubble's look settings sit in one Bubble card. Your current Carousel is kept as it was.

## [1.15.8] - 2026-12-08

- Plugins (Android and Windows): a "Paste where you are" plugin can now have an AI step first, and pastes what it wrote: its field named "text", else its first field (for example a "Paste with emojis" plugin); when that field is empty, the dictation is pasted as before.
- Android: "Sent to <plugin>" now shows for 1.5 s after a webhook plugin finishes (was 2.5 s); other hints are unchanged.
- Android: a second app icon, **Murmur: dictate**, starts dictating at once with no screen (open it again to stop), so a side key (Good Lock RegiStar), Bixby Routines, the Edge panel or an automation app (intent `dev.murmur.action.DICTATE`) can start a dictation. On a locked phone it asks for the unlock first, and so do plugin shortcuts.
- Android: a plugin can send its result to Tasker (Send to Tasker), with each AI field as its own Tasker variable, and the new "Daylio note" template tidies a dictated note and hands it to Tasker to open Daylio. The PC keeps such plugins and marks them phone only.

## [1.15.7] - 2026-12-08

- Android: in apps where holding the bubble says "Nothing to pick" (many browsers and chat apps), select text and pick Murmur in the selection menu (Copy, Share, ⋮) to read it aloud with the bubble or send it to a webhook or card plugin.

## [1.15.6] - 2026-12-07

- Android: Settings › AI cleanup › Give up after (1.5 to 15 seconds, as on Windows) sets how long each AI engine may take, your own AI server and OpenRouter included, so a slower AI server can finish instead of falling back to the formatting rules.
- Android and Windows: when AI cleanup gives up on time, History details say so ("AI cleanup timed out after 4.5 s — rules used"), and the first time a hint points to Give up after.
- Android and Windows: with cloud speech to text, a slow provider no longer gets the cleanup's waiting time added to its own before Murmur falls back.

## [1.15.5] - 2026-12-07

- Android: selected text on the mode wheel. Select text in any app, then hold the bubble: the wheel offers Read aloud (with the usual pause and stop) and your webhook and card plugins, which get the selection as their text with no speaking and no cleanup (paste plugins are left out). Command Mode shows only when the selection is in a text field; Translate is left out. Without a selection the wheel is as before. Text in password and other sensitive fields is never read, and only the first 10,000 characters are used (a message says so). Whether a selection can be read depends on the app: text fields and selectable text in regular apps report it; selections in web pages may not (D160).
- Windows: Notetaker starts and stops Jabber and Webex call recordings within seconds. A call whose app runs its microphone and speaker at once now starts in 1-2 s and ends 3-4 s after hang-up (was about 12 s each); mute, a minimised call window and a drop of up to 3 s keep the call. A call that only shows its microphone keeps the 12 s wait. The debug log names the signal that started each call.
- Windows and Android: every connection (your own AI or speech server, OpenRouter, murmur-server, webhooks, model downloads) now trusts the certificates your device trusts, not only the public ones, so a server behind a company or home CA works without a pin (D162). On Android that includes CAs you or your company installed on the phone. When a certificate isn't trusted, the error now says so and names the server (`cert_untrusted`), instead of "can't reach OpenRouter".
- Android: share text to a plugin. Share text from any app and pick "Murmur plugin", then a webhook or card plugin (paste plugins are not offered: there is no field to paste into). Your most used plugins can also appear directly in the share sheet's top row; they open with that plugin picked and send on one tap. The text is sent as it is, without cleanup, up to 10,000 characters; longer text is not sent unless you choose "Send the first 10,000". The result shows in the sheet: Sent, the card's text with Copy, or the error with Send again and Copy. The first send to a new web address asks first, as in the editor. A plugin with an AI step reads its fields from the shared text first; if the AI can't, nothing is sent and the sheet offers Send again and Copy.
- Android: automation apps such as Tasker can run a plugin. Turn on "Allow automation apps" in Settings › Plugins (off by default) and copy the ready-made Tasker setup with its automation key. A call with `text` sends that text straight to the plugin; without it Murmur listens for that plugin. When the phone is locked or Murmur isn't ready to listen, a "Tap to run" notification waits for you instead, and it asks you to unlock first. An answer card that arrives while the phone is locked waits until you unlock. A wrong key runs nothing.
- Android: a "Run plugin" Quick Settings tile. It runs the plugin picked in Settings › Plugins (until you pick one, your most used), shows the plugin's name and icon, lights up while you dictate, and a tap while recording stops. On a locked phone it asks you to unlock first. It works right after a restart too; if the plugin was deleted or switched off, the tile says so and opens Plugins.

## [1.15.4] - 2026-12-07

- Windows: releases carry only the hybrid installer (the setup `.exe` and the `.msi`), and `SHA256SUMS-windows` lists just those, so there is no client-only installer to pick by mistake (D158). A client-only build can still be made from source.
- Android: plugins can have an AI step, like on the PC: in the editor, say what it is and list the fields (one per line, `name: what it looks like`), and Preview them on a sample sentence. The AI engine you chose for commands reads the fields after you speak; a webhook gets them as `fields` (the same body as the PC), a card shows them as `name: value` lines. If the AI can't, nothing is sent and the bubble offers Send again / Copy / Dismiss with the reason. PC plugins with an AI step now run and can be edited on the phone. Two new templates: Webhook with AI fields and Card with AI fields.

## [1.15.3] - 2026-12-07

- Android and Windows: plugins move between the phone and the PC as a file. Export saves `murmur-plugins-<date>.json` (Windows: Export… on the Plugins page; Android: the share icon on Plugins, then Save or Share), with webhook addresses included. Import shows what the file holds first: new plugins, updates of ones you have (Replace or Skip) and ones with the name of one you have under another id (Keep both, Replace or Skip). Nothing you have is deleted, and a PC plugin the phone can't run (a script) comes in marked "Windows only". Replacing keeps this device's on/off switch, and on the PC its shortcut when the file has none. On the PC, a plugin that runs a program, one whose shortcut is already taken (it loses the shortcut) and a phone plugin without a shortcut arrive switched off, and the preview says so; one the PC can't save (such as a script without a full path) is skipped. A file from a newer version of Murmur is refused with a message. Android's "Export all data" backup already holds your plugins.

## [1.15.2] - 2026-12-07

- Android: plugins as launcher shortcuts. Long-press the Murmur icon to start one of your two most used plugins (next to New note and Quick note), and "Add to home screen" in a plugin's editor puts it on the home screen with its icon and colour. A shortcut works right after a restart too: it starts Murmur and then the plugin. A shortcut to a plugin that was deleted, switched off or runs only on the PC says so instead of doing nothing, and so does one used before Murmur has its permissions.

## [1.15.1] - 2026-12-07

- Android: holding the bubble now opens a mode wheel instead of recording; **hold-to-talk is gone** (tap still dictates, tap again to stop). Slide to Command Mode, Translate or a plugin and let go to start listening in that mode; let go in the middle or outside to cancel. With more than three plugins the wheel shows your three most-used and More: rest on More to see the next ones, or let go on it for the full list. The separate Command Mode (✎) and Translate (⇄) buttons beside the bubble are gone too; their settings now decide whether they appear on the wheel. With TalkBack, the bubble's actions menu lists every mode.
- Android: Settings › Plugins lists your plugins like the PC (icon, colour, what each does, a switch), with templates and a simple editor: paste here, show in a card, or send to a webhook (http:// allowed, with an "unencrypted" note). The first send to a new address asks first. Test run records on the bubble; a failed send offers Send again, Copy and Dismiss. Plugins from the PC with a script or AI step show as "Windows only" or "AI fields: not on the phone yet".
- Android: Read aloud now uses your murmur-server's voice first whenever a server address and token are saved (also when dictation runs on the phone), with the same four voices as Windows (American female by default, British female, American male, British male) in Settings › Read aloud. It reads sentence by sentence; when the server is offline, your own AI server's voice reads, else the phone's, with no error shown, and Murmur doesn't ask that server again for 10 minutes unless its settings change. Murmur server reads English; a sentence in another language (such as Hebrew inside English text) is read by your own AI server's voice or the phone's voice for that language, and the reading goes on.
- Android: the bubble now shows in every app, not only in text fields: with no text field it rests as a small dot, and what you dictate there appears in a card with Copy. It stays hidden on the lock screen, in banking apps, in apps you exclude and over Murmur itself. Settings → Bubble & commands → "Show the bubble" switches back to "In text fields".
- Windows: the Plugins page shows each plugin as a full-width card: an icon and colour for what it does (script, webhook, paste, bubble or AI step), its name, a line saying where the dictation goes, its shortcut and its switch. A plugin that is off is greyed out.
- Android and Windows: cloud AI cleanup no longer comes back empty with newer reasoning models (such as Qwen 3.8 27B) before the model list is refreshed; an empty answer now tries your next cleanup option before falling back to the formatting rules.

## [1.15.0] - 2026-12-06

- Android and Windows: AI cleanup in the cloud (OpenRouter or your own server) now gets more time for long dictations (up to 8 s, was the default 2.5 s), so a two-minute dictation is cleaned up instead of pasted as the raw transcript. A quick answer still pastes as fast as before.
- AI cleanup at Medium (cloud models) now drops a leading "so", puts quotation marks around quoted sayings, titles and named sections, numbers steps said in order, writes "kind of" and "want to" for "kinda" and "wanna" in emails and documents (chats keep them), and fixes an obviously misheard common word ("conference loom" → "conference room") while leaving your dictionary words alone. Light and High are unchanged.
- Windows: the Notetaker starts recording (or asks) about 1–2 s after you join a Zoom call, was about 4 s, and stops about 3–4 s after the call ends, was about 10 s. Webex and Jabber calls keep their timing (about 12 s to start and to stop).
- Windows: Nemotron streaming 0.6B is no longer offered as This PC model; Parakeet stays the English model. If Nemotron was your pick, Murmur starts on the default model (Whisper) and keeps your other settings. A Nemotron download already on disk is left there; delete its folder to free the space.
- murmur-server: Nemotron streaming is no longer supported as the speech model.
- Windows: when your server is too slow or unreachable and this PC takes over, Hebrew speech (in the Notetaker or a dictation) is now transcribed in Hebrew; before, the PC could start before its Hebrew model was ready and write English gibberish.
- Windows: Read aloud's server voices are now American female (the one formerly called "American female 2"), British female, American male and British male. The old "American female" is gone; if you had picked it, Read aloud uses the new American female.
- murmur-server: Read aloud sounds cleaner: each sentence gets more refining passes (8 instead of 5). A 150-word passage takes about 4 s longer to prepare, and the first words start about half a second later. `[tts] steps` in the server config changes it.
- Windows and murmur-server: AI cleanup on your server works again for dictations transcribed on this PC. The server's model needs well over 3 s to read its instructions after a cache miss, so every such cleanup ran out of time and the text was pasted with the formatting rules only. The server now finishes reading them in the background after a timeout, so the next dictation is fast, and the PC gives long dictations more time (3 s plus 15 ms per character, at most 8 s), as the server already did for its own.
- Windows: History details name the speech model for every route (this PC, your server or the cloud) and say how the AI cleanup went: which model ran and, when its text was not used, why (for example "AI too slow, formatted text used").

## [1.14.0] - 2026-12-05

- Windows: Settings › Read aloud › Voice lists five server voices by name (American female, American female 2, British female, American male, British male) instead of ten codes; American female is the default, and a server voice you picked that is no longer listed reads as American female. Read aloud now uses your server's voice whenever a server address and token are set, even with "Your server" switched off for dictation; dictation itself still stays on this PC then. If the server was unreachable when Murmur started, Read aloud picks up its voices once it is back, without a restart.
- Windows and murmur-server: Nemotron now transcribes while you speak, so the text pastes about a fifth of a second after a short dictation and about half a second after a two-minute one (was about 7 s after two minutes). Its words show in the live preview as they are heard. Very quiet speech is still transcribed after you stop, as before.
- Windows: Read aloud shows a spinner and "Generating…" (with Stop) until the voice actually starts, then the usual card with Pause and Stop. Stop and Esc cancel it while it is still generating.
- Windows: moving the mouse onto the Read aloud card's Pause or Stop no longer makes the card disappear while the voice goes on; the buttons work. The same fix keeps the hands-free ✕ / ✓ and an error's "Fix →" link on screen under the mouse.

## [1.13.0] - 2026-12-05

- Windows: Test run and Dry run in the plugin editor try the plugin as it is in the editor, saved or not; no need to save first.
- Windows: Save keeps the plugin editor open and shows a small "Saved", so you can test right after saving.
- Windows: a plugin's name and its On switch sit at the top of the editor, always in view; the shortcut stays on the Trigger card.
- Windows: a plugin can be saved without a shortcut (or another missing piece): it is saved switched off, with a note why ("Add a shortcut to turn it on").
- Windows: a plugin's pop-up output now shows its result in the Murmur bubble, where Command Mode shows its answers ("Show in the bubble"): the cleaned text, or with an AI step its fields as `name: value` lines; Esc closes it and History keeps the text. Saved plugins with the pop-up output show there too. A real Test run shows it as well; a dry run shows the text on the node.
- Windows and Android: settings that never needed a choice are gone, each fixed at one value. Windows: the engine badge on the Murmur bar (off), Keep the Murmur bar on screen (off), the Cancel shortcut (always Esc), Use dictionary words when listening (on), Use text on screen (on), Check the server every (30 s) and the Developer page with its 7-tap unlock (the AI cleanup engine library loads from next to the app). Android: the engine badge, the Parakeet decoding choice and Health cache. On both, cloud AI cleanup you consented to always gets the text around the cursor and the words on screen, never the app name; and "Encrypt the connection" is replaced by the server address: start it with https:// (or wss://) to encrypt. A saved encrypted connection keeps working (its address gets wss://).
- Windows and Android: an encrypted server address is now saved as `wss://` + host. Going back to an older build after this update breaks the server connection until you remove `wss://` from the address and turn Encrypt the connection back on.
- murmur-server and Windows: Read aloud can use a natural voice on your server (Supertonic 3: English and 30 other languages, not Hebrew). The server's container downloads it on first start when its models folder is writable; otherwise run `tools/fetch-models.sh --supertonic` into that folder. Windows then reads with it while connected, starting with the first sentence while the rest is made. This PC's voice reads when the server is unreachable, for text the server's voice can't read (such as a Hebrew sentence), and for the rest of a reading the server fails midway. Settings › Read aloud › Voice lists the server's voices next to this PC's; a server voice picked there wins over the Speech model setting.
- Windows: MobaXterm (installed or portable) is a terminal in the Code style group, so dictation there gets the Code style and stays on one line.
- Windows: Nemotron streaming 0.6B (English, 662 MB) can be picked as This PC model in Settings › Speech to text, next to Parakeet and Whisper, and downloaded there. It is an experiment: on our test clips it makes more errors than Parakeet and takes longer to paste (about 1.7 s after a 5 s dictation, 7 s after a two-minute one; the pill says "Transcribing…" when it takes longer than 3 s), it ignores dictionary words while listening, and Parakeet stays the recommended model.

## [1.12.0] - 2026-12-04

- Windows: a plugin can show its result in a pop-up instead of pasting or sending it: the cleaned text, or with an AI step its fields as `name: value` lines, with Copy and Close (Esc closes). In the editor a dry run shows the text on the node instead of opening the window.
- Windows: the Notetaker is no longer hidden. Meetings shows in the sidebar, the tray and Settings › Shortcuts, marked Beta (a badge on the sidebar entry and the page heading). Call detection is off unless you turn it on (a detection setting or meeting shortcut you chose before it was hidden is kept); meetings recorded earlier show in the list.
- Windows and Android: a fifth style group, Code, in Style per app, holding terminals, code editors and AI chats by default; move apps in or out like the other groups. Dictation there gets AI cleanup in the Code style: a capital first letter, no final full stop, numbers as digits ("5.4"), technical names in their official spelling ("PyMongo") and spoken symbols as characters when the words read as a command or path ("dash m" becomes "-m"). Terminals no longer skip AI cleanup; moving one back to Other gives it normal cleanup. In a terminal the cleaned text stays on one line unless you say "new line". With AI cleanup off or in raw mode nothing changes. On Windows the JetBrains IDEs join the Code group too, and an app you had put in Other only to keep its built-in group (an AI app or terminal) moves to Code.
- murmur-server: update the server before the apps, so it reads the Code group (an older server gets these dictations as Other). On Windows, going back to an older build after choosing Code for an app resets your settings.
- Windows: the Notetaker's "Record this meeting?" window sizes itself to its text, so Not now and Record are no longer cut off at the bottom (for example at 125% or 150% display scale).
- Windows (Notetaker, still hidden): a meeting's page has two tabs, Transcript (opens first, with Copy transcript) and Summary (the summary and action items, who wrote it, Regenerate and a new Copy summary that copies both as plain text; says when the summary is being written, failed or not made yet). Arrow keys move between the tabs and each tab keeps its scroll position.
- Windows: Notetaker (still hidden) stops a recording it started about 12 s after a Zoom call ends, even with Zoom still open on its home screen; before, Zoom's leftover sound stream kept the call going and the recording ran on.

## [1.11.4] - 2026-12-04

- Windows: inline links in Settings help text (Read aloud's "(AI provider).", Shortcuts' "Plugins.") stay on one line with their brackets and full stop instead of leaving them alone on the next line.
- Windows: the Plugins editor's graph is restyled as a node graph on a dotted board that fills the editor's height: the trigger with Speech to text under it, the AI step in the middle and the output on the right, at full size. Cards show each step's kind, name and details (the trigger's keys; the AI step's fields; a webhook's URL, method and what counts as success; a script's path, interpreter and timeout), with ports, curved edges, the selected step and the edges out of it in purple and a dashed line where the text is also sent. A plugin still in the old automatic layout is laid out anew; one whose steps were moved keeps its places. "+ Add step", "Test run", the test sample and Dry run sit along the bottom of the board, the panel beside it names the selected step, and the saved plugins' chips are slimmer pills.

## [1.11.3] - 2026-12-03

- Windows: the search field in Settings is full width again, with its suggestions in a readable list under it instead of two narrow columns side by side.

## [1.11.2] - 2026-12-03

- Windows: a plugin's editor is its own page in the main window instead of a small dialog that squeezed its graph. "← Plugins" or Esc goes back; leaving for another page keeps unsaved changes for when you come back. Delete asks first, and Save refuses if the plugin was changed or deleted elsewhere meanwhile.
- Windows: a plugin's graph shrinks to fit the editor's width, so every step shows without scrolling sideways, and the box is only as tall as the graph.

## [1.11.1] - 2026-12-03

- Windows: the Plugins icon is now a set of blocks.

## [1.11.0] - 2026-12-03

### Added

- **History shows how each dictation was made (Windows, Android).** On Windows, each row on the main page has a Details (ⓘ) button that opens a panel. On Android, a dictation's details page has new rows. Both show the type (dictation, Command Mode, transform), where speech ran, the speech model, the AI cleanup model, the cleanup level, the style, the language, the word count and, on Windows, the app, the audio length and the processing time. These are saved with every new dictation. Older dictations, and values an engine doesn't report (this PC and your server don't name their speech model), show "Not recorded". A retry saves the details of the new version. Android backups carry the new fields (D131).
- **Windows: each plugin is a graph in its editor.** Its trigger, Speech to text and its steps are drawn as boxes joined by lines; scroll the box to see more. Every plugin shows its steps, instead of a "made elsewhere" note. You can move a step by dragging it, or by focusing it and using the arrow keys (Shift moves further); its place is saved with the plugin. Steps without a saved place get one that doesn't overlap the others (D124).
- **Windows: edit a plugin on its graph.** The plugin editor is now the graph with a panel beside it, replacing the form. "+ Add step" adds the AI step (reads fields) or the output (paste, webhook or script); a second output or a second AI step is refused with a short reason. Select a box (click, or Tab to it and press Enter) to edit it in the panel: the plugin's name, shortcut and on switch, the AI step's text, fields and preview, the webhook URL or the script, and "Goes to", which joins steps; a join that would make a loop, or one out of the output, is refused. Every plugin opens editable, including ones a newer version made (their unknown steps can be joined, moved or deleted). Deleting a step joins what came before it to what came after.
- **Windows: test a plugin on its graph.** The Test tab is gone: "Test" under the plugin's graph runs the saved plugin on a typed sample (or hold its shortcut and speak), and each box gets a badge with its result in words ("ok · 120 ms", "failed · 40 ms"). Speech to text shows the raw transcript, or "skipped" for a typed sample. Select a box to see what its step got and gave, and "Retry this step" runs only that step on what the steps before it gave (after a retried AI step, the output gets its new fields). Test tests the saved plugin, so with unsaved changes it waits: "Save to test your changes". "Dry run" (on by default) asks the AI but sends, runs or pastes nothing. A screen reader announces the run's outcome (a failure as an alert), and reads a box's result when the box is focused; the badges don't animate when Windows asks for reduced motion.
- **Windows: New plugin starts from a template, and saved plugins are chips.** "New plugin" opens a picker: Blank, TickTick task, Start Claude agent, Send to webhook, Python script or Notes file. The one you pick opens in the graph editor. A starter script it copies never replaces a copy you already edited. The Plugins page shows each saved plugin as a chip with its name, shortcut and output type, plus what it still needs before it can run (for example "Off until you set a shortcut."). Click the chip to open the plugin in the graph editor. The switch beside the chip turns the plugin on or off at once. The chips replace the list and the "Start from a template" section. At 20 plugins, "New plugin" is off and says why.

- **Windows: search the settings.** A search field sits at the top of the Settings sidebar (Ctrl+F jumps to it while Settings is open). Type part of a setting's name, its description or a common word for it ("hotkey", "microphone", "dark mode") and up to 8 matches show with their page. Pick one with a click or the arrow keys and Enter: its page opens, scrolled to the setting, which is highlighted for a moment (without animation when Windows asks for reduced motion). Esc clears the search. Settings hidden in your build are not suggested.

### Changed

- **Windows: a plugin sends to one place.** The editor no longer has "Also send to": each plugin pastes, calls a webhook or runs a script. A plugin you saved with two outputs keeps the first; each other output becomes its own plugin named "<name> (webhook)", "(script)" or "(paste)", switched off and without a shortcut, so nothing is lost, even when that takes you past 20 plugins (D133).
- **Windows: voice actions are now Plugins, in the main side panel.** They moved out of Settings to their own page next to Style, with a puzzle-piece icon. The editor, your saved plugins and their shortcuts are unchanged; old links to the page still open it.
- **Read aloud with your own server's voice starts sooner and reads long text.** Windows and Android send the selection one sentence at a time (at most about 300 characters, split at a comma or space when longer) and play each as it arrives, asking for the next sentence while one plays. A slow server no longer times out on a long selection. If a later sentence fails, reading stops with the usual error; Esc or Stop asks for nothing more. Phone and PC voices are unchanged.

- **Android: Read aloud has its own Settings page, with a voice per language.** Settings → Read aloud holds the Reading speed, a voice for each language (English, Hebrew, your dictation and keyboard languages) and your own AI server's voice. Each language opens a list of only its voices, with readable names such as "English (US) · Voice 3 · high quality" and Automatic first; ▶ plays a short sample at your Reading speed. Read aloud uses the voice for the selection's language, else Automatic. A voice you chose before moves to its language, and backups carry the new setting. The Bubble page is now "Bubble & commands".
- **Windows: the Verbatim cleanup level is gone.** Settings → AI cleanup now offers Rules only, Light, Medium and High. If you had Verbatim picked, Murmur switches you to Rules only once, so punctuation, numbers and spoken commands are tidied by the fixed rules on your PC (still no AI).
- **Windows: Settings → General and System are replaced by pages named for what they hold.** Dictation (microphone, languages, hands-free, longest dictation, live preview, sounds, pasting, learning from corrections), Shortcuts, Read aloud, and Appearance and app (theme, Murmur bar, engine tag, start at sign-in, run setup again). Every setting keeps its value; only where it is shown moves. Settings opens on Dictation.

## [1.10.1] - 2026-12-02

### Fixed

- **Android: read-aloud settings are easier to find.** The Settings row that opened the bubble page was called "Bubble size", although that page also holds Command mode and Read aloud (Reading speed, Voice, your own server's speech). The row and the page are now called "Bubble, commands & read aloud".

## [1.10.0] - 2026-12-02

### Added

- **Windows: voice actions.** Settings → Voice actions lists actions you make yourself: hold an action's shortcut, speak and let go, and the cleaned-up dictation is pasted where you are, sent to a webhook, or both at once ("Also send to"). Each action has its own shortcut, so several can sit side by side; the bar says what each part did ("Sent to webhook · Pasted"). The webhook setting that was under General moves here: your URL and shortcut become one action, switched on if both were set. Going back to an older version afterwards loses that webhook setting (D124).
- **Windows: voice actions can run a script.** Pick a Python script, a PowerShell script or any program as "Send to" (or "Also send to"): it gets the dictation as JSON on its input, never as arguments, and the first line it prints shows on the bar (its first error line if it fails). It runs without a console window, with your permissions, and is stopped with everything it started after 10 s. Keep keys in your environment variables (D125).
- **Windows: voice actions can read fields with AI.** In the voice action editor, turn on "Read fields with AI first", say what the dictation is and list the fields you want (one per line, such as `title` or `due: YYYY-MM-DD or null`). Preview shows what the AI reads out of sample text. The fields are sent as `fields` next to the text to the webhook and the script. The AI engine is the one for commands and transforms: this PC, your own AI server, or OpenRouter only with its permission. If the AI isn't on, takes more than 8 s or doesn't answer with the fields, nothing is sent, the bar says "AI couldn't read fields" and the text stays in History. A paste in the same action waits for the fields. Esc while the AI reads stops the action at once and nothing is sent (D127).
- **Windows: voice action templates.** Settings → Voice actions has a "Start from a template" gallery: TickTick task, Start Claude agent, Send to webhook, Python script, Notes file and Blank. A card opens the editor filled in, with no shortcut yet. Cards that run a script copy a starter script to `%APPDATA%\Murmur\actions` the first time and never overwrite it, so your edits stay. Each script reads the dictation as JSON on its input and takes its settings from environment variables: the TickTick task script adds the task through TickTick's Open API with your token in `TICKTICK_TOKEN` (and has the AI read a title, due date and list first), the agent script starts `claude -p` in `MURMUR_AGENT_DIR` and returns at once, and the notes script appends each dictation to the file in `MURMUR_NOTES_FILE`.
- **Windows: test a voice action.** The voice action editor has a Test tab for a saved action. Type a sample and press "Run test", or hold the action's shortcut and speak: each step shows what it got, what it gave back (the AI's fields, a script's whole output), how long it took and any error. A typed sample skips speech-to-text and cleanup. "Dry run" (on by default) still asks the AI but sends and runs nothing, and a typed test never pastes. "Retry this step" runs one step again on what it got; without dry run that really sends again. One test runs at a time, none while you dictate, and Esc stops it.
- **Windows: Command Mode and transforms can use their own AI model.** Settings → AI cleanup → "Commands and transforms use": Same as cleanup (the default, unchanged), your own AI server, Cloud · OpenRouter (only after its permission) or This PC. Dictation cleanup keeps its own order and AI provider, so your server can clean dictations while commands go to your own AI server, whichever AI provider is picked. If the chosen engine isn't ready, the bar says so and no other engine is used.
- **Android: Command Mode can use its own AI model too.** Settings → AI cleanup → Commands: Same as cleanup (the default, unchanged), your own AI server, Cloud · OpenRouter (only after its permission) or This phone. As on Windows, your server can clean dictations while commands go to your own AI server. If the chosen engine isn't ready, the bubble says so and no other engine is used. Backups carry the choice.
- **Android: "read this to me".** Select text, tap ✎ and say "read this to me" (tested in English, Hebrew, German, French and Spanish): the phone reads the selected text aloud with a voice installed on the phone, never an online one. The bubble shows "Reading aloud" with a Stop button, and starting a new dictation or command stops it first. The text in the field never changes, and History lists it as spoken. With nothing selected it says "Select text to read aloud". Read aloud is not yet on Windows: there it shows a notice and changes nothing.
- **Command Mode understands "read this to me" with the small AI model.** With the server's default model (Qwen2.5 1.5B), asking to hear the selection now reads it aloud 36 times in 38 in our test (English, Hebrew, German, French and Spanish), up from never: before, the model rewrote the text instead. "Read this and fix the typos", "translate this" and "say this more politely" still edit the text in English and Hebrew; in German, "say it more politely" is still read aloud. "What does this say?" now gets an answer instead of an edit, and a Hebrew selection is no longer read with an English voice. Edits are as good as before.
- **Windows: "read this to me".** Select text, hold the Command Mode keys and say "read this to me": the PC reads the selected text aloud with a Windows voice for its language (the default voice when there is none), on this PC. The Murmur bar shows "Reading aloud" with the start of the text and a Stop button. Esc, Stop, or starting any dictation, command or transform stops it first, so the microphone never hears it. The text in the field never changes, and History lists it as "Read aloud". With nothing selected it says "Select text to read aloud".
- **Read aloud: Pause and Resume, and long selections.** The "Reading aloud" card on the Android bubble and the Windows Murmur bar has a Pause button; Resume goes on from the sentence it paused in. Stop, Esc and starting a new dictation, command or transform still stop it, also while paused. Android reads a long selection sentence by sentence, so text longer than the phone's voice can take at once is read to the end.
- **Read aloud: speed and voice.** Settings → Read aloud (Android: Bubble settings; Windows: General) has a Reading speed from 0.5× to 2× (1× by default) and a Voice: "Automatic by language" (the default) or one of the voices installed on the device. When no voice for the selection's language is installed, the card says so ("No Hebrew voice installed") and the default voice reads it. Both settings are kept across restarts and in Android's backup; older settings start at the defaults.
- **Read aloud with a voice from your own AI server.** Settings → Read aloud (Android: Bubble settings; Windows: General) has an optional speech model and voice for your own AI server (empty by default, which keeps the device's voice). It is used only while your own AI server is the chosen AI provider. With a model set, the selection is read by that server (its OpenAI-style `/v1/audio/speech`) at your Reading speed, and Pause, Resume and Stop work as before. If the server is down, answers with an error or sends audio that won't play, the device's own voice reads instead, within about a second when the server can't be reached and after 8 seconds when it stops answering. The text goes only to your own AI server, never to OpenRouter or murmur-server; no permission is asked, and a saved key still goes only to the address it was tested on. Android's backup carries the setting.

### Changed

- **Your own AI server is now listed above Cloud.** In Windows setup ("Polish what you say?"), Windows Settings → AI provider and the Android Cloud page, your own AI server comes before Cloud (OpenRouter). Only the order changed: what starts selected and what each choice does stay the same.

### Fixed

- **murmur-server: a stopped server no longer answers one last request.** A request that arrived while the server was shutting down could still be served, or cut off without an answer; now every connection after the stop is refused.
- **Windows: an error on the Murmur bar can no longer be wiped away early.** An error stays at least 4 s, until you press Esc, or until you start a new dictation. Two late messages could still cut it short: a "fell back" cloud notice that arrived just after the error replaced it, and a webhook that was dropped after its dictation had already timed out put the bar back to rest at once.
- **Windows: a failed "paste last transcript" no longer leaves its error on the bar for good.** Like every other error, it now stays at least 4 s (longer for a long message) and then goes away, Esc closes it, and starting a dictation replaces it at once. Before, it stayed until your next dictation.
- **Windows: the developer debug log records the right style when the app is slow to read the text field.** A dictation's line could be written before the field snapshot finished, and then showed the "other" style. A pasted, sent or answered dictation's line now waits for the snapshot, which its History row already did, so it adds no extra delay.

## [1.9.0] - 2026-12-01

### Removed

- **Android: one app instead of three.** The phone-only and server-only Android builds are gone; the app that uses the phone's own engine, your Murmur server and (if you turn it on) the cloud is now the only one, and releases ship a single APK, `murmur-android-X.Y.Z-debug.apk`. The version line in Settings no longer ends in "(hybrid)". If you used the phone-only or server-only build, install the new APK over it: your settings, dictionary and history stay. If you update from the phone-only build, the app now has internet permission, but it does not connect anywhere until you set up your Murmur server (or turn on a cloud provider yourself). Coming from the server-only build, the phone has no speech model yet, so it cannot take over when your server is out of reach until you add one in Settings → Speech to text (D123).

### Added

- **Windows: set up your own AI server in a minute.** The setup walkthrough's AI cleanup step now offers "Your own AI server" next to your Murmur server and the cloud: type its address and key, it is tested as you type, a cleanup model is picked from its list (change it if you like), and Continue makes it clean your dictation first, with your other cleaners after it as a fallback. If the server also offers a speech model you can tick "Also use it for speech to text" (off by default). In Settings → AI provider the same happens after Test connection: the model is picked for you and cleanup starts using the server; the AI cleanup page is only for fine-tuning (D121).
- **Android: set up your own AI server with its address, its key and one tap.** Settings → Cloud → Your own AI server (or the new optional "Set up AI cleanup" card on Home, or "Your own AI server" on Permissions) now has an address field, filled in with the address your Murmur server recommends; add the key if your server needs one and tap Test connection. When the server answers, the address and key are saved, a cleanup model is picked from its list (change it if you like) and your dictation is cleaned there first, with your other cleaners after it as a fallback. No permission prompt for your own server: OpenRouter still asks. A saved key is sent only to the address it was tested with; for another address the page asks for that server's key. The Cloud page now calls LiteLLM "Your own AI server", as on Windows (D121).
- **murmur-server can recommend an AI server.** Set `MURMUR_AI_URL` (or `ai_url` in `config.toml`) to your OpenAI-compatible server's address and the Windows and Android apps fill it in for their users. Only the address is shared; keys stay in each app (D121).

- **Android: Automatic hears which language you speak.** With the small language-detection model (`ggml-tiny-q5_1.bin`, 32 MB, the file Windows already uses) next to the Hebrew model, Automatic identifies English or Hebrew from your speech on the phone instead of following the keyboard. Import it with the Hebrew model's folder or .zip, or on its own; a Hebrew model downloaded from your server brings it along when the server has it. When you speak the other language the phone starts loading its model at once and transcribes the whole recording again on it; with "Keep both languages loaded" there is no wait. Without the file nothing changes: a Hebrew keyboard still picks the Hebrew model (D119).

### Changed

- **Windows: softer, less robotic sounds.** The start, stop, lock, paste and error sounds are now soft rounded pops in place of the old beeps, and a little quieter. Your own sound files in `%APPDATA%\Murmur\sounds` still replace them.
- **Android: softer start, stop and error sounds.** The beeps when dictation starts and stops, and when a command fails, are now short, rounded "pop" sounds, the same notes the Windows app uses. They play at the same moments as before, follow the notification volume and Do Not Disturb as before, and are no louder than the old beeps.
- **Windows: Transforms works without turning it on.** Select text and press Win+Shift+Q (Polish) or Win+Shift+W (Prompt Builder), or your own transform's shortcut, and it is rewritten; Win+Alt+O shows what changed. The "Opt in" switch and the "Transforms is off" banner are gone, and Transforms is on after the update even if you had left it off; your saved transforms are kept. If you had picked a transform to apply after every dictation while Transforms was off, that choice is cleared so your dictations are not suddenly rewritten: pick it again to use it. The cloud and privacy settings still decide where the text may go (D120).
- **Windows: no permission prompts for your own AI server.** It is your server, so typing its address is enough: no "send my text" or "send my audio" question, for cleanup or speech. OpenRouter still asks before anything is sent. A plain-http address shows a one-line reminder instead. A saved key still goes only to the address it was typed with: a new key is saved only after Test connection succeeds with it (D121).

### Fixed

- **Android: the bubble no longer stays away until Murmur is opened again.** When a Murmur screen was rebuilt (for example after turning the phone) but the new copy never showed, the app still thought one of its own screens was in front and kept the bubble hidden over every other app until a Murmur screen was opened and closed again. That wait now ends after two seconds. Also, after the Accessibility service reconnected, the first text field did not bring the bubble up. A bubble window the phone dropped or refused is now put back reliably (before, one failed re-add could leave it invisible until the app restarted), and after turning the phone (or changing the screen resolution) the bubble returns to its spot on the screen instead of sitting off the edge. With the debug log on, a `bubble_hidden` line now says why a bubble that should show is not on screen (own screen, snoozed or window missing), and `bubble_readded` when its window was put back.
- **Android: the bubble is no longer hidden under the keyboard.** A bubble you had dragged low was covered whenever the keyboard came up. It now moves up to sit just above the keyboard while it is open, and goes back to its spot when the keyboard closes; where you placed it is not changed.
- **Retrying a long recording transcribes all of it.** History's "Retry with current settings" (and the re-run in another language) on a recording longer than about 30 seconds returned only a different fragment each time: the recording is fed to the engine much faster than real time, and audio that did not fit the engine's 30-second input buffer was thrown away. That overflow now waits in a second buffer until the engine reads it, so nothing is lost below the recording cap; live dictation behaves as before.

## [1.8.1] - 2026-11-26

### Added

- **Setup recommends models that suit your PC or phone.** Murmur reads the RAM, the free disk space and (on Windows) whether AI can run on the graphics chip, and recommends the speech, AI cleanup and Hebrew models from one table: Parakeet with 4 GB of RAM or more (whisper base or tiny below), Qwen2.5 1.5B for AI cleanup with 8 GB (Llama 3.2 3B with a graphics chip), none below 8 GB. Each model says whether it fits this device, or why not ("needs 1.3 GB free", "needs 8 GB RAM", "needs a graphics chip"); one that doesn't fit can still be picked. Windows: setup's speech and AI cleanup steps start on the recommended model, and Settings → Speech to text and AI cleanup mark the same ones. Android: the model import pages show a Recommended badge and a fits line instead of the old "flagship phones" notes (D117).

### Changed

- **Windows: Send to webhook accepts `http://` to any address.** Before, plain `http://` worked only for an address on your own network; now any `http://` URL is saved and sent, with no extra setting, like your own server. Without https the dictation and any token in the URL cross the network unencrypted, and Settings says so. `https://` is unchanged (D116).

### Fixed

- **Server: the Docker images run on CPUs without AVX-512.** The published 1.8.0 image (and the CUDA image) stopped with an illegal instruction (SIGILL, exit code 132) seconds after start on CPUs without AVX-512, such as most desktop Intel CPUs before Ice Lake and many AMD ones. CI compiled whisper.cpp for its own build machine, which has AVX-512. The images are now built for a fixed baseline: an x86-64 CPU with AVX2, FMA, F16C and BMI2 (Intel Haswell, 2013, or newer; AMD Excavator / Zen or newer). CI fails the build if the server binary or its plugins contain AVX-512 code (D118).

## [1.8.0] - 2026-11-26

### Added

- **Server: a ready-made Docker image with each release.** No build needed: `docker run ghcr.io/bashycodes/murmur-server:<version>` (or `:latest`, the newest release), and `:<version>-cuda` / `:latest-cuda` for NVIDIA GPUs. The Compose file uses it by default (update with `docker compose pull`); building from the source still works (`-f deploy/docker-compose.build.yml up -d --build`). See `docs/server-setup.md`.
- **Server: wrong keys are rate-limited.** An address that sends a wrong key 10 times within a minute is refused for 30 seconds, even with the right key, and the wait doubles on each repeat, up to 15 minutes. The limit is per address the server sees (per /64 for IPv6): a device that shares its address with the one sending wrong keys (same NAT, or every client behind Docker's port proxy or a reverse proxy) is refused too. Connections from the server machine itself are never refused. Tune or turn it off with `[auth_throttle]` in `config.toml` (`docs/server-advanced.md`, D112).
- **Apps: a clear message when your server has locked you out.** After too many wrong keys, Windows and Android now say "Too many wrong keys from this address. Try again in N s. Your key isn't checked until then." (in dictation, Test connection, Users & keys and model downloads, counting down from the check) instead of saying the server can't be reached, and the Windows engine badges say "Locked out". The apps don't try to reconnect until the wait is over. A download that stops this way keeps what it already has.
- **Team dictionary.** An admin keeps one word list on the server (names, product words, "heard as" fixes) and every app using that server downloads it and uses it like its own dictionary words: help hearing them, the AI cleanup spelling them, and the rewrites. A word in your own dictionary wins over the same word in the team list. Edit it in *Users & keys* (Windows and Android, admin key); everyone else sees it read-only on the Dictionary page. Apps fetch it at start and when Settings opens, keep the last copy for offline use, and show nothing without a server. If the server refuses the app's key, the saved copy is dropped and no team list is used; Windows says so on the Dictionary page. Up to 500 entries of at most 6 words / 64 characters each; no snippets (D115, `docs/server-advanced.md`).

### Changed

- **Live transcription is always on.** Windows and Android transcribe each phrase while you speak on every dictation, so long dictations finish soon after you stop. The "Live transcription" (Windows) and "Transcribe while I speak" (Android) switches are gone from Settings → Speech to text; if you had turned it off, it is on again. The speech model on your PC or phone and your own server work this way; the cloud speech engine still gets your audio once, after you stop (D114).
- **New installs use Automatic language.** On Windows and Android a fresh install detects each dictation's language from your speech ("Automatic", first in the language list) instead of following the keyboard. Hebrew still goes to the Hebrew model: through language detection on Windows and on the server, and on the phone (which has no spoken language detection) when the keyboard is Hebrew and a Hebrew model is imported. If you were on Keyboard language, you're moved to Automatic once; you can switch back in Settings. Any other language you picked, including Phone language, stays.
- **Connecting to your server without encryption just works.** The apps no longer refuse a plain `ws://` connection to your own server at a public address, and there is no "Allow an unencrypted connection" switch to find anymore: turn TLS on or off as your server needs, on Windows and Android, in setup and in Settings. The server likewise accepts a wildcard (`0.0.0.0`) or public bind without TLS and without any extra flag; `--insecure-bind-any` and the container's `MURMUR_INSECURE_BIND_ANY` are no longer needed (old command lines keep working). Without TLS, audio, text and your key cross the network unencrypted, and the server settings say so. Settings saved by an older version load as before (D111).

## [1.7.1] - 2026-11-25

### Added

- **Windows: set up English, Hebrew and auto-detect from one folder of model files.** Setup's model step has "Use model files on this PC": pick a folder (such as the unzipped models bundle) and a checklist shows the English speech model, the Hebrew speech model and the language auto-detect model it found, each with its size, or "not found" with Download or Skip. "Use these" copies them with the usual fingerprint checks and, with all three, sets the language to Detect automatically. This also turns off "Keyboard language", which would otherwise pick each dictation's language from the keyboard layout so auto-detect never ran; a Download from the checklist that completes the three does the same. Models are recognised by their files, so renamed folders and loose files work; damaged or unknown files are listed. The same checklist is in Settings → Speech to text → Advanced → "Import from folder…".
- **Server: context counts in the log.** The `result` and `cleaned` lines end with `ctx_screen_words= hotwords= dict_terms_in_prompt= screen_names_in_prompt=` (numbers only, never the words); `dict_terms_in_prompt` counts only dictionary entries.

### Changed

- **Learn from my edits catches quick fixes before a send.** Windows re-reads the field every 250 ms instead of every second (a saved 1000 ms, the old default, moves to 250 ms; a saved 100–249 ms now runs at 250 ms) and reads it once more when focus leaves; Android reads it shortly after each text change. A fix followed by Send or by clearing the field is now learned from the text just before the clear; the cleared field itself is never taken as an edit (D110).
- **Windows: the cloud cards are locked while the cloud is off.** With "Use the cloud" off for speech or for cleanup, the provider card on Settings → Speech or → AI cleanup was only dimmed and could still be edited (send dictionary words, language, model, Test). Now its controls are disabled, like the Transforms page while opted out, and a banner says "Cloud speech / Cloud cleanup is off" with a Turn on button that runs the switch's usual consent step. Settings are kept.
- **Windows: an AI provider needs only its own switch; selected text is asked for on the same card.** Dictation cleanup through OpenRouter or your own AI server never needed "Text around the cursor"; only Command Mode and transforms on selected text do, because the selection counts as text around the cursor. The provider card on Settings → AI cleanup now says so and offers "Also send it" there (shown only while cloud cleanup is on and that switch is off), instead of the switch being findable only in Advanced. A refused Command Mode or transform still opens this page. What is sent is unchanged: the text around the cursor goes only when its switch is on.
- **Android: the resting dictation bubble is a violet Murmur tile.** While it waits, the bubble is a rounded violet square with the dark Murmur mark, instead of the mark on a round dark pill; it takes the same space (smaller when shrunk) and the dot, recording, errors and hold-to-talk look as before.
- **Speech recognition: on-screen words give the names on screen as hints, not whole chat bubbles.** With "Send on-screen words" on, the speech-recognition hints (Parakeet and Hebrew hotwords, the Whisper prompt) and mid-sentence casing now use up to 50 short name-like candidates from the screen (capitalised names, @mentions, sender and header labels), newest messages first. Whole bubbles filled the hint budget with the oldest sentences on a long screen and cut the names further down. The gain is on long screens and in speech recognition only: on a full screen in a synthetic test the names came out right in 35 % of clips instead of 10 %, at the same English error rate; on a short screen 35 % instead of 30 %. AI cleanup still gets the on-screen words as before (D107).
- **Speech recognition: names on screen get a stronger hint than dictionary words.** The on-screen name candidates now reach Parakeet and the Hebrew model with their own hotword score (2.5) instead of the dictionary's 1.0; dictionary words are unchanged. In a synthetic test the names came out right in 40 % of clips instead of 35 %, with no change in the English or Hebrew error rate. A stronger hint for every hotword was also tried, and dropped: it got the names right in 50-55 % of clips, but with a 30-word dictionary it made the English error rate worse. A phrase can no longer carry a `:` word that the recognizer would read as a score.
- **AI cleanup: on-screen words give a short list of names, not every word on screen.** With "Send on-screen words" on, the cleanup prompt no longer appends up to 200 raw screen entries to its dictionary line. It gets a separate `SCREEN NAMES` line with at most 20 names from the screen that the transcript seems to misspell (picked the same way as dictionary words), and a note to use those spellings only where the transcript clearly means that name. In a synthetic bench on the server's model, timeouts on busy screens fell from 90 % to 0 % (D108).
- **Translate: the bar says why a translation failed.** Instead of "Not translated" for every failure, Android's bar and the Windows pill say "Couldn't translate to Hebrew. Typed as said.", "Translation timed out. Typed as said." or "No AI set up for translation." (Windows, while this PC's model is still loading: "AI still loading. Typed as said."); anything else is "Not translated. Typed as said." (D90).
- **Windows: Polish is Win+Shift+Q and Prompt Builder is Win+Shift+W.** The built-in transforms' default shortcuts were Win+Alt+1 and Win+Alt+2, which Windows 11 also uses for taskbar jump lists. If you never changed them, they move to the new keys when you update; a shortcut you picked yourself stays, and so does Win+Alt+1 / 2 when another Murmur shortcut already uses the new key. A new transform is offered the first free Win+Shift letter that Windows doesn't use, instead of Win+Alt+3 (D109).
- **murmur-server: the log line for a cleanup request names its task** (`task=translate`, `task=cleanup` …), still without any text.

### Fixed

- **Windows: the Transforms page is locked while Transforms is off.** With the opt-in off, the page could still be edited, so the feature looked active when it wasn't. Now its controls are greyed out and a banner at the top says Transforms is off, with a "Turn on Transforms" button (the same as the Opt in switch); turning it on unlocks the page at once. Your saved transforms are kept.
- **Translate: when one AI can't translate, the next one tries.** An answer not fully in the target language used to end the translation, even with the cloud set up. Now the next AI on your cleanup route tries: the cloud only when it is already set up and allowed for cleanup, then the on-device model. With the server as the only AI, nothing changes (D90).
- **Windows: the Murmur bar sometimes did not appear while dictating.** It was placed once at startup, bottom centre of the primary screen, and only shown or hidden after that. Now every show places it on the monitor under the mouse (else the one with the app in front, else the primary), above that monitor's current taskbar and at its own display scaling, and raises it on top again, also when the bar is always shown and a new dictation starts. A bar that is up is placed again when a monitor is added or removed, the taskbar moves, resizes or appears, or the scaling changes, and the bar shows or hides as soon as "Keep the Murmur bar on screen" is switched. At a high scaling on a small screen (175 % on 1080p) the bar is cut to the screen instead of reaching past it. Turning a meeting recording on or off can no longer hide a bar a dictation had just shown. If the bar has not drawn itself 150 ms after showing, the app repaints it; after 500 ms it sends the state again. The debug log (Developer → Debug log) records each new show (visible, position, work area, whether the pill is inside it, topmost, and the window class of another always-on-top window covering the pill) and warns when the bar ends up hidden, off screen, not on top, covered, misplaced or undrawn; it never records dictation text or window titles.
- **Windows: error messages on the Murmur bar stay long enough to read.** An error used to rest the bar after half a second (a notice such as "No speech heard" or "… Typed as said." after 1.5 s), so the bar hid before it could be read. Errors and notices now stay 4 s, longer for long text (50 ms a character past 40, at most 8 s), also when the bar is always shown. A new dictation replaces one at once, and Esc closes it sooner, as it does a Command Mode answer.

### Known issues

- **Translate: English → Hebrew needs the cloud or a stronger model on your server.** The server's default 1.5B model leaves English words in its Hebrew, so with the server alone such a dictation is typed as said.

## [1.7.0] - 2026-11-24

### Added

- **Windows: "Allow an unencrypted connection" for your server.** On a network you trust, such as an air-gapped company network that uses public address ranges inside, Settings → Your server can now connect without TLS to any address. It is off by default and shown for a public IP address; the page warns that audio, text and the access token then cross the network unencrypted. The server must accept such clients too (`--insecure-bind-any`, Docker `MURMUR_INSECURE_BIND_ANY=1`). Android follows later (D100).
- **Windows: send a dictation to a webhook.** Settings → General → Send to webhook takes a URL and its own hold-to-talk shortcut (off until both are set). A dictation made with that shortcut is cleaned up as usual, then POSTed as JSON (`text`, `raw`, `app`, `time`) to the URL instead of being pasted; the Murmur bar says "Sent to webhook" or "Webhook failed (HTTP …)". One attempt with a 10 s limit, no retry; the text stays in History either way. The URL needs `https://`, except for an address on your own network, by the same rule as "Your server" but without its "allow an unencrypted connection" opt-in. Esc after the request went out cannot call it back: the bar then says "Already sent to webhook" or why it failed (D105).
- **Windows: a warning when auto-detect can't pick out Hebrew.** With "Detect automatically" on and a Hebrew model downloaded but no language-detection model (`ggml-tiny-q5_1.bin`, D34), every dictation silently stayed English. Settings → General → Languages now says so, with a one-click Download of just that model (32 MB, same confirm dialog and fingerprint check as other downloads). Builds without the downloader, and a Hebrew model from your server, show the warning with a link to where to get it. The warning goes away once the model is there, or with a fixed language or no Hebrew model. It is not shown for "Keyboard language", which only falls back to auto-detect for a keyboard layout it doesn't know. A language-detection model set from your server whose file has since gone no longer blocks the downloaded one: the app then uses the file in the models folder.
- **Android: "Source on GitHub" in Settings → About.** Under the version line ("Version X (hybrid) · commit"), a new row with an external-link arrow opens the project page in the browser.

### Changed

- **Android: the resting dictation bubble shows the Murmur mark.** While the bubble waits (full or shrunk to the small circle), its main button shows the violet Murmur mark instead of the white microphone, drawn straight on the dark pill without the grey disc so the mark's darker violet keeps 3:1 contrast. Recording, processing, errors, the repair alert and the dot look as before; hold-to-talk still shows the microphone. `tools/brand/gen-icons.py` now also writes the bubble's drawable from `docs/brand/murmur-mark.svg`.
- **AI cleanup defaults to Medium strength** (was Light) on Windows and Android. Only a fresh install starts at Medium; on a fresh Android install, turning AI cleanup on without picking a strength cleans at Medium and the picker shows it. An existing install keeps the strength it runs at today: a saved Light, High or No AI stays, and an Android install that never picked a strength (including restores of older backups) keeps the Light it ran at. Whether AI cleanup is on by default does not change. The shared core's fallback for a config without a level stays Light.
- **Dark is the default theme** (was System) on Windows and Android, and Android gets a theme setting: Settings → Theme (Dark, Light or System; until now the app always followed the phone). Only a fresh install starts dark; an existing install keeps what it shows today (System, or the theme picked on Windows), including Android restores of older backups. The Android bubble stays dark either way (D104).
- **A hands-free dictation no longer ends by itself after a pause by default** (it stopped after 1.5 s of silence) on Windows and Android: it runs until you stop it. The option stays: Windows Settings → General → Hands-free stops after, Android Settings → Timing and limits → Stop after silence (ms). Only a fresh install starts with it off; an existing install keeps what it has, including an Android install that never changed it (1.5 s) and restores of older backups (D104).

### Removed

- **The pick-up of data from before the Murmur rename.** The Windows app no longer copies an old `%APPDATA%\FlowClone` folder on start, its uninstaller no longer deletes that folder (delete it by hand if one is left), and Android's Restore no longer accepts a `flow-clone-backup` file. Every install already ran the one-time pick-up (D83).
- **The other compatibility with the names before the Murmur rename** (D102). murmur-server and the apps speak only the `murmur.v1` protocol name (no `flow.v1`), and read only `MURMUR_*` environment variables, in the binaries and the Docker image (`FLOW_*` names are no longer read). An app or server still on the old protocol name no longer connects. `tools/server/install.sh` no longer copies the config and token of an old `flow-server` install or warns about its unit. The Windows app no longer reads the old `show_flow_bar_always` setting. Every install already runs Murmur 1.6.x.
- **Windows: the paste buttons in History ("Paste again" and "Paste what you said").** They hid the Settings window so the text could land in the app you were in before, which looked as if Murmur had closed. Use Copy and "Copy what you said" on the row instead, or the "paste last transcript" hotkey and tray item; all of them are unchanged.

### Fixed

- **Android: "Send on-screen words" works.** The toggle in Settings → Cloud had no effect: no words from the screen were ever read. With it on, a dictation now reads the visible text of the app you dictate into (names, titles, the message you are replying to), up to 2000 characters, without repeats and without the field you are typing in. Like the text around the cursor, the words help speech recognition on the phone or your server, and cleanup; cloud cleanup gets them only with its consent, and cloud speech-to-text never does. Password and sensitive fields are never read, and nothing is read in banking or excluded apps or while you type into a password field. Off by default, as before.
- **Auto-detect follows the language you spoke most, not your first 3 seconds** (Windows with a Hebrew model and "Detect automatically", and murmur-server with language detection; D106). A dictation that starts in English and goes on in Hebrew (or the other way round) used to be transcribed entirely in its first language. A Hebrew dictation that began with a breath or an English name could also go to the English model. Language detection now keeps listening while you speak, and the dictation is transcribed in the language most of it is in. On a public test set, auto-detect picks the right language 93 % of the time instead of 86 %: mixed dictations 64 of 80 instead of 41, Hebrew 112 of 120 instead of 108. English results are unchanged. A dictation that switches language takes about a second longer to transcribe after you stop. Upgrade murmur-server too (`docs/findings/2026-11-24-language-detect.md`).
- **Windows: the help links in Settings open again.** The "Your server" and hybrid-architecture help links pointed at a branch that no longer exists on GitHub; they now open the docs on `main`.
- **Windows: a company server name no longer counts as public before it is looked up.** For a server name such as `asr.corp.example.com`, TLS was forced on when saved, even when it pointed at a private 10.x address. Names are now judged by the addresses they resolve to when the app connects, as `.local` names already were. Android follows later (D100).

## [1.6.1] - 2026-11-14

### Changed

- **Windows setup shows "by bashycodes" again.** The first setup step's header reads "Murmur by bashycodes", as in the design; 1.6.0 had left the byline out everywhere, but only the Settings footer should go without it.

## [1.6.0] - 2026-11-14

### Added

- **Windows Settings links to Murmur on GitHub.** The Settings window's footer, under the page list, now shows a GitHub button next to "Murmur <version>"; it opens github.com/bashycodes/murmur in the browser.

## [1.5.0] - 2026-11-14

### Added

- **Windows shows the server's speech models** (D98). Settings → Speech → Engines → Your server now reads "<host> · Parakeet unified 0.6B (English) · Hebrew: Zipformer Hebrew · 23 ms. Connection →": the default speech model and each per-language model, by the titles the server reports, once the app has checked the server. An older server shows the line as before.
- **The colleague bundle can carry Gemma 3 12B** (D99, owner decision; replaces the rule that Gemma is never handed on). `tools/colleague-bundle.sh --gemma` adds `<name>-gemma-model.zip`: the pinned model, its `model.toml`, `SHA256SUMS.txt`, the Gemma Terms of Use and Prohibited Use Policy, and Google's notice. The install note says how to unzip it for a GPU server; without `--gemma` the bundle is unchanged.
- **The server names its models, and Windows shows the server's cleanup model** (D98). Settings → AI cleanup → Your server now reads "<host> · Qwen 2.5 1.5B (cleanup). Cleans the text with its own AI model.": the server reports its cleanup, speech and per-language speech models, named by the library's `model.toml` title when the model is in the library folder, else by its folder or file name. An older server shows the line as before.
- **Android names the server's models** (D98). Where the phone shows Your server as an engine (Speech to text, AI cleanup, the menu's Engines card) it now names the models the server runs, by their titles and per-language ones by language name: "Your server · parakeet-unified-en-0.6b-int8 · Hebrew: Hebrew (zipformer), then this phone", "Ready · Qwen 2.5 1.5B (cleanup)", "Light · Your server · Qwen 2.5 1.5B (cleanup), then rules". The router's health report carries the hello's `models` (fixture `health_ok_models.json`). An older server shows the text as before.

### Changed

- **Docs: the colleague install note only claims stock Whisper turbo when the bundle has it; host-network server setup documented** (amends D77). Without `--gpu-models` (D84) the note now says `whisper-large-v3-turbo-q5_0` is not in the models zip and gives its pinned download, instead of saying both turbo models are in the zip. `docs/container.md` §10 adds running the server with `--network host`, `MURMUR_BIND_CONTAINER_IP=0` and a fixed `bind` list, next to the `-p 0.0.0.0:7313:7313` quick start.
- **Windows setup shows your server's address and token straight away** (amends D73). Picking Your server on step 2 now opens the Server address, Access token and Test fields at once; the "I already have a server ▸" fold is gone, and "No server yet? … set up a server →" stays.
- **Docs: measured GPU needs for the server's cleanup models.** The colleague install note's "Choose by GPU memory" list now gives each model's measured memory: Gemma 3 12B 9.8 GB, so a card with more than 10 GB, and Llama 3.2 3B 2.9 GB. It also warns that Llama 3.2 3B sometimes changes the meaning of Hebrew dictations and long spoken numbers. On an Intel Arc 140V laptop GPU, Gemma takes 1.5 s per dictation at the median (`docs/findings/2026-11-14-gpu-cleanup-bench.md`).

## [1.4.0] - 2026-11-13

### Added

- **Windows setup offers "Your server" for AI cleanup** (step 4, D36). With a server saved in step 2 it is a choice next to Rules only, On this PC and Cloud, and it is recommended over On this PC unless the server is known to have no AI cleanup model. Picking it turns on the same switch as Settings → AI cleanup → Your server and puts the server first in the cleanup order. Without a saved server the choice is greyed out and says to set the server up in step 2 first.
- **Translation hotkey** (D90): dictate and Murmur pastes the cleaned text translated into another language (by default your other keyboard language), in one AI call that prefers your server or the cloud. Windows: hold Ctrl+Win+Shift; Android: tap ⇄ on the bubble.
- **Windows: Ctrl+, opens Settings** from the Murmur window. It works only while that window has focus, so it never takes the keys from another app, and Settings → General lists it under Shortcuts.
- **Command Mode answers questions about the selection** (D86, Android and Windows). Select text, hold the Command shortcut and ask "explain this" or "what does this mean": the answer shows in a card (Windows: above the Murmur bar, until Esc or up to a minute; Android: next to the bubble, with Copy and Dismiss) and the selected text is left as it was. A question with nothing selected is answered the same way. On Windows a rewrite now reads the selection again before replacing it and, if it changed meanwhile, pastes nothing ("Selection changed: text left unchanged"), as Android already did.

### Changed

- **Windows: "Cloud" now means OpenRouter only** (D96). Settings → Cloud is now **Settings → AI provider**, where you pick OpenRouter or **Your own AI server (OpenAI-compatible)**, the path that used to say LiteLLM. With your own AI server picked, the engine rows on Speech to text and AI cleanup, their cards, the sidebar Engines card and Data and privacy name it instead of "Cloud". The Transforms banner now lists the engines a transform actually uses, in your cleanup order (your server never runs transforms, and the banner says so), and Data and privacy has a **Text to your server** row that is On while your server cleans your dictations.
- **Windows setup tells one story about where speech runs, in plain words** (steps 1, 2 and 4). A new install now recommends and preselects This PC, as step 1 promises; Your server is recommended only once a server is saved. The cards read "Private, works offline.", "Use a faster computer you own." and "Best accuracy. Audio is sent online.", and setup no longer mentions murmur-server, VPN, LiteLLM, ws://, gen-token, GGUF or Q4_K_M. Your server's address and token sit behind "I already have a server ▸", and the token field no longer cuts off its hint. Step 1 no longer names OpenRouter.
- **Windows setup's Cloud cleanup asks only for consent** (step 4). The provider switch and the LiteLLM address, key and model fields are gone, replaced by "Add details later in Settings → Cloud"; the consent box stays, naming where the text goes, because Cloud is never turned on without it (D28, D52). Setup turns Cloud cleanup on with the provider already saved in Settings → Cloud; when that provider has no key or address yet, the option says Cloud cleanup starts once you add it there.
- **Windows: Speech to text and AI cleanup show only the main settings.** Each page shows its engines, a **This PC model** picker with its status (Ready, Installed, In use, or a Download button) and its main switches. Everything else is in a closed **Advanced** fold, and every helper text is one line.
- **Windows: Speech to text → Advanced** holds the Hebrew model, Keep model loaded, dictionary words, Download from, other models and the model file or folder. Cleanup models are no longer listed on this page.
- **Windows: AI cleanup → Advanced** holds Give up after, Use text on screen, Also send to the cloud, Formatting rules first and the model file.
- **Windows: one Give up after for every cleanup engine.** Picking a time also sets the OpenRouter and LiteLLM limits, each within its provider's range, and changes nothing else.
- **Windows: the server's model library moved** to Settings → Your server → **Models on your server**.
- **Windows: Engine library** (the cleanup engine DLL) moved to Settings → Developer.
- **Windows: Your server → Advanced is a closed fold too.** It opens by itself when one of its fields has an error.
- **Windows: AI cleanup says "AI engines are skipped at …"** when an AI engine is on at Verbatim or Rules only.
- **Windows: going from Verbatim back to an AI level turns the formatting rules back on.**
- **Windows: model pickers no longer get cut off** in a narrow window.
- **Windows setup's speech-model step is one choice, and only for This PC** (step 3, D94). It shows the recommended model and "More languages ▸", each with a chip saying Installed, Downloading 34% or Not installed, and a Download button when it is not there. The file paths, the drop zone and "Download from" are gone from setup; they stay in Settings → Speech to text. When step 2 picks Your server or Cloud, setup skips this step (4 steps instead of 5). The Whisper row is named after the file it uses ("Whisper large-v3-turbo"), not always "Whisper base".
- **Running Windows setup again keeps your current setup** (Settings → General → Run setup, D95). Every step opens on what is saved now, and Continue on a step you left as it was saves nothing. Before Finish, step 5 says what Finish changes ("Finish changes Cleanup: Your server → Rules only.") with "Keep my old setup", which puts those choices back, and Change, which goes to that step; when nothing changed it says so. It covers where speech runs, your server's address and token (a new token is named, never shown), the speech model, where downloads come from, cleanup and its model file, the shortcut and the microphone.

### Fixed

- **Windows: uninstalling with "Delete the application data" ticked now deletes Murmur's data.** It removes `%APPDATA%\Murmur` (settings, history, dictionary, notes, meetings, downloaded models) and the pre-rename `%APPDATA%\FlowClone`, so a reinstall starts with setup again. Before, it removed only Tauri's own folders and a reinstall kept the old settings. Left unticked, or when an update replaces the app, nothing is deleted.
- **Windows: setup left half way opens again at the next start.** Setup saves each step as it goes, and the app opened its window by itself only when there was no settings file at all, so after quitting mid-setup (or with an unfinished setup copied from the old FlowClone folder) the next start stayed in the tray with setup waiting in a hidden window. The window now opens at start whenever setup is not finished.
- **Windows: double-tapping the dictation key (Right Alt) starts hands-free reliably** (D92). The second tap now counts from when you let go of the first, up to half a second later, so a slower first tap or a longer pause between taps no longer falls back to nothing; taps are timed when you press them, not when Murmur gets to them, so fast taps work with sounds and audio muting on; and a double tap while the last dictation is still being processed starts hands-free if it is pasted within half a second. Esc clears a pending first tap. Holding the key to talk and a single tap work as before.
- **Local Whisper no longer types out your dictionary.** When Whisper writes back the dictionary and screen words it was primed with (on a near-silent recording, or after you stop talking), Murmur decodes once more without them, or cuts the recited list off the end of what you said. The prompt now puts your dictionary last, where Whisper weighs it most, and keeps it to 900 characters so a long screen list never pushes it out. Windows, Android and murmur-server.
- **Windows: the dictation key works while a Murmur window has focus.** In setup's "Now try it" step, holding Right Alt (or your push-to-talk keys) with the Murmur window in front did nothing: no pill, no text in the practice box, though the same key worked in every other app. The likely cause: the app's window toolkit had signed Murmur up for raw keyboard input, and while that is on, Windows appears to skip Murmur's own keyboard hook for keys going to a Murmur window. It is now off, so the practice box, Settings fields and the Scratchpad should take dictation like any other app. If it ever comes back, the log says so at startup.
- **AI cleanup, Command Mode, summaries and Test cleanup drop a reasoning model's leading `<think>…</think>` text** (also an unfinished `<think>…`, or reasoning that ends in `</think>` because the model's template opened the block) before using the answer, so a LiteLLM or custom server in front of a reasoning model no longer types its reasoning into the field. A `<think>` tag inside the text itself is kept.
- **Hebrew dictations no longer get foreign words from AI cleanup** (every cleanup path, D65). An answer that stays mostly Hebrew but adds letters of another alphabet (Arabic, Cyrillic, Chinese, …), a broken character, or an English word that is not in what you said, your dictionary or the screen is not used: the text is pasted without AI cleanup instead (`llm_language_changed`). English words you said, and names and acronyms you said in Hebrew letters that the AI writes in English ("בסלאק" → "ב-Slack", "איי פי איי" → "API"), are kept. Upgrade murmur-server too.
- **Windows: browser tabs on a site the app groups don't list now get their style from the tab title**, and a host that carries a known site's name as a whole label (`slack.example.org`, `outlook.example.org`, `discord.example.net`) counts as that site; lookalikes such as `slackware.example.org` stay "other". The site names are a `hosts.parts` rule in the app groups.
- **Windows: Settings → Users & keys fits the window.** The table shows Name, Last used, Dictations and Revoke, with no horizontal scroll at about 1040 px; the app build, creation date, last connection, audio minutes and downloads show when you hover a name, and names no longer break mid-word. Dates use one format ("11 Nov 2026, 22:51"), revoked keys are folded under "Show revoked (N)", and Settings pages now scroll under a solid header instead of under the close button.
- **Windows setup's layout no longer breaks or jumps** (every step after the welcome). Each step's content scrolls above a fixed footer bar with its own background, so Continue never covers text (the Cloud consent on step 4) and "Step N of 5" stays in place; the content is top-aligned, so picking an option no longer moves the options or the heading. Back and Continue line up with the cards, and a picked card or option always has the same purple ring, whether it was preselected or clicked.
- **Windows setup keeps the cleanup model file chosen on step 4** when Continue also turns Cloud cleanup off: the field was redrawn from the saved settings before it was read.
- **Windows: small wrong facts.** Settings → Developer's "Last dictation" shows the newest dictation in history (not Command Mode or transform rows) until the app's first dictation (it said "No dictation yet" while Home listed many). Insights: the heatmap legend reads Less → More, every part of the words bar is named (with its share) in a key below it, "Longest" shows only when it beats the current streak, and dates use the app's date format instead of ISO. Settings → Your server's address hint now reads "Name or IP address only, e.g. homeserver".
- **Dictionary suggestions skip corrections that switch script** (Android and Windows): an edit from a Latin word to a Hebrew one (or Cyrillic, Greek, Arabic, …) is a change of language, not a misheard word, so it is no longer offered as a dictionary entry. The other way round (a name heard in Hebrew letters corrected to its Latin spelling) is still offered.
- **Windows: the Scratchpad / Notes window works again.** Opening a note from Settings → Scratchpad (New note, Quick note, a note in the list) built the window inside the app window's request handler, where WebView2 cannot finish creating it: the window stayed blank and white, ignored typing and could not be closed. It now opens from the app's event loop, and so does the "Record this meeting?" prompt.
- **Windows: the notes window no longer flashes white when it opens.** It starts in the colour of the Theme setting (Settings → General → Theme; System follows Windows), and the page uses that theme too.
- **Windows: Esc closes the notes window.** In the Notes list, Esc with text in Search clears the search first.
- **Windows: the notes window comes to the front with the caret in the note.** Opened while another app had the foreground (the new-note shortcut), Windows kept it behind that app, so typing went elsewhere. The app now brings it to the front itself, without sending a key, and the editor takes the caret whenever the window gets focus.
- **AI cleanup keeps more of your spoken "new line" and punctuation** (D89). Since the list and correction work (D60), the AI cleanup sometimes turned lines you dictated with "new line" into a bulleted list or a blank line. A new prompt version (v6; 1.3.0's v5 stays for bench and replay) shows dictated layout after the list examples and self-corrections last, and says that "new line" is one line break and never a list. On the 3B stand-in model, "new line" cases go from 5 to 7 of 15 (the earlier v4c prompt also got 7). On a fresh check set written after the prompt was settled, "new line" goes from 4 to 5 of 10 and spoken marks from 6 to 8 of 10. Spoken marks on the tuning sets stay at 15 of 18. Lists and corrections keep their gains: corrections 6 of 7, parity format 25 of 31. Known limits: the 1.5B model still turns "new line" items into a list under every prompt (1 of 15, same as v4c and v5). The prompt is about 340 tokens longer, so on the local engine with a full dictionary and cursor text, dictations over about 60 words can be cut short.
- **Windows: the speech model on this PC no longer says "Loading" forever** when your server does the listening and this PC is kept cold (D24). The model was never loaded, yet it was reported as loading with no file; it now reads "On standby" in Settings and "loads on demand" in the tray, and setup shows whether the file is there (D94). Setup's last step no longer says dictation is ready when it would fall back to a model file that isn't there.
- **Whisper's made-up "Thank you." on noise can now be caught with the VAD off on multilingual models** (D91; Windows GPU Whisper, murmur-server, and any Whisper model given dictionary words). whisper.cpp reported a no-speech probability of about 0 for these, so it could be pasted; Murmur now reads that probability itself. Like OpenAI Whisper, text is dropped only when Whisper also has low confidence in it, so a real short "you" is kept; confidently made-up text on noise can still get through.

## [1.3.0] - 2026-11-13

### Added

- **Cloud speech to text on your LiteLLM proxy** (Windows; D85). With LiteLLM as the Cloud provider, Test connection on the Cloud page now finds the proxy's speech models (LiteLLM's `audio_transcription` models, or names like whisper on other OpenAI-compatible servers) and offers them in a new Speech model list. With one set, the Speech page's cloud card is no longer "Not available": switching it on asks once to send audio to that proxy's host, and dictations go to `/audio/transcriptions` there. Cost comes from LiteLLM's cost header and is never counted in the OpenRouter budget. A LiteLLM-only Cloud setup now works end to end. Android is unchanged (cleanup on the proxy, speech on OpenRouter).
- **murmur-server's NVIDIA (CUDA) image runs Whisper on the graphics card** (D84). Whisper speech models, the main one and per-language ones such as Hebrew, now load on the GPU in the CUDA image (until now only AI cleanup did). Without a GPU or the NVIDIA driver the server runs them on the processor and the log says why. The CPU image behaves the same. Parakeet stays the English default.
- **Stock Whisper large-v3 turbo in the model list** (`whisper-large-v3-turbo-q5_0`, 574 MB; D84): the most accurate model for any language when it runs on a graphics card. On the server's CUDA image, `MURMUR_STT=whisper-large-v3-turbo-q5_0` makes it the main speech engine, and `MURMUR_HEBREW=ivrit-whisper-large-v3-turbo-q5_0` puts Hebrew on ivrit.ai's turbo. On a PC it downloads like the other models and runs through the Vulkan GPU engine. On a processor it is slow (about 13 s per dictation), so the colleague bundle leaves it out unless `tools/colleague-bundle.sh --gpu-models` asks for it.
- **Gemma 3 12B is a cleanup model for servers with a GPU.** A murmur-server with an NVIDIA GPU of more than 10 GB can now run Gemma 3 12B Instruct (Q4_K_M) for AI cleanup. It is in the server catalogue as `gemma-3-12b-it-q4_k_m`, pinned by SHA-256.
  - Whoever runs the server downloads the model from Hugging Face and accepts Google's Gemma Terms of Use. Murmur never bundles or hands on Gemma: the colleague bundle leaves it out, even with `--llm all`.
  - It was benchmarked against Qwen2.5-7B and Qwen2.5-14B in English and Hebrew. It was the only one that made no harmful Hebrew edit; Qwen2.5-14B mixed Chinese, Cyrillic and Arabic into Hebrew lines.
  - The GPU setup is in `docs/colleague-install.md` ("With a GPU"), and the results are in `docs/model-benchmarks.md`.

### Changed

- **Android: the OpenRouter page is now "Cloud", with an OpenRouter | LiteLLM switch** (D78, as on Windows). One Cloud provider at a time: picking LiteLLM (or any OpenAI-compatible server) is saved at once, even before its address and model are set (it sends nothing until then), and shows its address, optional key and Test connection, which also fills its model list; it does AI cleanup only, so cloud speech turns off and its switch reads "Not available". Settings saved with LiteLLM cleanup next to cloud speech are fixed once on start, with a notice on the Cloud page that no longer replaces a notice not yet dismissed (the D28 migration's or the router's). Settings shows "Cloud: OpenRouter · key saved · $0.42 this month", AI cleanup reads "… · Cloud, then rules", the usage card names the proxy "Your proxy" with the cost it reported, and the debug log says "LiteLLM".

### Fixed

- **Android: Developer settings → Status & server info: the cleanup section is "Cloud cleanup"**, not "Cloud cleanup (OpenRouter)", since its status covers LiteLLM too.
- **Android: the Speech to text warning for cloud speech without consent points to the Cloud page** (it said "OpenRouter page").
- **Command Mode and Transforms no longer say "OpenRouter" while your Cloud provider is LiteLLM** (D78, Android and Windows). A selection that may not leave the device is refused with the real destination ("… would send the selection to LiteLLM (10.0.0.5)" or "… to OpenRouter"), and "needs AI" reads "… or cloud text cleanup". On Windows the Murmur bar's Fix link for that refusal opens the AI cleanup page, where the "Text around the cursor" switch is, for either provider.
- **Android: the bubble no longer covers Murmur's own screens** (such as the reorder arrows under Settings → Speech to text → Change order): it hides on every Murmur screen in full screen, except the note editor and a dictation already running.
- **Android: Settings → Speech to text rows open their engine's page.** Tapping "Your server" (or OpenRouter, or the phone's engine) opens that engine's settings; only the switch at the end of the row turns it on or off. Before, tapping anywhere on the row toggled it and nothing on the page led to the server's address and key.
- **Android: the Server page is easier to fill in.** Keyboard Next goes host → port → (certificate pin, while TLS is on) → token → Done and never lands on the TLS switch (Enter used to turn TLS on); the warning box at the top keeps one height so it no longer pushes the fields around while you type, and its warnings say "this phone" instead of "the client"; the token help now points to `murmur-server keys add <name>`, the command that makes a key for the phone.
- **Android: settings top bars stay put.** Back and Save no longer scroll away with a long page (Settings, Developer settings, OpenRouter pages).
- **Android: the Speech to text summary tells the truth.** The drawer, Settings and Developer settings show the same text ("This phone, then your server"). An engine counts once it has what it needs: the phone a speech model for the current language (a Hebrew model alone counts for Hebrew), your server an address, OpenRouter consent. Engines that are on but missing it are named ("This phone · server not set up"). With none ready, the line turns red and reads "Not set up: add your server or import a speech model", instead of a green "Server first → Phone" on a fresh install.
- **Android: a passing Test connection shows in Settings at once.** Settings → Connections → Your server reads "Connected · N ms" on return instead of "Not checked yet".

## [1.2.0] - 2026-11-12

### Added

- **Copyright and third-party notices ship with every build** (D80). The Windows installer (`COPYRIGHT.txt`, `NOTICE.txt` next to the app), the Android APK (`assets/licenses/`), the murmur-server container image (`/opt/murmur-server/`) and the colleague bundle (its root and the server source archive) now carry `COPYRIGHT` (all rights reserved, no open-source licence), `NOTICE` (the licences of the libraries, fonts and models used, with copyleft and restricted ones marked) and `THIRD-PARTY-LICENSES` (their full texts). Each model zip of the colleague bundle carries `MODEL-LICENSES.txt`, and the model list shows each model's licence.
- **No text-to-speech code (espeak-ng, GPL-3.0) in the speech engine** (D80): Windows, the server and its image use sherpa-onnx's no-TTS libraries, and Android builds it from source with TTS off (`apps/murmur-android/tools/build-sherpa-android.sh`). Builds refuse a library that has it.

- **Windows: download models from your server or Hugging Face** (D79). Setup's speech-model and cleanup steps and Settings → Speech to text → Download models from offer "Your server" (the default once a server is set, works with no internet) or "Hugging Face"; picking Your server in setup without one asks for its address right there; models your server doesn't have say "Not on your server". Downloads from the server are checked against the same fingerprints and resume like Hugging Face ones. When speech runs on your server, setup's model step can be skipped ("Skip — use my server only").

- **AI cleanup spells your dictionary words right** (every cleanup path: phone, PC, murmur-server and AI cleanup; D64). When a dictation holds something close to a dictionary entry ("quill mate" for Quillmate, "Marbelford" for Marbleford), the cleanup is told that entry and writes its spelling when the word is meant as that name; ordinary words that only look alike stay. Only the entries close to what you said are sent, at most 20, so a large dictionary no longer makes the AI cleanup fail or slow down (with about 200 entries the whole list used to overflow the 1.5B model's prompt). A repeated word that is an entry ("bop bop" for BopBop) is no longer shortened as a stutter. On the phone, a tidy dictation with such a word now runs the on-device model instead of skipping it. Known limits: the 1.5B model often keeps a sound-alike that is itself a real word; the 3B can respell a look-alike name inside an ordinary phrase.

- **Android: speech recognition listens for your dictionary words** (D68). With at least one dictionary word, the phone's on-device English recognizer now listens for those words, as the PC does (parity English set: 27 → 30 of 37 terms right). It costs about 0.15–0.2 s per dictation, and adding the first word (or removing the last) reloads the speech model once, never in the middle of a dictation. With an empty dictionary nothing changes. Unlike the PC, the phone does not keep a second recognizer to retry a dictation that comes back empty (it would take about 0.7 GB more memory). Hebrew dictation and call transcription are unchanged.

- **Android: correct a dictation in History, and corrected names are offered for the dictionary** (D68). A dictation's page has a new "Correct the text": your fix is saved as a new version, and a name you corrected ("gina" → "Jenna") is offered straight away (Add word, Add as fix, or Not now, which keeps it in the Dictionary's suggestions); other changed words land in the suggestions as before. If the speech engine isn't loaded yet, the fix is saved and you're told its words weren't learned.

- **Android (hybrid debug builds only): English speech probe folder batch.** "Run folder batch" runs every WAV in `nano-batch/<set>/` through Gemini Nano and/or the platform recognizer and writes one line per clip and engine to a new `nano-batch/results/batch-<UTC>.jsonl` each batch; `tools/probes/parity/nano_rows.py` turns it into parity scorecard rows. Batch runs feed the platform recognizer as one segmented session, so a pause in the clip no longer ends the transcript at the first endpoint. Dictation is unchanged.

### Changed

- **Live preview is off by default** (Android: *Settings → Bubble → Live preview*; PC: *Settings → General → Live preview*). On a fresh install the bubble (phone) and the Murmur bar (PC) no longer show your words while you speak, which saves battery and the partial decodes that can delay the text. Turn it on in Settings to get it back; if you already changed or saved settings, your choice stays.
- **New Murmur logo on the app icons**: five purple level-meter bars that form an M. Android has an adaptive launcher icon (white mark on a purple gradient) with a themed-icon layer; the Windows app, installer and tray use the new tile. Sources in `docs/brand/`, regenerate with `tools/brand/gen-icons.py`.
- **Renamed to Murmur** (everything; D83). The Android app is a new app (`dev.murmur`): export a backup in the old app, install Murmur, Restore (old backups are accepted), then enter the server token and API keys again and turn Accessibility on for Murmur (`apps/murmur-android/INSTALL.md`). The Windows app copies its old data folder (settings, history, dictionary, notes, models) on first start, once; saved API keys and the server token do not carry over, enter them again. murmur-server still accepts the old `FLOW_*` environment variables and the old `flow.v1` protocol name for now, each with a notice; `tools/server/install.sh` copies the old config and token and warns about the old service, which it leaves running. Server keys are not carried over: add them again. The "Flow bar" is the "Murmur bar".
- **Text fitting at the cursor rewritten** (phone, PC and murmur-server; D82). It behaves as before, with a few fixes. Acronyms keep their case when you dictate mid-sentence ("and NASA called" no longer becomes "and nASA called"; "iPhone" still works). No stray space is added before a line break that follows the cursor, before your email signature, or after a "press enter" the cleanup had already removed, and a dictation of only spaces inserts nothing. Replacing a selection that has spaces around it keeps your final period. Dictionary replacements now also match when you leave extra spaces between the words ("zen  trix" → your "Zentrix" entry). Dictionary suggestions from your edits no longer repeat a word or suggest bare numbers. Unused helpers that never ran in the apps (IDE file tagging, Slack name tagging) are gone. Upgrade murmur-server together with the apps: with an older server the app shows the pipeline warning and the text may come out slightly different.
- **PC: app-specific text rules follow the shared app list** (D81, D82). The email signature (Outlook, including the new Outlook, and other email apps), the dropped final period for short messages in chat apps (Slack, Teams, WhatsApp, …) and the plain insert in this app's own windows now use the shared app list, with app names matched with or without ".exe". Before this fix the list's names never matched on the PC, so none of the three applied.
- **Our own list of special apps, one list for the phone and the PC** (D81). The apps where the phone's bubble stays hidden (banking and payment), the browsers, the chat apps that get extra insert checks and the email / work / personal style buckets on both apps now come from one file of naming rules plus lists of well-known apps. Any app whose package name says bank (or a big bank's name) stays hidden. Fewer niche apps get a style group by default; pick one per app in Style. On the PC, app names now match exactly rather than by the start of the name, with common variants (such as VS Code Insiders) listed; Copilot, Ollama, LM Studio, Mailspring, kitty, WezTerm and other popular apps are new.
- **"OpenRouter" is now "Cloud", with OpenRouter or LiteLLM as its provider** (PC; D78). The Settings tab, engine rows and switches say Cloud. On the Cloud page you pick one provider: OpenRouter (key, privacy, budget, as before) or your LiteLLM proxy (address, optional key, Test connection with model count and latency; the AI cleanup page offers the proxy's model list). LiteLLM does AI cleanup only, so picking it turns cloud speech off and the Speech page says why. LiteLLM errors read in plain words ("the server rejected the key, or needs one", "the server has no model by that name"). Setup's AI cleanup step offers Cloud with the same OpenRouter | LiteLLM switch. LiteLLM's cost is read from its `-original` cost header when the main one is missing. Saved settings and keys carry over unchanged. Android is unchanged (its custom server and OpenRouter speech still work together); its Cloud page comes later.
- **Windows setup recommends your server for speech** (D73). On a clean install the "Where should your voice become text?" step now has Your server selected and marked Recommended, with the server address, access token and Test right below; without a server, pick This PC in one click (the help line under the server fields says so). If you already use a server or OpenRouter, or you finished setup with This PC before, setup keeps that choice. Builds without the server engine still recommend This PC.
- **Windows: the Murmur bar is hidden when idle on a new install.** "Show Murmur bar at all times" (Settings → System) is now Off by default, so the bar appears only while you dictate (or record a meeting). Existing installs keep their saved setting.
- **murmur-server: faster AI cleanup on long dictations** (D69). The server's cleanup now copies the unchanged stretches of your dictation several words at a time instead of word by word, and gets a head start on what you said while you are still talking. On the parity set the cleanup's typical time drops from about 4 s to about 2.6 s; on that set the text is identical on 12 of 13 dictations and the quality scores are unchanged. Set `[model] llm_draft = 0` to turn it off. The phone and PC are unchanged.
- **murmur-server: setup is now a Docker build and one `docker run`** (D77). From the source: `docker build -t murmur-server -f deploy/docker/Dockerfile .`, then `docker run` with your models folder mounted read-only at `/models` (one folder per model with its `model.toml`, e.g. a bundle's unzipped `library/`) and one volume for keys. The config is derived from the models in the folder on every start; nothing is downloaded. The admin key is written to the volume and never logged: `docker exec murmur-server cat /data/admin.token` shows it. The setup guide (`docs/server-setup.md`) is a short quick start; the install without Docker, TLS, GPU and tuning moved to `docs/server-advanced.md` and `docs/container.md`. CI builds the image and checks it starts (nothing is published). The colleague install note puts Docker first.
- **AI cleanup recognises dictionary words with a number in them when you say the number** (every cleanup path: phone, PC, murmur-server and AI cleanup; D67). A dictionary entry such as "Velk42" is now passed to the cleanup when you say "velk forty two", so it is spelled as in your dictionary; a different number ("velk forty three") does not count. Known limit: an entry made of an ordinary word and a number can be passed for everyday speech that happens to contain both ("win ten dollars" next to an entry Win10), as it already was when the speech model wrote the digits; the cleanup still keeps words used in their ordinary sense.
- **On-device AI cleanup writes spoken numbers, times and dates as digits** (phone and PC local model, English only, D63; the changed prompt v2 is also what murmur-server's cleanup and the Windows cloud-cleanup test send). A short, tidy dictation such as "Let's meet at eleven forty on the twelfth" used to skip the model as "already clean" and kept the words. Now the model runs and writes "11:40 on the 12th", and a code read digit by digit becomes one number. "One of those", "a second ago" and "the fourth floor" stay words. Such dictations take about a second longer on the phone. Hebrew dictations are still never woken up for numbers, but the shared v2 prompt prefix changed the wording of some cleaned Hebrew dictations (accepted; Hebrew cleanup quality is tracked separately). Known regressions on the on-device 1.5B: "Don't forget that we have dinner at eight" now loses "that", and the 113-case cleanup suite goes from 91 % to 90 %.
- **AI cleanup turns dictated lists into lists and keeps only the correction** (cloud and custom-server AI cleanup, prompt v5, D60). "A few things for the trip: tent, stove, maps" becomes a bulleted list, and counted items become a numbered one, with the lead-in kept. "At 5, no, 6" becomes "at 6". An ordinary "No problem" stays; the smaller models still sometimes drop a contrast such as "Friday, not Monday". This change left the on-device and murmur-server cleanup prompt (v2) as it was (D63 later changed v2 for spoken numbers). Known issue: with v5, spoken "new line" / "new paragraph" and spoken punctuation ("comma", "period") come out worse on smaller models (on the 3B, a "new paragraph" followed by "A or B" can become a bulleted list).
- **A dictated "Here's a list...:" lead-in is kept** (every cleanup path: on-device on the phone and the PC, murmur-server and AI cleanup). It used to be stripped as a model preamble.
- **The keyboard active when you stop dictating decides the language** (Android and Windows, with the language following the keyboard). Switch from English to Hebrew mid-dictation and the whole recording is transcribed in Hebrew; on the phone the other speech model loads first if it isn't loaded (the bubble says so), and with *Keep both languages loaded* nothing loads. The same keyboard throughout works as before. The debug log line gains `start_language` and `stop_language` (D58).
- **Windows: hold Right Alt to dictate.** Right Alt is the new push-to-talk key instead of Ctrl+Win, and it starts at once like any push-to-talk key; if you never changed Ctrl+Win, it moves to Right Alt on the next start, so Ctrl+Win alone no longer dictates (set it back in Settings → General → Shortcuts if you prefer it; a shortcut you picked stays). While Right Alt is your push-to-talk key, no app sees it: it never opens a menu bar, and on keyboards where Right Alt is AltGr (Hebrew, many European layouts) it no longer types AltGr letters; type them with Left Ctrl+Left Alt instead. The tray tooltip names your push-to-talk key. Hands-free (Ctrl+Win+Space) and Command Mode (Ctrl+Win+Alt) are unchanged (D57).
- **AI cleanup keeps what you dictated in parentheses, quotes and formulas.** The safety check that threw away the AI's cleaned text, and pasted the uncleaned text instead, whenever the result had words or marks it could not trace back to your speech is gone on every path (phone, PC, murmur-server, cloud). It rejected correct parentheses, quotes and math. The uncleaned text is still used when the AI is too slow, fails or answers with nothing. The debug log no longer has a `rejected_text` field. Upgrade murmur-server too: dictations it cleans (server route or server cleanup) run its own core, and an older server still applies the check (D59).
- **AI cleanup: the cloud section is titled "Cloud server".** On Windows its title no longer switches between "OpenRouter" and "Custom server" as you pick the provider: the "Send text to" list names it. On Android the cloud page is titled "Cloud server" and its cleanup switch reads "Clean up text with the cloud server" whichever provider is picked.

### Fixed

- **Android: settings pages no longer scroll under the status bar.** On the AI cleanup pages the "ENGINES" header drew over the clock and the "Import model file…" button stuck over the status bar; every settings page now keeps clear of it.
- **Android: notes at the top of the AI cleanup pages are no longer cut off at the right edge.**
- **Android: AI cleanup's Model row shows a short model name on one line** instead of the file name broken mid-word.
- **Android: each model in "From your server" has its own Download** (AI cleanup and speech model pages), so it is clear which model a download fetches.
- **Android: the AI cleanup and speech model pages describe what the app does now.** They no longer say cleanup runs only on the phone or that nothing comes from the internet: they say to turn on the "This phone" engine, that a model can be imported or (hybrid and remote builds) downloaded from your server, and that the Recommended links are for a computer.
- **Android: the Server page no longer loses what you typed.** Valid changes on Settings → Server are saved when you go back or switch away from the app (no need to tap ✓); changes that are not valid yet ask before they are discarded. A Save button sits under the form, and the field you type in (such as the token) scrolls above the keyboard.

- **Android: the drawer's Engines lines open the right page.** "Speech to text" opens Settings → Speech to text and "AI cleanup" opens Settings → AI cleanup (OpenRouter's page in the `remote` build); both used to open Developer settings. A failed speech engine's notice on Home also opens Speech to text.
- **Android: the drawer's AI cleanup line says the same as Settings** (strength, then the engines in the order they are tried, then the rules: "Light · Your server, then rules"); it could say "Off · formatting rules only" while Settings said your server cleans.
- **Android: the drawer's Permissions row names what is missing** ("Microphone") next to its "1 to fix", and both update when you come back from granting it.
- **Android: AI cleanup → Engines shows your server's real state.** Its row read "Not connected yet" until a dictation had used the server, even after Server → Test connection passed. It now uses the same health check as Speech to text: "Not set up", "Not reachable", "Connected", or "Ready · has an AI model".
- **Android: the first AI cleanup model switches "This phone" on.** Downloading or importing a cleanup model when none was active left the phone engine's switch off, so nothing cleaned up on the phone even with it first in the order. Its row also says when it is off ("· off, tap to use it") instead of "not loaded". A switch you turned off with a model in place stays off.
- **Setup no longer stops on `bad_config: invalid custom cleanup model id ""`** (PC and phone; D76). Settings kept across an uninstall with "Cloud server" picked for AI cleanup and no model named yet made 1.1.2 refuse every save, so setup's "Where should your voice become text?" step could not continue. An empty model means the cloud server is not set up yet, and nothing is refused. Every refused setting now reads as a sentence without the `bad_config:` code, for example "The AI cleanup server's model name "two words" is not valid: …" or "The server port must be 1-65535.".
- **Cleanup no longer repeats text that is already in the field** (every cleanup path: phone, PC, murmur-server and AI cleanup; D71). The cleanup sees the text around the cursor and sometimes copied it into its answer. With "Gate code: " already typed and only the number dictated, the field read "Gate code: Gate code: 4719". Words at the start of the answer that repeat the text before the cursor, or at the end that repeat the text after it, are now dropped, unless you plausibly said them yourself: a spoken number the cleanup wrote as digits, a name it corrected, or words with an "um" between them all stay.
- **No more stray "Yeah." at the end of a dictation** (PC, phone and murmur-server, with "Decode while speaking"; D72). In a quiet room, the click of the key that stops a dictation could end up alone in the last piece. That piece was then made up to 100 times louder on its own, and the speech model wrote a word for it, usually "Yeah.". A piece is now only made louder when the dictation's typical speech is quiet, so a click after normal speech stays quiet; a dictation that is quiet all the way through is still raised, even with one cough or desk bump in it. A recording with nothing in it but the taps that start and stop it is now empty instead of "Yeah.".
- **No more stray capitals mid-sentence after a pause** (PC, phone and murmur-server, any speech model, with "Decode while speaking" on; D70). Pausing in the middle of a sentence could leave the next word capitalised ("we should look at Options for the room", "it went fine, The next part"), mostly when AI cleanup did not run. The words around each pause now take their case and punctuation from the decode that heard both sides; names stay capitalised.
- **Windows setup: "Now try it" says why it can't work instead of doing nothing** (D75). On a clean install with no speech model on this PC and no server address, holding Right Alt in the last setup step showed nothing in the step (the reason only reached the pill). The step now checks before you talk and says what is missing in plain words for the engine you chose (no speech model yet, no server address, your server can't be reached), clears that once it is ready, and while you hold the shortcut it shows listening, working, and any error from the pill.

- **Whisper no longer repeats a stretch of text when "Decode while speaking" is on** (PC and phone whisper models, murmur-server whisper; D66). A short piece decoded with the trimmed encoder window could loop a long phrase with a few words between the copies; that now counts as degenerate and is decoded again with the full window. Parity set, whisper small: segmented WER 20.9% → 18.3% (unsegmented 16.8%).
- **Windows: with cloud cleanup switched off in Cleanup order, the "Try it" row says so.** With a key saved but OpenRouter (or your custom server) switched off in Cleanup order, it showed "cloud_cleanup_not_configured — … save a key". It now says cloud cleanup is off in Cleanup order and has a "Turn on in Cleanup order" button.
- **Windows: the "Try it" row words every other cause too, without backend codes.** It tells apart a missing key, missing consent and a custom server without its address or model, and a failed Test names the cause in words.
- **Hebrew dictations stay Hebrew after AI cleanup** (phone and PC local model, and murmur-server cleanup). The on-device model used to turn long Hebrew dictations into English. Its prompt now shows it a Hebrew example when you dictate in Hebrew (by the speech model's language, or by the letters when it gives none), and an AI answer that comes back in another alphabet than your dictation (Hebrew, Arabic, Cyrillic, Greek) is not used: the text is pasted without AI cleanup instead (`llm_language_changed` in the debug log; every cleanup path, D65). English dictations are unchanged. A long Hebrew dictation can take the local model longer than its time limit, and then it is also pasted without AI cleanup. Upgrade murmur-server too: it builds the prompt for the dictations it cleans. Measured with the 1.5B local model and a 20 s time limit on a PC; not yet measured on the phone (3 s limit), with murmur-server's model, or for cloud AI cleanup.
- **Windows: picking "Custom server" is saved at once.** It used to be saved only once both the server address and the model were filled in, so saving the key in between reloaded the settings, set the list back to OpenRouter and emptied the address (dictation kept using OpenRouter). Now the list always shows what dictation uses; until the address and model are set, cleanup skips your server and the next engine in the cleanup order cleans, and while cloud cleanup is on, its row in the cleanup order shows "Enter the address" or "Pick a model".
- **Windows: "Load models" / "Test connection" with a saved custom-server key no longer fail with a bare 401.** The saved key only goes to a server you agreed to send text to; for a server not agreed to yet the page now asks first and remembers the answer, instead of calling it without the key.
- **`murmur-cli transcribe` keeps the whole clip.** A WAV longer than 30 s lost everything past the first 30 s (counted as `dropped_samples`), because the replay fills the session's audio buffer faster than the core empties it. The buffer is now sized to the clip. Live dictation is unchanged.

## [1.1.2] - 2026-11-05

### Added

- **Android: record while the speech model loads.** Right after the app starts, or after switching the keyboard between English and Hebrew, the bubble starts recording at once instead of saying the model is still loading. It shows which model is loading, and your words are transcribed on the phone as soon as it is ready, never sent to your server for this (X still discards it). If the model takes more than 2.5 minutes or fails to load, the recording stops, the bubble shows why, and the recording waits in History for "Retry with current settings".
- **Android: "Keep both languages loaded" (Settings → Speech to text, off by default).** With the Hebrew model and a default model installed, both stay in memory (up to about 1.1 GB, depending on the models) so switching the keyboard between English and Hebrew never waits for a model to load; takes effect at the next dictation.
- **Windows: AI summary and action items for a meeting (Notetaker, still hidden).** Made after the transcript on your AI cleanup order (this PC, your server, OpenRouter with consent), in the meeting's language, long meetings in chunks; a Regenerate button on the meeting's page. flow-server advertises the `summary` feature; older servers are skipped (D53).
- **AI cleanup through your own server (LiteLLM / OpenAI-compatible).** Windows and Android (hybrid) can send AI cleanup to a server you run instead of OpenRouter: base URL (http or https), optional key, model from its list or typed; cloud speech-to-text stays on OpenRouter; its cleanups and any reported cost show on their own "Custom server" usage line, outside OpenRouter's spend and budget (D52).

### Changed

- **Android: APKs from CI and from GitHub releases install over your own build.** They are now signed with the same debug key as the owner's local builds, so updating between them keeps your settings, dictionary, history and models instead of needing an uninstall (D56).
- **Faster model loads.** The Hebrew Zipformer model loads about 3× faster on a laptop (6.7 s → 2.2 s; the phone, where it took 16.6 s, is not measured yet), and on Android a keyboard switch between English and Hebrew no longer reloads the AI cleanup model (~38 s on the phone). With the debug log on, each load's per-model times go to it.

### Fixed

- **Side panel names the engines that will clean up your text.** Android's drawer said "Off" when only your server (or only a custom server) cleaned; it now lists the engines in the order cleanup tries them, skipping a server with no AI model, and Settings → AI cleanup no longer names a custom server that is not set up. Windows' Engines card names a custom server instead of "OpenRouter".

## [1.1.1] - 2026-11-04

### Changed

- **Windows: Notetaker hidden again behind its coming-soon page; recordings kept.** No tray line, shortcut, call detection or background meeting job; meetings already on disk are left untouched (D51).

## [1.1.0] - 2026-11-04

### Added

- **Docs: moving to a network with no internet.** `docs/air-gapped.md` gains a transfer checklist, every model to download (pinned, checked; list in `docs/air-gapped-models.txt`) and the server config to use them; review in `docs/findings/2026-11-04-air-gap-readiness.md`.
- **Server: every connection's end is logged.** Each WebSocket connection
  now leaves one `disconnected` line when it ends, however it ends, with the
  key id, client version, duration, control messages, audio bytes received,
  sessions, results, errors, cancels and cleanups, the session still open
  (if any), why it ended (`client_closed`, `idle`, `dead_peer`, `no_hello`,
  `proto_mismatch`, `socket_error`, `not_reading`, `shutdown`, `panic`) and
  an outcome (`errors`, `result`, `cleaned`, `no_audio`, `no_result`; the
  worst wins). Each session that ends without a result also gets one
  `session ended` line with its reason (`cancelled`, `replaced`,
  `too_large`, `wall_clock`, `busy`, `worker_failed`, `disconnect`),
  duration and audio bytes. Counts and timings only, never text; the client
  string is quoted and cut to 64 characters. These replace the "session
  ended by disconnect", "cancelled" and wall-clock lines.
- **Model catalogue: Parakeet unified and the recommended whisper files.**
  The Windows and Android catalogues gain Parakeet-unified-en 0.6B int8 (the
  phone's default English model) and whisper base.en / base / tiny.en /
  small.en q5_1 (the files Android recommends), each pinned to its SHA-256,
  so a server library copy tagged with these ids is checked against the
  built-in fingerprints. One shared list of catalogue ids
  (`flow_protocol::library::CATALOGUE`) is tested against both apps.

- **Android (hybrid debug builds only): English speech probe.** Developer
  settings → Diagnostics → **English speech probe** compares Google's
  Gemini Nano speech (ML Kit GenAI, advanced or basic mode) with the
  platform on-device recognizer (biasing terms, formatting), from the mic
  or a synthetic TTS / picked WAV clip, and shows status, download,
  partials, latency and every error code. An overlay runs the same
  engines over another app, to learn whether Gemini Nano refuses when
  Flow Clone is not on top (`BACKGROUND_USE_BLOCKED`). Each run is one
  line in `files/probe-english.jsonl`. Dictation is unchanged
  (`docs/findings/2026-11-02-pixel-offline-dictation.md`, PQ-a / PQ-d).

- **Hebrew models scored on the owner's own dictations (H7).** On 16
  clips zipformer-he scores 13.6–14.4 % WER against parakeet-he's 18.9 %,
  answers in about 50 ms after the last audio instead of 420 ms, and the
  phone matches the host, so zipformer-he stays the Hebrew default and
  parakeet-he stays selectable
  (`docs/findings/2026-11-02-h7-hebrew-stt-scores.md`).

- **Android: transcribe new call recordings automatically.** The Calls
  page has a switch, **Transcribe new call recordings**. Once it is on (it
  asks for access to audio files), every call recording Samsung saves
  afterwards is transcribed on the phone in the background, one at a time,
  and never while you dictate; a recording you pick yourself goes first. A
  notification says when a transcript is ready. Recordings from before the
  switch was turned on are left alone, a recording is never transcribed
  twice, and the recordings themselves are only read. Failures are listed on
  the Calls page, where you can try them again. The setting stays on after a
  restart (D49).
- **Windows: a meeting shows where it was transcribed.** An open meeting's
  details line now ends with "Transcribed on: This PC" (or Your server /
  OpenRouter; with several, how many parts each one did), stored with the
  meeting. The debug log has one line per transcribed part with the route
  and engine (never the text) (D47).
- **Windows: choose where meetings are transcribed.** Settings › Speech to
  text has a third ordered list, **Meetings**, built like Engines and the
  AI cleanup order: this PC, your server and OpenRouter, each moved up or
  down and switched on or off. Recorded meetings are transcribed by the
  first one that is on and answers, and fall back down the list when it
  is unreachable; dictation keeps its own order. Until you change it, the
  list is the same as your dictation engines. This PC's model is loaded
  for a meeting only when this PC is first or the engines above it fail.
  OpenRouter needs the same audio consent as for dictation (D47).
- **Windows: Notetaker notices Zoom, Webex and Jabber calls.** On the
  Meetings page, choose what happens when a call starts: **Ask me** (a
  small "Record this meeting?" box in the corner) or **Start recording
  automatically** (the recording chip shows on the Flow bar). The
  recording stops by itself about 12 s after the call ends; a recording
  you started yourself is never stopped by it. Off until you turn it on;
  while on it looks every 3 s at which of these apps shows a meeting
  window or uses the microphone, and does nothing more while none of them
  runs (D48).
- **Windows: Notetaker records meetings (Meetings page).** Start and stop
  a recording from the tray, the Meetings page or an optional shortcut
  (Settings › General). Your microphone and what the PC plays are
  recorded as two separate tracks; a blinking chip on the Flow bar shows
  the recording. When you stop, the meeting is transcribed into turns
  labelled **Me** (mic) and **Others** (PC sound) in time order, on its
  own engine and only between dictations, so dictating during a long
  transcription is never held up. The Meetings page lists meetings (date,
  length, app) and opens, copies, deletes or retries them. The audio of
  the last 3 meetings is kept; older audio is deleted, transcripts stay
  (D45).
- **Meeting transcription (minutes to hours).** A recording of any length
  is cut at pauses into chunks of 8-30 s, and each chunk runs as one normal
  dictation on the route order with its fallbacks. The result is a
  transcript of timestamped segments (start, end, text). Only the open
  chunk is held in memory, silence is skipped without being transcribed,
  and progress and cancellation are exposed. Hebrew and English follow the
  dictation language setting. This is the shared engine for the coming
  Windows Notetaker and Android call transcription: `flow_core::meeting`,
  with `flow_router::meeting` for the router (D44). `flow-cli meeting
  file.wav` prints the timestamped transcript of a long WAV and streams it
  from disk (`--json`, `--progress`; `--router` with the `remote` feature
  adds a server route).
- `flow_core::audio::WavBlocks` / `Resampler`: read a WAV of any length
  block by block as 16 kHz mono.
- **Android: Calls.** A new page in the drawer (on-device builds: local
  and hybrid) transcribes a call recording you pick: Samsung's m4a call
  recordings, WAV and anything else the phone can decode. It runs on the
  phone only, in Hebrew or English, with progress and Cancel in a
  notification, and keeps going with the screen off. The recording is only
  read, never changed or deleted; the transcript is kept on the phone and
  can be opened, copied or deleted. Dictation always comes first: the call
  job uses its own copy of the speech model and pauses between chunks
  while you dictate (D46).

### Changed

- **Keys: "Last seen" is now "Last used" and "Last connected".** Last used
  counts only dictations, text-only cleanups and model downloads; last
  connected is any request, so opening Users & keys or a connection check
  no longer looks like use. Shown in the Windows and Android Users & keys
  pages and `flow-server keys list`. An older `key-usage.json` loads as is: its last seen becomes last
  connected, and last used shows "unknown" (app) / "-" (CLI) until the key
  is next used. The admin API still sends `last_seen` for older apps (D50).
- **AI cleanup always runs on your server or OpenRouter.** The "already
  clean" skip ("AI not needed") now applies only when the phone's or PC's
  own small model would clean first, since that model damages tidy text.
  A tidy dictation whose first cleaner is flow-server or the cloud is
  cleaned, including the first one after the server drops (the cloud next
  in line takes it); it never falls through to the on-device model. The
  server cleaning its own sessions no longer skips either. Phone AI stays
  off by default (D43).
- **Asides, degrees and times read naturally.** "my bike in parentheses
  which is the green one is locked outside" → `My bike (which is the green
  one) is locked outside`: an "in parentheses which/who …" aside spoken
  without pauses now closes right before the sentence goes on ("write the
  date in parentheses which …" and other literal uses stay words).
  "20 degrees" → `20°` ("-3°C", "350°F"; "degrees of freedom", "two
  degrees in history" stay words). Times use lowercase am/pm (`7 am`,
  `6:30 pm`, was `7 AM`), also when the speech model spells the letters
  ("7 A M"). The AI cleanup prompts aim at the same text and add a comma
  before an "and" that opens a clause with a time or place ("…, and at
  7 am the heater …").

### Fixed

- Windows: the AI cleanup order (D36) now applies to dictations
  transcribed on this PC. With this PC's AI model off, cleanup went no
  further than this PC, so your server and OpenRouter never cleaned a local
  dictation: the model slot ignored the router's cleanup plan. It now keeps
  the plan and puts it back on every model it loads (speech model change,
  on-demand load, AI model on or off). The speech route is unchanged.
  What you will notice: with server cleanup on, this PC's dictations are
  now cleaned by the server even when server speech is off (one server
  connection per dictation, text only). With this PC's AI model on and
  first, a dictation transcribed on the server is now cleaned on this PC
  (the server skips its LLM), as the order says.

- Windows: a meeting recording started while the previous meeting's
  transcription was still tidying up old audio could lose its WAVs (they
  were taken for orphans, because the new meeting file appeared after the
  clean-up listed the meetings). A WAV is now an orphan only if its meeting
  file is missing when the clean-up looks at it, and a transcription is
  reported finished only after its clean-up.

- **Server library: a `catalogue_id` alone is enough.** `/v1/models` fills a
  missing `engine` from the catalogue entry, so the apps no longer mark such
  a model "Not usable". The "no engine" message now lists every engine,
  `sherpa_online` included. A test now covers tag edits being picked up by
  the rescan without a restart.

- **`tools/phone/call-decode.sh` works on Android 17.** `exec-in`/`exec-out`
  skip the device shell there, so the push silently did nothing (exit 0) and
  the hash check failed with "got sha256sum:". The file now goes through
  `/data/local/tmp` and `shell` + `run-as`, and a failed hash prints the
  phone's own output.
- Windows: CI builds no longer call themselves "-dirty" (1.0.0's installers
  reported e.g. `a24090a-dirty`). The installer step's `tauri build`
  rewrote `apps/flow-windows/Cargo.toml` (it adds `features = []` to a
  `tauri-build` entry without one) just before building the shipped exe;
  the entry now has it. CI also checks the tree after the installers.
- Windows: with meeting detection off, the app now does no detection work
  at all. Before, it still ran one empty look at startup (a
  `meeting-detect: signals: no meeting app running` line in the debug log)
  and checked the recorder every 3 s; now the detector only takes down a
  "Record this meeting?" box when you turn it off mid-call (D48).
- Android: the floating bubble no longer gets stuck on a red error while the speech model loads. A tap during the load now shows a pulsing "…" (still loading, with a toast naming the model) instead of the error "!", and the bubble goes back to normal by itself once the model is ready, or shows the real error if the load fails. Each tap checks again: ready starts dictating, still loading says so again, and only a real engine error opens the app. Before, the error stayed for good and every tap opened the app.
- Android: switching the keyboard language while the Hebrew model loads (D37) now loads the model the new language needs. The running load can't be interrupted, so its model is dropped when it finishes, freed before the next load (still one model in memory), and never becomes the active engine. A dictation meanwhile says which model it waits for ("Loading the default speech model…"), not the Hebrew one. Switching back from a loaded Hebrew model now names the default model too, instead of a generic "still loading".
- Android: Settings ▸ Accessibility now lists the service as "Murmur" (it showed "Effortless on-device voice dictation", so it was hard to find). The hybrid and remote builds no longer claim "no internet permission" in the accessibility description.
- flow-server `install.sh`: an upgrade with `--sherpa-lib` pointing at the install's own lib dir no longer stops halfway with "are the same file" (libs that are already the installed files are kept), and without `--sherpa-lib` an upgrade now uses the installed libs. The binary and libraries are staged first and renamed into place together, the binary last, so a failed copy leaves the previous binary and libraries in place instead of a new binary next to old libs.
- Quiet speech (around -60 to -50 dBFS, e.g. a soft voice or a low-gain mic) is no longer dropped as "no speech" or returned blank, on every platform (shared `flow-core`). The speech detector now measures speech against the recording's own noise floor when that floor is very low, and quiet speech it accepts is raised in level before the speech model, whose own silence check used to blank it. Silence and noise alone are still skipped. On the 49 Hebrew FLEURS bench clips, the 15 that came back empty on the phone now reach the model (21 % WER on them in a host-side check).
- Command Mode and transforms (Android and Windows) keep Hebrew text in Hebrew. Before, an instruction such as "make it more formal" on selected Hebrew text usually came back as an English rewrite on the on-device model (9 of 10 synthetic cases on Qwen2.5-1.5B; now 0 of 10). The prompt now tells the model to answer in Hebrew and shows a Hebrew example. If the answer still comes back in another script, the app asks once more, and if that answer is also in another script it leaves the selection unchanged with "AI changed the text's language". Asking to translate ("translate this to English", "תתרגם לאנגלית") still changes the language. The same lock applies to Arabic, Cyrillic and Greek text.
- OpenRouter cleanup is no longer skipped as "AI not needed (already clean)" when your server comes before it in the AI cleanup order but cannot clean (unreachable, or no AI model). Since 0.11.0 the default order (phone → server → cloud) with the phone AI off made the server the first engine. A tidy-looking dictation then hit the phone's "already clean" check, and nothing cleaned it. OpenRouter also got the formatted text with the older prompt instead of the raw transcript. When the server's circuit is open or it has no AI model, OpenRouter now counts as first: it gets the raw transcript with no skip, as when it is first in the order. (Shared `flow-core`/`flow-router`, so Windows too.) Finding: `docs/findings/2026-11-02-local-cleanup-skipped.md`.
- Windows: whisper on the CPU is built optimised again. Through 1.0.0 the CI built whisper.cpp without optimisation (MSVC `/Od`), so on the CPU it was 6–18× slower than whisper.cpp's own build: about 4.5 min for a 10 s Hebrew clip with ivrit turbo, and 10.6 s instead of 1.6 s with the base model. This hit the app's built-in whisper (English on every PC without a GPU, and Hebrew whisper without a Vulkan driver) and the GPU plugin's CPU fallback. The cause was the Rust `cmake` crate, which drops CMake's Release flags with the Visual Studio generator. CI now passes `/O2 /Ob2 /DNDEBUG` itself and fails the build if a whisper.cpp project is not compiled with `/O2`. On the test laptop, a 10 s Hebrew clip on the CPU now takes 18 s instead of 267 s (whisper-cli: 15 s), and with the base model 1.1 s instead of 10.6 s. The portable AVX2 baseline is unchanged. Finding: `docs/findings/2026-11-02-win-cpu-whisper-speed.md`.
- Android debug log: a dictation that got no AI cleanup at all now says why in a new `llm_off` field (`ai_cleanup_off`, `no_phone_model`, `phone_model_failed` or `no_engine_available`), shown in the in-app viewer as "no AI cleanup (…)". Before, the line only had `llm: null`.
- Windows: Settings → Speech to text says why a whisper Hebrew model runs on the CPU, instead of "no graphics chip found" on PCs that have one. The reasons are: the CPU is forced (`FLOW_WHISPER_DEVICE=cpu`), the graphics chip plugin (`flow_whisper_vulkan.dll`) is missing, no Vulkan graphics chip was found, or the graphics chip failed (with the short error). The not-yet-downloaded hint uses the same reasons. The CPU line now says "expect slow dictations" instead of "several seconds". Finding: `docs/findings/2026-11-02-vulkan-he-laptop-check.md` (bug 2).

## [1.0.0] - 2026-11-01

### Added

- **Windows: Hebrew on the graphics chip with ivrit.ai Whisper turbo.**
  Settings → Speech to text → Hebrew model offers ivrit.ai Whisper turbo
  (574 MB, Apache-2.0), the most accurate Hebrew model (about 20 % word
  errors against Zipformer's 27 %). Whisper now runs on the GPU through
  Vulkan (new `flow_whisper_vulkan.dll` in the installers, D42): about 1 s
  per dictation on a laptop's integrated GPU. Without a usable GPU or
  Vulkan driver the app falls back to its CPU whisper, where this model is
  slow (about 13 s), so Settings recommends it only when it finds a GPU
  (Zipformer otherwise) and says where Hebrew runs: the graphics chip's
  name, or the CPU and why. It downloads from Hugging Face, from your
  server's library, or imports from a file like the other models; the
  default whisper model also uses the GPU when there is one.
  `FLOW_WHISPER_DEVICE=cpu` forces the CPU.

- **Guide: running Flow Clone with no internet (`docs/air-gapped.md`).**
  One short owner page for a closed network: install the server (host
  build or the Docker image moved with `docker save` / `docker load`),
  copy and tag models into its library, create the admin key on the
  command line and the other keys from the app's Users & keys, set up the
  Windows and Android apps so they download their models from the server,
  copy models by hand when there is no server, and the network-free local
  Android app. Linked from the README, the Android install guide and the
  server setup guide.
- **Air-gapped end-to-end check (`tools/e2e/airgap/run.sh`).** Builds
  flow-server from the checkout and runs it on loopback with a temp state
  dir and model library, then drives it with the apps' own client code: an
  admin key from the CLI, a user key from the admin API, a library model
  downloaded and its SHA-256 checked, one dictation (public clip), the
  user's dictations and downloads in the admin's key list, then revoke and
  the key refused on every route. Both processes run under strace and the
  check fails on any connection to a non-loopback address (in a loopback-only
  network namespace too, where the system allows unprivileged ones).
- **Server: Docker image, Compose file and Helm chart.** Run flow-server
  in a container with your own models: a locally built CPU image (with
  Parakeet, whisper, TLS and LLM cleanup) and an NVIDIA CUDA variant that
  runs LLM cleanup on the GPU. Models, keys and config are volumes, so
  nothing is baked in and keys survive restarts and rebuilds. On first
  start the server waits until you add the admin key (`docker compose exec
  flow-server flow-server keys add owner --admin`, or `kubectl exec` with
  the chart). It runs as a non-root user on a read-only filesystem and
  keeps the server's LAN/VPN-only rules: it binds the container's own
  address instead of `0.0.0.0`. The image can be built offline from host
  binaries and moved to air-gapped hosts with `docker save` / `docker
  load`. Nothing is published to a registry. See `docs/container.md`.
- **Windows: with a server set, models download from its library instead
  of Hugging Face (D41).** Settings → Speech to text → From your server
  lists every model your server serves (speech to text, Hebrew, AI cleanup,
  language detection) with its size and what it is for; Download (after
  the usual confirm dialog) installs and selects it, Use switches to one
  already downloaded. Built-in models are checked against the fingerprints
  in the app, models you added against the fingerprint your server lists.
  An interrupted download resumes where it stopped. While a server is set
  the app never contacts Hugging Face; models the app can't load (a
  voice-activity model, an unknown engine) are listed with the reason.
- **Android (hybrid): download models from your own server (D41).** Each
  model screen (Speech model, Parakeet, Hebrew model, AI cleanup) gains
  "From your server": tap Show models on your server to list what the
  server's library has for that slot, then Download (the confirm dialog
  shows the size, since you may be on mobile data). The model lands in the
  same place an import would and is selected; Use switches to one already
  downloaded. Built-in models are checked against the fingerprints in the
  app, models you added against the ones your server lists. An interrupted
  download keeps what arrived and Resume continues from there; Cancel keeps
  nothing. Hebrew models you add yourself (streaming or Parakeet) now work
  too. Import .zip / Import from file stay. Nothing ever comes from the
  internet, and the local build has no download code or network permission
  at all (D9 amended).
- **flow-remote: model library client (D41)** shared by the apps: list the
  server's models and download a file resumably (HTTP Range) with its
  SHA-256 checked, over the same TLS pin and key as dictation.

- **Server: model library, so the apps can get models from your own server
  (D40).** Copy a model folder into the server's library folder (default
  `<state dir>/library`, or `[library] dir`) and tag it with a small
  `model.toml` (kind, title, optional language, catalogue id and engine);
  the server lists tagged models with each file's size and SHA-256 at
  `GET /v1/models` and serves the files, with resume (HTTP Range), on the
  same port and TLS as dictation, to any valid key. New and changed folders
  are picked up without a restart; `flow-server library list` shows what is
  served and why a folder was skipped. Downloads count toward the key
  (`keys list` → DOWNLOADS). The Windows and Android apps download from it (D41).
- **Android (debug builds): on-device benchmark.** A shell-only
  `BenchActivity` measures STT (WER/CER, latency, RTF) and AI cleanup
  (88-suite score, LLM latency) on the phone. It reads the models the app
  already has, in place, and runs them through the app's own engine code.
  Fixtures are public clips; the results are scored on Linux
  (`tools/probes/android_bench/`). Release builds do not contain it.
  (`keys list` → DOWNLOADS). App-side download comes in later releases.
- **Windows: manage the server's keys from the app (D39).** With an admin
  key saved in Settings → Your server, a new **Users & keys** page lists
  every key with its last use, app, dictation count and audio minutes,
  creates a key (name, admin switch; the secret is shown once in a copy box
  and kept nowhere) and revokes one after a confirm, with a warning when it
  is the key this app uses. The page is hidden for non-admin keys.
- **Android: manage the server's keys from the phone (D39).** In the
  hybrid and remote apps, with an admin key saved, Settings → Your server
  shows **Users & keys**: every key with its app, last use, dictations,
  audio minutes and model downloads; create a key (name, admin switch; the
  secret is shown once with a Copy button that marks the clip sensitive,
  and is never stored or logged) and revoke one after a confirm. The last
  admin key can't be revoked. Hidden for non-admin keys and in the
  on-device-only app.
- **Server: admin API (D39).** `GET /v1/whoami`, `GET`/`POST
  /v1/admin/keys` and `DELETE /v1/admin/keys/{id}` on the usual port, with
  the usual key; non-admin keys get 403. The server refuses to revoke the
  last admin key, from the API and from `flow-server keys revoke` (which
  gets `--force` to override). The CLI and the running server can now both
  change keys at once safely (a lock file). The client is in the shared
  `flow-remote` crate, ready for Android.
- **Server: one key per device instead of one shared token (D38).** On the
  server, `flow-server keys add <name> [--admin]` creates a key and prints
  its secret once, `keys list` shows each key's last use, app version,
  dictation count and audio minutes, and `keys revoke <name>` locks out one
  device at its next connection without touching the others or open
  sessions. Changes apply without restarting the server. Only a hash of each
  secret is stored. Upgrading needs nothing: the existing token becomes the
  admin key `owner`, and the apps keep working with it unchanged.
- **Windows: import a model from a folder, .zip or file (no network).**
  "Import from file…" next to each downloadable model in Settings → Speech to
  text (default and Hebrew models) and AI cleanup installs that catalogue
  model from files copied to the PC, for air-gapped PCs and client-only
  builds without the downloader. The dialog lists the files the model needs;
  each is checked against the same pinned size and SHA-256 as a download and
  goes through a `.part` file, and only when all of them match is anything
  moved into place (a mismatch installs nothing). The imported model is then
  selected exactly as after a download. The Hebrew models' language-ID file
  is optional and can be imported later on its own. Other or custom model
  files are refused.

### Changed

- **"quote unquote" at the start of a sentence quotes the whole sentence.**
  Mid-sentence it still quotes one word ("she called it quote unquote cozy
  and left" → `she called it "cozy" and left`); at the start of a
  dictation or right after a sentence end or line break it now quotes up to
  the sentence end ("quote unquote the new menu is great" → `"The new menu
  is great."`). Same scope in the fallback rules, both AI cleanup prompts
  (local, server and cloud models) and the guard, which now rejects an AI
  answer that quotes the wrong words (the rest of the sentence mid-sentence,
  or one word at a sentence start).

### Fixed

- **Hebrew (zipformer) no longer suspected of dropping first words.** The
  13 s FLEURS clip that seemed to lose its first three words on the server
  has every word; the speaker reads them last, and the output has them
  there. Leading padding, VAD trimming and endpointing were checked and
  are fine; a regression test now covers that clip and a soft lead-in
  before speech (`docs/findings/2026-10-31-zipformer-first-words.md`).

- **Windows: the Users & keys page may call the server.** Its four
  commands were missing from the settings window's permissions, so Tauri
  refused them; the capabilities test caught it.

- **Server: upgrading with `install.sh` keeps language detection working.**
  The installer now builds with whisper (language ID, Silero VAD), reuses
  the installed model when no `--model` is given, and `--start` restarts a
  running server, so a re-install no longer stops a server whose config
  sets `lid_path`. `--no-whisper` opts out unless the config needs it.
- **Server: AI cleanup no longer times out on the first or a long
  dictation.** The LLM is warmed at startup, and its time budget grows
  with the transcript (`llm_timeout_per_char_ms`, default 15 ms per
  character, capped by `llm_timeout_max_ms`, default 8 s).
- **AI cleanup notices when your server gains an AI model, without a
  restart.** After a server upgrade that added AI cleanup, Settings → AI
  cleanup kept saying the server "has no AI cleanup model: skipped" and the
  server was never asked, until the app restarted or "Test connection" ran.
  A "no AI model" answer is now believed for the health interval only
  (`server.health_ttl_s`, 30 s): after it the app checks the server again
  once in the background, and the next dictation tries it. A server that
  has AI cleanup costs no extra connections. The Windows AI cleanup page
  re-reads the status every 10 seconds while it is open.

## [0.12.0] - 2026-10-31

### Added

- **Dictation language follows the keyboard (D37).** New language option
  "Keyboard language", now the default: each dictation uses the language of
  the keyboard you type with. A Hebrew keyboard (Gboard on Android, a Hebrew
  layout in the app you dictate into on Windows) means Hebrew, so the Hebrew
  model is used when it is installed, without changing the app's language.
  An unknown keyboard language falls back to the old behaviour: the phone
  language on Android, auto-detect on Windows. Users on Phone language
  (Android) or Detect automatically (Windows) move to it once; a language
  you picked stays. On Android a switch to or from Hebrew reloads the speech
  model ("Loading the Hebrew speech model…"). Settings → Language shows
  "Keyboard language · now: Hebrew"; the debug log line gains
  `language_source` (keyboard / phone / fixed; Windows: keyboard / fixed /
  auto, plus `language`).
- **Android: "Hebrew model" on Settings → Speech to text.** The Hebrew model
  import was only reachable through the model row; it now has its own row
  on that page.
- **Windows: AI cleanup on the graphics chip.** The installers now ship the
  AI cleanup engine twice: `flow_llm_vulkan.dll` (GPU through Vulkan) and
  `flow_llm.dll` (CPU). The app loads the Vulkan one first. On a PC without
  a Vulkan driver it loads the CPU one instead. With no usable GPU, or a GPU
  that fails to load the model, the Vulkan one runs on the CPU.
  `FLOW_LLM_DEVICE=cpu` forces the CPU. Settings and the tray say where
  cleanup runs. Both builds keep the portable AVX2 baseline (`GGML_NATIVE=OFF`).
- **Windows: Llama 3.2 3B Instruct for AI cleanup.** Settings → AI cleanup →
  On this PC can download Llama 3.2 3B Instruct Q4_K_M (2.0 GB, pinned
  revision and SHA-256). The row recommends it when cleanup runs on a GPU,
  and Qwen2.5 1.5B on a CPU-only PC. On the laptop's Arc 140V iGPU it scored
  80 % on the 88-suite at p50 0.62 s
  (`docs/findings/2026-10-30-laptop-model-benchmark.md`).

### Changed

- **Windows: the default AI cleanup model is now Qwen2.5 1.5B.** With no
  model file set, local cleanup loads `qwen2.5-1.5b-instruct-q4_k_m.gguf`
  instead of the 0.5B. On the 88-suite the 1.5B scores 74 % and the 0.5B
  43 %; the 1.5B takes about 1 s (p50) on a laptop CPU. A PC that has only
  the old 0.5B file keeps using it. Nothing is migrated or deleted, and a
  model chosen in Settings stays as it is.

## [0.11.1] - 2026-10-30

### Fixed

- **Windows 0.11.0 installers were missing:** CI's newer clippy rejected two
  audio-byte conversions in history. 0.11.1 is 0.11.0 with that fixed.

## [0.11.0] - 2026-10-30

### Added

- **AI cleanup over the server (all platforms).** Settings → AI cleanup has a
  "Cleanup order" list like the speech route order: On this device, Server and
  Cloud, each with a switch, default device → server → cloud. Each dictation
  is cleaned by the first one that is on and ready, falling back down the
  list, whichever route transcribed it; the server cleans text sent to it
  with a new `clean` request (protocol feature `clean`). The Developer
  cleanup order and "Allow cloud cleanup" settings move into this list
  (decision D36). If AI cleanup was off before the update, the Server entry
  starts off, so nothing changes until you turn it on.
- **Windows: press a shortcut to set it.** Change on a shortcut (Settings →
  General, setup's push-to-talk, and a transform's new "Press keys") now
  records: hold the keys, let go, and that chord is saved. The keyboard hook
  records it, so Right Alt is told apart from AltGr and the Win key works.
  Shortcuts don't fire while recording. Esc, 10 s without keys, or leaving
  the window cancels. "Type instead" opens the old text field for keys you
  can't press.
- **Windows: download AI cleanup models.** Settings → AI cleanup → On this PC
  has a "Download a model" row like the speech one: Qwen2.5 0.5B Instruct
  (Q4_K_M, 491 MB, the default) or Qwen2.5 1.5B Instruct (Q4_K_M, 1.1 GB),
  each pinned to a Hugging Face commit and SHA-256 checked. A finished
  download turns cleanup on this PC on with that file and loads it; Use
  switches between downloaded models and Delete removes one (turning local
  cleanup off when it was in use). Pins: `docs/findings/2026-10-30-cleanup-model-pins.md`.

- **Retry with current settings (Windows, Android).** History can transcribe a
  dictation's exact recording again with the settings active now (speech
  route, engine, model, language, dictionary, style, AI cleanup), styled for
  the original app and never pasted. Windows: a Retry icon beside Copy and
  Paste again; Android: "Retry with current settings" in the card ⋮ menu and
  on the details screen. Each retry is a new version: the card shows the
  newest, and numbered pills (0 = original) show earlier ones. Copy, Paste
  again and Insights use the newest. The recordings of the newest 20 History
  rows are kept for this ("Keep recordings for retry" in Data and privacy /
  Settings > History; 0 turns it off), never from password or protected
  fields, and deleted with their row (D35).
- **Core: Hebrew zipformer engine.** A new speech engine, `sherpa_online`
  (also accepted as `zipformer`), runs streaming sherpa-onnx models such as
  ivrit.ai's 69 MB Hebrew zipformer. Use it as the Hebrew model
  (`languages.he = {asr_backend: "sherpa_online", asr_path: <dir>}`) or as the
  default one. Dictionary words are passed as hotwords, which fix the spelling
  of words the model already hears. Builds without the `parakeet` feature
  report a load error for it, as they do for Parakeet.
- **Server: Hebrew.** flow-server can load a Hebrew model next to English
  Parakeet: `[model.languages.he]` in its config (example in
  `crates/flow-server/dist/config.example.toml`, guide in
  `docs/server-setup.md`). Sessions whose language is set to Hebrew decode on
  it and return `"language":"he"`; everything else, auto-detect included,
  stays on the default model. `hello_ok` / `/v1/health` list the server's
  languages (`"languages":["he"]`, a new optional field), and the `result`
  log line and debug capture record the language and the model that decoded.
- **`tools/fetch-models.sh --hebrew`** downloads the 69 MiB Hebrew zipformer
  (pinned revision, SHA-256 checked, already-verified files skipped);
  `--hebrew-parakeet` the 642 MiB Parakeet-he alternative. `FLOW_MODELS_DIR`
  picks the destination.
- **Core: Hebrew auto-detect (H6, D34).** Set `ModelConfig.lid_path` to a
  multilingual whisper model (`ggml-tiny-q5_1.bin`) next to a `languages`
  map. An auto-detect dictation then has its first 3 s identified (~70 ms
  on an i7-6700) and decodes Hebrew on the Hebrew model. Without
  `lid_path`, nothing changes.
- **Android: Hebrew model.** *Settings → Speech to text → Model on this
  phone → Hebrew model* imports ivrit.ai's zipformer-he (69 MiB) or
  parakeet-v3-he as a folder or a .zip; each file's size and SHA-256 are
  checked against the pinned release. With the dictation language set to
  Hebrew (or a Hebrew phone language), the phone loads only that model, so
  one model stays in RAM; switching language reloads the engine (a few
  seconds, "Loading the Hebrew speech model…"). If it fails to load,
  whisper is used. flow-ffi accepts `load_language` in the model config for
  this (`FlowCore::load_models_for`).
- **Windows: Hebrew dictation.** Settings → General → Languages is now a
  picker (Detect automatically, English, Hebrew, or Other… for typed codes).
  Settings → Speech to text has a **Hebrew model** choice: Zipformer
  (recommended, 72 MB), Parakeet Hebrew (673 MB) or None. With the language
  set to Hebrew, dictations decode on that model; every other language keeps
  the default model, and both stay loaded, so switching language reloads
  nothing. Both Hebrew models are in the download catalogue (pinned commit,
  SHA-256 per file, CC-BY-4.0 credit shown in the row). Choosing Hebrew with
  no Hebrew model downloaded shows a hint that links to the download. A
  missing Hebrew model never blocks the default one.
- **Windows: auto-detect hears Hebrew.** Each Hebrew model download now
  also fetches Whisper tiny (32 MB, `ggml-tiny-q5_1.bin`) as a language-ID
  model. With it present and a Hebrew model chosen, "Detect automatically"
  sends Hebrew speech to the Hebrew model and everything else to the default
  one. Without it, auto-detect stays English as before; a Hebrew model
  downloaded earlier shows "Download 32 MB…" to fetch just that file.

### Fixed

- **Windows: Launch at login after a reinstall.** With Launch at login on,
  the app now re-points its startup entry at its own exe each time it starts.
  Before, the entry was written only when settings were saved, so after
  reinstalling to a new folder (the "Flow Clone" → "Murmur" rename) it
  pointed at a deleted exe and the app no longer started at login.
- **Windows: opening the app twice.** Starting Murmur while it already
  runs no longer adds a second tray icon (and a second keyboard hook): the
  new launch brings the running app's Settings window to the front and
  exits. A dictation in progress is not interrupted.

## [0.9.2] - 2026-10-30

### Fixed

- **Windows: crash a few seconds into a dictation with local Whisper** on
  CPUs without AVX-512 (e.g. Intel Core Ultra / Lunar Lake, most AMD and
  consumer Intel chips). whisper.cpp was compiled for the CI machine's CPU;
  it is now built for an AVX2 baseline that every supported PC has.

## [0.9.1] - 2026-10-30

### Changed

- **Speech in languages other than English** no longer goes through the
  English-only clean-up rules (filler words, spoken punctuation, number
  formatting, capitalisation). Whitespace tidy, the closing full stop, your
  dictionary and "press enter" still apply. Groundwork for Hebrew in 0.10.0;
  per-language models are not selectable in the apps yet.

### Fixed

- **Windows build:** a merge slip in 0.9.0's source broke the Windows
  installer build, so 0.9.0 shipped without Windows installers. 0.9.1 has
  them.
- The model-downloader tests now pass on Windows.

## [0.9.0] - 2026-10-30

### Added

- **Windows: Transforms.** Select text anywhere and press a shortcut to have
  AI rewrite it with your own instruction. Two built-ins come ready:
  *Polish* (Win+Alt+1) and *Prompt Builder* (Win+Alt+2); edit them or make
  up to 20 of your own on the new *Transforms* page (sidebar, between Style
  and Scratchpad), and try one on sample text with *Try it out*. Transforms
  are **off until you turn on *Opt in***, so an upgrade never takes your
  Win+Alt+digit keys. *Auto Apply After Dictation* runs a chosen transform on
  every dictation; if it fails or takes longer than 8 s, your words are pasted
  as dictated and the Flow bar says "Transform skipped", so nothing is lost.
  Win+Alt+O opens Home on the latest transform's before / after. Transforms
  use the same AI cleanup engines (OpenRouter, then this PC) and the same
  privacy check as Command Mode; with nothing selected the Flow bar says
  "Select text to transform". Decision D32.
- **Windows: download a speech model in the app.** First-run setup and
  Settings → Speech to text offer *Download* for Parakeet TDT 0.6B v2 (661 MB),
  Whisper base (148 MB) or Whisper small (190 MB). Nothing downloads until you
  press *Download* and confirm a dialog that shows the size, source and folder;
  then a progress bar with *Cancel* runs while you carry on. Every file is
  pinned to a fixed Hugging Face version and checked against its SHA-256
  before it is used; when it finishes the app switches to the new model. The
  client-only (`local`) build has no downloader. Decision D31.
- **Windows: first-run setup.** A fresh install opens a short guided setup
  over the app window: pick how speech is turned into text (your server, this
  PC, OpenRouter), point the app at a model, choose AI cleanup, and try a
  dictation. *Set up later* skips it; Settings → General → *Run setup* opens
  it again. Existing installs don't see it.
- **Windows: Browse buttons and links that open.** Model and folder fields in
  Settings and setup have *Browse* / *Choose folder* / *Choose file* buttons
  that open the Windows file picker, instead of typing a path. Links to
  Hugging Face, OpenRouter keys and the server guide now open in your browser
  instead of being copied (only links to those sites and this project are
  allowed).
- **Windows: Scratchpad page.** Notes are now in the app window's sidebar:
  pinned then recent notes with their first line and time, search, pin, and a
  click opens the note (or a new one) in the notes window. The page shows your
  Scratchpad shortcut. The notes window itself matches the new look, light
  and dark. *Notetaker* has a "Later" page; nothing behind it yet.
- **Windows: Light / Dark / System theme.** Settings → General → *Theme*. The
  app window, the notes window and the Flow bar all follow it; *System*
  follows Windows as before.
- **Windows: Fix links on the Flow bar.** When a dictation falls back or
  can't run, the bubble has a link to the settings page that fixes it ("Fix
  →", or "Choose a model →" when a model is missing): Speech to text, AI
  cleanup, Your server or OpenRouter. The link is clickable; the rest of the
  Flow bar still lets clicks through to the app underneath.
- **Windows: shorter history retention.** Settings → Data and privacy → keep
  history *Forever*, *30 days*, *7 days* or *Don't keep* (an old "24 hours"
  choice keeps working).
- **Windows: where each dictation ran.** New history rows remember whether
  speech ran on this PC, your server or OpenRouter, and Home shows it as a
  pill on each row (older rows show none).
- **Android: Permissions page.** Setup and status moved off the main screen
  to their own page (menu ☰ → *Permissions*): the five permissions with their
  state, *Keep it running* for your phone maker, and the engine / language /
  AI cleanup / version status. The drawer shows how many permissions need
  fixing, Home shows a notice that leads there while dictation can't start,
  and the bubble's mic-permission and Accessibility-repair taps open it
  directly.
- **Android: Settings → Speech to text.** Turning your server, this phone and
  OpenRouter on or off, and the order they are tried in, moved from Developer
  settings to this page: one switch per engine, *Change order*, the model on
  this phone with *Import another model*, *Keep loaded while the server is
  used* and *Transcribe while I speak*. Turning OpenRouter on asks for the
  same consent as the OpenRouter page. Engine badge, Parakeet decoding and
  *Test session* stay in Developer settings → *Engine options*.

### Changed

- **New look on Windows and Android.** Both apps now follow the Murmur
  app design (`docs/design/app-design/`): warm light and dark colours, the
  Figtree and EB Garamond typefaces, rounded cards. Every feature works as
  before; the notes below say where things moved.
- **Windows: the settings window is now the app window.** It opens at
  1280×800 with a sidebar (Home, Insights, Dictionary, Snippets, Style,
  Transforms, Scratchpad, Notetaker "Later", an Engines card, Settings).
  Settings is a dialog over it with its own pages: General, System, Data and
  privacy, Speech to text, AI cleanup, Your server, OpenRouter, Developer.
  Changes save as you make them (no footer *Save*); only the server address
  keeps a *Save* button so a half-typed host never reconnects. The tray's
  links open the matching page.
- **Windows: Home and Insights.** Home's history rows show the time, the
  text, hover actions and a *This PC* / *Your server* / *Cloud* pill; app and
  word count are in the time's tooltip, and only "You corrected it" and "Not
  pasted" keep a badge. The side panel adds "Where speech ran this week".
  Insights shows your speed against typing, fixes made (AI cleanup /
  dictionary), total words split by where speech ran, "Where you dictate" by
  app, and your streak with an 18-week activity heatmap.
- **Windows: Dictionary and Snippets.** Tabs (All / Words / Replacements),
  search, A–Z sort, read-only *heard → word* and *say → paste* rows that open
  an edit card, and a *Learn from my corrections* card holding the pending
  suggestions. Every add, edit, delete and import saves at once with an
  *Undo*. Replace-all import and export are under *Import and export*.
- **Windows: Style.** A tab per app group, a banner naming the apps in that
  group, and a card per style with a sample message; a click saves it. *Style
  per app* stays below.
- **Windows: Settings pages.** General shows shortcuts as keycaps with
  *Change*, languages by name, and hands-free silence as a list (1–5 s,
  Never). Data and privacy has a tile per route with *Edit →*, retention, and
  the debug log (moved here from Developer). Speech to text says what each
  engine is doing (this PC's model and whether it is loaded), and the
  Parakeet decoding choice is now a *Use dictionary words when listening*
  switch. Your server shows host and port in one row, timeouts as lists, the
  last health result, and *Test a dictation* next to *Test connection*. AI
  cleanup has the levels Verbatim / Rules only / Light / Medium / High with a
  "You said / Pasted" example and OpenRouter / This PC as a ranked list.
  OpenRouter shows the saved key masked with *Remove* / *Check key*, and this
  month's cost against a budget meter. The model picker has filter chips,
  badges and prices, and says how many models the zero-retention filter
  hides.
- **Windows: Flow bar.** Restyled for every state (idle, hold to talk,
  hands-free with cancel / stop-and-paste, working, done with the engine
  letter, fell back, can't dictate), in light and dark.
- **Android: new app shell.** The main screen is now a top bar with the menu,
  a bottom bar (Home / Dictionary / Style / Snippets) and a drawer (menu ☰)
  with your words / wpm / day streak, an Engines card, Settings, Permissions,
  Help and, under *More*: Notes, Quick note, Insights, History, Start / Stop
  bubble, Speech model and Developer settings. Home lists recent dictations as
  cards by day with the text, time and app, where it ran, *Copy* and ⋮ (*Open
  details*, *Delete*). Back closes the drawer first.
- **Android: Dictionary and Snippets are tabs.** Each has search, cards
  (*heard → word*, *say → paste*) and a + button; learned-word suggestions
  show in a card above the words while any wait. Import / export JSON is the
  top-bar button. The edit page has *Save* and *Delete* in its top bar.
- **Android: Style tab.** Pills per group (Personal / Work / Email / Other),
  the phone's apps in that group (+ adds one), and a card per style with its
  rule and an example; a tap saves it.
- **Android: Settings.** The hub is grouped General (Language, Writing style,
  Bubble, Excluded apps, Timing & limits), Models (Speech to text, AI
  cleanup), Connections (Your server, OpenRouter), Data & privacy (Keep
  history, Learn from my edits, Debug log), Back up & restore, Advanced and
  About. Rows show live state: the server row reads the last check
  ("Connected · 41 ms"), the OpenRouter row this month's cost. *Save* is in
  the top bar on form pages. OpenRouter, the model picker and model import use
  the same top bar; OpenRouter shows this month's cost (total / speech /
  cleanup, with the budget) above the request counts.
- **Android: dictation bubble.** A dark pill with light waveform and controls
  and a dark preview tooltip above it, so it reads on light and dark apps.
  Sizes, positions and behaviour are unchanged; red is used only for errors
  and the repair alert.

- **Android: History, Notes, the note editor and Insights in the new look.**
  Each has the design's top bar with back. History shows dictations as cards
  grouped by day, like Home: the text, the time and app, where it ran, and
  Copy and ⋮ (*Open details*, *Delete*). *Clear all* moved to the top bar.
  Notes are cards too, and *New note* is now the + button. Insights opens
  with the words / wpm / day-streak numbers and how your speed compares with
  typing. Top apps have bars. Everything else works as before, in light and
  dark.

### Fixed

- **Windows: the "max recording" countdown shows.** The warning before a
  dictation hits its length limit was sent but never drawn; the Flow bar now
  shows a countdown chip.

## [0.8.0] - 2026-10-29

### Added

- **Android: back up and restore all your data.** Settings → *Back up &
  restore* → *Export all data* saves one file (`flow-clone-backup-<date>.json`)
  wherever you pick: Notes and the Quick note, History, Dictionary and
  snippets, learned-word suggestions, Insights and all settings. *Restore
  from a backup* checks the whole file first, shows what it holds and, once
  you confirm, replaces the app's data with it, so a reinstall that wiped
  everything gets it all back. API keys and the server token are never in
  the file: enter them again after a restore (models are not included
  either). A backup from a newer app version is refused with a clear
  message. Format: `docs/backup-format.md` (meant for the Windows app too).

### Changed

- **Renamed to Murmur.** Every "Flow Clone" the apps show (Windows
  window titles, tray, Settings About row, installer and exe name; Android
  app name, notifications, accessibility notice, setup and battery help) and
  the release titles now say "Murmur". Data and settings are unaffected:
  the Windows data folder (`%APPDATA%\FlowClone`), the stored keys, the
  launch-at-login entry and the Android package (`dev.flowclone`) keep their
  old internal names, so Android updates in place. On Windows the installer
  is now `Murmur_<version>_…` and installs to a new "Murmur"
  folder: uninstall "Flow Clone" afterwards (settings carry over), and turn
  "Launch app at login" off and on once so it points at the new exe.
- Product text no longer names a specific VPN. App strings (Android main
  screen and Developer settings, Windows settings), server messages, the
  example config, the systemd unit and the docs now say "your LAN or a VPN".
  The address rules are unchanged: 100.64.0.0/10 and fd7a:115c:a1e0::/48
  still count as private when reached through a VPN interface.
- `tools/server/install.sh` without `--bind` now picks the server's first
  100.64.0.0/10 IPv4 from `ip -4 addr` (any mesh VPN) instead of asking one
  VPN's CLI; on such a machine it binds the same address as before.
- The packaged `flow-server.service` no longer orders itself after one VPN's
  daemon; a bind to a VPN address that is not up yet still retries every 3 s.

### Fixed

- AI cleanup with a model entered by id (not in the catalogue) now turns
  reasoning off when the model allows it. Before, the lookup lost the model's
  parameter list, so models that reason by default (e.g. Nemotron 3.5
  Lightning) spent the whole output budget reasoning and returned nothing,
  and every dictation fell back to the raw transcript.

## [0.7.1] - 2026-10-28

### Fixed

- **Windows release build.** The release's version check stopped on the
  Windows build server: it read CHANGELOG.md as Windows-1252 text and failed
  on characters like → and ✎, so 0.7.0 shipped without the Windows
  installer. The version tool now always reads, writes and prints UTF-8.

## [0.7.0] - 2026-10-28

### Added

- **Windows: Command Mode.** Select text, hold **Ctrl+Win+Alt** (change it
  in Settings → General → Shortcuts), say what to do ("make this more
  formal", "translate to Spanish", "make it a bulleted list") and let go:
  the selection is replaced by the rewritten text. With nothing selected
  it writes new text at the cursor ("write a short thank-you note"). Uses
  the AI cleanup model on this PC, or OpenRouter text cleanup if you turned
  that on (the selection only goes to OpenRouter with *Send text around the
  cursor* on). The pill turns orange while it works; Esc cancels. Without
  an AI, or if it doesn't answer in 25 s, you hear the error sound and the
  selected text stays as it was; your clipboard is always put back.
  History shows the instruction, the original text and the result.
- **Android: Command Mode.** Select text in any app and a **✎** button
  appears next to the bubble's mic: tap it, say what to do ("make it
  shorter", "make this more formal", "translate to Spanish"), and the
  selection is replaced by the rewrite; the text around it stays as it was.
  The instruction ends on a pause or ✓ (✕ cancels); the line above the
  bubble says *Command: …* while it listens. *Settings → Bubble → Command
  mode*: *When text is selected* (default), *Always* (also without a
  selection: say what to write at the cursor) or *Off*. Tap, hold and drag
  on the mic work as before. Uses the same AI and rules as Windows Command
  Mode (the on-device AI cleanup model, or OpenRouter text cleanup only with
  *Send text around the cursor* on). Password, PIN, number, phone and URL
  fields, banking apps and your excluded apps are refused before anything is
  read. Without an AI, if it doesn't answer in time, or if the selection
  changed meanwhile, you hear the error tone, the bubble says why and the
  text is left untouched (an answer that could not go in can still be
  copied). History shows the instruction, the original text and the result;
  commands don't count in Insights.
- **Windows: Scratchpad.** A plain-text window to dictate into, edit and
  copy out: tray → *Scratchpad…*, or a shortcut you set under *Settings →
  General → Shortcuts → Open Scratchpad* (none by default). Dictation types
  into it like any other app (style *Other*); its edits are not used to
  learn dictionary words and it is not listed under *Style per app*. The
  text is saved to `%APPDATA%\FlowClone\notes\scratchpad.txt` shortly after
  you stop typing, when the window closes and when you quit, and is there
  again next time. *Copy all*, *Clear* (with *Undo clear*) and a word count.
- **Windows: Notes.** Tray → *Notes…* lists your saved notes (the
  Scratchpad is the pinnable *Quick note* at the bottom, nothing lost):
  title (first line), last edited, word count; search by content; *New
  note*; *Pin* (pinned first); *Export…* `.txt` / `.md` (a copy in
  Downloads, never overwriting a file); *Delete* (click twice). A note opens
  in the Scratchpad editor (← *All notes* to go back) and saves itself the
  same way. Optional shortcut *Settings → General → Shortcuts → New note +
  dictate* (none by default) creates a note, opens it and starts hands-free
  dictation into it. Each note is a plain `.txt` in
  `%APPDATA%\FlowClone\notes\` (plus a small `index.json` for pins and
  times; `.txt` files copied in by hand show up too). An existing
  `scratchpad.txt` is moved there on first start.
- **Android: Scratchpad.** *Main screen → More → Scratchpad* (or long-press
  the app icon → *Scratchpad*) opens one big text field to dictate into,
  edit and copy out: tap it, tap the bubble and talk, like in any other app.
  It is the only screen of Flow Clone's own where the bubble appears. The
  text saves itself as you go (and when you leave the screen) and is there
  again after the app is closed or the phone restarts; it stays on the phone.
  *Copy all* (removed from the clipboard after a minute, like every copied
  transcript), *Share*, *Clear* (asks first) and a word count.
- **Android: Notes.** *Main screen → More → Notes* keeps as many dictated
  notes as you like, in the same editor as the Scratchpad (the bubble works
  in every note, and still nowhere else in Flow Clone). The list shows each
  note's first line and when it last changed, pinned notes first; search
  finds words anywhere in a note; *New note*, and per note *Pin*, *Share* and
  *Delete* (asks first). Long-press the app icon → *New note* opens a fresh
  note with the keyboard up (tap the bubble to dictate; it doesn't start
  recording by itself). The Scratchpad is now the *Quick note*: same text,
  pinned at the top of Notes, still on the main screen and the icon
  shortcut. Notes stay on the phone (no sync), saved as you go. An untouched
  new note isn't kept.
- **Windows: Insights tab.** *Settings → Insights* shows total words
  dictated, words in the last 7 days, average speaking speed (words per
  minute of recording), current and longest daily streak, an estimate of
  time saved versus typing (assumes 40 wpm, shown on the page), the number
  of dictations, your top apps by words, and a 7-day words-per-day chart.
  Everything is counted on the PC in `%APPDATA%\FlowClone\insights.json`
  (words, recording length and app per local day; no text) and never leaves
  it. The counts are kept apart from History, so deleting History or a
  short retention setting doesn't reset them; on first start they are
  filled in once from the History you already have. *Reset stats* (with a
  confirmation) clears them. The stats math lives in `flow-core` so Android
  can reuse it.
- **Android: Insights page.** *Main screen → More → Insights* shows the same
  stats as the Windows Insights tab: total words dictated, words in the last 7
  days, average speaking speed, current and longest daily streak (a streak
  isn't broken before today's first dictation), time saved versus typing
  (assumes 40 wpm, shown on the page), the number of dictations, your top
  apps by name, and a 7-day words-per-day chart. Days follow the phone's time
  zone. The counts live on the phone in their own file (words, recording
  length and app per day; no text), so clearing History or setting it to
  *Never* keeps them; the first time, the History you already have is counted
  in once. *Reset stats* (asks first) clears them. The math mirrors
  `flow-core`'s, checked against the same test vectors.
- **Android: learn dictionary words from your edits.** After a dictation is
  typed in, the app re-reads that same field (about once a second, for up
  to 45 s, or until your edit has stopped changing for 8 s). If you corrected
  a word, say "flo clone" → "Flow Clone", it shows up under *Dictionary →
  Suggestions* with *Add* (or *Add as fix*, which replaces "flo clone" from
  then on) and *Dismiss*; a dismissed word is never suggested again, and
  nothing is added without your tap. Watching stops when you move to another
  field or app, start a new dictation, or press Enter in the dictation.
  Password and other sensitive fields and banking apps are never re-read.
  *Settings → Privacy → Learn from my edits* (on by default, like Windows)
  turns it off; then the field is not read again after inserting.
- **Windows: custom cue sounds.** Put `start.wav`, `stop.wav`, `lock.wav`,
  `paste.wav` or `error.wav` in `%APPDATA%\FlowClone\sounds\` to replace
  that cue's built-in tone (read at the first cue, so restart after changing
  them). A file that isn't a RIFF/WAVE or is over 2 MB is ignored with a
  `[sounds]` log line; the Sounds setting still turns every cue off.
- **Windows: push-to-talk on Right Alt alone.** Shortcuts can name one side
  of a modifier: `Right Alt` / `Left Alt` (also `RAlt`, `AltGr`), `Left Ctrl`
  / `Right Ctrl`, `Left Shift` / `Right Shift`. Plain `Ctrl`, `Alt` and
  `Shift` still match either side, so existing shortcuts are unchanged. With
  push-to-talk = `Right Alt`, Left Alt and Alt+Tab don't start dictation,
  the release doesn't focus the menu bar, and on AltGr keyboard layouts the
  fake Left Ctrl Windows sends with Right Alt is ignored (it also no longer
  makes AltGr fire a Ctrl+Alt shortcut) and is never left stuck.
- **Debug log: why an AI cleanup answer was not used.** When AI cleanup's
  answer is rejected, dropped, times out or fails, the Android and Windows
  debug-log line now has `rejected_text` (the model's answer, if any) and
  `guard_detail` (the guard's reason: the unsupported sentence or literal
  mark kind, the dropped clause or word count, the timeout or the error).
  The Android log viewer shows them as "AI answer not used". Both follow the
  `text` rules: only with the debug log on, and `<redacted>` for password
  fields, banking and denylisted apps. flow-core's `CommitResult` and
  `RouteInfo` carry them as additive optional fields, set only next to
  `cloud_fallback`, so results without cloud cleanup are unchanged.
- **Debug: replay harness.** `tools/replay/run.sh --in DIR` re-runs the
  phone's saved dictation recordings on the PC through each speech model
  (Parakeet, whisper, OpenRouter cloud STT), cleanup model (fallback rules,
  local Qwen, OpenRouter models) and prompt version (v4c, v2) on the real
  pipeline, and prints a score table against the expected text and the
  phone's own results, plus the OpenRouter spend (capped, default $0.05).
  Recordings and results stay outside the repo. See `tools/replay/README.md`.
- **Android debug: one-command pull.** `tools/phone/pull-debug.sh` copies
  the phone's debug log, the kept dictation WAVs (only new ones,
  sha256-checked) and the two settings files with every token, key,
  secret, password and auth value removed into a temp directory on the PC,
  and prints how many lines, WAVs and bytes came over. Read-only on the
  phone; needs a debug build. See INSTALL.md, "Keep last dictation audio".
- **Android debug: a WAV file as the microphone.** `tools/phone/play-wav.sh
  hello.wav` pushes a 16 kHz mono WAV to a debug build and runs one normal
  dictation on it instead of the mic (route order, AI cleanup, insert guard,
  insertion into the focused field), in real time or with `--fast`, so a
  dictation can be tested on the phone without anyone speaking. The debug
  log line says `"source":"wav"` (`"mic"` otherwise). Protected fields are
  refused; only the platform tools' shell can trigger it, and release builds
  do not contain it. See INSTALL.md, "Feed a WAV file as the microphone".
- **flow-server debug capture (beta, off by default).** A new `[debug]`
  config section (`capture = true`, `max_files = 30`, `max_age_h = 72`)
  makes the server keep each session's received audio as a WAV plus one
  JSON line (transcript, cleaned text, timings, route) in its state
  directory, laid out like the phone's debug folder so server-route
  dictations can be replayed too. Mode 0600, pruned on every save and at
  start, never the token or any key, nothing uploaded. `check-config`
  validates it. See docs/server-setup.md §9.

### Changed

- **Windows: per-app style picker.** AI cleanup → Writing style → *Style
  per app* is now a table instead of `app = group` text lines: pick a group
  (Personal / Work / Email / Other) per app, remove rows, and add apps from
  the ones you recently dictated into without typing an exe name (or type
  one, a web host or a URL). The built-in exe → group mapping is listed
  read-only so you can see why an app is in a group. Only exe names are
  remembered (`recent_apps.json`, newest 12, nothing kept with history
  retention "Never"). Same `app_buckets` pref: existing entries load as rows
  unchanged.
- **Android: Style per app is an app list.** Settings → Writing style →
  Style per app no longer asks for typed `package = group` lines. Each
  override is a row with the app's icon and name, a group dropdown
  (Personal / Work / Email / Other) and a remove button; "Add app" opens a
  searchable list of the apps on the phone that have a launcher icon, with
  the ones you dictated into recently first, and then asks for the group
  (the app's built-in one preselected). Changes apply at once, no Save.
  Overrides typed before load as rows (same stored format); an app that is
  no longer installed shows its package name and can still be removed. The
  app now declares a launcher-intent `<queries>` entry to see that list (not
  `QUERY_ALL_PACKAGES`), so an override for an app without a launcher icon
  also shows as its package name.
- **Android: more debug audio kept.** Developer settings → "Keep last
  dictation audio" now keeps the last 30 dictations (was 10), each for
  72 hours (was 24), so a replay session's early recordings are not pushed
  out by later dictations. Protected targets, cancelled dictations and
  *Clear audio* are unchanged.

## [0.6.0] - 2026-10-27

### Added

- **AI cleanup prompt v4c.** flow-core has a second cleanup prompt, v4c,
  for AI cleanup, which formats the raw transcript in one pass. In chat apps it keeps capitals and words like
  "Okay," and only relaxes punctuation, and it puts a blank line before a
  list. On Llama-3.3-70B through OpenRouter it passes 90 % of the
  formatting suite (v4b: 76 %). The cloud path uses it (D30); the
  on-device model keeps prompt v2.
- **Android: Shrink to a dot.** Settings → Bubble has a "Shrink to a dot"
  switch (default on) under "Shrink bubble" (the old switch, renamed). When
  on, the bubble shrinks to a small 16 dp dot after 5 s idle instead of the
  smaller mic bubble; it scales with Bubble size and is as easy to tap and
  drag as before. The switch is greyed out while "Shrink bubble" is off.
- **Android: Bubble size.** Settings → Bubble has a "Bubble size" slider
  from 75 % to 150 % (steps of 5 %, default 100 %). Every bubble look
  scales with it, including its buttons, waveform and the space it keeps
  from the screen edges, and the bubble resizes as you move the slider. It
  stays where you left it, and a large bubble never ends up off-screen.

### Removed

- **Android: six toasts that repeated what the app already shows.** No
  more toast when you snooze the bubble (the "bubble hidden" notification
  stays), when a shake brings it back (you still feel the buzz), when you
  copy from the bubble's ⧉ button, when you switched fields while
  dictating (the bubble's ✓ / ⧉ / dismiss buttons stay), when the cloud
  failed and another engine took over (the live preview's route label
  shows it), or when the microphone stopped (what was heard is still
  transcribed). Error toasts and copy toasts from History and the
  notification are unchanged.

### Fixed

- **Auto-format without AI: four common dictation shapes.** "First thing
  …, second thing …, third thing …" makes a list without a leftover
  "Thing" on each item; "he told me and I quote … unquote" becomes `He
  told me, "…,"` without the stray "and I"; amounts keep their space
  ("about $250", not "about$250"); and "a hundred and seventy six" is
  `176`, not "a hundred and 76".
- **AI cleanup no longer turns a literal "in parentheses" or "quote" into
  marks.** When the words are used as words ("The formula is in parentheses
  on the board", "Can you send me a quote"), an AI result that adds `( )`,
  `[ ]` or quotation marks is rejected and the fallback rules' text is used.
  Spoken commands (paired, or between pauses) still convert.

## [0.5.0] - 2026-10-24

### Changed

- **AI cleanup is the main path** (D30). With cloud text cleanup on, the
  raw transcript goes straight to Llama-3.3-70B on OpenRouter with prompt
  v4c, which does all the formatting and light edits in one pass; a
  loosened guard checks it and a blank line is always put before a list.
  If the cloud is off, slow (2.5 s), fails or its answer is rejected, the
  on-device pipeline runs as before; with no local model, the fixed
  rules. The debug log and the route label show which one was used and
  why the cloud was not. Cloud off: unchanged.
- **OpenRouter is now the only cloud service** (D28), for cloud
  speech-to-text and for the new cloud text cleanup. ElevenLabs, Deepgram,
  AssemblyAI, direct OpenAI/Groq and custom server addresses are removed
  from the apps (not just hidden): the cloud builds contain no other
  provider address and the build check fails if one appears. The OpenRouter
  address is fixed, your key is only ever sent there, and redirects are
  never followed.
- **What happens to your existing cloud settings:** on the first start after
  the update (Android and Windows), the old provider list is converted once.
  An OpenRouter entry keeps its key, model and consent. Every other provider
  and **its stored API key is deleted** from the phone's Keystore / Windows
  Credential Manager. If one of those other providers was your active cloud
  speech-to-text, cloud speech-to-text is **switched off** (not silently
  moved to OpenRouter). A model with no zero-retention provider is replaced
  by the default. A notice says what changed until you dismiss it. Nothing
  changes if you never used cloud speech-to-text.
- One **OpenRouter** page replaces *Developer → Cloud providers*: Android
  *Settings → Dictation → Cloud (OpenRouter)* (also in Developer settings),
  Windows a new *OpenRouter* settings tab. It holds the API key (never shown
  again after saving; *Check key* shows the credit left and this month's
  usage), privacy switches (zero-retention providers only and no data
  collection, both on; turning one off asks first), speech-to-text and text
  cleanup as two separate switches with their own consent, and usage split
  speech / cleanup under one monthly budget.
- Default cloud speech-to-text model: `openai/whisper-large-v3-turbo`
  (zero-retention providers; about $0.01-0.04 per hour of audio).

### Added

- **Cloud text cleanup (opt-in, off by default):** your dictation can be
  tidied by an OpenRouter model (default `meta-llama/llama-3.3-70b-instruct`)
  instead of, or before, the on-device AI. Its own consent dialog lists what
  is sent: by default only the dictated words, the kind of app, your writing
  style and your dictionary; text around the cursor, on-screen words and the
  app name each have their own switch, off by default. Choose "OpenRouter
  first, device AI as backup" or "device AI first". After 2.5 s the
  formatted text is pasted without waiting (and the request is cancelled so
  it stops billing). It is never used on your own server route, is checked
  against your budget before each call, and works with the local AI off.
- A model picker with every OpenRouter model that can do the job: dedicated
  transcription models, audio-input chat models (marked "may paraphrase";
  answers instead of a transcript are rejected) and text models for cleanup.
  Search, filters (zero-retention only, fast providers, free), price per hour
  of audio or per dictation, and any model id typed by hand. The list is
  only downloaded when the page opens or a cloud use is on, cached 24 h, and
  a built-in list works offline.
- Exact cost per dictation from OpenRouter, shown in usage and in the debug
  log (`llm_engine`, `llm_model`, `llm_cost_usd`, `llm_ttft_ms`,
  `llm_generation_id`, `stt_model`, `stt_cost_usd`).
- Clear error when a chosen model has no zero-retention provider.

### Fixed

- flow-server's result log line printed `speech_ms=Some(7200)
  peak_dbfs=Some(-2)`; it now prints plain numbers and leaves out unknown
  values.

## [0.4.0] - 2026-10-24

### Added

- Android: a dictation that could not go into the field (you switched
  fields while it was transcribing, the field is protected, or typing it
  failed) is never lost any more. The bubble now offers ✓ insert here,
  ⧉ copy and ✕ dismiss, and a "Dictation not inserted" notification stays
  until you tap it to copy the text (it never shows the text itself). The
  text was already saved in History; before this, dismissing the bubble or
  starting the next dictation left History as the only copy. The
  notification copies the same text as History (a list keeps its line
  breaks).
- Android Developer settings: the Routing row and "Route in use" spell out
  the order, e.g. "Phone first → Server" or "Server only".
- Debug log (Android): `route_order` (the engines tried, in order),
  `speech_ms` (speech the engine's VAD heard) and `peak_dbfs` (peak level),
  so an empty "blank_asr" result can be diagnosed from the log alone.
- Android History: a dictation that was not inserted says why on its detail
  page ("You switched apps", "Protected field", "Couldn't paste") and has
  *Insert with the bubble*: go back to the app, tap the field and press ✓ on
  the bubble. Each row also names where it was transcribed ("Server · AI
  cleaned"). Shown for dictations saved from this version on.
- flow-core: `timings.speech_ms` and `timings.peak_dbfs` in every commit
  result (additive). flow-server logs them, plus `start_to_commit_ms`, on
  each result line.

### Changed

- Android: every screen now has the Settings look (grouped cards, rows that
  show their current value, TalkBack-friendly rows, 48 dp targets, light /
  dark with the system).
  - Main screen: a *Setup* card lists the five permissions, each with its
    state ("Granted") or the action that fixes it ("Grant"). While one that
    dictation needs is missing, a banner at the top names it and *Setup*
    moves above *Status*. The phone-specific "Keep it running" steps fold
    open and closed.
  - Dictionary & snippets: separate *Dictionary* and *Snippets* lists, *Add*
    in the top bar, search once a list reaches 8 entries, an edit page whose
    *Save* turns on only when something changed and is valid (errors appear
    under the field, not as toasts), a prompt before discarding edits, and
    a confirmation before deleting.
  - History: dictations grouped by day (Today, Yesterday, …), one line each
    with the time, app and result. A detail page has the full text, the raw
    transcript and the timings. A dictation that was not inserted says "Not
    inserted — tap to copy" and copies when tapped.
  - Model import (speech, Parakeet, AI cleanup): a status card shows the
    active model, its size and the engine. Recommended models list size,
    speed and quality, and tapping one copies its download link. Deleting
    an imported model now asks first.
  - Cloud provider page: the same layout. The API key field is still never
    exposed to accessibility services.

## [0.3.0] - 2026-10-24

### Added

- Spoken formatting commands work reliably (D27): say "quote … end quote",
  "open paren … close paren", "open bracket … close bracket" or "dash" and
  you get `"…"`, `(…)`, `[…]` and `—`, with or without the AI model. A
  command said on its own ("in parentheses the USB-C one") is converted only
  where the pauses make it an aside, and literal uses ("a quote from the
  CEO") stay words. In our 88-case test set, correctly formatted dictations
  go from 44 % to 92 %, and none of the 16 must-not-change cases regress.
- Writing style per app bucket (D27 layer 1), both apps: Personal messages /
  Work messages / Email / Other, each Formal, Casual or Very casual with an
  example line (Windows also offers Excited). Chats now default to **casual**
  (no stiff final period), email and everything else stay formal. Android
  sends the styles at all for the first time (Settings → Dictation → *Writing
  style*, applies at once; hub reads "Chats casual · Email formal"); Windows
  moves an untouched all-formal set to the new defaults once.
- *Style per app*: put an app into another bucket than the built-in list
  (Android `package = work`, Windows `exe-or-host = work`).
- Debug log fields `style` (style sent for the target) and `llm`
  (`formatted`, the core `fallback_reason`, or null), both platforms
  (additive to the D21 schema).

### Changed

- The formatting rules run without the AI model (D27): with "Clean up with
  local AI" off, Android now gets spoken punctuation, quotes / parentheses /
  dashes, fillers, numbers, lists and the style; the texts say so.
- Windows: LLM budget default 1500 → 3000 ms (a stored 1500 moves once);
  cleanup level "None — exactly what you said" is now **No AI** (formatting
  rules only), plus a separate **Verbatim** (= Auto-format off); a stored None
  opens as Verbatim, the old "Raw mode" box (it only ever skipped the LLM)
  becomes No AI and is removed (`prefs_rev` 3).
- "AI not needed (already clean)" (`llm_skipped_clean`) shows as a normal
  result in the Developer *Active engine* row and Android history, not as a
  failure; other fallbacks read "AI too slow / result not used, formatted text
  used".
- The AI cleanup (prompt v2) keeps formatting you already dictated, makes
  lists only when you actually enumerate, and is skipped when the text is
  already clean, so most short dictations commit with no AI wait (48 of 88
  test cases; commit p50 0 ms, p90 2.1 s with the 1.5B model). Its output
  is rejected when it invents a number you did not say.
- flow-server and the apps take ~15 s longer to load the AI model (its
  instructions are prepared at load so the first dictation is not slower).
- AI cleanup notes mention the slightly longer model load (prompt v2
  instructions are prepared at load).

## [0.2.1] - 2026-10-24

### Fixed

- Windows installers are attached to the release again: the v0.2.0 tag
  build stopped at the clean-tree check (the Windows checkout turned the UI
  files into CRLF, so the front-end build showed `ui/dist` as modified) and
  its release build lost the sherpa-onnx / onnxruntime DLLs after a warm CI
  cache. The UI files are now LF on every checkout, the DLLs are copied from
  the prebuilt package, and the clean-tree check runs on every push. The
  v0.2.0 release has the Android APKs only; 0.2.1 is the same app code with
  both platforms' artifacts.
- `tools/release.sh` dry run prints `a/FILE` instead of `a/a/FILE`.

## [0.2.0] - 2026-10-24

### Added

- Versioning (D26): one product version in the top-level `VERSION` file,
  derived by every crate, the Tauri installer and the Android
  versionName/versionCode (`MAJOR*10000 + MINOR*100 + PATCH`); git commit +
  dirty flag shown on the Android main screen and Developer → Build, the
  Windows About row and Developer build line, flow-server's `ready` log line
  and `hello_ok.server`, and as `app_version` / `build` on every D21 debug-log
  line. `tools/check-version.sh` (CI + `tools/check-build-matrix.sh`),
  `tools/release.sh` (local commit + annotated `vX.Y.Z` tag), tag-triggered CI
  builds with versioned artifacts and a GitHub release.
- Shared Rust core `flow-core` (D2): the v2 session API (start / push /
  late context / partials / commit / cancel), whisper.cpp ASR (D3/D4),
  Parakeet-TDT via sherpa-onnx in the same binary (D12), energy+ZCR VAD and the
  silence-hallucination guard (D16), the whisper encoder window fitted to the
  clip (D20), deterministic post-processing (checked against 108 Windows + 58
  Android test vectors), deterministic spoken cleanup (D15), opt-in local LLM
  cleanup through the `flow-llm` llama.cpp plugin with the support/coverage
  guard and the short few-shot prompt (D5, D10, D11, D13, D14), C ABI and JNI
  bindings (`flow-ffi`), `flow-cli` dev harness.
- Hybrid local/server dictation (D17): `flow-router` (one session API over local,
  server and cloud routes, buffered replay, circuit breaker), `flow-remote`
  WebSocket client, self-hosted `flow-server` (LAN/Tailscale only, bearer
  token, stores no audio or text, systemd unit, `tools/server/install.sh`),
  wire protocol v1 (`flow-protocol`), equivalence / toggle-matrix / build-matrix
  contract tests.
- Opt-in third-party cloud STT (D18): `flow-cloud` with OpenAI-compatible,
  OpenRouter, ElevenLabs, Deepgram and AssemblyAI adapters, per-provider
  consent, keys in OS secure storage, never in client-only builds.
- Hands-free endpointing (D19) and pause-segmented incremental decoding for
  long dictations (D22), with sentence case and a closing period at segment
  joins (D25).
- Windows app (Tauri 2, D1): overlay pill, tray, push-to-talk / tap-lock
  hotkeys, paste with clipboard restore, history, dictionary, learn from
  edits, settings and Developer tab, client-only and hybrid MSI/NSIS
  installers built in CI.
- Android app (Kotlin, D1/D6): accessibility-service dictation, `local` /
  `hybrid` / `remote` flavours with per-flavour network and native-library
  gates (D7, D17), on-device whisper / Parakeet, Developer settings hub,
  model import, debug APKs built in CI.
- Opt-in local transcript debug log on both platforms (D21).
- `tools/server/install.sh --llm` / `--llm-model FILE`: builds flow-server
  with the `llm` feature, installs the `libflow_llm.so` plugin and (for a new
  config) writes `llm_path` / `llm_lib`; an existing config with `llm_path`
  turns `--llm` on by itself (before, re-running the installer on such a box
  installed a server that refused to start).
- Server-side LLM cleanup cost measured (`docs/findings/2026-10-23-server-llm-cleanup-cost.md`;
  `hybrid_latency --remote-only / --reps / --jsonl`): Qwen2.5-1.5B on the
  home box adds about +3.1 s median release→text and 1.8 GB RSS. The user
  keeps LLM cleanup on, on the server and the phone (2026-10-24).

### Changed

- Android main Settings is now a hub with focused sub-pages, in the Developer
  settings look: status card, Dictation (Language, Speech engine, AI cleanup,
  Timing & limits), Bubble & apps, Privacy, Advanced, About (version + build,
  7-tap Developer unlock). Each row shows its current value; switches and
  choices apply at once, typed fields save from the top bar with a discard
  prompt. The main screen's Language / AI cleanup lines open their pages.
  Same prefs keys.
- ASR model defaults refreshed from the benchmarks (D4, D23): Parakeet-unified
  English on the server, greedy decoding without hotwords, long clips decoded
  in ≤ 20 s pieces.

### Fixed

- Never fail a dictation while the server is unreachable and on-device is
  allowed (D24): on-demand phone-model load with buffered replay, longer
  adaptive connect timeout, connection pre-warm.
- All P1/P2 findings of the 2026-10-22 review (`docs/reviews/2026-10-22-integration.md`).

[Unreleased]: https://github.com/bashycodes/murmur/compare/v2.6.3...HEAD
[2.6.3]: https://github.com/bashycodes/murmur/compare/v2.6.2...v2.6.3
[2.6.2]: https://github.com/bashycodes/murmur/compare/v2.6.1...v2.6.2
[2.6.1]: https://github.com/bashycodes/murmur/compare/v2.6.0...v2.6.1
[2.6.0]: https://github.com/bashycodes/murmur/compare/v2.5.1...v2.6.0
[2.5.1]: https://github.com/bashycodes/murmur/compare/v2.5.0...v2.5.1
[2.5.0]: https://github.com/bashycodes/murmur/compare/v2.4.0...v2.5.0
[2.4.0]: https://github.com/bashycodes/murmur/compare/v2.3.1...v2.4.0
[2.3.1]: https://github.com/bashycodes/murmur/compare/v2.3.0...v2.3.1
[2.3.0]: https://github.com/bashycodes/murmur/compare/v2.2.1...v2.3.0
[2.2.1]: https://github.com/bashycodes/murmur/compare/v2.2.0...v2.2.1
[2.2.0]: https://github.com/bashycodes/murmur/compare/v2.1.1...v2.2.0
[2.1.1]: https://github.com/bashycodes/murmur/compare/v2.1.0...v2.1.1
[2.1.0]: https://github.com/bashycodes/murmur/compare/v2.0.6...v2.1.0
[2.0.6]: https://github.com/bashycodes/murmur/compare/v2.0.5...v2.0.6
[2.0.5]: https://github.com/bashycodes/murmur/compare/v2.0.4...v2.0.5
[2.0.4]: https://github.com/bashycodes/murmur/compare/v2.0.3...v2.0.4
[2.0.3]: https://github.com/bashycodes/murmur/compare/v2.0.2...v2.0.3
[2.0.2]: https://github.com/bashycodes/murmur/compare/v2.0.1...v2.0.2
[2.0.1]: https://github.com/bashycodes/murmur/compare/v2.0.0...v2.0.1
[2.0.0]: https://github.com/bashycodes/murmur/compare/v1.16.9...v2.0.0
[1.16.9]: https://github.com/bashycodes/murmur/compare/v1.16.8...v1.16.9
[1.16.8]: https://github.com/bashycodes/murmur/compare/v1.16.7...v1.16.8
[1.16.7]: https://github.com/bashycodes/murmur/compare/v1.16.6...v1.16.7
[1.16.6]: https://github.com/bashycodes/murmur/compare/v1.16.5...v1.16.6
[1.16.5]: https://github.com/bashycodes/murmur/compare/v1.16.4...v1.16.5
[1.16.4]: https://github.com/bashycodes/murmur/compare/v1.16.3...v1.16.4
[1.16.3]: https://github.com/bashycodes/murmur/compare/v1.16.2...v1.16.3
[1.16.2]: https://github.com/bashycodes/murmur/compare/v1.16.1...v1.16.2
[1.16.1]: https://github.com/bashycodes/murmur/compare/v1.16.0...v1.16.1
[1.16.0]: https://github.com/bashycodes/murmur/compare/v1.15.8...v1.16.0
[1.15.8]: https://github.com/bashycodes/murmur/compare/v1.15.7...v1.15.8
[1.15.7]: https://github.com/bashycodes/murmur/compare/v1.15.6...v1.15.7
[1.15.6]: https://github.com/bashycodes/murmur/compare/v1.15.5...v1.15.6
[1.15.5]: https://github.com/bashycodes/murmur/compare/v1.15.4...v1.15.5
[1.15.4]: https://github.com/bashycodes/murmur/compare/v1.15.3...v1.15.4
[1.15.3]: https://github.com/bashycodes/murmur/compare/v1.15.2...v1.15.3
[1.15.2]: https://github.com/bashycodes/murmur/compare/v1.15.1...v1.15.2
[1.15.1]: https://github.com/bashycodes/murmur/compare/v1.15.0...v1.15.1
[1.15.0]: https://github.com/bashycodes/murmur/compare/v1.14.0...v1.15.0
[1.14.0]: https://github.com/bashycodes/murmur/compare/v1.13.0...v1.14.0
[1.13.0]: https://github.com/bashycodes/murmur/compare/v1.12.0...v1.13.0
[1.12.0]: https://github.com/bashycodes/murmur/compare/v1.11.4...v1.12.0
[1.11.4]: https://github.com/bashycodes/murmur/compare/v1.11.3...v1.11.4
[1.11.3]: https://github.com/bashycodes/murmur/compare/v1.11.2...v1.11.3
[1.11.2]: https://github.com/bashycodes/murmur/compare/v1.11.1...v1.11.2
[1.11.1]: https://github.com/bashycodes/murmur/compare/v1.11.0...v1.11.1
[1.11.0]: https://github.com/bashycodes/murmur/compare/v1.10.1...v1.11.0
[1.10.1]: https://github.com/bashycodes/murmur/compare/v1.10.0...v1.10.1
[1.10.0]: https://github.com/bashycodes/murmur/compare/v1.9.0...v1.10.0
[1.9.0]: https://github.com/bashycodes/murmur/compare/v1.8.1...v1.9.0
[1.8.1]: https://github.com/bashycodes/murmur/compare/v1.8.0...v1.8.1
[1.8.0]: https://github.com/bashycodes/murmur/compare/v1.7.1...v1.8.0
[1.7.1]: https://github.com/bashycodes/murmur/compare/v1.7.0...v1.7.1
[1.7.0]: https://github.com/bashycodes/murmur/compare/v1.6.1...v1.7.0
[1.6.1]: https://github.com/bashycodes/murmur/compare/v1.6.0...v1.6.1
[1.6.0]: https://github.com/bashycodes/murmur/compare/v1.5.0...v1.6.0
[1.5.0]: https://github.com/bashycodes/murmur/compare/v1.4.0...v1.5.0
[1.4.0]: https://github.com/bashycodes/murmur/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/bashycodes/murmur/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/bashycodes/murmur/compare/v1.1.2...v1.2.0
[1.1.2]: https://github.com/bashycodes/murmur/compare/v1.1.1...v1.1.2
[1.1.1]: https://github.com/bashycodes/murmur/compare/v1.1.0...v1.1.1
[1.1.0]: https://github.com/bashycodes/murmur/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/bashycodes/murmur/compare/v0.12.0...v1.0.0
[0.12.0]: https://github.com/bashycodes/murmur/compare/v0.11.1...v0.12.0
[0.11.1]: https://github.com/bashycodes/murmur/compare/v0.11.0...v0.11.1
[0.11.0]: https://github.com/bashycodes/murmur/compare/v0.9.2...v0.11.0
[0.9.2]: https://github.com/bashycodes/murmur/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/bashycodes/murmur/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/bashycodes/murmur/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/bashycodes/murmur/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/bashycodes/murmur/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/bashycodes/murmur/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/bashycodes/murmur/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/bashycodes/murmur/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/bashycodes/murmur/compare/v0.3.0...v0.4.0
