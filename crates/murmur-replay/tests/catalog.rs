//! The replay loads the live catalogue like the apps, so a model missing
//! from the baked snapshot still gets its reasoning-off control.

use murmur_cloud::testing::{override_base_url, MockServer, Reply};

#[test]
fn live_catalogue_reaches_the_cloud_cleaner() {
    const ID: &str = "vendor/new-thinker";
    let srv = MockServer::start(|r, _| {
        let data = if r.path().starts_with("/api/v1/models") {
            serde_json::json!([{
                "id": ID, "name": "New Thinker", "context_length": 32768,
                "pricing": {"prompt": "0.0000001", "completion": "0.0000004"},
                "architecture": {"input_modalities": ["text"], "output_modalities": ["text"]},
                "supported_parameters": ["reasoning", "include_reasoning", "max_completion_tokens"],
                "reasoning": {"mandatory": false, "supported_efforts": ["high", "low", "none"]}
            }])
        } else {
            serde_json::json!([])
        };
        Reply::json(200, serde_json::json!({ "data": data }))
    });
    let _base = override_base_url(&srv.url("/api/v1"));
    assert!(murmur_cloud::catalog::resolve(ID).is_none(), "not baked");
    assert_eq!(murmur_replay::load_live_catalog(None), Ok(1));
    let c = murmur_cloud::OpenRouterCleaner::new(
        murmur_cloud::CleanupSettings {
            model: ID.into(),
            ..Default::default()
        },
        murmur_router::SecretString::new("k"),
    );
    let info = c.model_info().expect("from the live catalogue");
    assert_eq!(info.reasoning_effort(), Some("none"));
}
