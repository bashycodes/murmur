//! `murmur-server keys import` (D236): another system's keys as Murmur keys,
//! on the files of a running server, and the LiteLLM example from the docs.

mod common;

use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};

use common::*;
use murmur_cloud::testing::{MockServer, Reply};
use murmur_protocol::admin::WhoAmI;
use murmur_server::keys::{read_list, sha256_hex, Key, KEYS_FILE, OWNER};
use serde_json::json;

const ANN: &str = "sk-LEAKCHECK-ann-000001";
const BEN: &str = "sk-LEAKCHECK-ben-000002";
const EVE: &str = "sk-LEAKCHECK-eve-000003";

/// `name,sha256:…`
fn hashed(name: &str, key: &str) -> String {
    format!("{name},sha256:{}", sha256_hex(key))
}

/// `keys import -` with `list` on stdin: worked, and what it printed. Never a
/// key or a hash.
fn import(dir: &Path, list: &str, flags: &[&str]) -> (bool, String) {
    let file = dir.join("list");
    std::fs::write(&file, list).unwrap();
    let stdin = std::fs::File::open(&file).unwrap().into();
    let (ok, out, err) = run_with(dir, &[&["keys", "import", "-"], flags].concat(), stdin);
    assert_eq!(out, "");
    for line in list.lines() {
        let key = line.rsplit(',').next().unwrap().trim();
        let key = key.strip_prefix("sha256:").unwrap_or(key);
        assert!(key.len() < 16 || !err.contains(key), "{err}");
        assert!(!err.contains(&sha256_hex(key)), "{err}");
    }
    (ok, err)
}

fn imported(dir: &Path, list: &str, flags: &[&str], counts: &str) {
    let (ok, err) = import(dir, list, flags);
    assert!(ok, "{err}");
    let last = err.lines().last().unwrap();
    assert!(last.starts_with(&format!("{counts} (in ")), "{err}");
}

fn records(dir: &Path) -> Vec<Key> {
    cli(dir).list().into_iter().map(|k| k.key).collect()
}

fn named(dir: &Path, name: &str) -> Key {
    let mut keys = records(dir).into_iter();
    keys.find(|k| k.name == name).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_server_takes_imported_keys_and_closes_pruned_ones() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write_config(dir);
    let s = start(file_cfg(dir)).await;
    let whoami = |key: &'static str| http_get(s.addr(), "/v1/whoami", Some(key));
    assert_eq!(whoami(ANN).await.0, 401);

    let both = format!("Ann,{ANN}\r\n\r\n{}\n", hashed("Ben", BEN));
    imported(
        dir,
        &both,
        &[],
        "2 added, 0 already there, 0 revoked, 0 still revoked",
    );
    let mut open = Vec::new();
    for (key, name) in [(ANN, "Ann"), (BEN, "Ben")] {
        let mut ws = connect(s.addr(), Some(key)).await.unwrap();
        hello(&mut ws).await;
        open.push(ws);
        // Exactly what clients from before the new field got.
        let id = named(dir, name).id;
        let want = format!(r#"{{"id":"{id}","name":"{name}","admin":false}}"#);
        assert_eq!(whoami(key).await, (200, want));
    }
    let [mut ann, mut ben] = <[Ws; 2]>::try_from(open).unwrap();
    let hash = sha256_hex(BEN);
    assert_eq!(http_get(s.addr(), "/v1/whoami", Some(&hash)).await.0, 401);

    // Again: nothing new, but the mark follows the last import.
    let before = records(dir);
    for (flags, ai_key) in [(&["--ai"][..], true), (&[], false), (&["--ai"], true)] {
        imported(
            dir,
            &both,
            flags,
            "0 added, 2 already there, 0 revoked, 0 still revoked",
        );
        let me: WhoAmI = serde_json::from_str(&whoami(BEN).await.1).unwrap();
        assert_eq!((me.ai_key, me.admin), (ai_key, false));
    }
    let owner: WhoAmI = serde_json::from_str(&whoami(TOKEN).await.1).unwrap();
    assert!(owner.admin && !owner.ai_key);
    let ids = |keys: &[Key]| keys.iter().map(|k| k.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&records(dir)), ids(&before));

    let only_ann = format!("Ann,{ANN}\n");
    let flags = ["--ai", "--prune", "--yes"];
    imported(
        dir,
        &only_ann,
        &flags,
        "0 added, 1 already there, 1 revoked, 0 still revoked",
    );
    closed_as_revoked(&mut ben).await;
    assert!(connect(s.addr(), Some(BEN)).await.is_err());
    dictate(&mut ann, 1, 300).await;

    // Listed again: the same key as before.
    imported(
        dir,
        &both,
        &flags,
        "1 added, 1 already there, 0 revoked, 0 still revoked",
    );
    assert!(connect(s.addr(), Some(BEN)).await.is_ok());
    assert_eq!(ids(&records(dir)), ids(&before));
    s.kill();
}

