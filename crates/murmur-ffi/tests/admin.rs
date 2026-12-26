//! D39 admin API through murmur-ffi (feature `admin`): the JSON layer against
//! a real in-process murmur-server, and (with `jni`) a real JVM driving the
//! `dev.murmur.admin.NativeAdmin` exports. The JVM test skips when no
//! `java` is on PATH.
#![cfg(feature = "admin")]

use std::path::PathBuf;
use std::process::Command;

use murmur_ffi::{admin_api, org_api};

const TOKEN: &str = "admin-test-token-0123456789abcdef";

struct InProcessServer {
    addr: std::net::SocketAddr,
    handle: murmur_server::ServerHandle,
    _rt: tokio::runtime::Runtime,
}

impl InProcessServer {
    fn start() -> Self {
        Self::start_with(|_| {})
    }

    fn start_with(tweak: impl FnOnce(&mut murmur_server::config::Config)) -> Self {
        use murmur_core::config::{AsrBackend, ModelConfig};
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        // A token without state_dir = in-memory keys; the token is admin key `owner`.
        let cfg = murmur_server::config::Config {
            bind: vec!["127.0.0.1:0".into()],
            token: Some(TOKEN.into()),
            model: ModelConfig {
                asr_backend: AsrBackend::Mock { text: "x".into() },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut cfg = cfg;
        // The default is this machine's own library, and the server reads every byte of it.
        cfg.library.dir = Some("/nonexistent".into());
        tweak(&mut cfg);
        let handle = rt.block_on(async {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            murmur_server::serve(cfg, vec![l])
                .await
                .expect("server starts")
        });
        Self {
            addr: handle.addr(),
            handle,
            _rt: rt,
        }
    }

    /// The `ServerConfig` JSON Android sends (`DevSettings.toServerConfigJson`).
    fn cfg(&self, token: &str) -> String {
        serde_json::json!({
            "host": self.addr.ip().to_string(), "port": self.addr.port(), "tls": false,
            "tls_pin_sha256": null, "token": token, "connect_timeout_ms": 1500,
            "commit_timeout_base_ms": 3000, "health_ttl_s": 30,
        })
        .to_string()
    }
}

fn json(line: &str) -> serde_json::Value {
    serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))
}

