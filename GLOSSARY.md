# Murmur

A dictation app: the user speaks, and polished text is inserted where they are typing.

## Language

**Transcript**:
The words the speech model heard, before any cleanup.
_Avoid_: raw text, ASR output

**Live transcription**:
Transcribing a dictation while the user still speaks: each phrase is turned into text at a pause of 0.8 s or more, so stopping leaves only the last phrase to transcribe (D22, `segment_pause_ms`). Always on, with no setting, since D114. The speech model on the device and the Murmur server do it; the cloud route does not (it gets the audio once, after the user stops). Not the live preview, which only shows words next to the bar or bubble.
_Avoid_: decode while speaking, transcribe while I speak (old setting names), streaming (that is an engine kind)

**AI cleanup**:
The language-model step that turns a transcript into finished text: punctuation, sentence and paragraph breaks, spoken commands such as "quote unquote" or "in parentheses", quotation marks, hyphens, numbers, self-corrections, lists, tone and light edits (dropping fillers, short trims, unit abbreviations), all in one pass.
_Avoid_: post-processing, formatting rules, LLM cleanup, spoken commands (as a separate stage)

**Style group**:
A set of apps that share one writing style for AI cleanup: Personal, Work, Email, Code or Other. The user can move any app to another group on the **Style** page.
_Avoid_: bucket, app category (in the UI)

**Code style**:
The writing style of the Code style group: terminals, code editors and AI chats. It starts with a capital, drops only the final full stop, writes numbers as digits ("5.4") and technical names in their official spelling ("PyMongo"). Spoken symbols ("dash m", "slash", "pipe") become characters when the words read as a command or a path, as AI cleanup judges from context.
_Avoid_: terminal mode, developer style, raw mode

**Local API**:
The Windows app's OpenAI-compatible endpoint on 127.0.0.1 that lets other apps on the PC transcribe a WAV through Murmur, with the user's own engine and cleanup (D201, Settings › Apps). Each app uses an app key (`mm_app_…`) made by hand.
_Avoid_: server (that is the Murmur server), plugin, integration

**Plugin**:
A saved "hold these keys, speak, let go" shortcut that sends the cleaned-up dictation where the user chose: pasted where they are, to a webhook, or both at once (Windows, D124). Stored as a small graph of steps so a node editor can open it later. On Windows it can instead start by itself **when a meeting ends**, on its first summary that works, once per meeting (D217). A webhook output may post a custom JSON body template, it may send a key in one header the user names (kept on the device, not in the plugin; D256), and a plugin may ask before sending (the phone shows what it would send, with Send and Cancel; D210). It replaced the single webhook setting of D105. Called a voice action until D132; code and the `voice_actions` prefs key keep that name.
_Avoid_: voice action (in the UI), webhook shortcut, send to webhook (as a setting), recipe

