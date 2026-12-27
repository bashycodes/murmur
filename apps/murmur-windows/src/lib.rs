//! Windows shell of Murmur, the self-hosted dictation app.
//!
//! Pure, platform-independent logic (chord matching, dictation state machine,
//! resampling, paste planning, context truncation/bucketing, prefs) lives in
//! plain modules and is unit-tested on any host. Win32 code sits behind
//! `#[cfg(windows)]` in `win` submodules.

pub mod action_run;
pub mod action_script;
pub mod action_templates;
#[cfg(all(feature = "app", windows))]
pub mod app;
pub mod audio;
pub mod backup;
pub mod cloud;
pub mod context;
pub mod controller;
pub mod core_adapter;
pub mod core_api;
pub mod credentials;
pub mod debug_log;
pub mod dev_settings;
pub mod dictation;
pub mod dictionary;
pub mod ducking;
pub mod fail_reason;
pub mod foreground;
pub mod functions;
pub mod history;
pub mod hotkeys;
pub mod input;
pub mod insights;
pub mod keyboard_language;
pub mod learn;
pub mod local_api;
pub mod machine_fit;
pub mod meetings;
pub mod model_download;
pub mod model_import;
pub mod notes;
pub mod openrouter;
#[cfg(feature = "remote")]
pub mod org_setup;
pub mod overlay;
pub mod paste;
pub mod prefs;
pub mod recent_apps;
pub mod router_adapter;
pub mod secrets;
pub mod server_admin;
#[cfg(feature = "remote")]
pub mod server_library;
pub mod server_plugins;
pub mod shell;
pub mod single_instance;
pub mod sounds;
pub mod speaker_model;
pub mod suggestions;
pub mod team_dictionary;
pub mod transforms;
pub mod tts;
pub mod undo;
#[cfg(feature = "tls")]
pub mod updates;
pub mod voice_actions;
pub mod webhook;
pub mod whats_new;