#[test]
fn an_import_leaves_keys_added_another_way_and_an_admins_revoke_alone() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write_config(dir);
    run(dir, &["keys", "list"]); // imports the owner's token
    let (_, phone) = cli(dir).add("phone", false).unwrap();
    let (_, old) = cli(dir).add("old", false).unwrap();
    let device = "synthetic-device-id-0001";
    cli(dir).sign_in(device, "tablet").unwrap();
    cli(dir).revoke("old", false).unwrap();
    let others = records(dir);
    assert_eq!(others.len(), 4);

    let three = format!("ann,{ANN}\nben,{BEN}\neve,{EVE}\n");
    imported(
        dir,
        &three,
        &[],
        "3 added, 0 already there, 0 revoked, 0 still revoked",
    );
    cli(dir).revoke("ben", false).unwrap();
    // Everybody's own keys in the list, too: known, and as they were.
    let all = format!("{three}x,{TOKEN}\ny,{phone}\nz,{old}\n");
    let flags = ["--ai", "--prune", "--yes"];
    imported(
        dir,
        &all,
        &flags,
        "0 added, 4 already there, 0 revoked, 2 still revoked",
    );
    assert_eq!(records(dir)[..4], others);
    assert!(!named(dir, "ben").active());

    // An admin's revoke outlives a list without the key; --prune's doesn't.
    let ann = format!("ann,{ANN}\n");
    imported(
        dir,
        &ann,
        &flags,
        "0 added, 1 already there, 1 revoked, 0 still revoked",
    );
    assert_eq!(records(dir)[..4], others);
    imported(
        dir,
        &three,
        &[],
        "1 added, 1 already there, 0 revoked, 1 still revoked",
    );
    assert!(named(dir, "eve").active() && !named(dir, "ben").active());
}

#[test]
fn a_bad_line_changes_nothing_and_only_its_number_is_shown() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write_config(dir);
    imported(
        dir,
        &hashed("ann", ANN),
        &[],
        "1 added, 0 already there, 0 revoked, 0 still revoked",
    );
    let before = std::fs::read(dir.join("state").join(KEYS_FILE)).unwrap();
    let half = &sha256_hex(EVE)[..40];
    for (bad, why) in [
        (EVE.to_string(), "expected name,key"),
        (
            format!("eve,{EVE},eve.long.address@example.com"),
            "one comma",
        ),
        (hashed("Eve, desk", EVE), "one comma"),
        ("name,key".into(), "shorter than 16"),
        ("key_alias,token".into(), "shorter than 16"),
        (format!("eve,{}", sha256_hex(EVE)), "put sha256: before"),
        (
            format!("eve,sha-256:{}", sha256_hex(EVE)),
            "put sha256: before",
        ),
        (
            format!("eve,SHA256={}", sha256_hex(EVE)),
            "put sha256: before",
        ),
        ("eve,sk-short-1234".into(), "shorter than 16"),
        (format!("eve,sha256:{half}"), "64 hex"),
        (
            format!("eve,SHA256:{half}zzzzzzzzzzzzzzzzzzzzzzzz"),
            "64 hex",
        ),
        (format!("eve,Bearer {EVE}"), "a space"),
        (format!("eve,\"{EVE}\""), "a quote"),
        (format!("eve,{EVE}é"), "another character"),
    ] {
        for flags in [&[][..], &["--prune", "--yes"]] {
            let (ok, err) = import(dir, &format!("ben,{BEN}\n\n{bad}\n"), flags);
            assert!(!ok && err.contains("nothing changed: line 3: "), "{err}");
            assert!(err.contains(why), "{why}: {err}");
            assert!(!err.contains("sk-") && !err.contains(half), "{err}");
        }
    }
    // A key typed where the file belongs, and no admin keys.
    let (ok, _, err) = run(dir, &["keys", "import", EVE]);
    assert!(
        !ok && err.contains("can't read the list") && !err.contains(EVE),
        "{err}"
    );
    let (ok, err) = import(dir, &format!("eve,{EVE}"), &["--admin"]);
    assert!(!ok && err.contains("expected"), "{err}");
    let after = std::fs::read(dir.join("state").join(KEYS_FILE)).unwrap();
    assert!(before == after, "keys.json changed");
}

