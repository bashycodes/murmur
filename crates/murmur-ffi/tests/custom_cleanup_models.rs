//! D52 `json_api::custom_cleanup_models` (`nativeCustomCleanupModels`):
//! `{"models": [...]}` from a fake OpenAI-compatible server, the typed key
//! sent as bearer, `{"error", "message"}` without the key or URL.
#![cfg(feature = "cloud")]

use murmur_cloud::testing::{MockServer, Reply};
use murmur_ffi::json_api::{custom_cleanup_models, load_models, open_router, set_cloud_key_for};

#[test]
fn lists_models_and_reports_errors_without_secrets() {
    let srv = MockServer::fixed(Reply::json(
        200,
        serde_json::json!({"data": [{"id": "gpt-4o-mini"}, {"id": "Llama-3.1-8B"}]}),
    ));
    let v: serde_json::Value = serde_json::from_str(&custom_cleanup_models(
        None,
        &srv.url(""),
        Some("sk-ffi-LEAKCHECK-01".into()),
    ))
    .unwrap();
    assert_eq!(
        v["models"],
        serde_json::json!(["Llama-3.1-8B", "gpt-4o-mini"])
    );
    assert_eq!(
        srv.requests()[0].header("authorization"),
        Some("Bearer sk-ffi-LEAKCHECK-01")
    );
    let srv = MockServer::fixed(Reply::json(401, serde_json::json!({"error": "nope"})));
    let out = custom_cleanup_models(None, &srv.url("/v1"), Some("sk-ffi-LEAKCHECK-02".into()));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["error"], "auth_failed");
    assert!(
        !out.contains("LEAKCHECK") && !out.contains("127.0.0.1"),
        "{out}"
    );
    let v: serde_json::Value =
        serde_json::from_str(&custom_cleanup_models(None, "not a url", None)).unwrap();
    assert_eq!(v["error"], "connect_failed");
}

/// D228: the router's settings name another AI server than the key does, as
/// after an engine load during which both changed.
#[test]
fn the_saved_key_reaches_only_the_server_it_was_saved_for() {
    let srv = MockServer::fixed(Reply::json(200, serde_json::json!({"data": []})));
    let key_for = srv.url("/v1");
    // Another host of the same machine.
    let in_settings = key_for.replace("127.0.0.1", "localhost");
    let cfg = serde_json::json!({
        "allow_server": false,
        "allow_client": true,
        "cloud": {"schema": 2, "custom_cleanup": {
            "base_url": in_settings, "model": "m", "consent_host": "localhost", "consent_at_ms": 1,
        }},
    });
    let core = load_models(r#"{"asr_backend":{"mock":{"text":"x"}}}"#).unwrap();
    let h = open_router(&cfg.to_string(), Some(core)).unwrap();
    let to = serde_json::json!({"adapter": "custom", "base_url": key_for}).to_string();
    set_cloud_key_for(&h, &to, Some("sk-ffi-LEAKCHECK-03".into())).unwrap();
    let sent = |url: &str| {
        let out = custom_cleanup_models(Some(&h), url, None);
        assert_eq!(out, r#"{"models":[]}"#);
        let r = srv.requests().pop().unwrap();
        r.header("authorization").map(str::to_string)
    };
    assert_eq!(sent(&in_settings), None);
    assert_eq!(sent(&key_for).unwrap(), "Bearer sk-ffi-LEAKCHECK-03");
}

#[test]
fn address_is_normalised_by_the_router() {
    use murmur_ffi::json_api::custom_cleanup_address;
    let v: serde_json::Value = serde_json::from_str(&custom_cleanup_address(
        " http://[2001:DB8::0:1]:4000/ ",
        "m-1",
    ))
    .unwrap();
    assert_eq!(v["url"], "http://[2001:db8::1]:4000/v1");
    assert_eq!(v["host"], "2001:db8::1");
    assert_eq!(v["model_ok"], true);
    let v: serde_json::Value =
        serde_json::from_str(&custom_cleanup_address("http://x/v1?k=1", "two words")).unwrap();
    assert_eq!(v["error"], "bad_base_url");
    assert_eq!(v["model_ok"], false);
    assert!(v.get("host").is_none());
}