#[test]
fn json_api_round_trip() {
    let s = InProcessServer::start();
    let cfg = s.cfg(TOKEN);
    let me = json(&admin_api::whoami(&cfg));
    assert_eq!(me["ok"], true, "{me}");
    assert_eq!(me["value"]["admin"], true, "{me}");
    let created = json(&admin_api::create_key(&cfg, " phone ", false));
    assert_eq!(created["ok"], true, "{created}");
    assert_eq!(created["value"]["key"]["name"], "phone");
    let secret = created["value"]["secret"].as_str().unwrap().to_owned();
    assert_eq!(secret.len(), 43);
    let list = json(&admin_api::list_keys(&cfg));
    let keys = list["value"]["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 2, "{list}");
    assert!(keys.iter().all(|k| k.get("secret").is_none()), "{list}");
    assert!(keys
        .iter()
        .any(|k| k["current"] == true && k["id"] == me["value"]["id"]));
    assert!(
        keys[0]["downloads"].is_number(),
        "D40 download stats: {list}"
    );
    let phone = s.cfg(&secret);
    assert_eq!(json(&admin_api::whoami(&phone))["value"]["admin"], false);
    assert_eq!(json(&admin_api::list_keys(&phone))["code"], "forbidden");
    assert_eq!(
        json(&admin_api::create_key(&cfg, "phone", false))["code"],
        "name_taken"
    );
    let me_id = me["value"]["id"].as_str().unwrap();
    assert_eq!(
        json(&admin_api::revoke_key(&cfg, me_id))["code"],
        "last_admin"
    );
    let id = created["value"]["key"]["id"].as_str().unwrap();
    let r = json(&admin_api::revoke_key(&cfg, id));
    assert!(r["value"]["key"]["revoked"].is_number(), "{r}");
    assert_eq!(json(&admin_api::whoami(&phone))["code"], "unauthorized");
}

/// The team dictionary through the JSON layer: an admin adds, a user's
/// refresh downloads and caches, the next refresh is unchanged (304), a
/// user can't edit, and the cache is read without the network.
#[test]
fn team_dictionary_round_trip() {
    let s = InProcessServer::start();
    let d = tempfile::tempdir().unwrap();
    let admin_cache = d.path().join("admin.json");
    let user_cache = d.path().join("user.json");
    let (ac, uc) = (admin_cache.to_str().unwrap(), user_cache.to_str().unwrap());
    let cfg = s.cfg(TOKEN);
    let added = json(&admin_api::team_dictionary_add(
        &cfg, ac, " zephyr ", "Zephyr",
    ));
    assert_eq!(
        added["value"]["entries"],
        serde_json::json!([{"word":"zephyr","replacement":"Zephyr"}]),
        "{added}"
    );
    json(&admin_api::team_dictionary_add(&cfg, ac, "Quillon", ""));
    let secret = json(&admin_api::create_key(&cfg, "phone", false))["value"]["secret"]
        .as_str()
        .unwrap()
        .to_owned();
    let phone = s.cfg(&secret);
    let r = json(&admin_api::team_dictionary_refresh(&phone, uc));
    assert_eq!(r["value"]["changed"], true, "{r}");
    assert_eq!(r["value"]["entries"].as_array().unwrap().len(), 2, "{r}");
    assert!(r["value"].get("error").is_none(), "{r}");
    let r = json(&admin_api::team_dictionary_refresh(&phone, uc));
    assert_eq!(r["value"]["changed"], false, "{r}");
    let cached = json(&admin_api::team_dictionary_cached(&phone, uc));
    assert_eq!(cached["value"]["entries"][1]["word"], "Quillon");
    assert_eq!(
        json(&admin_api::team_dictionary_add(&phone, uc, "Brixwell", ""))["code"],
        "forbidden"
    );
    assert_eq!(
        json(&admin_api::team_dictionary_remove(&phone, uc, "Quillon"))["code"],
        "forbidden"
    );
    let r = json(&admin_api::team_dictionary_remove(&cfg, ac, "ZEPHYR"));
    assert_eq!(r["value"]["entries"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(
        json(&admin_api::team_dictionary_remove(&cfg, ac, "ZEPHYR"))["code"],
        "not_found"
    );
    let r = json(&admin_api::team_dictionary_refresh(&phone, uc));
    assert_eq!(r["value"]["changed"], true, "{r}");
}

fn plugins_text(name: &str) -> String {
    serde_json::json!({"format": "murmur-plugins", "version": 1, "voice_actions": {"v": 1, "items": [
        {"id": "va_1", "name": name, "enabled": true, "trigger": {"kind": "hold", "chord": ""},
         "entry": ["s"], "steps": [{"id": "s", "kind": "popup", "next": []}]}]}})
    .to_string()
}

/// D224 through the JSON layer: none, a file, and the cached copy, asked for
/// or because the server is gone.
#[test]
fn server_plugins() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("plugins.json");
    let cache = d.path().join("cache.json");
    let cache = cache.to_str().unwrap();
    let s = InProcessServer::start_with(|c| c.plugins = Some(file.clone()));
    let cfg = s.cfg(TOKEN);
    let ask = |fetch: bool| json(&admin_api::server_plugins(&cfg, cache, fetch));
    let names = |r: &serde_json::Value| {
        let va = murmur_core::plugins_file::read(r["value"]["file"].as_str().unwrap()).unwrap();
        va.items.into_iter().map(|a| a.name).collect::<Vec<_>>()
    };
    let r = ask(true);
    assert_eq!(r["value"]["error"]["code"], "not_found", "{r}");
    assert!(names(&r).is_empty(), "{r}");
    std::fs::write(&file, plugins_text("Add a task")).unwrap();
    assert!(names(&ask(false)).is_empty(), "not fetched yet");
    let r = ask(true);
    assert_eq!(
        (names(&r), r["value"].get("error")),
        (vec!["Add a task".into()], None)
    );
    drop(s);
    assert_eq!(names(&ask(false)), ["Add a task"]);
    let r = ask(true);
    assert_eq!(names(&r), ["Add a task"]);
    assert_eq!(r["value"]["error"]["code"], "connect_failed", "{r}");
    let r = json(&admin_api::server_plugins(&cfg, " ", true));
    assert_eq!(r["code"], "bad_request");
}

/// D237 through the JSON layer: the server says that the typed Murmur key is for
/// its AI server too, whose address is ready to save. Another key's isn't.
#[test]
fn org_connect_says_what_the_key_is_for() {
    const BOTH: &str = "sk-LEAKCHECK-both-7a31";
    const PLAIN: &str = "sk-LEAKCHECK-plain-7a31";
    let s = InProcessServer::start_with(|c| c.ai_url = Some("http://127.0.0.1:9/".into()));
    let keys = s.handle.keys().unwrap();
    for (key, ai) in [(BOTH, true), (PLAIN, false)] {
        let list = murmur_server::keys::read_list(&format!("ann,{key}")).unwrap();
        keys.import(&list, ai, false).unwrap();
    }
    let ask = |key: &str| {
        json(&org_api::call(
            &serde_json::json!({
                "do": "connect", "to": json(&s.cfg("")), "saved": json(&s.cfg("")), "saved_ai": "", "ai_key_saved": false,
                "form": {"address": "x", "key": key},
            })
            .to_string(),
        ))
    };
    for (key, ai_key) in [
        (BOTH, serde_json::json!(BOTH)),
        (PLAIN, serde_json::Value::Null),
    ] {
        let r = ask(key);
        let v = &r["value"];
        assert!(v["token"] == key && v["ai_key"] == ai_key, "{key}");
        assert_eq!(v["ai_line"], "AI server: 127.0.0.1, unencrypted");
        assert_eq!(v["ai_url"], "http://127.0.0.1:9/v1");
    }
    for (key, code) in [
        ("sk-LEAKCHECK-somebody-elses", "unauthorized"),
        ("sk-LEAKCHECK with a space", "bad_request"),
    ] {
        let r = ask(key);
        assert!(
            r["code"] == code && !r.to_string().contains("LEAKCHECK"),
            "{r}"
        );
    }
}

/// D237: after step 1 saved the key for the AI server too. The note is one line
/// that holds neither the key nor the address.
#[cfg(feature = "cloud")]
#[test]
fn org_tests_the_ai_server() {
    use murmur_cloud::testing::{MockServer, Reply};
    let ai = MockServer::start(|r, _| match r.header("authorization") {
        Some("Bearer sk-LEAKCHECK-good") => Reply::json(200, serde_json::json!({"data": []})),
        _ => Reply::raw(401, "LEAKCHECK said by the server"),
    });
    let url = ai.url("/v1");
    let note = |key: &str| {
        let r = serde_json::json!({"do": "test_ai", "url": url, "key": key});
        json(&org_api::call(&r.to_string()))["value"]["note"].clone()
    };
    assert_eq!(note("sk-LEAKCHECK-good"), "");
    assert_eq!(
        note("sk-LEAKCHECK-bad"),
        "AI server test failed: the server rejected the key, or needs one. Tell your admin."
    );
    drop(ai);
    assert_eq!(
        note("sk-LEAKCHECK-good"),
        "AI server test failed: cannot reach the server. Tell your admin."
    );
}

/// D225 through the JSON layer: the calls of "Set up with my organization" in
/// the app's order, and nothing of the typed key in any answer or error.
#[test]
fn org_calls_set_a_phone_up() {
    use serde_json::{json as j, Value};
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("org-setup.toml");
    let state = d.path().join("organization.json");
    let s = InProcessServer::start_with(|c| c.org_setup = Some(file.clone()));
    let call = |v: Value| {
        let r = org_api::call(&v.to_string());
        assert!(!r.contains("LEAKCHECK"), "{r}");
        json(&r)
    };
    let cfg = |token: &str| json(&s.cfg(token));
    let connect = |key: &str, saved: &str| {
        call(j!({
            "do": "connect", "to": cfg(""), "saved": cfg(saved), "saved_ai": "", "ai_key_saved": false,
            "form": {"address": "x", "key": key},
        }))
    };
    let next = |again: bool| {
        call(j!({
            "do": "next", "server": cfg(TOKEN), "state": state, "again": again,
            "now": {"speech": "device", "cleanup": "off"},
            "runs": {"speech": ["device", "server"], "cleanup": ["own_ai"]},
        }))
    };
    let view_of = |server: Value| {
        let v = j!({"do": "view", "server": server, "host": "https://h", "state": state});
        call(v)["value"].clone()
    };
    let view = || view_of(cfg(TOKEN));

    let r = call(j!({"do": "split", "address": " https://murmur.example.lan:8080/ "}));
    assert_eq!(
        r["value"],
        j!({"host": "https://murmur.example.lan", "port": 8080})
    );
    assert_eq!(connect("", "")["message"], "Type your Murmur key.");
    assert_eq!(connect("sk-LEAKCHECK-bad-key", "")["code"], "unauthorized");
    let r = connect(TOKEN, "");
    assert_eq!(r["value"]["token"], TOKEN, "{r}");
    assert_eq!(
        (&r["value"]["ai_key"], &r["value"]["ai_line"]),
        (&Value::Null, &j!(""))
    );
    assert_eq!(connect("", TOKEN)["ok"], true, "the saved key is enough");

    // No setup is no setup, never "applied".
    assert_eq!(next(false)["code"], "no_setup");
    assert_eq!(view()["applied"], false);
    std::fs::write(
        &file,
        "name = \"Example Org\"\n[engines]\nspeech = \"own_ai\"\ncleanup = \"own_ai\"\n\
         meetings = \"server\"\n[speech_model_source]\nlibrary = \"m\"\n",
    )
    .unwrap();
    let r = next(false);
    let v = &r["value"];
    assert_eq!(v["applies"], true, "{r}");
    // The engines this app has, and only what changes.
    assert_eq!(v["engines"], j!({"cleanup": "own_ai"}));
    assert_eq!(view()["applied"], false, "not before the app saved it");
    let applied = j!({"do": "applied", "server": cfg(TOKEN), "state": state, "setup": v["setup"]});
    assert_eq!(call(applied)["ok"], true);
    assert_eq!(
        view(),
        j!({
            "address": format!("https://h:{}", s.addr.port()), "applied": true,
            "name": "Example Org", "model_pending": true,
        })
    );
    // Another server typed by hand since: nothing of this setup is open there.
    let mut other = cfg(TOKEN);
    other["host"] = "192.0.2.9".into();
    let v = view_of(other);
    assert_eq!(
        (&v["applied"], &v["model_pending"]),
        (&j!(false), &j!(false)),
        "{v}"
    );
    assert_eq!(next(false)["value"]["applies"], false, "once");
    assert_eq!(next(true)["value"]["applies"], true, "again when asked");
    assert_eq!(call(j!({"do": "installed", "state": state}))["ok"], true);
    assert_eq!(view()["model_pending"], false);
    // The app's settings are back to its defaults: not applied.
    assert_eq!(call(j!({"do": "forget", "state": state}))["ok"], true);
    assert_eq!((&view()["applied"], &view()["name"]), (&j!(false), &j!("")));
    assert_eq!(next(false)["value"]["applies"], true);

    // A key for one address: not for the same host without its https://.
    let ai =
        j!({"base_url": "https://10.0.0.5/v1", "consent_host": "10.0.0.5", "consent_at_ms": 1});
    let r = call(j!({"do": "move_ai", "custom": ai, "url": "http://10.0.0.5:4000"}));
    assert_eq!(r["value"]["consent_host"], "", "{r}");
    for bad in [
        "not json",
        r#"{"do":"connect","form":"sk-LEAKCHECK"}"#,
        r#"{"do":"sk-LEAKCHECK"}"#,
    ] {
        let r = org_api::call(bad);
        assert_eq!(json(&r)["code"], "bad_request");
        assert!(!r.contains("LEAKCHECK"), "{r}");
    }
}

/// D234 through the JSON layer: the question about a public `http://` AI
/// server, its yes, and the app's own AI server, which isn't asked about.
#[test]
fn org_connect_asks_about_an_unencrypted_ai_server() {
    use serde_json::json as j;
    let ai = "http://203.0.113.5:4000/v1";
    let s = InProcessServer::start_with(|c| c.ai_url = Some(ai.into()));
    let connect = |yes: &str, saved_ai: &str| {
        let r = j!({
            "do": "connect", "to": json(&s.cfg("")), "saved": json(&s.cfg("")), "saved_ai": saved_ai, "ai_key_saved": false,
            "form": {"address": "x", "key": TOKEN, "ai_plain_ok": yes},
        });
        json(&org_api::call(&r.to_string()))
    };
    for (yes, saved_ai) in [
        ("", ""),
        ("http://203.0.113.5:4001/v1", "https://203.0.113.5:4000/v1"),
    ] {
        let r = connect(yes, saved_ai);
        assert_eq!((&r["code"], &r["message"]), (&j!("ai_plaintext"), &j!(ai)));
    }
    for (yes, saved_ai) in [(ai, ""), ("", ai)] {
        assert_eq!(connect(yes, saved_ai)["value"]["ai_url"], ai);
    }
}

/// D225: step 3 looks the model up in the server's library.
#[cfg(feature = "library")]
#[test]
fn org_model_comes_from_the_library() {
    let d = tempfile::tempdir().unwrap();
    let (file, lib) = (d.path().join("org-setup.toml"), d.path().join("lib"));
    let state = d.path().join("organization.json");
    std::fs::create_dir_all(lib.join("synthetic")).unwrap();
    std::fs::write(lib.join("synthetic/ggml-x.bin"), b"weights").unwrap();
    let tag = "kind = \"stt\"\ntitle = \"Synthetic\"\nengine = \"whisper\"\n";
    std::fs::write(lib.join("synthetic/model.toml"), tag).unwrap();
    std::fs::create_dir_all(lib.join("example-he")).unwrap();
    std::fs::write(lib.join("example-he/tokens.txt"), b"tokens").unwrap();
    let tag = "kind = \"hebrew\"\ntitle = \"Example Hebrew\"\nengine = \"parakeet\"\n";
    std::fs::write(lib.join("example-he/model.toml"), tag).unwrap();
    let s = InProcessServer::start_with(|c| {
        c.org_setup = Some(file.clone());
        c.library.dir = Some(lib);
        // The library's hash cache goes here, not in this user's own.
        c.state_dir = Some(d.path().join("state"));
    });
    let ask = |source: &str| {
        std::fs::write(&file, source).unwrap();
        std::fs::write(&state, r#"{"model_pending": true}"#).unwrap();
        let r = serde_json::json!({"do": "model", "server": json(&s.cfg(TOKEN)), "state": state});
        json(&org_api::call(&r.to_string()))
    };
    let library = "[speech_model_source]\nlibrary = \"synthetic\"\n";
    // The server reads its library on its own, after it has started.
    let t0 = std::time::Instant::now();
    while ask(library)["value"]["models"].as_array().map(Vec::len) != Some(2) {
        assert!(t0.elapsed().as_secs() < 20, "{}", ask(library));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let r = ask(library);
    assert_eq!(r["value"]["id"], "synthetic", "{r}");
    assert_eq!(r["value"]["models"][1]["title"], "Synthetic");
    // Hebrew on this phone: its models too, for the app to take one (D242).
    let hebrew = |top: &str| ask(&format!("{top}{library}"))["value"]["hebrew"].clone();
    let he = serde_json::json!(["example-he"]);
    let none = serde_json::json!([]);
    assert_eq!(r["value"]["hebrew"], none);
    assert_eq!(hebrew("languages = [\"en\", \"he\"]\n"), he);
    let elsewhere = "languages = [\"he\"]\n[engines]\nhebrew_speech = \"server\"\n";
    assert_eq!(hebrew(elsewhere), none);
    let gone = ask("[speech_model_source]\nlibrary = \"synthetik\"\n");
    assert_eq!(gone["message"], murmur_remote::org_connect::MODEL_GONE);
    // A folder is for PCs: the list, for the app to pick from.
    let r = ask("[speech_model_source]\nfolder = 'C:\\Models'\n");
    assert_eq!(r["value"]["id"], serde_json::Value::Null, "{r}");
    assert_eq!(r["value"]["models"].as_array().unwrap().len(), 2);
    // No longer named: nothing left to do.
    assert_eq!(
        ask("name = \"Example Org\"\n")["value"],
        serde_json::json!({})
    );
    assert!(std::fs::read_to_string(&state)
        .unwrap()
        .contains("\"model_pending\":false"));
}

/// D112: after a wrong key locks this address out, every admin call answers
/// `throttled` with the server's wait, even with the right key.
#[test]
fn a_locked_out_address_is_throttled_with_the_wait() {
    let s = InProcessServer::start_with(|c| {
        c.auth_throttle.max_failures = 1;
        c.auth_throttle.lockout_secs = 40;
        c.auth_throttle.exempt_loopback = false;
    });
    let wrong = json(&admin_api::whoami(&s.cfg("wrong-token-0123456789abcdef")));
    assert_eq!(wrong["code"], "unauthorized", "{wrong}");
    let r = json(&admin_api::list_keys(&s.cfg(TOKEN)));
    assert_eq!(
        (r["ok"].clone(), r["code"].clone()),
        (false.into(), "throttled".into()),
        "{r}"
    );
    let n = r["retry_after_s"].as_u64().expect("a wait");
    assert!(n > 30 && n <= 40, "{r}");
}

#[test]
fn contract_lists_every_admin_symbol() {
    let contract = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/murmur-android/JNI_CONTRACT.md"),
    )
    .unwrap();
    let want: std::collections::BTreeSet<&str> = contract
        .split('`')
        .filter(|w| w.starts_with("Java_dev_murmur_admin_NativeAdmin_native"))
        .collect();
    assert_eq!(want.len(), 11, "{want:?}");
    let src = include_str!("../src/jni_admin.rs");
    let have: std::collections::BTreeSet<&str> = src
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.starts_with("Java_"))
        .collect();
    assert_eq!(have, want);
}

#[cfg(feature = "jni")]
#[test]
fn jvm_admin_round_trip() {
    if Command::new("java").arg("-version").output().is_err() {
        eprintln!("SKIP: no java on PATH");
        return;
    }
    let mut features = vec!["jni", "admin"];
    if cfg!(feature = "cloud") {
        features.push("cloud");
    }
    let st = Command::new(env!("CARGO"))
        .args(["build", "-q", "-p", "murmur-ffi", "--lib", "--features"])
        .arg(features.join(","))
        .status()
        .unwrap();
    assert!(st.success());
    let exe = std::env::current_exe().unwrap();
    let lib_dir = exe.parent().unwrap().parent().unwrap().to_path_buf();
    let src =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/java/dev/murmur/admin/JniAdmin.java");
    let caches = tempfile::tempdir().unwrap();
    let plugins = caches.path().join("plugins.json");
    std::fs::write(&plugins, plugins_text("Add a task")).unwrap();
    let s = InProcessServer::start_with(|c| c.plugins = Some(plugins));
    let out = Command::new("java")
        .arg(format!("-Djava.library.path={}", lib_dir.display()))
        .arg("--enable-native-access=ALL-UNNAMED")
        .arg(&src)
        .arg(s.cfg(TOKEN))
        .arg(s.cfg("TOKEN"))
        .arg(caches.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let l: Vec<&str> = stdout.lines().collect();
    assert_eq!(l.len(), 17, "{stdout}");
    assert_eq!(json(l[0])["value"]["admin"], true, "{}", l[0]);
    assert_eq!(json(l[1])["value"]["keys"].as_array().unwrap().len(), 1);
    let (created, len) = l[2].rsplit_once(" LEN ").unwrap();
    assert_eq!(len, "43");
    let created = json(created);
    assert_eq!(created["value"]["secret"], "<SECRET>");
    assert_eq!(created["value"]["key"]["name"], "phone");
    assert_eq!(json(l[3])["value"]["admin"], false);
    assert_eq!(json(l[4])["code"], "forbidden");
    assert!(
        json(l[5])["value"]["key"]["revoked"].is_number(),
        "{}",
        l[5]
    );
    assert_eq!(json(l[6])["code"], "unauthorized");
    assert_eq!(json(l[7])["code"], "bad_request");
    assert_eq!(json(l[8])["code"], "bad_request");
    let one = serde_json::json!([{"word": "Quillon"}]);
    assert_eq!(json(l[9])["value"]["entries"], one, "{}", l[9]);
    assert_eq!(json(l[10])["value"]["entries"], one, "{}", l[10]);
    assert_eq!(json(l[10])["value"]["changed"], true, "{}", l[10]);
    assert_eq!(json(l[11])["value"]["entries"], one, "{}", l[11]);
    assert_eq!(json(l[12])["value"]["entries"], serde_json::json!([]));
    assert_eq!(json(l[13])["code"], "bad_request");
    let file = json(l[14])["value"]["file"].as_str().unwrap().to_owned();
    assert!(file.contains("Add a task"), "{}", l[14]);
    assert_eq!(json(l[15])["value"]["file"], file.as_str(), "cached");
    assert_eq!(json(l[16])["value"]["port"], 8080, "{}", l[16]);
}
