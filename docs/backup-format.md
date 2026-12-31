# Backup file format (`murmur-backup`, version 1)

**Back up & restore** writes every piece of user data into one UTF-8 JSON
file, so data survives an install that wipes it (uninstall, a signing-key
change, a new PC or phone). Android: Settings → Privacy & backup. Windows:
Settings → Data and privacy → Back up & restore (D240).

Both apps use the same wrapper. The sections differ, because the stores do:
`platform` says whose they are, and each app restores only its own. Windows
refuses a phone's file with a sentence of its own; the phone refuses a PC's as
damaged, because the entries of the PC's `settings` have no `type`. Moving data
between a phone and a PC is not offered. A phone's file has no recordings and no
call transcripts.

The file is not encrypted. It holds what was dictated and, in plugins, webhook
addresses with whatever is in them.

Code: Android `apps/murmur-android/app/src/main/java/dev/murmur/data/Backup.kt`
(format, pure) and `BackupIo.kt` (stores), tests `BackupTest`, `BackupIoTest`.
Windows `apps/murmur-windows/src/backup.rs` (format and stores) and
`src/app/backup_page.rs` (the running app), tests `src/backup/tests.rs`.

## Android: the file

Default name `murmur-backup-YYYY-MM-DD.json`; the user picks where it
goes (Storage Access Framework, no storage permission).

```json
{
  "format": "murmur-backup",
  "version": 1,
  "app_version": "0.7.1",
  "platform": "android",
  "created": "2026-10-29T10:00:00+02:00",
  "data": {
    "settings":          { "<key>": { "type": "string", "value": "he" } },
    "developer":         { "<key>": { "type": "long",   "value": 8765 } },
    "dictionary":        [ { "word": "brb", "replacement": "be right back", "isSnippet": true } ],
    "learn_suggestions": { "pending": [ ... ], "dismissed": [ ... ] },
    "insights":          { "backfilled": true, "days": { "2026-10-28": { "words": 12, "ms": 3000, "count": 2, "apps": { "com.chat": 12 } } } },
    "notes":             [ { "id": "scratchpad", "text": "...", "pinned": true, "created": 1730000000000, "updated": 1730000000000 } ],
    "history":           [ { "created_at": 1730000000000, "app_id": "com.chat", "status": "FORMATTED", "asr_text": "...", "final_text": "...",
                             "inserted": true, "audio_ms": 1200, "fallback_reason": null, "asr_ms": 300, "llm_ms": 0, "total_ms": 900,
                             "insert_outcome": "inserted", "route": "local", "command_original": null } ]
  }
}
```

| Section | Android store | Shape |
|---|---|---|
| `settings` | SharedPreferences `murmur_settings` | key → `{type, value}`; type is `string`, `bool`, `int`, `long`, `float` or `string_set` (value = array of strings) |
| `developer` | SharedPreferences `dev` (routing, server address, OpenRouter config, usage) | as `settings` |
| `dictionary` | `files/dictionary.json` | the shared dictionary export `[{word, replacement?, isSnippet}]` |
| `learn_suggestions` | `files/learn_suggestions.json` | as stored |
| `insights` | `files/insights.json` | the Insights file shape shared with Windows (`crates/murmur-core/src/insights.rs`) |
| `notes` | `files/notes/` (`<id>.txt` + `index.json`; includes the Scratchpad / Quick note, id `scratchpad`) | id (`[a-z0-9][a-z0-9_-]{0,63}`), text, pinned, created/updated epoch ms |
| `history` | `history.db` table `history` (v4 columns, plus `transform` / `transformed` (v6) and `stt_model` / `llm_model` / `cleanup_level` / `style` / `language` (v7, D131); missing or null = not recorded), oldest first | one object per row; row ids are not kept |

Preference keys are the stores' own keys, so the meaning of a key is defined
by the app version that wrote it; app migrations (e.g. the endpoint default)
run on restored values as on any stored ones.

## Android: never in a backup

- Secrets: the Murmur key (`server.token_sealed`), cloud API keys
  (`cloud.key_sealed.<id>`) and any key whose name contains token, secret,
  password, key_sealed, api_key or credential. They are Keystore-sealed and
  could not be opened on another install anyway. The filter runs on export
  and again on import (a hand-edited file cannot plant one).
- Device-local `murmur_settings` values: `model_path`, `parakeet_path`,
  `llm_model_path`, `service_stopped_by_user`, `whats_new_2`, `first_run`.
- Models (`files/models`, `files/parakeet`, `files/llm`), the debug log and
  debug audio (`files/debug/`).

After a restore on another install the user enters API keys and the Murmur
key again and re-imports models. On the same phone the saved ones go on
working with the servers they were saved for; a restored server that isn't one
of them gets none, and the app asks for its key (D228).

## Android: reading rules

1. Refuse unless `format` is `murmur-backup` and `version` is an integer
   ≥ 1. A `version` above the reader's own is refused with "made by a newer
   version, update the app" (never half-read).
2. Parse and validate **every** section before writing anything: a malformed
   section, a note with an invalid or duplicate id, or a setting with an
   unknown type rejects the whole file.
3. Restore is **replace**, per section: a section present in the file (even
   empty) replaces that store; a section absent (or `null`) leaves it alone.
   Secrets and device-local values already on the install are kept.
4. Each store is written atomically on its own (temp file + rename, the notes
   directory swapped by rename, History in one SQLite transaction). Stores are
   not one transaction together: an I/O failure half-way can leave some
   restored, which a second restore of the same file completes.

A new section or field is a compatible change (old readers ignore it). A
change old readers would misread bumps `version`. Files from before D123
(one Android build) also carry a build `flavor` field; readers ignore it.

