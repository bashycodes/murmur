# Notetaker: recording did not stop when a Zoom call ended, 2026-12-04

> **Status:** fixed on `feat/notetaker-call-end` (ticket "Notetaker 9"). Found in the
> Notetaker 7 real-call check: a test build of 1.11.4 with the Notetaker switched on, detection
> set to "Ask me", two short Zoom calls on a Windows 11 laptop.

## What happened

- Both calls were detected, the prompt appeared, and Record started a recording.
- When each call ended, the recording kept running until it was stopped by hand, 10-15 s after
  the end. It should stop by itself about 12 s after the call ends (4 looks, 3 s apart).

## Evidence (read-only, after the calls)

- **No signal log:** the debug log was off, so the detector's `signals:` lines were not written.
  An SSH session runs outside the desktop session and sees neither its windows nor its audio
  sessions, so the live signals could not be read afterwards either.
- **The microphone consent store** (`CapabilityAccessManager\ConsentStore\microphone`) had not
  been updated for weeks for any app, so it can't date the calls. The detector doesn't use it.
- **Zoom after the calls:** two `Zoom.exe` processes. One is the client, started before the
  calls. The other was started right as the second call ended and was still running an hour
  later, with no call. It is Zoom's meeting process (`--action … --runaszvideo`), with the audio
  session and device libraries loaded (`AUDIOSES.DLL`, `mmdevapi.dll`, a camera capture filter).
  The names of Zoom's log files show a new meeting process starting at the end of the first
  call too.
- **No false prompt** after either call, and no recording since. So, after the call, no Zoom
  process showed a meeting window or an active microphone for long enough to count as a new call.

## Root cause

Once a call has started, [`Detector`](../../apps/murmur-windows/src/meetings/detect.rs) keeps it
going while any sighting of the client remains, and that includes `Level::Alive`: an active
*render* (speaker) session of any `zoom.exe`. After a call, Zoom keeps a meeting process running
with its audio set up. A render stream left running in that process is the only signal that
fits all of the above: it is too weak to start a call (so no false prompt), but it resets the
end countdown on every look, so the call never ends. The test fixtures always ended a Zoom call
with no Zoom audio at all, which is why the tests didn't catch it.

## Fix

Once a call has shown its meeting window or helper (`ZPContentViewWndClass`,
`ZPFloatToolbarClass`, `CptHost.exe`), the speaker stream (and a bare leftover process) no
longer keeps it going. The meeting window, the share helpers or Zoom's microphone still do, so a
view that hides the meeting window (floating mini video, immersive or docked layouts) keeps a
live call while the mic is captured. Mute keeps the meeting window. Screen sharing swaps it for
the share toolbar and `CptHost.exe`. A gap of under 4 looks is still tolerated. Calls with no
window signal (Webex, Jabber, a Zoom window class we don't know) keep the old rule: the
microphone or sound keeps them going. A recording the user started by hand is still never
stopped by detection.

**Trade-off:** a Zoom call in a view without a known meeting window, with the mic closed (muted
in a client that stops capture on mute), has only its speaker stream left and ends after about
12 s. Zoom is expected to keep capturing while muted, but this is unverified.

**Update (D143, 2026-12-05):** looks are 1 s apart now, so a Zoom call starts 1-2 s after its
meeting window appears and ends 3-4 s after its window, helpers and mic are gone; a gap of up
to 3 s is tolerated. The muted-view case above then ends after about 4 s. Mic-only calls keep
about 12 s to start and to end.

Regression scenarios in `tests/fixtures/meeting-detect/scenarios.json`, run with the new
`zoom_after_meeting` signal (Zoom on its home screen, a second `zoom.exe`, speaker stream
active): the call ends and stops the recording, a mini-window view with the mic on, a 30 s mute and a share don't, a second call
right after is asked about / recorded again, a recording started by hand is left alone.

**Still unconfirmed:** which stream stayed active was inferred, not observed. The next real call
should run with the debug log on (Settings → Developer). Its `signals:` lines show the window
classes and session states after the call ends.

## Notetaker 7 real-call check

| Check | Result |
|---|---|
| "Ask me" prompt appeared when the Zoom call started | pass (window cut off: ticket Notetaker 8) |
| Recording after Record | pass |
| Me / Others transcript | pass |
| Summary and action items | pass (useful) |
| Meeting title is the date and time | pass |
| Recording stops by itself when the call ends | **fail** (this note) |
| Jabber call | not yet tested |