#[test]
fn prune_asks_first_and_refuses_an_empty_list() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write_config(dir);
    let two = format!("ann,{ANN}\nben,{BEN}\n");
    imported(
        dir,
        &two,
        &[],
        "2 added, 0 already there, 0 revoked, 0 still revoked",
    );
    let before = records(dir);
    for empty in ["", "\n \n"] {
        let (ok, err) = import(dir, empty, &["--prune", "--yes"]);
        assert!(!ok && err.contains("the list is empty"), "{err}");
    }
    // The list came through stdin, so there is nobody to ask.
    let ann_eve = format!("ann,{ANN}\neve,{EVE}\n");
    let (ok, err) = import(dir, &ann_eve, &["--prune"]);
    assert!(
        !ok && err.contains("nothing changed") && err.contains("--yes"),
        "{err}"
    );
    assert_eq!(records(dir), before);
    // Nothing to revoke: no question.
    imported(
        dir,
        &two,
        &["--prune"],
        "0 added, 2 already there, 0 revoked, 0 still revoked",
    );

    #[cfg(target_os = "linux")]
    {
        let list = dir.join("list");
        std::fs::write(&list, &ann_eve).unwrap();
        let args = ["keys", "import", list.to_str().unwrap(), "--prune"];
        let (ok, out) = on_a_terminal(dir, &args, "n\n", || {});
        assert!(!ok && out.contains("nothing changed"), "{out}");
        assert_eq!(records(dir), before);
        let (ok, out) = on_a_terminal(dir, &args, "y\n", || {});
        assert!(ok && out.contains("no longer in the list: 1 "), "{out}");
        let counts = "1 added, 1 already there, 1 revoked, 0 still revoked";
        assert!(out.contains(counts), "{out}");
        assert!(!named(dir, "ben").active() && named(dir, OWNER).active());
    }
}

/// Looking for each one's free number from 2 on would take minutes.
#[test]
fn five_thousand_keys_without_a_name_get_one_each() {
    let d = tempfile::tempdir().unwrap();
    let key = |n: usize| format!("sk-LEAKCHECK-{n:010}");
    let list: String = (0..5000).map(|n| hashed("", &key(n)) + "\n").collect();
    let store = cli(d.path());
    let n = store.import(&read_list(&list).unwrap(), false, false);
    assert_eq!(n.unwrap().added, 5000);
    let names = records(d.path()).into_iter().map(|k| k.name);
    assert_eq!(names.collect::<HashSet<_>>().len(), 5000);
    assert!(store.authenticate(&key(4999)).is_some());
}

/// `revoke` makes a pruned key an admin's: no list brings it back.
#[tokio::test(flavor = "multi_thread")]
async fn a_pruned_key_can_be_revoked_for_good() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write_config(dir);
    let s = start(file_cfg(dir)).await;
    let three = format!("ann,{ANN}\nben,{BEN}\neve,{EVE}\n");
    let prune = ["--prune", "--yes"];
    imported(
        dir,
        &three,
        &[],
        "3 added, 0 already there, 0 revoked, 0 still revoked",
    );
    let ann = format!("ann,{ANN}\n");
    imported(
        dir,
        &ann,
        &prune,
        "0 added, 1 already there, 2 revoked, 0 still revoked",
    );
    // By name with the CLI, by id as the admin API does.
    let (ok, _, err) = run(dir, &["keys", "revoke", "ben"]);
    assert!(ok && err.contains(&named(dir, "ben").id), "{err}");
    let eve = named(dir, "eve").id;
    let api = s.keys().unwrap();
    assert_eq!(api.revoke_id(&eve, false).unwrap().id, eve);
    imported(
        dir,
        &three,
        &prune,
        "0 added, 1 already there, 0 revoked, 2 still revoked",
    );
    for key in [BEN, EVE] {
        assert_eq!(http_get(s.addr(), "/v1/whoami", Some(key)).await.0, 401);
    }
    // Now they are like any other revoked key.
    assert!(api.revoke_id(&eve, false).is_err());
    let (ok, _, err) = run(dir, &["keys", "revoke", "ben"]);
    assert!(!ok && err.contains("no active key"), "{err}");
    s.kill();
}