**Show in a card**:
A plugin output that shows its result in a card with Copy instead of typing or sending it (Android: above the bubble; Windows: in Command Mode's answer bubble, D139). Code keeps `popup` (D198).
_Avoid_: pop-up, show in the bubble (as the output's name)

**Notes**:
Saved text notes in the app, one of them the **Quick note** that can't be deleted and that the Notes shortcut opens. Code, files and the `scratchpad` shortcut key keep the old name (D198).
_Avoid_: Scratchpad

**Style**:
The page (on Android in Settings, D257) that sets each **Style group**'s writing style. Settings rows and labels say "Style" (D198).
_Avoid_: Writing style (as a label)

**Plugin icon**:
The symbol a **Plugin** shows wherever it is listed, picked in its editor from the apps' shared list of Material Symbols and saved as the symbol's name in its `icon` (D191). None, or a name this build's list doesn't have, shows its output's icon.
_Avoid_: emoji, logo, avatar

**Selected-text plugin**:
Not a kind of plugin any more (D190): every **Plugin** the user starts runs on the text they have selected (the Carousel or selection menu on Android; its shortcut tapped, or held over a selection, on Windows), no speaking, and a Paste here output replaces the selection; with nothing selected it runs on what they say. Only one that starts when a meeting ends (D217) gets the meeting instead. The phrase now means a plugin run that way, and the templates made for it (D187, D189). D187's "Runs on" choice is gone; an older file's `runs_on` is kept and ignored. Windows' transforms (D32) became plugins (D189); code and History's `transform` column keep that name. Command Mode stays the way to give a one-off spoken instruction.
_Avoid_: transform (in the UI; the retired Windows feature of D32), text plugin, "Runs on"

**Contact field**:
An AI field of a **Plugin** marked to be looked up in the phone's contacts (Android, D211): the AI reads a person's name, the phone finds the contact and the send also gets `<field>.phone` (digits with the country code, no `+`) and `<field>.name`. Two matches or none ask on the bubble; the PC treats it as a plain field.
_Avoid_: recipient, contact lookup (in the UI)

**Auto**:
The built-in mode that picks the **Plugin** after the dictation: one AI call reads what was said against each plugin's name, "Use when…" line and AI fields, then runs the plugin that fits with the fields it read; when none fits, the text is typed as a normal dictation (D170). Windows: the Auto plugin shortcut; Android: a **Carousel** item.
_Avoid_: router, assistant, agent (in the UI)

**Digital assistant**:
Android's system choice of assistant app (Default apps › Digital assistant app, role `ROLE_ASSISTANT`). With Murmur chosen, the side key's long press starts **Auto**, or a normal dictation when Auto can't pick; Murmur shows no assistant screen (D172); on the lock screen it runs without the unlock (D176). Not a mode of its own: Auto is still the thing that picks.
_Avoid_: voice assistant, Murmur assistant (for Auto)

**Keyboard language**:
The language setting (Android `keyboard`, Windows "Keyboard language" on; the default from D37 until Automatic replaced it, D113) that makes a dictation use the language of the keyboard active when the recording stops (D58): a keyboard switched mid-recording changes the language, and the whole recording is transcribed again in it. The start keyboard only opens the live session (D37).
_Avoid_: input language, IME language, start language (as the result's language)

**Murmur server**:
The self-hosted murmur-server: speech to text, AI cleanup and voices on the user's own machine, reached with a key. In sentences "the Murmur server".
_Avoid_: your server, home server, server (alone, in UI copy)

**Organization setup**:
The one file on a **Murmur server** that offers default settings to the apps signed in to it: engines, AI server models, cleanup level, languages, summary prompt, speech model source (D214), OpenRouter cleanup model and the Android app's own settings (D251). It is for setting up an app without typing them in: an app applies it once, or again on "Reset to organization defaults" (D222, D225). Nothing in it is enforced, and it never carries keys, addresses or consent.
_Avoid_: policy, managed settings, profile

**Plugin catalogue**:
The one plugins file on a **Murmur server** that its admin offers to the apps signed in to it (D224). A list to pick from: nobody gets a **Plugin** by itself, one that is added arrives off, and a later change there is offered as an update. The UI says "From your Murmur server".
_Avoid_: plugin store, marketplace, managed plugins

**App update**:
A newer Murmur release that the admin put in a folder on a **Murmur server**, offered to the apps signed in to it (D232, D233). The app takes it only with a signature by Murmur's release key, and installs it on a click, never by itself; on Android the phone asks as well.
_Avoid_: auto-update, upgrade

**OpenRouter**:
The online engine reached with the user's OpenRouter key. Its page and every label name it "OpenRouter" (D198); prose may still say "the cloud".
_Avoid_: Cloud (as a page or label), AI provider, online service

**Cloud**:
The two engines that send text or audio off the user's own machines: OpenRouter and the **AI server**. They are separate engines: each function picks either, and both can be set up at once (D200; "one Cloud provider at a time", D78, is retired). Consent refusals name the destination (provider and host, e.g. "AI server (10.0.0.5)") because consent is bound to it (D52, D78). On Windows the AI server asks no consent: typing its address is the consent (D121); a Murmur server may recommend that address (`hello_ok.ai_server`). Other messages say "the cloud".
_Avoid_: OpenRouter (as the umbrella term), online service

**AI server**:
The cloud engine that is any other OpenAI-compatible endpoint the user runs (typically a LiteLLM proxy; vLLM or Ollama work too). Labels say "AI server (OpenAI-compatible)" where it sits next to the Murmur server (Windows' Functions and Engines pages), "AI server" elsewhere, "the AI server" in sentences (D198). In code and settings it is still `custom` or `own_ai` (`cloud.custom_cleanup`, key id `custom`; its speech model is `cloud.custom_cleanup.stt_model`; D52, D78, D85). `cloud.cleanup_provider = "custom"` now only says AI cleanup's cloud engine where no function choice exists (D200).
_Avoid_: your own AI server, custom server (in UI copy), local server (that is the Murmur server), your server (that is the Murmur server)

**Carousel**:
The half circle of modes that opens round the Android bubble while it is held (D154): Command Mode, Translate, Read aloud, Copy last and the plugins that are on. *Settings → Bubble → Hold the bubble* chooses which of them it shows and in what order (D168, D261). An item still shows only where it works: Read aloud with selected text, Command Mode and Translate in a text field. The code calls it the mode wheel (`ModeWheel`, `WheelItem`). The UI shows neither name: it says "Hold the bubble".
_Avoid_: Carousel, mode wheel, weapon picker, radial menu (in the UI)

**Hide for 15 minutes**:
Taking the resting Android bubble off the screen for 15 minutes, in every app: dragged to the small "zZ" circle. A shake or "Show now" in the notification brings it back (D261, D267). The code says snooze.
_Avoid_: snooze (in the UI)

**Command Mode**:
Speaking an instruction about the selected text instead of dictating ("make this more formal", "translate to Spanish"): the AI rewrites the selection, or writes new text at the cursor when nothing is selected. A question about the selection is answered in a card, and a request to read it aloud starts **Read aloud**; neither changes the text (D86). Android starts it from the bubble's **Carousel** (hold the bubble in a text field, slide to ✎; D154, D168), Windows with Ctrl+Win+Alt.
_Avoid_: edit mode, AI command, transform (a saved instruction is a **Selected-text plugin**)

**Read aloud**:
Command Mode's third outcome: asked to read, speak or say the selection aloud, the AI replies `[SPEAK]` and the selection's language, and the app speaks the selected text itself (never the AI's reply) with a voice installed on the device or one of the Murmur server's voices. Nothing is written; starting any dictation or command stops it first. On Android it is also a **Carousel** item while text is selected (D160) and the first row when Murmur is picked in a text selection menu (D163).
_Avoid_: TTS, narrate, text to speech (the engine, not the feature)

**Engine**:
A place a function runs: this device (phone or PC), the **Murmur server**, the **AI server** (OpenAI-compatible, e.g. LiteLLM) or **OpenRouter**. Each function has exactly one; there is no fallback list (D167). On Android the UI says "Runs on" and shows the engines as places (**Place**).
_Avoid_: route (the old speech list's entries), provider, Cloud provider (retired, D200), backend

**Function**:
Something the app does that needs an engine: speech to text, Hebrew speech (Android), meetings (Windows), AI cleanup, commands and plugins, translate, read aloud, summaries (Windows), calls (Android, on the device only). Its own options (model, voice, target language) stay with it (D167). Windows picks each one's engine on Settings → **Functions** (D177); Android on the page of the job itself: Speech to text, AI cleanup or Read aloud (D260).
_Avoid_: feature (too broad), task (`CleanTask` is a prompt kind)

**Place**:
An **Engine** as Android's pages show it: a row under "Runs on", with a page of its own for its address, key and models. One that isn't set up is set up by tapping it; **Connect** asks it and saves what worked (D260).
_Avoid_: engine (in Android's UI), provider

**Finish setup**:
The button on Android's Home while dictation can't start: it opens the setup pages of what is still missing, and nothing else (D264).
_Avoid_: Permissions page (it is gone)

**Fallback rules**:
The fixed text rules used only when AI cleanup cannot run or its answer is rejected.
_Avoid_: deterministic layer, spoken cleanup

**Route order**:
The ordered list of speech routes (own server, this device, cloud) a dictation tries; when one fails, the next takes over. A meeting's chunks follow the meeting order.
_Avoid_: fallback chain, prefer (the old two-route setting)

**Meeting order**:
On Windows, the route order meeting transcription uses (Settings › Speech to text › Meetings), with its own on/off switches; the same as the dictation route order until the user changes it.
_Avoid_: meeting routes, meeting fallback chain

**Meeting**:
A recording of any length (a meeting, a phone call) transcribed into timestamped segments, rather than typed into a text field. It is cut at pauses into chunks of at most 30 s, and each chunk is transcribed as one ordinary dictation.
_Avoid_: long dictation, notetaker session (Notetaker is the Windows feature that records one)

**Call transcript**:
The Android Calls page's result: a meeting transcript of one call recording the user picked, made on the phone by its own engine and kept in the app. The recording itself is only read, unless the user sends the transcript to Samsung (D245).
_Avoid_: call log, call recording (the audio file, which is not ours)
**Notetaker**:
The Windows feature that records a meeting (microphone + what the PC plays) and turns it into a transcript of Me / Others turns on the Meetings page.
_Avoid_: meeting bot, call recorder

**Main language** (of a meeting):
The language most of a meeting's speech is in, both sources together. On Automatic, the parts that came out in another language are transcribed again in it (D215), and with speaker labels so are the call's parts that came back empty, unless it is English (D247); on Mixed each part keeps its own.
_Avoid_: dominant language, detected language (one part's)

**Meeting summary**:
A short AI summary plus action items of one meeting transcript, written by the AI cleanup engines in the meeting's language and kept with the meeting; Regenerate writes it again.
_Avoid_: minutes, recap, notes (the per-chunk notes a long meeting is first condensed into)

**Meeting context**:
What the user wrote about one meeting in the Context box of its Summary tab: what it was about and who was there. Only the engine that writes the meeting's summary and answers questions about it gets it (D221, D229).
_Avoid_: field context (the text around the cursor, for AI cleanup), attendee list, meeting notes

**Meeting question**:
One question the user typed on a meeting's Ask tab and its answer, written by the engine for Summaries from that meeting's transcript and context alone, and kept with the meeting (D229). It knows nothing of earlier questions.
_Avoid_: chat, conversation, assistant

**Meeting detection**:
The Notetaker's watch for a Zoom, Webex or Jabber call (a meeting window, the app's microphone and speaker together, or its microphone alone for longer; not the app merely running) that asks to record it or records it, and stops that recording when the call ends.
_Avoid_: auto-record (one of its two modes), call detection on Android (no such feature)

**Me / Others**:
Who a meeting turn is from, by audio source: Me = the microphone, Others = what the PC plays (the other side of the call). Not voice recognition.
_Avoid_: speaker labels (those tell the Others apart)

**Speaker labels**:
Speaker 1, Speaker 2, … on a meeting's Others turns, numbered by who speaks first in that meeting. A model on the PC tells the voices apart after the call (D223); it doesn't know whose they are, and Speaker 1 of two meetings need not be the same person. A turn it isn't sure of stays Others. The user can give one a name in the transcript (D226): the name is that meeting's alone, and the number stays under it.
_Avoid_: diarization, voice recognition, speaker separation

**Segment**:
One timestamped piece of a meeting transcript: start, end (ms from the start of the recording) and text.
_Avoid_: chunk (the audio behind it), paste segment, utterance

## Server access

**Key** (to people: **Murmur key**):
A named secret that lets one person or device use the **Murmur server**. The apps call it "Murmur key", so that nobody takes it for the **AI server** key (D237); settings files and the protocol keep `token`. The server keeps only its hash, a stable id and usage counts. Revoking it locks out that device alone.
_Avoid_: token, access token, password, account, user

**Admin key**:
A key with the admin flag, for managing the server remotely (the admin tools come later). Plain keys only dictate.
_Avoid_: root key, master token

**Imported key**:
A **key** that people already had for another system and that an admin added to the **Murmur server** from that system's list, as the key or only its hash (`keys import`, D236). Never an admin key. The list can be imported again: with `--prune`, imported keys that are gone from it are revoked. With `--ai` they are keys of the **AI server** too, and *Set up with my organization* sets up both servers with the one key (D237).
_Avoid_: synced key, external key, AI key (one can be both)

**Team dictionary**:
The one shared word list on a server: admin keys edit it, every app using the server downloads it and uses it under its own dictionary (a personal entry wins on the same word). Words and "heard as" replacements only, never snippets.
_Avoid_: shared dictionary, global dictionary, server dictionary

**Personal dictionary**:
The words and snippets a user keeps in their own app (Dictionary page), as opposed to the team dictionary.
_Avoid_: local dictionary, my words

**Owner**:
The admin key named `owner` that the old single server token became on upgrade, so existing installs keep working unchanged.
_Avoid_: default token, legacy key
