# Murmur features you might miss

Murmur works without any setup: hold a key (Windows) or tap the bubble
(Android), speak, and the cleaned-up text is typed where your cursor is.
Many of its features stay out of sight until you need them. This page lists
the ones you probably won't find by yourself. It is not a full manual.

Each entry says which app has it: **Windows**, **Android** or **Both**.
Settings paths use the labels you see in the app. Shortcuts are the
defaults; you can change them all in Windows under *Settings →
Shortcuts*.

## Hotkeys and gestures

**Double-tap to go hands-free** (Windows). Tap the push-to-talk key twice
within half a second to keep listening without holding anything. The
dictation stops when you go quiet, or when you click ✓ (finish) or ✕
(cancel) on the Murmur bar.
*How:* double-tap **Right Alt**. Its own shortcut is **Ctrl+Win+Space**.

**Paste or copy your last dictation** (Windows). The text you dictated last
is typed in again, or put on the clipboard. This helps when it went into
the wrong window.
*How:* **Shift+Alt+Z** pastes it, **Shift+Alt+X** copies it. (There is no
tray item for this.)

**Cancel a dictation** (Both). Throws away what you are saying, and nothing
is typed.
*How:* Windows: **Esc**. Android: ✕ next to the bubble.

**Push to talk steps aside for Windows shortcuts** (Windows). If you hold
the push-to-talk keys and then press another key, such as Ctrl+Win+Left to
switch desktops, Murmur takes it as a Windows shortcut and drops the
recording.
*How:* this is automatic.

**Open Settings from the keyboard** (Windows).
*How:* **Ctrl+,** while a Murmur window is focused. It only works there,
so it never takes a key away from another app.

**Search the settings** (Windows). Type in the field at the top of the
Settings sidebar and pick a match: its page opens at that setting.
*How:* **Ctrl+F** while Settings is open, then the arrow keys and Enter.

**Hold the bubble** (Android). Tapping the bubble starts a dictation.
Holding it opens a half circle: Command Mode and Translate in a text field,
Read aloud when text is selected, and your plugins. Slide to one and let go to
start listening in that mode, or, with text selected, to read it aloud or run
the plugin on it at once; let go in the middle to cancel. What
doesn't fit is behind More. You choose what it shows (*Copy last* is off at
first) and in what order. With TalkBack, the bubble's actions menu lists the
same.
*How:* long-press the bubble, slide, let go. *Settings → Bubble → Hold the
bubble* to choose.

**Hide the bubble, then shake it back** (Android). Drag the bubble onto
**Hide 15 min** at the bottom of the screen to hide it for 15 minutes. It
works in every app. Shake the phone, or tap *Show now* on the notification,
to bring it back sooner. A shake also shows a hidden bubble for a few
seconds.
*How:* drag it down, or *Settings → Bubble → Hide for 15 minutes*. Shaking
is on by default: *Settings → Advanced → Shake to bring it back*.

**One tap out of a failed dictation** (Android). When a dictation fails,
tap the bubble: try again, use this phone instead, or open the settings that
solve it. The recording is kept, so you don't have to say it again.
*How:* tap the bubble, or tap the dictation on Home.

**A smaller bubble while you're not using it** (Android). After a few idle
seconds the bubble shrinks, down to a small dot if you like.
*How:* *Settings → Advanced → Resting bubble*. Its size (75–150%) is under
*Settings → Bubble*.

**Launcher shortcuts for notes** (Android). Long-press the Murmur icon to
dictate straight into a **New note** or, with **Note**, the Quick note.

## Smarter text

**Spoken punctuation and formatting** (Both). You can say "comma",
"period", "question mark", "colon", "new line" and "new paragraph". "Quote
… unquote", "in parentheses", "open bracket … close bracket" and "dash" add
the marks too. Amounts, times and dates become digits ("forty dollars" →
$40, "three thirty pm" → 3:30 pm).
*How:* always on (D199); there is no switch.

