# Security

What guards the Murmur server's keys, then how the repo is kept clean of
secrets.

## Murmur keys and "Set up with my organization" (D236, D237)

Every route asks for a Murmur key. An imported one can be a person's AI server
key as well (`keys import --ai`).

| Abuse | What stops it |
|---|---|
| Guessing keys | Every route has the same check and the same lockout (D112): 10 wrong keys in a minute lock the address out of all of them, longer each time. The server's own keys have 43 random characters, and a plain key with fewer than 16 isn't imported |
| Leaking a key | The server keeps only its SHA-256. No key and no hash gets into its log or an answer, and an error about a list has only the line's number |
| Listening in | Plain `http://` is allowed (D111). Without `[tls]`, the log warns at startup when the server listens on every address or on a public one. The app asks before it sends a key to a public address that way |

*Set up with my organization* (Windows D222, Android D225) sends the key last. A
mistyped address first has to answer like a murmur-server, without the key. A
certificate that isn't trusted stops everything before that. A plain `http://`
connection to a public address (D111) sends nothing until the person clicks
*Connect anyway*, a yes for that address alone; the addresses checked are the
ones connected to. The app uses the key for the AI server only when the Murmur
server says that it is that one's key too, and a saved key only when the app has
no AI server key yet. Once it is saved, one request to the AI server tests it.
That server's address comes from the Murmur server: a plain `http://` one on the
internet is a second question, and the app sends that server nothing and changes
no setting or key until the yes to that address (D234). The Murmur server can't
give the yes. A saved AI server key goes, with text or audio, only to the host
it was typed for, and doesn't follow that host from `https://` to `http://`.
This setup doesn't take a saved Murmur key to another server or to `http://`
either, but an address edited in Settings does: on Windows also with the key
field left alone, on Android while the key is in it (D228). A stranger who runs
a murmur-server at the mistyped address still gets the key.

Known limits:

- An imported key is as strong as the other system made it. A hash can't be
  checked for its length, and a working key wipes the count of wrong ones from
  the same address, so somebody who has one can go on guessing. Import only
  long, random keys.
- A key imported with `--ai` opens two servers. Use `[tls]` or a VPN, so that
  nobody on the way can read it.
- Removing a key at its source does not remove it here until the next import
  with `--prune`. To shut someone out at once, also `keys revoke` it.
- A revoked key gets no new connection, and its open ones close within a few
  seconds. A dictation that is running may finish first, which takes at most
  `max_session_s` (20 min) plus its transcription.
- Addresses are all the lockout sees: behind a reverse proxy everyone shares
  the proxy's, and one on the same machine is never locked out (D112). Tries
  sent at the same moment may pass the 10 before the lockout starts.

## Plugins from the server (D224)

A plugin can run a program or send what you say to an address, so a list from
another machine is treated as a suggestion.

* **Nothing runs until the person switches it on.** A plugin from the server
  arrives off whatever the file says. The preview shows what it does and
  where. Windows shows a script's path, the address without its query string
  (which may hold a token) and, for one that starts after meetings, what it
  sends of them. Android shows the address's host; scripts and plugins for
  after meetings never run there, and it says so.
* **A change can't redirect a plugin that is on.** An update that changes
  anything but the icon, shortcut or layout switches it off. The name, "Use
  when" and the AI prompt count too: Auto picks a plugin by them, a script is
  told the name, and the prompt decides what the fields hold. So does an entry
  this app doesn't know. One that starts after meetings goes off on every
  update. A plugins file somebody imports by hand follows the same rules.
* **An update is never silent.** The person takes it, and the preview says
  when it replaces their own changes.
* **Names are text.** The apps never read them as markup. Control characters,
  direction marks and zero-width characters are refused anywhere in the file,
  by the server and again by the app. The two joiners that some scripts and
  emoji need are allowed.
* **What the file may hold.** The server refuses an entry a plugin doesn't
  have, so no cloud consent, and anything that looks like an AI key (`sk-…`,
  `gsk_…`, `hf_…`, `xai-…`, `AIza…`). No log line or error has a value from
  the file.

What it doesn't cover: everyone with a key can read the file, its web
addresses and any token in them. A key of another shape in an address or a
body isn't recognised. Over plain `ws://` or `http://`, someone on the network
can change the list on its way; the rules above still apply.

## App updates from the server (D232, D233)

An update runs a program on somebody's PC or phone, so the server is not
trusted with it. It only carries files.

| What could go wrong | What stops it |
|---|---|
| The server, or somebody on a plain `http://` network, offers their own installer | The manifest needs a signature by the release key, whose public half is built into the app. The version and notes on screen come from the manifest only after that check, and the file must have the size and SHA-256 in it. On Android the same Rust code checks (murmur-ffi), before Android sees anything |
| The right manifest with another file | The hash of the download is checked, and again on the file about to run. On Windows the app holds that file open from the hash until Murmur exits, so nobody can write or replace it in between. On Android the bytes go into Android's own copy (a `PackageInstaller` session) while they are hashed, and that copy is thrown away if they are the wrong ones |
| An APK for another kind of phone, or by somebody else | The manifest names each file's platform, and the app takes only `android-arm64`. Android itself refuses an APK that isn't signed like the installed one, but that proves nothing here: the APKs carry a debug key (D56), a repo secret that a workflow on any pushed branch can read, and it also signs builds from a developer's PC |
| An old release with a known bug, offered again | Only a version newer than the running one is offered. A signature never expires, so an app that is far behind can still be offered a release that is not the newest |
| Names that lead out of a folder | The server takes names only from the manifest, plain ones only, and follows no link out of the folder. The app doesn't use the server's names for its own files |
| A test key in a real build | There is none: tests make a key as they run. Nothing but the source file can change the built-in key |
| The release key leaks from CI | It is a secret of the GitHub environment `release`, which lets in only `v*` tags, and only the signing job names that environment: the build never has it, and a workflow on another branch can't ask for it. Whoever may push a `v*` tag still can. See `docs/versioning.md` §8 for the environment and for a new key |
| The release key has leaked | Nothing in the app. Whoever has it can make apps run their file from a Murmur server, or from the network in between when the address is plain `http://` |

