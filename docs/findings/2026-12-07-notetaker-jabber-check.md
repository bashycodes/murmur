# Notetaker: Jabber call check, slow start and stop, 2026-12-07

> **Status:** fixed on `feat/notetaker-jabber-fast` (ticket "Notetaker 12", D161). Found in the
> owner's real-call check of the Notetaker on Cisco Jabber calls (Windows).

## Result

| Check | Result |
|---|---|
| Jabber call detected, recording made | pass |
| Recording starts soon after the call starts | **fail**: about 12 s late |
| Recording stops soon after hang-up | **fail**: about 12 s late |

Overall the check passed: detection works on Jabber; only its timing was off.

## Why

D143 made Zoom fast because Zoom shows a meeting-only window. Jabber and Webex have no such
signal in the detector, so a call was known only by the client's microphone stream. A mic stream
alone can be a mic test, so it had to last 12 looks (12 s) to count, and a call with no window
signal ended only after 12 looks of nothing (D48, D143's `mic_end_polls`).

## Looking for a better signal

- **Call window class:** Jabber's call window is a separate top-level window, but no public
  source found (Cisco docs and user guides, Cisco community threads, AutoHotkey scripts) gives its
  window class. The owner's Windows PC has no Jabber installed, so it could not be listed either.
- **Call-only helper process:** none documented for Jabber; Webex's helpers (`webexhost.exe`,
  `atmgr.exe`) can linger after a meeting (D48), so they can't end a call.
- **Microphone and speaker at once (chosen):** a call runs both directions of audio. The
  things that must not start a call run only one: a chat ping or a ringtone is speaker-only, a
  level meter in audio settings is mic-only. The probe already reads both sessions per process,
  so this costs nothing new.

## Change

- `Level::Duplex`: the mic and speaker sessions of a client with no known meeting window
  (Webex, Jabber) are active in the same look. It starts a call on its 2nd look (1-2 s) and ends
  it after 4 looks with no sign (3-4 s), Zoom's D143 times.
- Mute (mic stream may stop), a minimised call window (the window is not used) and a drop of
  up to 3 s keep the call: the speaker stream alone still keeps a duplex call, unlike a Zoom
  window call.
- Without both streams at once, nothing changes: 12 s to start, 12 s to end.
- Zoom is unchanged: its own mic test runs both streams, and it has its window signal.
- The debug log says what started each call, e.g. `Jabber call detected by mic
  ciscojabber.exe + out ciscojabber.exe` (exe and window class names only, never titles).

Scenarios in `tests/fixtures/meeting-detect/scenarios.json`: a Jabber call in auto mode
(start in 2 s, 60 s muted, minimised, a 3 s drop, stop 4 s after hang-up, next call), ask mode,
a mic-only level meter that doesn't start, a mic-only call on the old times, Webex App mute.

## Unverified

- That Jabber and Webex keep a speaker session active for the whole call. If not, the call
  falls back to the 12 s times (no worse than before).
- A speaker test played while the audio settings' mic meter runs, for 2 s or more, would start a
  false call (a prompt, or a short recording that stops 4 s after the test).
- A softphone that opens the mic while the call still rings looks like a call: a prompt or a
  recording before answering, and a declined call in auto mode leaves a short recording (the
  recorder has no path that drops short or silent recordings, so they are not discarded).
- A call on hold that stops both streams for over 3 s ends, and counts as a new call on resume.

The next Jabber call with the debug log on (Settings → Developer) confirms it: its
`detected by` line should name `mic ciscojabber.exe + out ciscojabber.exe`, and its `signals:`
lines show the window classes seen during the call (a call-window class could replace this
signal later).
