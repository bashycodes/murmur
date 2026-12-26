//! "Set up with my organization" for Android (D225; feature `admin`): the
//! decisions both apps share (`murmur_remote::{org_connect, org_setup}`, D222)
//! as one function, JSON in and JSON out. The app keeps what is its own: its
//! settings, the Keystore, the speech model's files.
//!
//! [`call`] takes one [`Call`] and answers like [`crate::admin_api`]:
//! `{"ok":true,"value":…}` or `{"ok":false,"code":"…","message":"…"}`, where
//! `message` is the line to show as it is (`org_connect::Failure`). `connect`,
//! `test_ai`, `next` and `model` block (HTTP); the others touch at most one
//! small file. Nothing is logged, and no error holds the typed key; an answer
//! does only as `connect`'s `token` and `ai_key`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use murmur_core::engines::{Engine, Function, Functions};
use murmur_protocol::admin::AdminError;
use murmur_protocol::org_setup::OrgSetup;
use murmur_remote::org_connect::{
    self, connect_form, join_address, split_address, ConnectForm, Failure,
};
use murmur_remote::org_setup::{self, OrgState};
use murmur_router::cloud::{custom_server_address, CustomCleanupConfig};
use murmur_router::ServerConfig;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::admin_api;

/// `{"do": "<name>", …}`. `state` is [`OrgState`]'s file; `server` the saved
/// server with its key. No `Debug`: it holds keys.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Call {
    /// The one address field as the app's Host and Port fields.
    Split { address: String },
    /// What the page shows before anything runs; `host` as the app stores it.
    View {
        server: ServerConfig,
        host: String,
        state: PathBuf,
    },
    /// Step 1. `to` = the split address, checked by the app's own rules.
    Connect {
        form: Box<ConnectForm>,
        to: ServerConfig,
        saved: ServerConfig,
        /// The address of the app's AI server; empty = none.
        saved_ai: String,
        /// The app has a key for an AI server.
        ai_key_saved: bool,
    },
    /// Step 1 saved `key` for the AI server at `url` too: does that one work?
    #[cfg(feature = "cloud")]
    TestAi { url: String, key: String },
    /// The AI server's settings at the address the Murmur server names,
    /// without a key typed for it (`CustomCleanupConfig::move_to`).
    MoveAi {
        custom: CustomCleanupConfig,
        url: String,
    },
    /// Step 2. `runs` = the engines this app has for each of its functions,
    /// `now` = the person's choices.
    Next {
        server: ServerConfig,
        state: PathBuf,
        again: bool,
        now: Functions,
        runs: BTreeMap<Function, Vec<Engine>>,
    },
    /// Step 2's settings are saved in the app.
    Applied {
        server: ServerConfig,
        state: PathBuf,
        setup: Value,
    },
    /// Step 3: the models to install, looked up in the server's library.
    #[cfg(feature = "library")]
    Model {
        server: ServerConfig,
        state: PathBuf,
    },
    /// Step 3's models are in use.
    Installed { state: PathBuf },
    /// The app's settings are back to its defaults.
    Forget { state: PathBuf },
}

/// Run one [`Call`].
pub fn call(request: &str) -> String {
    let r = match serde_json::from_str(request) {
        Ok(c) => run(c),
        // The position only: serde's message can quote the request.
        Err(e) => Err(Failure::new(
            murmur_protocol::admin::code::BAD_REQUEST,
            format!("bad request at column {}", e.column()),
        )),
    };
    admin_api::answer(r.map_err(|f| AdminError::new(&f.code, f.text)))
}

fn run(c: Call) -> Result<Value, Failure> {
    let done = Ok(json!({}));
    match c {
        Call::Split { address } => {
            let (host, port) = split_address(&address);
            Ok(json!({"host": host, "port": port}))
        }
        Call::View {
            server,
            host,
            state,
        } => {
            let s = OrgState::load(&state);
            let saved = !server.host.is_empty() && !server.token.is_empty();
            let applied = saved && !s.applies(&server.addr(), false);
            Ok(json!({
                "address": join_address(&host, server.port),
                "applied": applied,
                "name": s.name,
                // Another server's setup is not this one's to finish.
                "model_pending": applied && s.model_pending,
            }))
        }
        Call::Connect {
            mut form,
            mut to,
            saved,
            saved_ai,
            ai_key_saved,
        } => {
            let me = admin_api::client_name();
            let c = connect_form(&form, &mut to, &saved, &saved_ai, ai_key_saved, &me);
            admin_api::wipe(&mut form.key);
            let c = c?;
            Ok(json!({
                "token": c.token,
                "tls_pin_sha256": to.tls_pin_sha256,
                "ai_key": c.ai_key,
                "ai_line": c.ai_line(),
                "ai_url": c.ai_server.and_then(Result::ok),
            }))
        }
        #[cfg(feature = "cloud")]
        Call::TestAi { url, key } => {
            use murmur_cloud::custom::{describe, list_models};
            let key = murmur_router::SecretString::new(key);
            let r = list_models(&url, Some(&key), std::time::Duration::from_secs(8));
            let note = r.err().map(|e| org_connect::ai_note(&describe(&e)));
            Ok(json!({"note": note.unwrap_or_default()}))
        }
        Call::MoveAi { mut custom, url } => {
            custom.move_to(custom_server_address(&url)?);
            Ok(json!(custom))
        }
        Call::Next {
            server,
            state,
            again,
            now,
            runs,
        } => {
            let client = admin_api::saved_client(server)?;
            let (setup, applies) = org_setup::next(&client, &OrgState::load(&state), again)?;
            let runs = |f, e| {
                runs.get(&f)
                    .is_some_and(|all| e == Engine::Off || all.contains(&e))
            };
            let engines = setup.engine_changes(&now, runs);
            Ok(json!({
                "applies": applies,
                "engines": Functions(engines.into_iter().collect()),
                "setup": setup,
            }))
        }
        Call::Applied {
            server,
            state,
            setup,
        } => {
            let mut s = OrgState::load(&state);
            s.set_applied(&server.addr(), &OrgSetup::read(&setup).0);
            s.save(&state)?;
            done
        }
        #[cfg(feature = "library")]
        Call::Model { server, state } => {
            use murmur_protocol::library::hebrew_models;
            use murmur_protocol::org_setup::SpeechModelSource;
            use murmur_remote::org_connect::MODEL_GONE;
            let client = admin_api::saved_client(server.clone())?;
            let Some((source, setup)) = org_setup::pending_model(&client, &state)? else {
                return Ok(json!({}));
            };
            let library =
                murmur_remote::library::LibraryClient::new(server, &admin_api::client_name())?;
            let models = library.list()?.models;
            // A folder is on a PC: the app picks from the library instead.
            let id = match source {
                SpeechModelSource::Folder(_) => None,
                SpeechModelSource::Library(id) if models.iter().any(|m| m.id == id) => Some(id),
                SpeechModelSource::Library(_) => return Err(Failure::new("", MODEL_GONE)),
            };
            // This phone takes the first it can run, unless `id` is for Hebrew (D242).
            let hebrew: Vec<&str> = match setup.hebrew_on_device(Function::HebrewSpeech) {
                true => hebrew_models(&models).iter().map(|m| &*m.id).collect(),
                false => vec![],
            };
            Ok(json!({"id": id, "hebrew": hebrew, "models": models}))
        }
        Call::Installed { state } => {
            org_setup::model_installed(&state)?;
            done
        }
        Call::Forget { state } => {
            OrgState::forget(&state)?;
            done
        }
    }
}