**Change your mind mid-sentence** (Both). Say "scratch that" or "never
mind" and the part before it is dropped. "No wait", "actually I mean" and
"or rather" keep only the correction: "meet at five, no wait, six" becomes
"meet at six". Filler words and stutters ("um", "I I think") are removed.
*How:* this is automatic.

**Say "press enter" to send** (Windows). End a dictation with "press enter"
and Murmur types the text, then presses Enter. In a chat app that sends
the message.
*How:* say it as the last words. "Send it press enter." types "Send it."
and sends it. On Android the words are typed like any others.

**Spoken lists become real lists** (Both). Items you number out loud
("first … second …") become a numbered list. Other lists of three or more
items ("a few things for the trip: tent, stove and maps") become a list
when AI cleanup is on.
*How:* numbered lists come from the formatting rules, which always run
(English). For other lists, turn on AI cleanup.

**Plugins on selected text** (Both). Every plugin also runs on the text
you select instead of what you say: select text in any app, tap the
plugin's shortcut (Windows) or hold the bubble and pick it (Android), and
a Paste here output replaces the selection; with nothing selected it
records as usual. On Windows, a hold over a selection in an app that
UI Automation can't read stays a dictation: tap the shortcut there. Ready-made
ones for it: **Polish** (clearer and shorter) and **Prompt Builder** (a rough
request turned into a clear prompt for an AI assistant) on Windows, **Fix
grammar** and **Make it shorter** on Android.
*How:* Windows: Plugins → New plugin → pick one. Android: *Plugins* → **+**;
one tap adds it. Or use any plugin with text selected. Windows' old Transforms became plugins on update, with the
same names and shortcuts.

**Plugins after a meeting** (Windows). A plugin can start by itself when a
meeting's summary is ready, once per meeting, and send it to a webhook or a
script, with an Ask AI step first if you like. When the transcription or the
summary fails, or summaries are off, its card on the Plugins page says why,
and it runs once a new one works. After it ran, a new summary or
transcription doesn't start it again, and a meeting recorded before the
plugin was on never does. Deleting the meeting stops it.
*How:* Plugins → a plugin → Trigger → Starts → **When a meeting ends**.

The step's text (`{{text}}`) is the summary. A webhook's Body can also use:

| Value | What it holds |
|---|---|
| `{{fields.meeting.title}}` | your title, or the summary's first words |
| `{{fields.meeting.summary}}` | the summary, the same as `{{text}}` |
| `{{fields.meeting.action_items}}` | the action items, one per line |
| `{{fields.meeting.transcript}}` | the whole transcript, a line per turn: `[0:42] Me: …` |
| `{{fields.meeting.start}}` | when it started, in UTC: `2026-09-21T14:13:20.000Z` |

For example `{"title": "{{fields.meeting.title}}", "notes": "{{text}}"}`; keep
each value inside quotes. With no Body a webhook gets the title, start,
summary and action items, in the JSON's `fields` (`"meeting.title": …`), and
the send time (`"time"`). The transcript is sent only when the Body names it.
A script runs on your PC and gets all of them, the transcript too, on stdin.
An Ask AI step reads the title, start, summary and action items, not the
transcript. What you write in the meeting's Context box goes to no plugin.

**Command Mode** (Both). Select text and say what to do with it: "make it
shorter", "turn this into bullet points". The selection is replaced with
the result. Ask a question instead ("what does this mean?") and the answer
shows in a card, and your text is left alone. With nothing selected, what
you say is written new at the cursor.
*How:* Windows: hold **Ctrl+Win+Alt** and speak. Android: in a text field, hold
the bubble and slide to ✎. It needs AI on the device, your AI server or
OpenRouter; the Murmur server doesn't do it. You choose where it runs under
*Commands & plugins* (Windows: *Settings → Functions*; Android: *Settings → AI
cleanup*).

**Snippets** (Both). Say a short phrase and get a long text you saved,
such as "my calendar link" → the link.
*How:* Windows: left sidebar **Snippets**; say the phrase on its own. Android: *Dictionary* → **+**, with *Insert exactly as
written* on.

