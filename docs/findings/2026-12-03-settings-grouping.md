# 2026-12-03: Windows settings, what goes where

**Question.** General and System had become catch-alls: a setting landed on
either one when no other page fit. Which pages, with which names, let a user
guess where a setting lives?

**Answer.** Replace General and System with four pages, each with one theme
that its name says. Only the layout moves: every control keeps its element
id and its `data-save` target, so saved prefs are untouched.

| Setting | Was | Now | Why |
|---|---|---|---|
| Every hotkey, Translate into, Open Settings keys | General → Shortcuts | **Shortcuts** | The longest list, and the one people look for by name. Translate into only matters for the Translate key, so it stays next to it. |
| Microphone, Languages, Hands-free stops after | General → Voice | **Dictation** → Listening | How Murmur hears you. |
| Longest dictation | System → Pasting | **Dictation** → Listening | A recording limit, not a paste setting. |
| Live preview | General → Voice | **Dictation** → Listening | Shown while you speak. |
| Dictation sounds, Mute other audio | System → Sound | **Dictation** → Sound | Both only happen while you dictate. |
| Paste with, Restore clipboard | System → Pasting | **Dictation** → Pasting | The last step of a dictation; two rows are too few for a page of their own. |
| Learn from my corrections | General → Voice | **Dictation** → Pasting | It re-reads the field after the paste. |
| Reading speed, Voice, server speech model, server voice | General → Read aloud | **Read aloud** | A separate feature (Command Mode reading a selection); matches the Android Read aloud page. |
| Theme, Keep the Murmur bar on screen, Show which engine was used | General / System → App settings | **Appearance and app** → Appearance | What Murmur looks like on screen. |
| Start when you sign in, Run setup again | System / General → Setup | **Appearance and app** → Start and setup | How Murmur starts and is set up. |

Sidebar, Settings section: Dictation, Shortcuts, Read aloud, Voice actions,
Appearance and app, Data and privacy. Dictation is the page Settings opens on.

**Links.** Page ids `settings-general` and `settings-system` are gone. "Set
a shortcut" (Scratchpad, Meetings) goes to Shortcuts; locking the developer
settings and the tray's old `general` tab go to Dictation. The overlay's
pages (`OVERLAY_SETTINGS_PAGES` in `src/app.rs`) never included either.

**Check.** `ui/tests/settings-pages.test.mjs`: each control id is on exactly
one of the four pages, the expected one, and no page saves a field the list
doesn't know.
