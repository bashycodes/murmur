//! The cleaner looks its model up on every request, so a catalogue that
//! arrives after it was built (first launch offline, a later refresh)
//! applies without rebuilding it. Own test binary: it registers the
//! process-wide catalogue store.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use murmur_cloud::catalog::{resolve, set_default_store};
use murmur_cloud::testing::Reply;
use murmur_cloud::{CatalogStore, CleanupSettings, OpenRouterCleaner};
use murmur_core::cleanup::{build_prompt, Cleaner};
use murmur_core::config::{CleanupLevel, FieldContext, Style};
use murmur_core::dictionary::Dictionary;
use murmur_router::SecretString;

const ID: &str = "vendor/late-thinker";

#[test]
fn catalogue_registered_after_the_cleaner_reaches_its_next_request() {
    let srv = mock(|r, _| {
        if r.path().ends_with("/chat/completions") {
            return Reply::sse(
                &[
                    "data: {\"id\":\"gen-l\",\"choices\":[{\"delta\":{\"content\":\"Hi.\"},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n",
                ],
                Duration::from_millis(1),
            );
        }
        let data = if r.path().ends_with("/models") {
            serde_json::json!([{
                "id": ID, "name": "Late Thinker", "context_length": 32768,
                "pricing": {"prompt": "0.0000001", "completion": "0.0000004"},
                "architecture": {"input_modalities": ["text"], "output_modalities": ["text"]},
                "supported_parameters": ["reasoning", "max_completion_tokens"],
                "reasoning": {"mandatory": false, "supported_efforts": ["high", "none"]}
            }])
        } else {
            serde_json::json!([])
        };
        Reply::json(200, serde_json::json!({ "data": data }))
    });
    assert!(resolve(ID).is_none(), "not baked");
    let c = OpenRouterCleaner::new(
        CleanupSettings {
            model: ID.into(),
            ..Default::default()
        },
        SecretString::new(KEY),
    );
    let p = build_prompt(
        "hi",
        CleanupLevel::Light,
        Style::default(),
        &FieldContext::default(),
        &Dictionary::default(),
    );
    let deadline = || Instant::now() + Duration::from_secs(3);
    c.clean(&p, deadline()).unwrap();

    let store = Arc::new(CatalogStore::in_memory());
    store.refresh(None, true).unwrap();
    set_default_store(Some(store));
    c.clean(&p, deadline()).unwrap();

    let chats: Vec<_> = srv
        .requests()
        .into_iter()
        .filter(|r| r.path().ends_with("/chat/completions"))
        .map(|r| r.json())
        .collect();
    assert!(chats[0].get("reasoning").is_none(), "{}", chats[0]);
    assert_eq!(chats[1]["reasoning"]["effort"], "none", "{}", chats[1]);
}