/// Names come from another system: one may be the id of somebody's key.
#[test]
fn revoke_by_id_takes_no_key_that_is_named_like_it() {
    let d = tempfile::tempdir().unwrap();
    let store = cli(d.path());
    let (phone, _) = store.add("phone", false).unwrap();
    let list = read_list(&format!("{},{EVE}\nann,{ANN}\nann,{BEN}", phone.id)).unwrap();
    store.import(&list, false, false).unwrap();
    let eve = store.authenticate(EVE).unwrap();
    assert_eq!(eve.name, phone.id);
    assert_eq!(store.revoke(&phone.id, false).unwrap().id, phone.id);
    // Also when that one is revoked already.
    assert!(store.revoke(&phone.id, false).is_err());
    assert_eq!(store.revoke(&eve.id, false).unwrap().id, eve.id);

    // An active key wins over a pruned one with the same name.
    let old = named(d.path(), "ann").id;
    let new = read_list("ann,sk-LEAKCHECK-ann-000009").unwrap();
    store.import(&new, false, true).unwrap();
    assert_ne!(store.revoke("ann", false).unwrap().id, old);
    assert_eq!(store.revoke("ann", false).unwrap().id, old);
}

/// The script in the docs, as it stands there, against a LiteLLM that pages.
#[cfg(target_os = "linux")]
#[test]
fn the_litellm_example_imports_every_page_or_nothing() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write_config(dir);
    let docs = include_str!("../../../docs/server-advanced.md");
    let blocks = docs.split("```sh\n").skip(1);
    let mut blocks = blocks.map(|b| b.split("```").next().unwrap());
    let block = blocks.find(|b| b.contains("/key/list")).unwrap();
    assert!(block.starts_with("#!/bin/sh\n"), "{block}");
    std::fs::write(dir.join("keys.sh"), block).unwrap();
    // `murmur-server` on the PATH, with this test's config.
    let bin = dir.join("murmur-server");
    let exe = env!("CARGO_BIN_EXE_murmur-server");
    let config = dir.join("config.toml");
    let wrapper = format!(
        "#!/bin/sh\nexec '{exe}' \"$@\" --config '{}'\n",
        config.display()
    );
    std::fs::write(&bin, wrapper).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    // The first page is full, the last five keys come on the second.
    let key = |n: usize| format!("sk-LEAKCHECK-{n:04}");
    let mut keys: Vec<_> = (0..105)
        .map(|n| json!({"token": sha256_hex(&key(n)), "key_alias": format!("user-{n}"), "blocked": null, "expires": null}))
        .collect();
    keys[1]["key_alias"] = json!("Ann \"desk\" O'Neil, Haifa");
    keys[2]["key_alias"] = json!(null);
    keys[3]["expires"] = json!("2999-01-02T03:04:05.123000Z");
    keys[4]["expires"] = json!("2999-01-02T03:04:05Z");
    keys[5]["expires"] = json!("2020-01-02T03:04:05.123000Z");
    keys[101]["key_alias"] = json!(format!("x\nroot,{EVE}"));
    keys[102]["key_alias"] = json!("");
    keys[103]["blocked"] = json!(true);
    keys[104]["blocked"] = json!(false);
    const ADMIN: &str = "sk-LEAKCHECK-admin";
    let now = Arc::new(Mutex::new(""));
    let state = now.clone();
    let litellm = MockServer::start(move |r, _| {
        let q = |k: &str| r.query_all(k).pop().unwrap_or_default();
        let admin = match r.header("authorization") {
            Some(a) if a == format!("Bearer {ADMIN}") => true,
            Some("Bearer sk-LEAKCHECK-user") => false,
            _ => return Reply::raw(401, "{}"),
        };
        if r.path() == "/config/list" {
            assert_eq!(q("config_type"), "general_settings");
            return Reply::raw(if admin { 200 } else { 400 }, "[]");
        }
        assert_eq!(
            (r.path(), q("return_full_object").as_str()),
            ("/key/list", "true")
        );
        let (page, size): (usize, usize) = (q("page").parse().unwrap(), q("size").parse().unwrap());
        assert!(size <= 100);
        let mut keys = keys.clone();
        match *state.lock().unwrap() {
            "no keys" => keys.clear(),
            "page 2 fails" if page == 2 => return Reply::raw(500, "{}"),
            "one deleted" if page == 2 => drop(keys.remove(0)),
            _ => {}
        }
        // Anybody else's own keys, with a 200.
        if !admin {
            keys.truncate(1);
        }
        let on_page: Vec<_> = keys.iter().skip((page - 1) * size).take(size).collect();
        let pages = keys.len().div_ceil(size);
        Reply::json(
            200,
            json!({"keys": on_page, "total_count": keys.len(), "current_page": page, "total_pages": pages}),
        )
    });
    let script = |admin_key: &str| {
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let out = Command::new("sh")
            .arg(dir.join("keys.sh"))
            .env("PATH", path)
            .env("LITELLM_URL", litellm.url(""))
            .env("LITELLM_ADMIN_KEY", admin_key)
            .env_remove("STATE_DIRECTORY")
            .stdin(Stdio::null())
            .output()
            .expect("sh, curl and jq");
        let said = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(said).unwrap())
    };
    let (ok, said) = script(ADMIN);
    assert!(ok && said.contains("103 added, 0 already there"), "{said}");
    let store = cli(dir);
    let name = |n: usize| store.authenticate(&key(n)).unwrap().name;
    assert_eq!(name(0), "user-0");
    assert_eq!(name(1), "Ann-desk-O-Neil-Haifa");
    assert_eq!(
        (name(2), name(102)),
        ("imported".into(), "imported-2".into())
    );
    // One key, whatever its alias says.
    assert!(name(101).starts_with("x-root-"), "{}", name(101));
    assert!(store.authenticate(EVE).is_none());
    assert_eq!(
        (name(3), name(4), name(104)),
        ("user-3".into(), "user-4".into(), "user-104".into())
    );
    for (n, why) in [(5, "expired"), (103, "blocked")] {
        assert!(store.authenticate(&key(n)).is_none(), "{why}");
    }
    assert!(records(dir).iter().all(|k| k.ai_key || k.name == OWNER));

    // Nobody loses their key because of an answer that isn't everybody's list.
    let before = records(dir);
    for (state, admin_key, why) in [
        ("", "sk-LEAKCHECK-user", "no proxy admin's key"),
        ("", "wrong", "no proxy admin's key"),
        ("page 2 fails", ADMIN, "500"),
        ("one deleted", ADMIN, "the keys changed meanwhile"),
        ("no keys", ADMIN, "the list is empty"),
    ] {
        *now.lock().unwrap() = state;
        let (ok, said) = script(admin_key);
        assert!(
            !ok && said.contains(why) && !said.contains("already there"),
            "{said}"
        );
        assert_eq!(records(dir), before, "{state} {admin_key}");
    }
}

#[test]
fn neither_a_list_nor_a_key_record_shows_a_hash() {
    let d = tempfile::tempdir().unwrap();
    write_config(d.path());
    imported(
        d.path(),
        &hashed("ann", ANN),
        &[],
        "1 added, 0 already there, 0 revoked, 0 still revoked",
    );
    let shown = format!("{:?}", cli(d.path()).list());
    assert!(shown.contains("ann") && shown.contains(OWNER), "{shown}");
    for key in [ANN, TOKEN] {
        assert!(!shown.contains(&sha256_hex(key)), "{shown}");
    }
    let e = read_list(&format!("ann,{ANN}\neve;{EVE}")).err().unwrap();
    assert!(e.starts_with("line 2: ") && !e.contains("sk-"), "{e}");
}
