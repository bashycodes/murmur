# Security

What AI key sign-in guards against, then how the repo is kept clean of
secrets.

## AI key sign-in (D220)

Off by default. On, `POST /v1/sign-in` is the one murmur-server route that
works without a Murmur key, so anyone who reaches the port may call it. How to
set it up: `docs/server-setup.md`.

| Abuse | What stops it |
|---|---|
| Guessing AI keys | A refused key counts towards the lockout for wrong keys (D112: 10 in a minute lock the address out of every route, longer each time), and in a second count that locks only sign-in. A good key of your own resets neither while you guess. Hanging up early still counts. At most 30 sign-ins a minute from everybody together |
| Flooding the AI server | The same 30 a minute, at most 3 calls each, all within 8 s, looking up its name included. At most 30 checks run at once, so name lookups that hang can't pile up. A bad key costs one call; a locked out address and a malformed request cost none |
| An AI server that accepts any key | Every sign-in checks that a made-up key is refused, between two checks of the real one. Nothing is remembered, because a server can start accepting any key later. Several copies behind one address can still get past this, see below |
| A hostile or broken AI server | Redirects are not followed, so a key goes to the configured address only. The answer's body is never read and nothing from it is logged or passed on. An AI server that is down is not a failed sign-in, so it locks nobody out |
| Listening in | Plain `http://` to the AI server only on this machine, the LAN or a VPN; the addresses checked are the ones connected to. The admin can allow it on the internet too (`ai_sign_in_plain_http`, off by default, D234): AI keys then travel there unencrypted, which the log and `check-config` say. To murmur-server the rules are as for every key (D111): plain is allowed, and the log warns at startup when there is no `[tls]` |
| Leaking a Murmur key to the AI server | People type either key in one field (D222), so this route gets Murmur keys too. One of this server's own, active or revoked, is refused before the AI server is asked. An active one is no guess and doesn't count towards the lockout |
| Guessing Murmur keys here | A guess goes to the AI server and counts when that refuses it. While the AI server is down it doesn't count, but it still takes one of the 30 turns a minute. With none left all keys get the same answer, a good Murmur key too |
| Leaking the AI key | It is in the request body and in the `Authorization` header to the AI server, never in an address. It is not stored, logged or repeated in an answer, also not when the request can't be read |
| A hostile app | The new key is never an admin key. The device name is cut to letters, digits, dots and dashes behind `signin-`, so it can't pass for a key an admin made. At most 1000 of these keys are kept, revoked ones included, so the admins' key page always loads |
| A web page in someone's browser | The request must be `application/json`, which a page may not send to another server without its permission, and murmur-server never gives it |
| Two sign-ins, the CLI and the admin page at once | Every change to `keys.json` takes the same file lock and reads the file again under it (D39) |

*Set up with my organization* (Windows D222, Android D225) sends the key last. A
mistyped address first has to answer like a murmur-server, without the key. A
certificate that isn't trusted stops everything before that. A plain `http://`
connection to a public address (D111) sends nothing until the person clicks
*Connect anyway*, a yes for that address alone; the addresses checked are the
ones connected to. The AI server's address comes from the Murmur server, after
signing in: a plain `http://` one on the internet is a second question, and the
app sends that server nothing and changes no setting or key until the yes to
that address (D234). The Murmur server can't give the yes, but it checks an AI
key with the AI server before the question, unencrypted if its admin set
`ai_sign_in_plain_http`. A saved AI key goes, with text
or audio, only to the host it was typed for, and doesn't follow that host from
`https://` to `http://`. Nor does a saved Murmur key. A stranger who runs a
murmur-server at the mistyped address still gets the key.

Known limits:

- **Turn off LiteLLM's `allow_requests_on_db_unavailable`** (in
  `general_settings`; it is off unless you set it). With it on, LiteLLM accepts
  any key while its database is down. One copy of LiteLLM in that state is
  noticed. With several copies behind a load balancer and only one of them in
  that state, the three answers can be yes, no, yes, and a wrong key gets in.
- Removing the AI key does not remove the Murmur key, and revoking the Murmur
  key does not stop the person signing in again. To shut someone out, remove
  the AI key first, then revoke. The other way round they can sign in again in
  between and get a new key.
- Nothing links a Murmur key to a person or an AI key, and a device chooses the
  name in its key, so an admin can miss some of a person's keys. The log line
  `AI key sign-in: key issued` has the address and the key's id. If in doubt,
  `murmur-server keys revoke --sign-in-keys` revokes them all at once: people
  whose AI key still works sign in again. It goes by how a key was made, so a
  key an admin called `signin-…` stays.
- A revoked key gets no new connection, and its open ones close within a few
  seconds. A dictation that is running may finish first, which takes at most
  `max_session_s` (20 min) plus its transcription. Signing in again on a device
  replaces that key's secret but revokes nothing: a connection opened with the
  old secret stays until it closes. Revoke the key to cut it off.
- With a public AI provider, anyone who has an account there gets in. Use only
  an AI server whose keys you hand out yourself.
- Whoever controls the AI server, or a plain `http://` path to it, decides who
  gets a key.
- An AI server that checks only what a key looks like is not detected.
- A Murmur key this server has no record of still reaches the AI server when it
  is typed for signing in: another server's, or an old one of a device that
  signed in again.
- A LiteLLM key that is over its budget still signs in.
- Someone with one working AI key can invent devices until the 1000 are used
  up, in about half an hour, and anybody can use up the 30 a minute. Both stop
  only new sign-ins. In that half hour the made-up devices also push out the
  record of every revoked sign-in key. Those keys stay dead; the server's log
  has a line with the id of each one.
- Addresses are all the lockout sees: behind a reverse proxy everyone shares
  the proxy's, and one on the same machine is never locked out (D112). Then,
  or with `max_failures = 0`, only the 30 a minute limits guessing. Tries sent
  at the same moment may pass the 10 before the lockout starts.
- Whoever knows the id a device signs in with and has a working AI key can
  replace that device's key. The id is another one for each address, so a server
  someone typed by mistake learns none that works here (D234).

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

## Speech models from Hugging Face (D31, D238)

The Windows app, and the Android app while no Murmur server is set, can
download a speech model from huggingface.co. Only a tap on Download starts it.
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