## Windows: the file

```json
{
  "format": "murmur-backup",
  "version": 1,
  "app_version": "2.7.0",
  "platform": "windows",
  "created": "2026-12-26T12:03:00.000Z",
  "data": {
    "settings":          { "theme": "dark", "dictionary": [ ... ], "voice_actions": { ... }, "developer": { ... } },
    "insights":          { "backfilled": true, "days": { ... }, "routes": { ... }, "fixes": { ... } },
    "learn_suggestions": { "pending": [ ... ], "dismissed": [ ... ] },
    "notes":             [ { "id": "scratchpad", "text": "...", "pinned": false, "created": 1730000000000, "updated": 1730000000000 } ],
    "history":           [ { "id": 7, "ts": 1730000000000, "app": "editor.exe", "raw": "...", "formatted": "...", "pasted": "...", "versions": [ ... ] } ],
    "meetings":          [ { "id": "m1730000000000", "started_ms": 1730000000000, "turns": [ ... ], "summary": { ... } } ]
  }
}
```

Everything the app keeps in `%APPDATA%\Murmur`, as `backup::STORES` lists it.
A test fills a profile through the app's own code and fails on a file that has
no choice there; others fail on a new History table or key-like setting.

A backup fails, and says so, when a store can't be read, also after a few
seconds of trying again: something missing from the file would be gone after a
restore. It reads History through a second connection, and the notes' files
without their lock, so no window waits for it.

| Store | In the file | Shape, or why not |
|---|---|---|
| `prefs.json` | `settings` | as stored: settings, dictionary, snippets, styles, plugins. Without this PC's own: microphone, thread count, paths to model files, the debug log's switch, the What's-new mark; and without the server token |
| `insights.json` | `insights` | as stored |
| `suggestions.json` | `learn_suggestions` | as stored |
| `notes\` | `notes` | as on Android; the text files with their entry of `index.json` |
| `history.sqlite` (with its write-ahead log) | `history` | a row per dictation with its id, and `versions` for one that was retried; rows past the retention setting are left out |
| its table `history_audio`, `meetings\*.wav` | no | audio |
| `meetings\*.json` | `meetings` | the files as stored: transcript, summary, questions, speaker names. One that isn't valid JSON is left out, and the page says how many |
| `models\` | no | large, and downloaded again |
| `api_keys.json`; Credential Manager | no | keys |
| `api.json` | no | this run's port |
| `organization.json` | no | this PC's id at the organization |
| `cloud_usage.json` | no | what this PC spent this month: an old count would lift the budget |
| `cache\`, `server-plugins.json`, `team-dictionary.json` | no | fetched again |
| `recent_apps.json` | no | this PC's apps; it fills again |
| `debug\` | no | the debug log, for bug reports only |
| `updates\` | no | installers |
| `actions\` | no | plugins' scripts: a data file carries no programs |
| `sounds\` | no | audio the person put there |
| `scratchpad.txt`, `prefs.json.corrupt`, `*.tmp`, `restore*` | no | leftovers and files on their way |

## Windows: reading rules

1. Nothing changes unless the whole file is good. It is refused, with the
   reason, when it isn't a `murmur-backup`, comes from another platform, has a
   `version` or an `app_version` above the reader's own, is over 512 MiB, or
   holds a section that can't be read: a wrong type, a note or meeting with an
   invalid or repeated id, a History id or time that is negative or above 2^50,
   a plugin with more than 100 steps, no section at all.
2. Restore replaces, per section; an absent one leaves its store alone. In
   `settings`, this PC's own values above stay. Recordings stay with the
   dictations and meetings that are in both, and so do files in `notes\` and
   `meetings\` that aren't Murmur's. Dictations past History's time limit in
   the restored settings don't come back; the question says how many.
3. **All or nothing.** The new stores are written to `restore.part`, which is
   renamed to `restore` once all of it is on the disk. Murmur restarts, and
   before it opens anything it moves each old store to `restore\old` and the
   new one in its place. The folder becomes `restore.done`, and every restored
   store is opened and read once. Only then is the old data deleted. A crash at
   any step goes on at the next start, and the page's message waits in
   `restore.done` until it has been shown. When a file can't be moved after a few
   seconds (another program holds it) or a restored store can't be opened, all of
   them go back and the page says that nothing was restored, also when Murmur
   was closed before it could. If even that fails, Murmur says so and doesn't
   start until it can finish. A `plan.json` that can't be read doesn't stop it:
   `restore` only gets its name once it is whole, so what is in it is swapped in.
4. **Keys** stay with the server they were saved for (D228): the restored
   Murmur server gets the key here only when it is the same server, and then
   this PC's certificate fingerprint too, not the file's. The AI server gets the
   key here only when the key is for its address. Nothing else is deleted. The
   page says which keys to type again, and that a speech model is missing when
   speech runs on this PC and none is there.
5. **Consents**: OpenRouter asks again (D178). The own AI server doesn't, as
   its address is the consent (D121), unless a key for another one is saved.
6. **Plugins** that are on in the file follow the rules of an import (D155,
   D217, D224). One that is here too stays on only when it is on here and the
   same in everything `plugins_file::same_reach` compares. A new one stays on,
   except one that runs a program. One that starts after meetings always arrives
   off, and so does one that couldn't be saved switched on. One that couldn't be
   saved even switched off is left out, as no setting could be saved with it. The
   page names both.
7. A meeting that wasn't finished when the backup was made (recording,
   transcribing, summarizing, a plugin waiting for it) arrives finished: nothing
   of it runs or is sent again. Its page says why; Transcribe again (when its
   recording is here) and Regenerate work.
