//! murmur-core: shared Rust core of Murmur, a self-hosted dictation app.
//!
//! See `docs/core-architecture.md`. Entry point: [`MurmurCore`].
pub mod actions;
pub mod align;
pub mod app_groups;
pub mod asr;
pub mod audio;
pub mod catalogue;
pub mod cleanup;
pub mod clock;
pub mod command;
pub mod config;
pub mod dictionary;
pub mod endpoint;
mod engine;
pub mod engines;
pub mod files;
pub mod hallucination;
pub mod insights;
pub mod learn;
pub mod lid;
#[cfg(feature = "llm")]
pub mod llama;
pub mod llm_keep;
pub mod load_timings;
pub mod meeting;
pub mod model_fit;
#[cfg(feature = "parakeet")]
pub mod parakeet;
pub mod paste;
pub mod plugins_file;
pub mod postprocess;
mod quiet_panic;
pub mod read_aloud;
pub mod recital;
pub mod screen_names;
pub mod script_lock;
pub mod segment;
#[cfg(feature = "parakeet")]
pub mod sherpa_online;
pub mod summary;
pub mod transform;
pub mod translate;
pub mod vad;
#[cfg(feature = "whisper")]
pub mod whisper;
#[cfg(feature = "whisper-plugin")]
pub mod whisper_plugin;

pub use endpoint::EndpointState;
pub use engine::{
    refinish, CommitResult, CommitStatus, CoreError, MurmurCore, RouteInfo, SessionPoll, Timings,
    Usd, PEAK_DBFS_FLOOR,
};
pub use quiet_panic::INTERNAL_ERROR;

/// murmur-core version (reported by the hybrid router and server).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Revision of the deterministic pipeline (VAD, hallucination guard,
/// spoken cleanup, post-processing, paste segments). Bump it whenever
/// any of them changes output for the same input, so a hybrid client and
/// its server can detect pipeline skew (D17).
pub const POSTPROCESS_REV: &str = "2026-11-09.1";