**Dictionary and learning from your fixes** (Both). Add names and jargon
so they are heard and spelled your way. With "heard as", a word that is
often misheard is always replaced. If you fix a word right after a
dictation, Murmur suggests adding it. Nothing is added until you say so.
*How:* Windows: sidebar **Dictionary**, and *Settings → Dictation →
Learn from my corrections*. Android: the **Dictionary** tab: ✓ adds a suggested
word, and *Learn from my edits* is there too. Both are on by default. You can
import and export the list as JSON.

**Team dictionary** (murmur-server, Both). An admin keeps one word list on
your server and every app using it gets those words too; your own entry
wins on the same word. Shown read-only under your dictionary.
*How:* edit it in *Users & keys*, on the Murmur server's page in each app, with
an admin key. See [server-advanced.md](server-advanced.md) §4.

**A writing style per kind of app** (Both). Chats get a casual tone,
email and everything else a formal one. You can change the style for each
group and move a single app into another group.
*How:* Windows: sidebar **Style** (with *Style per app* below it).
Android: *Settings → Style*; the apps you moved are listed below the groups.

**Try a dictation again** (Both). Murmur keeps the audio of your newest
dictations (20 unless you change it). After you change the model or the
cleanup, run one of them again and compare; earlier versions are kept, and
you can go back to one. *Edit* corrects the text.
*How:* the Retry button on a dictation (Windows: **Dictation** page; Android:
Home, the arrow beside it). How many are kept is in *Settings → Data and
privacy* (Windows) or *Settings → Privacy & backup → Keep recordings*
(Android; it can be Off). Password fields are never kept.

## Context

**Text around the cursor** (Both). Before cleanup, Murmur reads the field
you are typing in: up to 500 characters before and after the cursor, and
any selection. A dictation in mid-sentence then starts in lower case, gets
the right spacing, and doesn't repeat what is already there. It is never read
in password fields.
*How:* this is automatic.

**What OpenRouter or your AI server gets** (Both). When one of them does the
cleanup, it gets what you said, and also the text around the cursor and words
on the screen, so that names come out right. Never from password, banking or
other sensitive fields. The app asks before a job moves to OpenRouter,
and lists what is sent.
*How:* nothing is sent until you choose it for a job. Android lists what
leaves the phone under *Settings → Privacy & backup*, plugins that send to a web
address included, and each line opens the page where you change it.

**No bubble in some apps** (Android). The bubble stays away from banking and
payment apps. You can add more apps.
*How:* *Settings → Bubble → Hidden in apps*. Or hide the bubble and tap
*Never in <app>*.

## Languages