The server doesn't check the signature, so a wrong file shows only in the
app: nothing is offered, or the click fails. A check sends what fetching the
model list sends: the key, the address and the app's version. So the admin
can see which version each key's app last had and how much it downloaded
(`murmur-server keys list`).

The signature means "our CI built this file from the release's tag". It
doesn't vouch for what went into the build. The workflows therefore pin what
they run: actions by commit, the Tauri CLI and cargo-ndk by version, and the
programs the Windows one downloads by hash. The APK that gets signed comes from
the Android run of the same tag and commit, never from the release's page.

On Android an update needs two permissions. `REQUEST_INSTALL_PACKAGES`
lets the app ask Android to install an APK: the person allows it once, at the
first update, and Android still asks before each install. The app uses it for
its own updates only. `ACCESS_NETWORK_STATE` tells it whether the phone is on
mobile data, before an update or a speech model (below) downloads.

What it doesn't cover: another program of the same Windows user, which could
change Murmur itself just as well. The server can hold a release back, and
nobody is told. The installer still has no Windows code signature: SmartScreen
asks about files that came through a browser, not about this one, but a PC
with Smart App Control may refuse it.

## Models from Hugging Face (D31, D238, D266)

The Windows app, and the Android app while no Murmur server is set, can
download a speech model from huggingface.co, the Android app also a model for AI
cleanup. Only a tap starts it (*Download* on Windows, *Get* or *Use this phone* on
Android).
The files are a fixed list in the code (`crates/murmur-core/src/catalogue.rs`),
each with a pinned commit, a size and a SHA-256; a file that differs is deleted
before anything loads it. The app follows redirects only to Hugging Face's own
hosts and only encrypted. Like any web server, Hugging Face sees the device's
IP address and which file it asks for. The Android app sends it nothing else:
no key, no app name, no version.

With a Murmur server set, the Android app gets models from that server only. A
download from Hugging Face that is running when one is set stops.

## Leak scan

Two layers keep secrets and owner details out of the repo:

- **Local pre-push hook**: the owner's global `leak-scan` (private project
  names and similar; its patterns live outside the repo).
- **Repo-local scan**, `tools/checks/leak-scan.py`, run by CI (`repo-checks`)
  on every push and pull request: the tree at HEAD, the lines added in the
  pushed range, its commit messages, and its commit identities. CI is the
  layer that sees a merge made on github.com, which no local hook does.

Patterns are in `tools/checks/leak-patterns.txt`: `sk-` API keys (OpenRouter,
OpenAI), GitHub tokens (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`, `github_pat_`),
Hugging Face `hf_` tokens, AWS `AKIA`/`ASIA` key ids, PEM private keys,
JWT-shaped strings, tailnet addresses (100.64.0.0/10), and absolute home paths
(`/home/<user>`, `C:\Users\<name>`, also as `file://` URLs).

Commit author and committer emails must be GitHub noreply addresses
(`noreply@anthropic.com` is allowed for commits made by coding agents). A pull
request from an outside contributor whose commits carry a personal email fails
`repo-checks`; they need to set GitHub's "Keep my email addresses private" and
recommit. The scan cannot tell a real name from a handle, so the name a commit
displays is a manual check.

Fake values in tests carry a marker token as a delimited segment
(`sk-or-v1-LEAKCHECK-...`, `hf_FAKE...`; see `tools/checks/leak-allow.txt`);
a new fake uses one of them rather than a new allowlist entry. A hit prints
the pattern name, the location and at most 4 characters of the value
(tailnet addresses as `100.x.x.x`). Errors (bad range, bad pattern file)
exit 2.

Run it before pushing: `tools/checks/leak-scan.py origin/main...HEAD`.
Tests: `tools/checks/leak-scan_test.sh`.

## GitHub settings for the public repo (`bashycodes/murmur`)

Repository, Settings → Code security:

- [ ] **Secret scanning** on.
- [ ] **Push protection** on, so GitHub rejects a push carrying a known
      token format.
- [ ] Dependabot alerts on (optional, cheap).

Repository, Settings → Rules (ruleset on `main`):

- [ ] Block force pushes and deletion of `main`, and of `v*` tags.
- [ ] Once anyone else gets write access: restrict who may create `v*` tags.
      Such a tag is what reaches the release key (`docs/versioning.md` §8).
- [ ] Require a pull request before merging, with the `repo-checks` status
      check passing, or restrict who can push, so nothing lands on
      `main` without the CI leak scan.
- [ ] If merges are ever done in the web UI: only after the account settings
      below, since a web merge is authored with the account's commit email.

Account, Settings → Emails (the owner's GitHub account):

- [ ] **Keep my email addresses private**, so web commits and merges use the
      `users.noreply.github.com` address.
- [ ] **Block command line pushes that expose my email**, so a local commit
      made with a personal address is refused at push time.
- [ ] Profile display name: the name every web commit carries; check it is
      the one meant to be public.