**Translate as you dictate** (Both). Speak in one language and the text is
typed, cleaned up, in another. By default the other language is your
second keyboard language, so with English and Hebrew keyboards, English
comes out as Hebrew and Hebrew as English.
*How:* Windows: hold **Ctrl+Win+Shift**. Android: hold the bubble and slide to
⇄; it shows in a text field while two or more keyboard languages are on or a
language is set. The other language is set with *Translate into* (Windows:
*Settings → Functions → Translate*; Android: *Settings → AI cleanup*). It works
best with your server or the cloud; the on-device model translates poorly.
English into Hebrew needs the cloud or a stronger model on your server: the
server's default 1.5B model can't do it reliably. If the AI can't do it, the
dictation is typed as said and the app says why ("Couldn't translate to
Hebrew", "timed out", "No AI set up").

**Automatic language** (Both). By default Murmur detects the language of
each dictation from your speech, and Hebrew goes to the Hebrew model. On
Android this needs the small language-detection model next to the Hebrew
model (it is downloaded with it); switching to the other language's model then reloads it,
unless both are kept loaded. Without that file a Hebrew keyboard picks the
Hebrew model when one is imported.
*How:* this is the default (*Automatic* under *Settings → Dictation →
Languages* on Windows, and *Settings → Language* on Android).

**The language follows your keyboard** (Both). Murmur uses the language of
the keyboard that is active when you stop speaking. Switch the keyboard to
Hebrew halfway through and the whole dictation is transcribed as Hebrew.
*How:* Windows: pick *Keyboard language* under *Settings → Dictation →
Languages*. Android offers it only to who already used it; *Automatic* does the
same by listening.

**A separate Hebrew model** (Both). Hebrew dictations go to their own
speech model, and everything else to your main one.
*How:* Windows: *Settings → Functions → Speech to text → Advanced*. Android:
*Settings → Speech to text*, the gear beside *This phone*, *Get a model*.
*Keep both languages loaded* (Android, *Settings → Advanced*, off by default)
removes the wait when you switch, at the cost of about 1 GB of memory.

## Hands-free and live text

**Stop after a pause** (Both). A hands-free dictation can end by itself after
a pause you choose (for example 1.5 seconds of silence). Off by default: a
hands-free dictation runs until you stop it. Holding a key or the bubble is
never cut off.
*How:* Windows: *Settings → Dictation → Hands-free stops after*. Android:
*Settings → Bubble → Stop when I go quiet*.

**Live transcription** (Both). Murmur transcribes while you speak, so a
long dictation is ready soon after you stop.
*How:* always on, with nothing to set. It works with the speech model on
your PC or phone and with your own server; the cloud speech engine gets
your audio once, after you stop, so it transcribes everything then.

**Live preview** (Both). Shows the words next to the Murmur bar or the
bubble as you speak.
*How:* this is off by default. Windows: *Settings → Dictation → Live
preview*. Android: *Settings → Bubble → Show words as I speak*.

## Notes and recordings

**Notes** (Both). Notes you dictate and keep on the device. On Windows one
shortcut makes a new note and starts a hands-free dictation into it.
*How:* Windows: sidebar **Notes**, or tray **Notes…**. *Settings → Shortcuts*
has shortcuts for **Open Notes** and **New note and dictate**; neither
has one by default. Android: the notes icon on Home.

**Transcribe call recordings** (Android). Pick an audio file or call
recording and the phone turns it into text, in your dictation language. On a
phone that records calls, new recordings can be transcribed by themselves.
Everything stays on the phone. On a Samsung
phone, **Send to Samsung** writes a transcript into its call recording,
to read it in Samsung Voice Recorder (a try-out: keep a copy).
*How:* *Settings → Call recordings*.

## Privacy and self-hosting

**Your own server** (Both). Run `murmur-server` on your own machine and your
PCs and phones dictate through it over your LAN or VPN. If the server can't be
reached, the app says so and keeps the recording: try again later, or let the
device do it.
*How:* [server-setup.md](server-setup.md). Windows: *Settings → Engines →
Murmur server*. Android: *Settings → Speech to text → Murmur server*.

**A place for each job** (Both). Speech to text, AI cleanup, translating,
plugins and reading aloud each have one place to run: this device, your Murmur
server, your AI server or OpenRouter. Not every place can do every job; each
job lists the ones that can. A job runs only where you put it, never somewhere else
by itself.
*How:* Windows: *Settings → Functions*. Android: *Settings → Speech to text*,
*AI cleanup* and *Read aloud*, under *Runs on*.

**One key per person or device** (murmur-server, Both). Give each
device its own key, see when it was last used, and revoke it alone.
*How:* `murmur-server keys add <name>`, or *Users & keys* on the Murmur server's
page in either app, when the app uses an admin key. See
[server-advanced.md](server-advanced.md) §4.

**Models that fit this device** (Both). Murmur recommends the speech and
AI cleanup models that suit this PC or phone (its RAM, free disk and, on
Windows, the graphics chip). Windows says next to each model whether it fits
or why not, such as "needs 8 GB RAM", and lets you use it all the same. Android
lists only what the phone can run, and a model for one language such as Hebrew
only to who uses that language.
*How:* Windows: setup's model steps start on the recommended ones;
*Settings → Functions → Speech to text* and *AI cleanup* mark them. Android:
*Settings → Speech to text*, the gear beside *This phone*, *Get a model* (*Get
another model* once there is one).

**Models from a folder** (Windows). Point setup at one folder of model
files, such as the unzipped models bundle, and it sets up English, Hebrew
and language auto-detect from it with no download: each model is found by
its files (whatever the folders are called), copied and checked against
its fingerprint. What isn't there can be downloaded or skipped; files it
doesn't know, or that fail the check, are listed.
*How:* setup → *Add a speech model* → *Use model files on this PC*, or
*Settings → Functions → Speech to text → Advanced → Import from folder…*.
The unzipped models bundle looks like this; pick `library/` (or the folder
above it):

```
library/
  parakeet-tdt-0.6b-v2-int8/     English speech model
    encoder.int8.onnx  decoder.int8.onnx  joiner.int8.onnx  tokens.txt
  zipformer-he-int8/             Hebrew speech model
    encoder.int8.onnx  decoder.int8.onnx  joiner.int8.onnx  tokens.txt
  whisper-tiny-lid/              language auto-detect model
    ggml-tiny-q5_1.bin
  …                              other models: listed, imported separately
```

Folder names don't matter (the files and their fingerprints do), so the
app's own models folder, renamed folders or all the files in one folder
work too. The search goes four folders deep and up to 10,000 files; past
that, the checklist says the folder is large. With all three models there,
the language becomes *Detect automatically* and *Keyboard language* is
turned off, since it would otherwise choose the language for each
dictation itself.

**Models from your own server** (Both). The apps download speech and
cleanup models from your server's model library, so a network with no
internet works.
*How:* [air-gapped.md](air-gapped.md). With a server set, the apps' own model
lists come from it.

**Models without a server** (Both). The app downloads one from
Hugging Face when you ask for it, and checks it before it is used.
*How:* Android: *Use this phone* in setup, or *Get a model* as above, for speech and
for AI cleanup.
Windows: *Settings → Functions → Speech to text*.

**Cloud only if you ask** (Both). Cloud speech-to-text and cleanup
(OpenRouter, or your own OpenAI-compatible server such as LiteLLM) are
off until you connect one and choose it for a job. Before a job moves to
OpenRouter, the app asks.
*How:* Windows: *Settings → Engines*. Android: *Settings → Speech to text* or *AI
cleanup*, then tap the place.
Details: [cloud-stt.md](cloud-stt.md).

**Back up and restore** (Both). Notes, dictations, Dictionary, Insights,
settings and, on Windows, meetings in one JSON file, for a new phone or PC or
a reinstall. Keys, models, recordings and call transcripts are not included. A phone's file is for
phones, a PC's for PCs.
*How:* Windows: *Settings → Data and privacy → Back up & restore*. Android:
*Settings → Privacy & backup → Back up* and *Restore*, or *Restore a backup* on
setup's first page.
Format: [backup-format.md](backup-format.md).

**Insights stay on the device** (Both). Words dictated, speaking speed,
streaks, time saved and your top apps are counted on the device from word
counts only, with no text.
*How:* sidebar **Insights** (Windows) or *Settings → About Murmur → Insights*
(Android).

## Power user

**Which engine did that?** (Android). A dictation's page says where it was
transcribed and cleaned up, and how long that took.
*How:* Home, the arrow beside a dictation, *Details*.

**Paste that works everywhere** (Windows). For apps that ignore Ctrl+V,
switch to Shift+Insert or typing. Your clipboard is put back after each
paste.
*How:* *Settings → Dictation → Paste with* and *Restore clipboard after
pasting*.

**When something doesn't work** (Android). *About Murmur* says whether speech,
AI cleanup and the bubble work, and copies a report for whoever helps you; it
holds none of your text. The debug log is there too: it does contain your text,
is off until you turn it on, and never leaves the phone by itself.
*How:* *Settings → About Murmur*.

**Run setup again** (Windows). Go through setup again and keep your
current choices; before Finish it tells you what will change.
*How:* *Settings → Appearance and app → Run setup*.

**Server debug capture** (murmur-server). When a dictation through the
server comes out wrong, the server can keep the audio so you can replay
it. It is off by default.
*How:* [server-advanced.md](server-advanced.md) §9.
