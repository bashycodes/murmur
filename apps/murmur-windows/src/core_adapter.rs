//! The integration point with `murmur-core`: implements [`CoreApi`] on top of
//! `murmur_core::MurmurCore` and owns model loading.
//!
//! * Models load on background threads at startup, so the tray comes up at
//!   once. A dictation started while the speech model loads waits up to
//!   [`LOAD_WAIT`] for it; a missing model file is a clear error state
//!   ([`ModelStatus::Missing`]) and is never downloaded (DECISIONS D9).
//! * **Two-phase load.** The speech engine and the optional LLM cleaner
//!   (llama.cpp in the `murmur_llm` plugin, D10) load independently and are
//!   composed with `MurmurCore::from_engines`. Dictation works as soon as ASR
//!   is ready (results are RAW_TRANSCRIPT); when the LLM finishes loading
//!   (10-50 s on CPU) the core is rebuilt around the same ASR engine plus
//!   the cleaner. An LLM failure never blocks dictation: it is reported as
//!   [`LlmStatus`] and the shell keeps pasting deterministic output.
//!   Toggling the LLM never reloads whisper.
//! * The shell's API types are mapped onto murmur-core's here (pure functions,
//!   unit-tested), so the rest of the shell never names a murmur-core type.
//! * Default models: `%APPDATA%\Murmur\models\ggml-base.bin` (D4 CPU
//!   tier) and, when cleanup is on, `qwen2.5-1.5b-instruct-q4_k_m.gguf`
//!   (D11; the 0.5B file when only that one is there). Threads =
//!   murmur-core's default unless prefs `asr_threads` says otherwise.

use crate::core_api::{
    AppKind, CleanupLevel, CommitResult, CommitStatus, CoreApi, DictEntry, FieldContext,
    LearnCandidate, SessionConfig, StyleBucket, Styles, Timings,
};
use murmur_core::asr::AsrEngine;
use murmur_core::cleanup::Cleaner;
use murmur_core::config as fc;
use murmur_core::whisper_plugin::WhisperBackend;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

pub const DEFAULT_MODEL_FILE: &str = "ggml-base.bin";
/// D12: Parakeet-TDT-0.6B-v2 int8 (sherpa-onnx), a model *directory*.
/// English only; faster and more accurate than whisper on this CPU tier.
pub const DEFAULT_PARAKEET_DIR: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8";
/// D140: Nemotron-speech-streaming-en-0.6b 560 ms int8, a sherpa-onnx
/// online-transducer folder (`asr_engine = nemotron`).
pub const NEMOTRON_DIR: &str = "sherpa-onnx-nemotron-speech-streaming-en-0.6b-560ms-int8";
/// The Hebrew models' folders (docs/findings/2026-10-30-hebrew-model-pins.md),
/// the names `fetch-models.sh` and the murmur-core tests use too.
pub const ZIPFORMER_HE_DIR: &str = "zipformer2-66m-streaming-he-int8";
pub const PARAKEET_HE_DIR: &str = "parakeet-tdt-0.6b-v3-he-int8";
/// ivrit-ai whisper-large-v3-turbo q5_0 (`prefs.hebrew_model = ivrit_turbo`):
/// the Hebrew model for a PC with a GPU, a file in the models folder.
pub const IVRIT_TURBO_FILE: &str = "ggml-ivrit-large-v3-turbo-q5_0.bin";
/// Language-ID model for auto-detect (H6/D34): multilingual whisper tiny,
/// in the models folder; it comes with the Hebrew downloads.
pub const LID_FILE: &str = "ggml-tiny-q5_1.bin";
/// The `languages` key of the Hebrew route (D33).
pub const HEBREW: &str = "he";
/// D11: the cleanup model loaded when none is set. Qwen2.5 1.5B since the
/// 2026-10-30 laptop benchmark (74 % vs 43 % for the 0.5B on the 88-suite,
/// p50 about 1 s on a laptop CPU).
pub const DEFAULT_LLM_FILE: &str = "qwen2.5-1.5b-instruct-q4_k_m.gguf";
/// The default before that. A PC that has only this file in the models
/// folder keeps loading it: nothing is migrated or deleted.
pub const LEGACY_LLM_FILE: &str = "qwen2.5-0.5b-instruct-q4_k_m.gguf";
/// How long a dictation started during model load waits for it. Short:
/// `start_session` runs on the controller loop, which must stay responsive.
pub const LOAD_WAIT: Duration = Duration::from_secs(3);

/// `%APPDATA%\Murmur\models`.
pub fn models_dir(appdata: Option<&str>) -> PathBuf {
    appdata
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(crate::prefs::APP_DIR)
        .join("models")
}

pub fn default_model_path(appdata: Option<&str>) -> PathBuf {
    models_dir(appdata).join(DEFAULT_MODEL_FILE)
}

pub fn default_parakeet_dir(appdata: Option<&str>) -> PathBuf {
    models_dir(appdata).join(DEFAULT_PARAKEET_DIR)
}

/// The default cleanup model: [`DEFAULT_LLM_FILE`], or [`LEGACY_LLM_FILE`]
/// when only that one is in the models folder.
pub fn default_llm_path(appdata: Option<&str>) -> PathBuf {
    default_llm_in(&models_dir(appdata))
}

fn default_llm_in(dir: &std::path::Path) -> PathBuf {
    let new = dir.join(DEFAULT_LLM_FILE);
    let old = dir.join(LEGACY_LLM_FILE);
    if !new.is_file() && old.is_file() {
        old
    } else {
        new
    }
}

/// File name of the llama.cpp plugin the shell ships next to its exe.
pub fn llm_plugin_file() -> &'static str {
    murmur_core::llama::PLUGIN_FILE
}

// ------------------------------------------------------------------ status

/// Why a whisper model runs on the CPU, so Settings can say so instead of
/// "no graphics chip found" on a PC that has one (laptop check 2026-11-02,
/// bug 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CpuReason {
    /// `MURMUR_WHISPER_DEVICE=cpu`.
    Forced,
    /// No `murmur_whisper_vulkan.dll` next to the exe (or no Vulkan driver to
    /// load it): the built-in CPU engine runs it.
    NoPlugin,
    /// The plugin loaded but found no Vulkan device.
    NoGpu,
    /// A GPU was there but failed; the short error.
    GpuError(String),
}

impl CpuReason {
    /// Classify a whisper backend: `None` when it runs on a GPU.
    /// `plugin` = the GPU plugin loaded; `forced` = `MURMUR_WHISPER_DEVICE=cpu`.
    pub fn of(b: &WhisperBackend, plugin: bool, forced: bool) -> Option<Self> {
        if b.is_gpu() {
            return None;
        }
        Some(if forced {
            Self::Forced
        } else if let Some(e) = &b.gpu_error {
            Self::GpuError(short_error(e))
        } else if !plugin {
            Self::NoPlugin
        } else {
            Self::NoGpu
        })
    }

    /// Stable id for the UI ("forced", "no_plugin", "no_gpu", "gpu_error").
    pub fn id(&self) -> &'static str {
        match self {
            Self::Forced => "forced",
            Self::NoPlugin => "no_plugin",
            Self::NoGpu => "no_gpu",
            Self::GpuError(_) => "gpu_error",
        }
    }

    /// Settings' reason text, completing "Runs on the CPU: …".
    pub fn label(&self) -> String {
        match self {
            Self::Forced => "the CPU is forced (MURMUR_WHISPER_DEVICE=cpu)".into(),
            Self::NoPlugin => format!(
                "the graphics chip plugin ({}) is missing",
                murmur_core::whisper_plugin::GPU_PLUGIN_FILE
            ),
            Self::NoGpu => "no Vulkan graphics chip found".into(),
            Self::GpuError(e) => format!("the graphics chip failed ({e})"),
        }
    }
}

/// `MURMUR_WHISPER_DEVICE=cpu`, read the way the plugin reads it
/// (murmur-whisper `backend::force_cpu_from_env`).
pub fn whisper_cpu_forced() -> bool {
    std::env::var("MURMUR_WHISPER_DEVICE").is_ok_and(|v| v.trim().eq_ignore_ascii_case("cpu"))
}

/// First line of an error, at most 100 characters (Settings shows it inline).
pub fn short_error(e: &str) -> String {
    const MAX: usize = 100;
    let line = e
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("unknown error");
    if line.chars().count() <= MAX {
        return line.to_string();
    }
    let cut: String = line.chars().take(MAX - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Where a loaded speech model runs, plus why it is the CPU when it is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RunsOn {
    #[serde(flatten)]
    pub backend: WhisperBackend,
    /// [`CpuReason::id`]; `None` on a GPU and for the CPU-only engines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_reason: Option<&'static str>,
    /// [`CpuReason::label`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_why: Option<String>,
}

impl RunsOn {
    /// A CPU-only engine (sherpa-onnx): no reason to give.
    pub fn plain(backend: WhisperBackend) -> Self {
        Self {
            backend,
            cpu_reason: None,
            cpu_why: None,
        }
    }

    pub fn whisper(backend: WhisperBackend, plugin: bool, forced: bool) -> Self {
        let r = CpuReason::of(&backend, plugin, forced);
        Self {
            backend,
            cpu_reason: r.as_ref().map(CpuReason::id),
            cpu_why: r.as_ref().map(CpuReason::label),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelStatus {
    /// Not loaded, and no load is running: the slot was never asked to load
    /// (this PC is a cold fallback behind the server, D24 `keep_local_warm`
    /// off), so the router loads it when a dictation needs it. `path` is
    /// empty in the slot; [`idle_status`] names the model the prefs point at.
    Idle {
        path: String,
    },
    Loading {
        path: String,
    },
    Ready {
        path: String,
        load_ms: u64,
        /// Where it runs: a GPU (whisper through `murmur_whisper_vulkan.dll`)
        /// or the CPU. `None` for the mock engine. Boxed: keeps the status
        /// small.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backend: Option<Box<RunsOn>>,
    },
    /// The model file (Parakeet: directory) does not exist. Never
    /// downloaded automatically. `engine`: "whisper" | "parakeet".
    Missing {
        path: String,
        #[serde(default)]
        engine: String,
    },
    Failed {
        path: String,
        message: String,
    },
}

impl ModelStatus {
    pub fn is_ready(&self) -> bool {
        matches!(self, ModelStatus::Ready { .. })
    }

    /// Text for the error pill / tray notice; `None` when dictation can run.
    pub fn problem(&self) -> Option<String> {
        match self {
            ModelStatus::Ready { .. } => None,
            ModelStatus::Idle { .. } => {
                Some("Speech model on this PC is not loaded yet (it loads when needed)".into())
            }
            ModelStatus::Loading { .. } => Some("Speech model is still loading".into()),
            ModelStatus::Missing { path, engine } if engine == "parakeet" => Some(format!(
                "Speech model not found: {path}. Put the Parakeet model folder there \
                 ({DEFAULT_PARAKEET_DIR}) or choose one in Settings. Nothing is downloaded automatically."
            )),
            ModelStatus::Missing { path, engine } if engine == "nemotron" => Some(format!(
                "Speech model not found: {path}. Download Nemotron in Settings → Speech to text \
                 ({NEMOTRON_DIR}). Nothing is downloaded automatically."
            )),
            ModelStatus::Missing { path, .. } => Some(format!(
                "Speech model not found: {path}. Put a whisper.cpp ggml model there \
                 (e.g. ggml-base.bin) or choose one in Settings. Nothing is downloaded automatically."
            )),
            ModelStatus::Failed { path, message } => {
                Some(format!("Speech model failed to load ({path}): {message}"))
            }
        }
    }
}

/// State of the optional LLM cleanup (D5: off by default).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LlmStatus {
    /// Cleanup disabled in prefs: deterministic post-processing only.
    Off,
    Loading {
        path: String,
    },
    Ready {
        path: String,
        /// The `murmur_llm` plugin that was loaded.
        plugin: String,
        load_ms: u64,
        /// GPU or CPU (older plugins do not say). Boxed: keeps the status
        /// (the loader's error type) small.
        #[serde(skip_serializing_if = "Option::is_none")]
        backend: Option<Box<murmur_core::llama::LlmBackend>>,
    },
    /// The GGUF file does not exist. Never downloaded automatically.
    Missing {
        path: String,
    },
    /// `murmur_llm.dll` was not found next to the exe (or at `llm_lib_path`).
    PluginMissing {
        path: String,
        message: String,
    },
    Failed {
        path: String,
        message: String,
    },
}

impl LlmStatus {
    pub fn is_ready(&self) -> bool {
        matches!(self, LlmStatus::Ready { .. })
    }

    /// Settings / tray text when cleanup was asked for but cannot run.
    pub fn problem(&self) -> Option<String> {
        match self {
            LlmStatus::Off | LlmStatus::Ready { .. } | LlmStatus::Loading { .. } => None,
            LlmStatus::Missing { path } => Some(format!(
                "AI cleanup model not found: {path}. Put a GGUF instruct model there \
                 (e.g. {DEFAULT_LLM_FILE}) or choose one in Settings. Nothing is downloaded \
                 automatically; dictation keeps working without cleanup."
            )),
            LlmStatus::PluginMissing { message, .. } => Some(format!(
                "AI cleanup engine ({}) not found next to the app: {message}. \
                 Dictation keeps working without cleanup.",
                llm_plugin_file()
            )),
            LlmStatus::Failed { path, message } => Some(format!(
                "AI cleanup model failed to load ({path}): {message}. \
                 Dictation keeps working without cleanup."
            )),
        }
    }
}

/// What speech model to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelSpec {
    Whisper {
        path: PathBuf,
        threads: Option<usize>,
    },
    /// Parakeet-TDT (D12, feature `parakeet`); `dir` = the model directory.
    /// `decoding`: `Auto` (default; a second, greedy recognizer, ≈ +0.6 GB
    /// RSS, fine on a desktop) or `Greedy` (one recognizer, no hotwords).
    Parakeet {
        dir: PathBuf,
        threads: Option<usize>,
        decoding: fc::ParakeetDecoding,
    },
    /// Nemotron streaming (D140, feature `parakeet`): a sherpa-onnx online
    /// transducer folder, English, greedy only (no dictionary hotwords).
    Nemotron {
        dir: PathBuf,
        threads: Option<usize>,
    },
    /// murmur-core's `MockAsr` (fixed transcript): tests and model-free dev.
    Mock { text: String },
}

impl ModelSpec {
    pub fn from_prefs(prefs: &crate::prefs::Prefs, appdata: Option<&str>) -> Self {
        match prefs.asr_engine {
            crate::prefs::AsrEngineChoice::Whisper => ModelSpec::Whisper {
                path: prefs.resolved_model_path(appdata),
                threads: prefs.asr_threads,
            },
            crate::prefs::AsrEngineChoice::Parakeet => ModelSpec::Parakeet {
                dir: prefs.resolved_parakeet_dir(appdata),
                threads: prefs.asr_threads,
                decoding: prefs.developer.parakeet_decoding,
            },
            crate::prefs::AsrEngineChoice::Nemotron => ModelSpec::Nemotron {
                dir: prefs.resolved_nemotron_dir(appdata),
                threads: prefs.asr_threads,
            },
        }
    }

    /// The same model on half its CPU threads (at least 1), for a meeting
    /// transcription running beside dictation (D45): the dictation's
    /// threads stay free.
    pub fn background(self) -> Self {
        let half = |t: Option<usize>| Some((t.unwrap_or_else(fc::default_threads) / 2).max(1));
        match self {
            ModelSpec::Whisper { path, threads } => ModelSpec::Whisper {
                path,
                threads: half(threads),
            },
            ModelSpec::Parakeet {
                dir,
                threads,
                decoding,
            } => ModelSpec::Parakeet {
                dir,
                threads: half(threads),
                decoding,
            },
            ModelSpec::Nemotron { dir, threads } => ModelSpec::Nemotron {
                dir,
                threads: half(threads),
            },
            m @ ModelSpec::Mock { .. } => m,
        }
    }

    fn label(&self) -> String {
        match self {
            ModelSpec::Whisper { path, .. } => path.display().to_string(),
            ModelSpec::Parakeet { dir, .. } | ModelSpec::Nemotron { dir, .. } => {
                dir.display().to_string()
            }
            ModelSpec::Mock { .. } => "mock".into(),
        }
    }

    fn engine(&self) -> &'static str {
        match self {
            ModelSpec::Whisper { .. } => "whisper",
            ModelSpec::Parakeet { .. } => "parakeet",
            ModelSpec::Nemotron { .. } => "nemotron",
            ModelSpec::Mock { .. } => "mock",
        }
    }

    /// The equivalent murmur-core config (ASR only; the LLM is composed in
    /// separately, see the module docs).
    pub fn model_config(&self) -> fc::ModelConfig {
        match self {
            ModelSpec::Whisper { path, threads } => fc::ModelConfig {
                asr_backend: fc::AsrBackend::Whisper,
                asr_path: path.display().to_string(),
                llm_path: None,
                llm_lib: None,
                threads: threads.unwrap_or_else(fc::default_threads).max(1),
                ..fc::ModelConfig::default()
            },
            ModelSpec::Parakeet {
                dir,
                threads,
                decoding,
            } => fc::ModelConfig {
                asr_backend: fc::AsrBackend::Parakeet,
                asr_path: dir.display().to_string(),
                threads: threads.unwrap_or_else(fc::default_threads).max(1),
                parakeet_decoding: *decoding,
                ..fc::ModelConfig::default()
            },
            ModelSpec::Nemotron { dir, threads } => fc::ModelConfig {
                asr_backend: fc::AsrBackend::SherpaOnline,
                asr_path: dir.display().to_string(),
                threads: threads.unwrap_or_else(fc::default_threads).max(1),
                ..fc::ModelConfig::default()
            },
            ModelSpec::Mock { text } => fc::ModelConfig {
                asr_backend: fc::AsrBackend::Mock { text: text.clone() },
                ..fc::ModelConfig::default()
            },
        }
    }
}

/// A per-language model (D33 `ModelConfig.languages[language]`): today
/// only Hebrew (`prefs.hebrew_model`). It loads next to the default model,
/// independently of it, like the LLM: choosing, downloading or dropping it
/// never reloads the default model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageSpec {
    /// `languages` key, e.g. `"he"`.
    pub language: String,
    pub model: fc::LanguageModel,
    /// `ModelConfig.lid_path` (H6/D34): set when the language-ID model is
    /// in the models folder, so auto-detect dictations that sound like this
    /// language decode on it. `None` = auto-detect stays on the default
    /// model (English first), as before.
    pub lid_path: Option<String>,
}

impl LanguageSpec {
    /// The Hebrew route; `None` when the user chose no Hebrew model.
    pub fn from_prefs(prefs: &crate::prefs::Prefs, appdata: Option<&str>) -> Option<Self> {
        use crate::prefs::HebrewModel;
        let backend = match prefs.hebrew_model {
            HebrewModel::None => return None,
            HebrewModel::Zipformer => fc::AsrBackend::SherpaOnline,
            HebrewModel::ParakeetHe => fc::AsrBackend::Parakeet,
            HebrewModel::IvritTurbo => fc::AsrBackend::Whisper,
        };
        let dir = prefs.resolved_hebrew_dir(appdata)?;
        let lid = prefs.resolved_lid_path(appdata);
        Some(LanguageSpec {
            lid_path: lid.is_file().then(|| lid.display().to_string()),
            language: HEBREW.into(),
            model: fc::LanguageModel {
                asr_backend: backend,
                asr_path: dir.display().to_string(),
                threads: prefs.asr_threads,
                parakeet_decoding: prefs.developer.parakeet_decoding,
            },
        })
    }
}

/// The whole murmur-core model config the prefs describe: the default model
/// plus the per-language routes (`languages.he`). The shell loads the parts
/// itself (two-phase, see the module docs); this is the same config as one
/// value (logs, tests, `murmur-core` JSON).
pub fn model_config(prefs: &crate::prefs::Prefs, appdata: Option<&str>) -> fc::ModelConfig {
    let mut cfg = ModelSpec::from_prefs(prefs, appdata).model_config();
    if let Some(l) = LanguageSpec::from_prefs(prefs, appdata) {
        cfg.languages.insert(l.language, l.model);
        cfg.lid_path = l.lid_path;
    }
    cfg
}

/// What LLM to load for cleanup; `None` in prefs terms = cleanup off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmSpec {
    pub model_path: PathBuf,
    /// Explicit `murmur_llm` plugin; `None` = next to the exe (murmur-core lookup).
    pub lib_path: Option<PathBuf>,
    pub threads: Option<usize>,
}

impl LlmSpec {
    pub fn from_prefs(prefs: &crate::prefs::Prefs, appdata: Option<&str>) -> Option<Self> {
        prefs.llm_enabled.then(|| LlmSpec {
            model_path: prefs.resolved_llm_path(appdata),
            lib_path: prefs
                .llm_lib_path
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(PathBuf::from),
            threads: prefs.asr_threads,
        })
    }
}

/// A loaded cleaner and, for the status line, its plugin path and where it
/// runs (GPU or CPU).
pub struct LlmLoaded {
    pub cleaner: Arc<dyn Cleaner>,
    pub plugin: String,
    pub backend: Option<murmur_core::llama::LlmBackend>,
}

/// Loads a cleaner; injectable so the two-phase logic is testable without
/// llama.cpp.
pub type LlmLoader = Arc<dyn Fn(&LlmSpec) -> Result<LlmLoaded, LlmStatus> + Send + Sync>;

/// The real loader: GGUF existence check, then `murmur_core::llama`.
pub fn llama_loader() -> LlmLoader {
    Arc::new(|spec: &LlmSpec| {
        let path = spec.model_path.display().to_string();
        if !spec.model_path.is_file() {
            return Err(LlmStatus::Missing { path });
        }
        let threads = spec.threads.unwrap_or_else(fc::default_threads).max(1);
        let lib = spec.lib_path.as_ref().map(|p| p.display().to_string());
        match murmur_core::llama::LlamaCleaner::load(&path, threads, lib.as_deref()) {
            Ok(c) => Ok(LlmLoaded {
                plugin: c.plugin_path.display().to_string(),
                backend: c.backend(),
                cleaner: Arc::new(c),
            }),
            Err(e) => Err(classify_llm_error(path, e)),
        }
    })
}

/// Where local AI cleanup would run on this PC (Settings → AI cleanup
/// recommends a model by it): the plugin the loader picks (GPU build first,
/// murmur-core `llama::plugin_candidates`) and the device it would use.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LlmBackendView {
    /// A GPU runs the model (Vulkan).
    pub gpu: bool,
    /// "Vulkan" / "CPU"; empty when no plugin loads.
    pub backend: String,
    /// The GPU's name, or "CPU".
    pub device: String,
    /// The plugin's path; `None` = none found (`error` says why).
    pub plugin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whisper only: why it would run on the CPU ([`CpuReason::label`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_why: Option<String>,
}

impl LlmBackendView {
    pub fn from_probe(
        r: Result<(PathBuf, murmur_core::llama::LlmBackend), murmur_core::llama::LlamaLoadError>,
    ) -> Self {
        match r {
            Ok((path, b)) => Self {
                gpu: b.is_gpu(),
                backend: b.backend,
                device: b.device,
                plugin: Some(path.display().to_string()),
                error: None,
                cpu_why: None,
            },
            Err(e) => Self {
                gpu: false,
                backend: String::new(),
                device: String::new(),
                plugin: None,
                error: Some(e.to_string()),
                cpu_why: None,
            },
        }
    }
}

/// Probe the plugin once per explicit plugin path (`llm_lib_path`) and
/// cache it: it loads the plugin, and a Vulkan build starts the Vulkan
/// driver to list the GPUs (~0.1-1 s the first time).
pub fn llm_backend_probe(lib_path: Option<&str>) -> LlmBackendView {
    static CACHE: Mutex<Vec<(Option<String>, LlmBackendView)>> = Mutex::new(Vec::new());
    let key = lib_path.map(str::to_string);
    if let Some((_, v)) = CACHE.lock().unwrap().iter().find(|(k, _)| *k == key) {
        return v.clone();
    }
    let v = LlmBackendView::from_probe(murmur_core::llama::probe_backend(lib_path));
    // A missing plugin is not cached: it may be put next to the exe later.
    if v.plugin.is_some() {
        CACHE.lock().unwrap().push((key, v.clone()));
    }
    v
}

/// Where a whisper model would run on this PC (Settings → Speech to text
/// recommends the Hebrew model by it and says where Hebrew runs): the GPU
/// plugin's device when `murmur_whisper_vulkan.dll` loads, else the built-in
/// CPU engine (`plugin: None`, `error` says why the plugin did not load).
pub fn whisper_backend_view(
    r: Result<(PathBuf, WhisperBackend), murmur_core::whisper_plugin::WhisperPluginError>,
    forced: bool,
) -> LlmBackendView {
    use murmur_core::whisper_plugin::WhisperPluginError;
    match r {
        Ok((path, b)) => LlmBackendView {
            gpu: b.is_gpu(),
            cpu_why: CpuReason::of(&b, true, forced).map(|r| r.label()),
            backend: b.backend,
            device: b.device,
            plugin: Some(path.display().to_string()),
            error: None,
        },
        Err(e) => {
            let reason = match &e {
                _ if forced => CpuReason::Forced,
                WhisperPluginError::PluginNotFound { .. } => CpuReason::NoPlugin,
                WhisperPluginError::Backend(m) => CpuReason::GpuError(short_error(m)),
            };
            LlmBackendView {
                gpu: false,
                backend: "CPU".into(),
                device: "CPU".into(),
                plugin: None,
                error: Some(e.to_string()),
                cpu_why: Some(reason.label()),
            }
        }
    }
}

/// [`whisper_backend_view`] of the plugin next to the exe, probed once and
/// cached like [`llm_backend_probe`] (a missing plugin is not cached).
pub fn whisper_backend_probe() -> LlmBackendView {
    static CACHE: Mutex<Option<LlmBackendView>> = Mutex::new(None);
    if let Some(v) = CACHE.lock().unwrap().clone() {
        return v;
    }
    let v = whisper_backend_view(
        murmur_core::whisper_plugin::probe_backend(None),
        whisper_cpu_forced(),
    );
    if v.plugin.is_some() {
        *CACHE.lock().unwrap() = Some(v.clone());
    }
    v
}

/// Typed since core-p1 (CR-1): "plugin not found" gets its own status so
/// the settings page can say "ship murmur_llm.dll".
fn classify_llm_error(path: String, e: murmur_core::llama::LlamaLoadError) -> LlmStatus {
    use murmur_core::llama::LlamaLoadError;
    let message = e.to_string();
    match e {
        LlamaLoadError::PluginNotFound { .. } => LlmStatus::PluginMissing { path, message },
        LlamaLoadError::Backend(_) => LlmStatus::Failed { path, message },
    }
}

// ------------------------------------------------------------------ adapter

type Listener<T> = Box<dyn Fn(&T) + Send + Sync>;

struct Slot {
    status: ModelStatus,
    asr: Option<Arc<dyn AsrEngine>>,
    /// The per-language model (`None` status = none chosen).
    lang_status: Option<ModelStatus>,
    lang_spec: Option<LanguageSpec>,
    lang_asr: Option<(String, Arc<dyn AsrEngine>)>,
    /// Auto-detect's language identifier (H6), with the language model.
    lang_lid: Option<Arc<dyn murmur_core::lid::LanguageId>>,
    lang_generation: u64,
    llm_status: LlmStatus,
    cleaner: Option<Arc<dyn Cleaner>>,
    /// `from_engines(asr, cleaner)`; rebuilt whenever either changes.
    core: Option<Arc<murmur_core::MurmurCore>>,
    /// The router's cleanup plan (D28/D36), installed on every rebuilt
    /// core so a reload keeps the server and cloud hops.
    plan: Option<murmur_router::CleanupPlan>,
    /// Bumped per load so a slow, superseded load can't win.
    generation: u64,
    llm_generation: u64,
}

impl Slot {
    fn rebuild(&mut self) {
        self.core = self.asr.as_ref().map(|asr| {
            Arc::new(murmur_core::MurmurCore::from_language_engines_with_lid(
                asr.clone(),
                self.lang_asr.iter().cloned().collect(),
                self.lang_asr.as_ref().and(self.lang_lid.clone()),
                self.cleaner.clone(),
            ))
        });
        self.apply_plan();
    }

    /// Put the router's cleanup plan on the current core (if any).
    fn apply_plan(&self) {
        if let Some(c) = &self.core {
            murmur_router::install_cleanup_plan(c, self.plan.as_ref());
        }
    }
}

pub struct MurmurCoreAdapter {
    slot: Mutex<Slot>,
    loaded: Condvar,
    /// Core of the open session (stays fixed even if a reload lands mid-session).
    active: RwLock<Option<Arc<murmur_core::MurmurCore>>>,
    listener: Mutex<Option<Listener<ModelStatus>>>,
    lang_listener: Mutex<Option<Listener<Option<ModelStatus>>>>,
    llm_listener: Mutex<Option<Listener<LlmStatus>>>,
    llm_loader: LlmLoader,
}

impl MurmurCoreAdapter {
    pub fn new() -> Arc<Self> {
        Self::with_llm_loader(llama_loader())
    }

    /// Adapter whose LLM comes from `loader` (tests: a fake cleaner).
    pub fn with_llm_loader(loader: LlmLoader) -> Arc<Self> {
        Arc::new(MurmurCoreAdapter {
            slot: Mutex::new(Slot {
                // Nothing loads until `load` / `load_now` is called.
                status: ModelStatus::Idle {
                    path: String::new(),
                },
                asr: None,
                lang_status: None,
                lang_spec: None,
                lang_asr: None,
                lang_lid: None,
                lang_generation: 0,
                llm_status: LlmStatus::Off,
                cleaner: None,
                core: None,
                plan: None,
                generation: 0,
                llm_generation: 0,
            }),
            loaded: Condvar::new(),
            active: RwLock::new(None),
            listener: Mutex::new(None),
            lang_listener: Mutex::new(None),
            llm_listener: Mutex::new(None),
            llm_loader: loader,
        })
    }

    /// Called on every speech-model status change (tray notice). Fires once
    /// immediately.
    pub fn on_status(&self, f: impl Fn(&ModelStatus) + Send + Sync + 'static) {
        *self.listener.lock().unwrap() = Some(Box::new(f));
        self.notify();
    }

    /// Called on every LLM status change. Fires once immediately.
    pub fn on_llm_status(&self, f: impl Fn(&LlmStatus) + Send + Sync + 'static) {
        *self.llm_listener.lock().unwrap() = Some(Box::new(f));
        self.notify_llm();
    }

    pub fn status(&self) -> ModelStatus {
        self.slot.lock().unwrap().status.clone()
    }

    /// The status the UI and setup's readiness report: a slot nobody loaded
    /// (`Idle`) says whether the file of `spec` (the model a load would use)
    /// is there, through [`idle_status`]; any other state as it is. `None`:
    /// no model would be loaded, so `Idle` stays as it is.
    pub fn reported_status(&self, spec: Option<&ModelSpec>) -> ModelStatus {
        match (self.status(), spec) {
            (ModelStatus::Idle { .. }, Some(spec)) => idle_status(spec),
            (st, _) => st,
        }
    }

    pub fn llm_status(&self) -> LlmStatus {
        self.slot.lock().unwrap().llm_status.clone()
    }

    /// The per-language model's state; `None` = no language model chosen.
    pub fn language_status(&self) -> Option<ModelStatus> {
        self.slot.lock().unwrap().lang_status.clone()
    }

    /// Called on every per-language model status change. Fires once now.
    pub fn on_language_status(&self, f: impl Fn(&Option<ModelStatus>) + Send + Sync + 'static) {
        *self.lang_listener.lock().unwrap() = Some(Box::new(f));
        self.notify_lang();
    }

    /// (Re)load the per-language model in the background, or drop it
    /// (`None`). The default model and dictation keep running meanwhile; a
    /// missing folder is `Missing` and never blocks the default model.
    pub fn load_language(self: &Arc<Self>, spec: Option<LanguageSpec>) {
        let Some(generation) = self.begin_language(spec.clone()) else {
            return;
        };
        let spec = spec.expect("begin_language returns a generation only for Some");
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-lang-load".into())
            .spawn(move || {
                let (st, asr) = load_language_asr(&spec);
                let lid = asr.as_ref().and_then(|_| load_lid(&spec));
                me.finish_language(generation, &spec, st, asr, lid);
            });
        if let Err(e) = spawned {
            let failed = ModelStatus::Failed {
                path: String::new(),
                message: e.to_string(),
            };
            let mut s = self.slot.lock().unwrap();
            if s.lang_generation == generation {
                s.lang_status = Some(failed);
            }
            drop(s);
            self.notify_lang();
        }
    }

    /// Synchronous [`MurmurCoreAdapter::load_language`] (tests, on-demand load).
    pub fn load_language_now(&self, spec: Option<LanguageSpec>) -> Option<ModelStatus> {
        if let Some(generation) = self.begin_language(spec.clone()) {
            let spec = spec.expect("Some");
            let (st, asr) = load_language_asr(&spec);
            let lid = asr.as_ref().and_then(|_| load_lid(&spec));
            self.finish_language(generation, &spec, st, asr, lid);
        }
        self.language_status()
    }

    /// The spec the per-language slot holds or is loading.
    pub fn language_spec(&self) -> Option<LanguageSpec> {
        self.slot.lock().unwrap().lang_spec.clone()
    }

    /// Mark a new per-language load; `None` (after dropping the model)
    /// when `spec` is `None`.
    fn begin_language(&self, spec: Option<LanguageSpec>) -> Option<u64> {
        let generation = {
            let mut s = self.slot.lock().unwrap();
            s.lang_generation += 1;
            s.lang_status = spec.as_ref().map(|l| ModelStatus::Loading {
                path: l.model.asr_path.clone(),
            });
            s.lang_spec = spec.clone();
            // The old model keeps serving until the new one is ready; a
            // dropped route goes at once.
            if spec.is_none() && s.lang_asr.take().is_some() {
                s.lang_lid = None;
                s.rebuild();
            }
            s.lang_generation
        };
        self.notify_lang();
        spec.map(|_| generation)
    }

    fn finish_language(
        &self,
        generation: u64,
        spec: &LanguageSpec,
        status: ModelStatus,
        asr: Option<Arc<dyn AsrEngine>>,
        lid: Option<Arc<dyn murmur_core::lid::LanguageId>>,
    ) {
        {
            let mut s = self.slot.lock().unwrap();
            if s.lang_generation != generation {
                return; // superseded
            }
            s.lang_status = Some(status);
            s.lang_asr = asr.map(|a| (spec.language.clone(), a));
            s.lang_lid = lid;
            s.rebuild();
        }
        self.notify_lang();
    }

    fn notify_lang(&self) {
        let st = self.language_status();
        if let Some(f) = self.lang_listener.lock().unwrap().as_ref() {
            f(&st);
        }
    }

    /// Start loading the speech model on a background thread.
    pub fn load(self: &Arc<Self>, spec: ModelSpec) {
        let generation = {
            let mut s = self.slot.lock().unwrap();
            s.generation += 1;
            s.status = ModelStatus::Loading { path: spec.label() };
            s.asr = None;
            s.core = None;
            s.generation
        };
        self.notify();
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-model-load".into())
            .spawn(move || {
                let (status, asr) = load_asr(&spec);
                me.finish(generation, status, asr);
            });
        if let Err(e) = spawned {
            self.finish(
                generation,
                ModelStatus::Failed {
                    path: String::new(),
                    message: e.to_string(),
                },
                None,
            );
        }
    }

    /// Synchronous speech-model load (tests, CLI).
    pub fn load_now(&self, spec: &ModelSpec) -> ModelStatus {
        let generation = {
            let mut s = self.slot.lock().unwrap();
            s.generation += 1;
            s.generation
        };
        let (status, asr) = load_asr(spec);
        self.finish(generation, status.clone(), asr);
        status
    }

    fn finish(&self, generation: u64, status: ModelStatus, asr: Option<Arc<dyn AsrEngine>>) {
        {
            let mut s = self.slot.lock().unwrap();
            if s.generation != generation {
                return; // superseded
            }
            s.status = status;
            s.asr = asr;
            s.rebuild();
        }
        self.loaded.notify_all();
        self.notify();
    }

    /// Turn cleanup off (`None`) or (re)load the LLM in the background.
    /// Dictation keeps running on the current core meanwhile.
    pub fn load_llm(self: &Arc<Self>, spec: Option<LlmSpec>) {
        let Some(spec) = spec else {
            self.set_llm_off();
            return;
        };
        let generation = self.begin_llm(&spec);
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-llm-load".into())
            .spawn(move || {
                let t0 = Instant::now();
                let r = (me.llm_loader)(&spec);
                me.finish_llm(generation, &spec, r, t0.elapsed().as_millis() as u64);
            });
        if let Err(e) = spawned {
            self.finish_llm_status(
                generation,
                LlmStatus::Failed {
                    path: String::new(),
                    message: e.to_string(),
                },
                None,
            );
        }
    }

    /// Synchronous LLM load (tests).
    pub fn load_llm_now(&self, spec: Option<LlmSpec>) -> LlmStatus {
        let Some(spec) = spec else {
            self.set_llm_off();
            return LlmStatus::Off;
        };
        let generation = self.begin_llm(&spec);
        let t0 = Instant::now();
        let r = (self.llm_loader)(&spec);
        self.finish_llm(generation, &spec, r, t0.elapsed().as_millis() as u64);
        self.llm_status()
    }

    fn set_llm_off(&self) {
        {
            let mut s = self.slot.lock().unwrap();
            s.llm_generation += 1;
            s.llm_status = LlmStatus::Off;
            if s.cleaner.take().is_some() {
                s.rebuild();
            }
        }
        self.notify_llm();
    }

    fn begin_llm(&self, spec: &LlmSpec) -> u64 {
        let generation = {
            let mut s = self.slot.lock().unwrap();
            s.llm_generation += 1;
            s.llm_status = LlmStatus::Loading {
                path: spec.model_path.display().to_string(),
            };
            s.llm_generation
        };
        self.notify_llm();
        generation
    }

    fn finish_llm(
        &self,
        generation: u64,
        spec: &LlmSpec,
        r: Result<LlmLoaded, LlmStatus>,
        load_ms: u64,
    ) {
        match r {
            Ok(l) => self.finish_llm_status(
                generation,
                LlmStatus::Ready {
                    path: spec.model_path.display().to_string(),
                    plugin: l.plugin,
                    load_ms,
                    backend: l.backend.map(Box::new),
                },
                Some(l.cleaner),
            ),
            Err(st) => self.finish_llm_status(generation, st, None),
        }
    }

    fn finish_llm_status(
        &self,
        generation: u64,
        status: LlmStatus,
        cleaner: Option<Arc<dyn Cleaner>>,
    ) {
        {
            let mut s = self.slot.lock().unwrap();
            if s.llm_generation != generation {
                return; // superseded (toggled off, or another path chosen)
            }
            s.llm_status = status;
            s.cleaner = cleaner;
            s.rebuild();
        }
        self.notify_llm();
    }

    fn notify(&self) {
        let st = self.status();
        if let Some(f) = self.listener.lock().unwrap().as_ref() {
            f(&st);
        }
    }

    fn notify_llm(&self) {
        let st = self.llm_status();
        if let Some(f) = self.llm_listener.lock().unwrap().as_ref() {
            f(&st);
        }
    }

    /// The loaded core, waiting up to `wait` while a load is in progress.
    fn ready_core(&self, wait: Duration) -> Result<Arc<murmur_core::MurmurCore>, String> {
        let deadline = Instant::now() + wait;
        let mut s = self.slot.lock().unwrap();
        loop {
            if let Some(c) = &s.core {
                return Ok(c.clone());
            }
            let now = Instant::now();
            if !matches!(s.status, ModelStatus::Loading { .. }) || now >= deadline {
                return Err(s
                    .status
                    .problem()
                    .unwrap_or_else(|| "core unavailable".into()));
            }
            s = self.loaded.wait_timeout(s, deadline - now).unwrap().0;
        }
    }

    fn active(&self) -> Option<Arc<murmur_core::MurmurCore>> {
        self.active.read().unwrap().clone()
    }
}

fn load_asr(spec: &ModelSpec) -> (ModelStatus, Option<Arc<dyn AsrEngine>>) {
    let path = spec.label();
    let t0 = Instant::now();
    let threads = |t: &Option<usize>| t.unwrap_or_else(fc::default_threads).max(1);
    let engine = match spec {
        ModelSpec::Mock { text } => Ok(mock_engine(text)),
        ModelSpec::Whisper {
            path: p,
            threads: t,
        } => whisper_engine(p, threads(t)),
        ModelSpec::Parakeet {
            dir,
            threads: t,
            decoding,
        } => parakeet_engine(dir, threads(t), *decoding).map(on_cpu),
        // English only, so the engine reports "en" as Parakeet does.
        ModelSpec::Nemotron { dir, threads: t } => {
            sherpa_online_engine(dir, threads(t), "en").map(on_cpu)
        }
    };
    match engine {
        Ok((e, backend)) => (
            ModelStatus::Ready {
                path,
                load_ms: t0.elapsed().as_millis() as u64,
                backend: backend.map(Box::new),
            },
            Some(e),
        ),
        Err(e) => (status_of_load_error(path, spec.engine(), e), None),
    }
}

/// Load one per-language model (the engine reports `spec.language`).
fn load_language_asr(spec: &LanguageSpec) -> (ModelStatus, Option<Arc<dyn AsrEngine>>) {
    let m = &spec.model;
    let path = m.asr_path.clone();
    let t0 = Instant::now();
    let threads = m.threads.unwrap_or_else(fc::default_threads).max(1);
    let dir = std::path::Path::new(&m.asr_path);
    let engine = match &m.asr_backend {
        fc::AsrBackend::Mock { text } => Ok(mock_engine(text)),
        fc::AsrBackend::Whisper => whisper_engine(dir, threads),
        fc::AsrBackend::Parakeet => {
            parakeet_language_engine(dir, threads, m.parakeet_decoding, &spec.language).map(on_cpu)
        }
        fc::AsrBackend::SherpaOnline => {
            sherpa_online_engine(dir, threads, &spec.language).map(on_cpu)
        }
    };
    match engine {
        Ok((e, backend)) => (
            ModelStatus::Ready {
                path,
                load_ms: t0.elapsed().as_millis() as u64,
                backend: backend.map(Box::new),
            },
            Some(e),
        ),
        Err(e) => (status_of_load_error(path, m.asr_backend.name(), e), None),
    }
}

/// Auto-detect's language identifier (H6/D34) for `spec`, when its model is
/// there. A failure only logs: the language model still serves dictations
/// with the language set, and auto-detect stays on the default model.
fn load_lid(spec: &LanguageSpec) -> Option<Arc<dyn murmur_core::lid::LanguageId>> {
    let path = spec.lid_path.as_deref()?;
    let threads = spec
        .model
        .threads
        .unwrap_or_else(fc::default_threads)
        .max(1);
    match whisper_lid(path, threads) {
        Ok(l) => Some(l),
        Err(e) => {
            eprintln!("[model] language ID unavailable ({path}): {e}");
            None
        }
    }
}

#[cfg(feature = "whisper")]
fn whisper_lid(
    path: &str,
    threads: usize,
) -> Result<Arc<dyn murmur_core::lid::LanguageId>, String> {
    murmur_core::lid::WhisperLid::load(path, threads, true).map(|l| Arc::new(l) as _)
}

#[cfg(not(feature = "whisper"))]
fn whisper_lid(
    _path: &str,
    _threads: usize,
) -> Result<Arc<dyn murmur_core::lid::LanguageId>, String> {
    Err("this build has no whisper engine (feature `whisper`)".into())
}

/// Typed load errors (CR-1): `ModelNotFound` is the "put a model there"
/// state; everything else is a failed load.
fn status_of_load_error(path: String, engine: &str, e: murmur_core::CoreError) -> ModelStatus {
    match e {
        murmur_core::CoreError::ModelNotFound { path } => ModelStatus::Missing {
            path,
            engine: engine.into(),
        },
        e => ModelStatus::Failed {
            path,
            message: e.to_string(),
        },
    }
}

/// What `get_model_status` reports for a slot that was never loaded (`Idle`
/// with no path): the model the prefs point at, `Missing` when nothing is
/// there (the same existence check a load makes), else `Idle` with its path.
/// Never `Loading`: no load is running, and none starts until a dictation
/// needs one (D24), so a "Loading" here never resolved (setup step 3 showed
/// it for minutes on a PC whose speech runs on the server).
pub fn idle_status(spec: &ModelSpec) -> ModelStatus {
    let present = match spec {
        ModelSpec::Whisper { path, .. } => path.is_file(),
        ModelSpec::Parakeet { dir, .. } | ModelSpec::Nemotron { dir, .. } => dir.is_dir(),
        ModelSpec::Mock { .. } => true,
    };
    let path = spec.label();
    if present {
        ModelStatus::Idle { path }
    } else {
        ModelStatus::Missing {
            path,
            engine: spec.engine().into(),
        }
    }
}

/// The shell composes engines itself (two-phase LLM load), so it cannot go
/// through `MurmurCore::load_models`; this mirrors its existence check and
/// returns the same typed errors.
fn require(p: &std::path::Path, dir: bool) -> Result<String, murmur_core::CoreError> {
    let ok = if dir { p.is_dir() } else { p.is_file() };
    let s = p.display().to_string();
    if ok {
        Ok(s)
    } else {
        Err(murmur_core::CoreError::ModelNotFound { path: s })
    }
}

/// A loaded speech engine and where it runs (`None`: the mock).
type Loaded = (Arc<dyn AsrEngine>, Option<RunsOn>);

fn mock_engine(text: &str) -> Loaded {
    (Arc::new(murmur_core::asr::MockAsr::new(text)), None)
}

/// The sherpa-onnx engines run on the CPU.
fn on_cpu(e: Arc<dyn AsrEngine>) -> Loaded {
    (e, Some(RunsOn::plain(WhisperBackend::cpu())))
}

/// A whisper model: on the GPU through the Vulkan plugin
/// (`murmur_whisper_vulkan.dll` next to the exe, murmur-core `whisper_plugin`),
/// else on the built-in CPU engine. The plugin itself uses the CPU when it
/// finds no usable GPU or the GPU fails to load the model; when the plugin
/// does not load at all (no Vulkan driver: no `vulkan-1.dll`), or fails,
/// the built-in engine takes over. `MURMUR_WHISPER_DEVICE=cpu` keeps the
/// plugin on the CPU.
fn whisper_engine(p: &std::path::Path, threads: usize) -> Result<Loaded, murmur_core::CoreError> {
    use murmur_core::whisper_plugin::{load_with_fallback, PluginOptions, PluginOutcome};
    let path = require(p, false)?;
    let opts = PluginOptions {
        threads,
        // The full 30 s window, on the plugin and the built-in engine alike.
        fit_ctx: false,
        vad_model: None,
    };
    // The same seam as murmur-server (D84). No plugin next to the exe, or no
    // Vulkan driver: the CPU, quietly.
    let w = load_with_fallback(&path, &opts, None)?;
    if let PluginOutcome::Failed(m) = &w.plugin {
        eprintln!("[model] whisper GPU engine failed ({path}): {m}; using the CPU");
    }
    let plugin = !matches!(w.plugin, PluginOutcome::NotFound(_));
    Ok((
        w.engine,
        Some(RunsOn::whisper(w.backend, plugin, whisper_cpu_forced())),
    ))
}

#[cfg(feature = "parakeet")]
fn parakeet_engine(
    dir: &std::path::Path,
    threads: usize,
    decoding: fc::ParakeetDecoding,
) -> Result<Arc<dyn AsrEngine>, murmur_core::CoreError> {
    let path = require(dir, true)?;
    murmur_core::parakeet::ParakeetAsr::load_with(&path, threads, decoding)
        .map(|e| Arc::new(e) as Arc<dyn AsrEngine>)
        .map_err(|e| murmur_core::CoreError::Load(e.to_string()))
}

#[cfg(not(feature = "parakeet"))]
fn parakeet_engine(
    dir: &std::path::Path,
    _threads: usize,
    _decoding: fc::ParakeetDecoding,
) -> Result<Arc<dyn AsrEngine>, murmur_core::CoreError> {
    require(dir, true)?;
    Err(murmur_core::CoreError::Load(
        "this build has no Parakeet engine (feature `parakeet`)".into(),
    ))
}

#[cfg(feature = "parakeet")]
fn parakeet_language_engine(
    dir: &std::path::Path,
    threads: usize,
    decoding: fc::ParakeetDecoding,
    language: &str,
) -> Result<Arc<dyn AsrEngine>, murmur_core::CoreError> {
    let path = require(dir, true)?;
    murmur_core::parakeet::ParakeetAsr::load_with(&path, threads, decoding)
        .map(|e| Arc::new(e.with_language(language)) as Arc<dyn AsrEngine>)
        .map_err(|e| murmur_core::CoreError::Load(e.to_string()))
}

#[cfg(not(feature = "parakeet"))]
fn parakeet_language_engine(
    dir: &std::path::Path,
    threads: usize,
    decoding: fc::ParakeetDecoding,
    _language: &str,
) -> Result<Arc<dyn AsrEngine>, murmur_core::CoreError> {
    parakeet_engine(dir, threads, decoding)
}

/// Streaming zipformer (D33/H2 `AsrBackend::SherpaOnline`, feature `parakeet`).
#[cfg(feature = "parakeet")]
fn sherpa_online_engine(
    dir: &std::path::Path,
    threads: usize,
    language: &str,
) -> Result<Arc<dyn AsrEngine>, murmur_core::CoreError> {
    let path = require(dir, true)?;
    murmur_core::sherpa_online::SherpaOnlineAsr::load(&path, threads, Some(language))
        .map(|e| Arc::new(e) as Arc<dyn AsrEngine>)
        .map_err(|e| murmur_core::CoreError::Load(e.to_string()))
}

#[cfg(not(feature = "parakeet"))]
fn sherpa_online_engine(
    dir: &std::path::Path,
    _threads: usize,
    _language: &str,
) -> Result<Arc<dyn AsrEngine>, murmur_core::CoreError> {
    require(dir, true)?;
    Err(murmur_core::CoreError::Load(
        "this build has no sherpa-onnx engine (feature `parakeet`)".into(),
    ))
}

/// Session calls in murmur-core's own types: what the router's local
/// backend (`router_adapter::LocalBackend`) drives. The [`CoreApi`] impl
/// below maps the shell's types onto these.
impl MurmurCoreAdapter {
    /// Speech model loaded (dictation can start without waiting).
    pub fn is_ready(&self) -> bool {
        self.slot.lock().unwrap().core.is_some()
    }

    /// The loaded LLM cleaner (if any): the cloud backend (D18) shares it,
    /// so cloud text gets the same local cleanup as local ASR.
    pub fn cleaner(&self) -> Option<Arc<dyn Cleaner>> {
        self.slot.lock().unwrap().cleaner.clone()
    }

    /// The router's cleanup plan (D36 order: this PC → server → cloud):
    /// installed on the loaded core now and on every core a later load
    /// builds. `None` = the built-in LLM alone.
    pub fn set_cleanup_plan(&self, plan: Option<murmur_router::CleanupPlan>) {
        let mut s = self.slot.lock().unwrap();
        s.plan = plan;
        s.apply_plan();
    }

    /// Wait up to `wait` for a load in progress; `Err` = why it can't run.
    pub fn wait_ready(&self, wait: Duration) -> Result<(), String> {
        self.ready_core(wait).map(|_| ())
    }

    pub fn core_start(&self, cfg: fc::SessionConfig) -> Result<(), String> {
        let core = self.ready_core(LOAD_WAIT)?;
        core.start_session(cfg).map_err(|e| e.to_string())?;
        *self.active.write().unwrap() = Some(core);
        Ok(())
    }

    pub fn core_push(&self, pcm: &[i16]) -> bool {
        match self.active.read().unwrap().as_ref() {
            Some(c) => c.push_audio(pcm),
            None => false,
        }
    }

    pub fn core_set_context(&self, ctx: fc::FieldContext) {
        if let Some(c) = self.active() {
            c.set_context(ctx);
        }
    }

    pub fn core_partial(&self) -> Option<String> {
        self.active()?.partial().filter(|p| !p.trim().is_empty())
    }

    /// `None` = no active session.
    pub fn core_commit(&self) -> Option<murmur_core::CommitResult> {
        let core = self.active.write().unwrap().take();
        core.map(|c| c.commit())
    }

    pub fn core_learn_edit(
        &self,
        pasted: &str,
        edited: &str,
    ) -> Vec<murmur_core::learn::Candidate> {
        let core = self
            .active()
            .or_else(|| self.slot.lock().unwrap().core.clone());
        core.map(|c| c.learn_edit(pasted, edited))
            .unwrap_or_default()
    }
}

impl CoreApi for MurmurCoreAdapter {
    fn start_session(&self, cfg: SessionConfig) -> Result<(), String> {
        self.core_start(to_core_session(&cfg))
    }

    fn push_audio(&self, pcm: &[i16]) {
        self.core_push(pcm);
    }

    fn set_context(&self, ctx: FieldContext) {
        self.core_set_context(to_core_context(&ctx));
    }

    fn partial(&self) -> Option<String> {
        self.core_partial()
    }

    fn poll(&self) -> crate::core_api::Poll {
        let Some(core) = self.active() else {
            return crate::core_api::Poll::default();
        };
        let p = core.poll();
        crate::core_api::Poll {
            partial: p.partial.filter(|s| !s.trim().is_empty()),
            endpoint_reached: p.endpoint_reached,
            route: None,
        }
    }

    fn commit(&self) -> CommitResult {
        match self.core_commit() {
            Some(r) => from_core_result(r),
            None => CommitResult::failed("no active session"),
        }
    }

    fn cancel(&self) {
        if let Some(c) = self.active.write().unwrap().take() {
            c.cancel();
        }
    }

    fn learn_edit(&self, pasted: &str, edited: &str) -> Vec<LearnCandidate> {
        self.core_learn_edit(pasted, edited)
            .into_iter()
            .map(|cand| LearnCandidate {
                word: cand.corrected,
                heard: cand.original,
                replacement: None,
            })
            .collect()
    }
}

/// Startup entry: an adapter already loading the models from prefs.
pub fn make_core(prefs: &crate::prefs::Prefs, appdata: Option<&str>) -> Arc<MurmurCoreAdapter> {
    let a = MurmurCoreAdapter::new();
    a.load(ModelSpec::from_prefs(prefs, appdata));
    a.load_language(LanguageSpec::from_prefs(prefs, appdata));
    a.load_llm(LlmSpec::from_prefs(prefs, appdata));
    a
}

/// True when the prefs change means a different speech model must be loaded.
pub fn needs_reload(old: &crate::prefs::Prefs, new: &crate::prefs::Prefs) -> bool {
    ModelSpec::from_prefs(old, None) != ModelSpec::from_prefs(new, None)
}

/// True when the per-language model must be loaded, dropped or retried:
/// the choice changed, or it is chosen but not loaded (a folder that was
/// missing may be there now, e.g. after a download). Never touches the
/// default model.
pub fn needs_language_reload(
    core: &MurmurCoreAdapter,
    new: &crate::prefs::Prefs,
    appdata: Option<&str>,
) -> bool {
    let want = LanguageSpec::from_prefs(new, appdata);
    if core.language_spec() != want {
        return true;
    }
    matches!(
        core.language_status(),
        Some(ModelStatus::Missing { .. } | ModelStatus::Failed { .. })
    )
}

/// True when the prefs change means the LLM must be loaded or dropped.
pub fn needs_llm_reload(old: &crate::prefs::Prefs, new: &crate::prefs::Prefs) -> bool {
    LlmSpec::from_prefs(old, None) != LlmSpec::from_prefs(new, None)
}

// ------------------------------------------------------------------ mapping

fn parse_style(s: &str) -> fc::Style {
    let key = s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    serde_json::from_value(serde_json::Value::String(key)).unwrap_or_default()
}

fn to_core_styles(s: &Styles) -> fc::Styles {
    fc::Styles {
        personal: parse_style(&s.personal),
        work: parse_style(&s.work),
        email: parse_style(&s.email),
        other: parse_style(&s.other),
    }
}

fn to_core_level(l: CleanupLevel) -> fc::CleanupLevel {
    match l {
        CleanupLevel::None => fc::CleanupLevel::None,
        CleanupLevel::Light => fc::CleanupLevel::Light,
        CleanupLevel::Medium => fc::CleanupLevel::Medium,
        CleanupLevel::High => fc::CleanupLevel::High,
    }
}

pub(crate) fn to_core_dict(d: &[DictEntry]) -> murmur_core::dictionary::Dictionary {
    murmur_core::dictionary::Dictionary {
        entries: d
            .iter()
            .map(|e| murmur_core::dictionary::DictEntry {
                word: e.word.clone(),
                replacement: e.replacement.clone(),
                is_snippet: e.is_snippet && e.replacement.is_some(),
            })
            .collect(),
    }
}

pub fn to_core_session(c: &SessionConfig) -> fc::SessionConfig {
    fc::SessionConfig {
        languages: c.languages.clone(),
        dictionary: to_core_dict(&c.dictionary),
        styles: to_core_styles(&c.styles),
        cleanup_level: to_core_level(c.cleanup_level),
        raw_mode: c.raw_mode,
        max_samples: usize::try_from(c.max_samples).unwrap_or(usize::MAX).max(1),
        platform: fc::Platform::Windows,
        partial_interval_ms: c.partial_interval_ms,
        llm_timeout_ms: if c.llm_timeout_ms == 0 {
            fc::SessionConfig::default().llm_timeout_ms
        } else {
            c.llm_timeout_ms
        },
        vad: c.vad,
        hallucination_guard: c.hallucination_guard,
        spoken_cleanup: c.spoken_cleanup,
        llm_prefill: c.llm_prefill,
        endpoint_silence_ms: c.endpoint_silence_ms,
        segment_pause_ms: c.segment_pause_ms,
        ..fc::SessionConfig::default()
    }
}

/// Finer app kind first (terminal/AI change formatting); the style bucket
/// (which has a browser tab-title fallback) fills in when the kind is unknown.
pub fn to_core_category(kind: AppKind, bucket: StyleBucket) -> fc::AppCategory {
    match (kind, bucket) {
        (AppKind::Ai, _) => fc::AppCategory::AiPrompt,
        (AppKind::Email, _) => fc::AppCategory::Email,
        (AppKind::WorkMessaging, _) => fc::AppCategory::WorkChat,
        (AppKind::Messaging, _) => fc::AppCategory::PersonalChat,
        (AppKind::Document, _) => fc::AppCategory::Document,
        (AppKind::Terminal, _) => fc::AppCategory::Terminal,
        (AppKind::Other, StyleBucket::Email) => fc::AppCategory::Email,
        (AppKind::Other, StyleBucket::Work) => fc::AppCategory::WorkChat,
        (AppKind::Other, StyleBucket::Personal) => fc::AppCategory::PersonalChat,
        (AppKind::Other, StyleBucket::Code) => fc::AppCategory::Code,
        (AppKind::Other, StyleBucket::Other) => fc::AppCategory::Other,
    }
}

pub fn to_core_context(c: &FieldContext) -> fc::FieldContext {
    fc::FieldContext {
        // murmur-core's Windows lists key on the exe stem.
        app_id: c.app_id.trim_end_matches(".exe").to_string(),
        url_host: c.url_host.clone().unwrap_or_default(),
        app_category: to_core_category(c.app_kind, c.app_category),
        before: c.before.clone(),
        selected: c.selected.clone(),
        after: c.after.clone(),
        screen_words: c.screen_words.clone(),
        file_names: Vec::new(),
        context_known: true,
    }
}

pub fn from_core_result(r: murmur_core::CommitResult) -> CommitResult {
    use murmur_core::CommitStatus as S;
    let status = match r.status {
        S::Formatted => CommitStatus::Formatted,
        S::RawTranscript => CommitStatus::RawTranscript,
        S::Empty => CommitStatus::Empty,
        S::Error => CommitStatus::Error,
    };
    CommitResult {
        status,
        asr_text: r.asr_text,
        final_text: r.final_text,
        language: r.language,
        timings: Timings {
            asr_ms: r.timings.asr_ms,
            llm_ms: r.timings.llm_ms,
            total_ms: r.timings.total_ms,
            audio_ms: r.timings.audio_ms,
            dropped_samples: r.timings.dropped_samples,
            wait_ms: r.timings.wait_ms,
            segments: r.timings.segments,
            pre_asr_ms: r.timings.pre_asr_ms,
        },
        press_enter: r.press_enter,
        fallback_reason: r.fallback_reason,
        error: r.error,
        segments: r.segments,
        plain_text: r.plain_text,
        empty_reason: r.empty_reason,
        truncated: r.truncated,
        route: r.route,
        llm: r.llm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_background_model_uses_half_the_threads() {
        let w = |t| ModelSpec::Whisper {
            path: "m.bin".into(),
            threads: t,
        };
        assert_eq!(w(Some(8)).background(), w(Some(4)));
        assert_eq!(w(Some(1)).background(), w(Some(1)));
        assert_eq!(
            w(None).background(),
            w(Some((fc::default_threads() / 2).max(1)))
        );
        let m = ModelSpec::Mock { text: "x".into() };
        assert_eq!(m.clone().background(), m);
    }

    /// `SessionConfig::default()` has `max_samples: 0` (→ a 1-sample cap).
    /// The mock ASR ignored that; since core-p1 the VAD (D16) calls a
    /// 1-sample buffer silence and commits EMPTY, so give the session room.
    fn session() -> SessionConfig {
        SessionConfig {
            max_samples: 16_000 * 60,
            ..SessionConfig::default()
        }
    }

    #[test]
    fn default_model_path_is_under_appdata() {
        let p = default_model_path(Some(r"C:\Users\u\AppData\Roaming"));
        assert!(p.ends_with(Path::new("Murmur").join("models").join("ggml-base.bin")));
    }

    #[test]
    fn styles_parse_leniently() {
        assert_eq!(parse_style("casual"), fc::Style::Casual);
        assert_eq!(parse_style("Very Casual"), fc::Style::VeryCasual);
        assert_eq!(parse_style("formal"), fc::Style::Formal);
        assert_eq!(parse_style("nonsense"), fc::Style::Default);
    }

    #[test]
    fn session_mapping_keeps_dictionary_and_sets_windows() {
        let cfg = SessionConfig {
            languages: vec!["en".into()],
            dictionary: vec![
                DictEntry {
                    word: "gh".into(),
                    replacement: Some("GitHub".into()),
                    is_snippet: false,
                },
                DictEntry {
                    word: "sig".into(),
                    replacement: None,
                    is_snippet: true, // snippet without a body = plain word
                },
            ],
            cleanup_level: CleanupLevel::None,
            max_samples: 16_000 * 60,
            partial_interval_ms: Some(1000),
            ..SessionConfig::default()
        };
        let c = to_core_session(&cfg);
        assert_eq!(c.platform, fc::Platform::Windows);
        assert_eq!(c.forced_language(), Some("en"));
        assert_eq!(c.dictionary.entries.len(), 2);
        assert!(!c.dictionary.entries[1].is_snippet);
        assert_eq!(c.cleanup_level, fc::CleanupLevel::None);
        assert_eq!(c.max_samples, 16_000 * 60);
        assert_eq!(c.partial_interval_ms, Some(1000));
        let json = serde_json::to_string(&c.dictionary).unwrap();
        assert!(json.contains(r#""isSnippet":false"#), "{json}");
    }

    #[test]
    fn context_mapping() {
        let ctx = FieldContext {
            app_id: "slack.exe".into(),
            url_host: None,
            app_category: StyleBucket::Work,
            app_kind: AppKind::WorkMessaging,
            before: "Hi ".into(),
            ..FieldContext::default()
        };
        let c = to_core_context(&ctx);
        assert_eq!(c.app_id, "slack");
        assert_eq!(c.app_category, fc::AppCategory::WorkChat);
        assert_eq!(c.before, "Hi ");
        assert!(c.context_known);
        assert_eq!(
            to_core_category(AppKind::Other, StyleBucket::Email),
            fc::AppCategory::Email,
            "browser tab-title fallback"
        );
        assert_eq!(
            to_core_category(AppKind::Terminal, StyleBucket::Code),
            fc::AppCategory::Terminal
        );
        assert_eq!(
            to_core_category(AppKind::Other, StyleBucket::Code),
            fc::AppCategory::Code,
            "an app the user moved to Code"
        );
    }

    #[test]
    fn missing_model_is_a_clear_error_and_never_loads() {
        let a = MurmurCoreAdapter::new();
        let st = a.load_now(&ModelSpec::Whisper {
            path: PathBuf::from("/nonexistent/ggml-base.bin"),
            threads: None,
        });
        assert!(matches!(st, ModelStatus::Missing { .. }));
        let err = a.start_session(SessionConfig::default()).unwrap_err();
        assert!(err.contains("not found"), "{err}");
        assert!(err.contains("Nothing is downloaded"), "{err}");
        assert_eq!(a.commit().status, CommitStatus::Error);
    }

    #[test]
    fn async_load_is_awaited_by_start_session() {
        let a = MurmurCoreAdapter::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        a.on_status(move |st| s2.lock().unwrap().push(st.clone()));
        a.load(ModelSpec::Mock {
            text: "hello there".into(),
        });
        a.start_session(session()).unwrap();
        a.push_audio(&[3000; 16_000]);
        let r = a.commit();
        assert_eq!(r.status, CommitStatus::RawTranscript);
        assert_eq!(r.final_text.trim(), "hello there");
        let seen = seen.lock().unwrap();
        assert!(seen
            .iter()
            .any(|s| matches!(s, ModelStatus::Loading { .. })));
        assert!(seen.last().unwrap().is_ready());
    }

    #[test]
    fn a_slot_never_loaded_is_idle_not_loading() {
        // D24 cold fallback: no load runs until a dictation needs one, so
        // the status must not read as a load in progress.
        let a = MurmurCoreAdapter::new();
        assert!(matches!(a.status(), ModelStatus::Idle { ref path } if path.is_empty()));
        assert!(!a.status().is_ready());
        assert!(a.status().problem().is_some());
        // A wait on it gives up at once instead of waiting for a load.
        let t0 = Instant::now();
        assert!(a.wait_ready(Duration::from_secs(5)).is_err());
        assert!(t0.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn idle_status_names_the_file_and_says_when_it_is_missing() {
        let dir = std::env::temp_dir().join(format!("murmur-idle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ggml-large-v3-turbo.bin");
        std::fs::write(&file, b"x").unwrap();
        let there = ModelSpec::Whisper {
            path: file.clone(),
            threads: None,
        };
        assert_eq!(
            idle_status(&there),
            ModelStatus::Idle {
                path: file.display().to_string()
            }
        );
        // The adapter reports the same for a slot nobody loaded.
        let a = MurmurCoreAdapter::new();
        assert_eq!(a.reported_status(Some(&there)), idle_status(&there));
        assert!(
            matches!(a.reported_status(None), ModelStatus::Idle { ref path } if path.is_empty())
        );
        let gone = ModelSpec::Whisper {
            path: dir.join("nope.bin"),
            threads: None,
        };
        assert!(
            matches!(idle_status(&gone), ModelStatus::Missing { ref engine, .. } if engine == "whisper")
        );
        let pk = ModelSpec::Parakeet {
            dir: dir.join("no-dir"),
            threads: None,
            decoding: fc::ParakeetDecoding::default(),
        };
        assert!(
            matches!(idle_status(&pk), ModelStatus::Missing { ref engine, .. } if engine == "parakeet")
        );
        let pk = ModelSpec::Parakeet {
            dir: dir.clone(),
            threads: None,
            decoding: fc::ParakeetDecoding::default(),
        };
        assert!(matches!(idle_status(&pk), ModelStatus::Idle { .. }));
        let nm = ModelSpec::Nemotron {
            dir: dir.join("no-dir"),
            threads: None,
        };
        let st = idle_status(&nm);
        assert!(matches!(st, ModelStatus::Missing { ref engine, .. } if engine == "nemotron"));
        assert!(st.problem().unwrap().contains("Download Nemotron"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D140: the Nemotron choice is a sherpa online model on its own folder.
    #[test]
    fn nemotron_prefs_load_the_online_backend() {
        let prefs = crate::prefs::Prefs {
            asr_engine: crate::prefs::AsrEngineChoice::Nemotron,
            asr_threads: Some(4),
            ..crate::prefs::Prefs::default()
        };
        let spec = ModelSpec::from_prefs(&prefs, Some("/a"));
        let ModelSpec::Nemotron { ref dir, threads } = spec else {
            panic!("{spec:?}")
        };
        assert!(dir.ends_with(NEMOTRON_DIR));
        assert_eq!(threads, Some(4));
        let c = spec.clone().model_config();
        assert_eq!(c.asr_backend, fc::AsrBackend::SherpaOnline);
        assert_eq!(c.threads, 4);
        assert!(matches!(
            spec.background(),
            ModelSpec::Nemotron {
                threads: Some(2),
                ..
            }
        ));
    }

    #[test]
    fn cancel_then_commit_is_error_not_stale_text() {
        let a = MurmurCoreAdapter::new();
        a.load_now(&ModelSpec::Mock { text: "x".into() });
        a.start_session(session()).unwrap();
        a.push_audio(&[3000; 16_000]);
        a.cancel();
        assert_eq!(a.commit().status, CommitStatus::Error);
    }

    /// Capitalise + full stop.
    struct Sentence;
    impl Cleaner for Sentence {
        fn clean(
            &self,
            p: &murmur_core::cleanup::CleanPrompt,
            _deadline: Instant,
        ) -> Result<String, murmur_core::cleanup::CleanError> {
            let t = p.transcript.trim();
            let mut c = t.chars();
            let first = c.next().map(|f| f.to_uppercase().collect::<String>());
            Ok(format!("{}{}.", first.unwrap_or_default(), c.as_str()))
        }
    }

    fn fake_loader(delay_ms: u64, fail: Option<LlmStatus>) -> LlmLoader {
        Arc::new(move |_spec: &LlmSpec| {
            std::thread::sleep(Duration::from_millis(delay_ms));
            match &fail {
                Some(st) => Err(st.clone()),
                None => Ok(LlmLoaded {
                    cleaner: Arc::new(Sentence),
                    plugin: "fake-plugin".into(),
                    backend: None,
                }),
            }
        })
    }

    fn spec() -> LlmSpec {
        LlmSpec {
            model_path: PathBuf::from("/m/qwen.gguf"),
            lib_path: None,
            threads: Some(1),
        }
    }

    const SPEECH: &str = "please send the report today";

    fn dictate(a: &MurmurCoreAdapter) -> CommitResult {
        a.start_session(session()).unwrap();
        a.push_audio(&[3000; 16_000]);
        a.commit()
    }

    fn vk() -> WhisperBackend {
        WhisperBackend {
            backend: "Vulkan".into(),
            device: "Intel(R) Arc(TM) 140V GPU (16GB)".into(),
            gpu_error: None,
        }
    }

    #[test]
    fn whisper_on_the_gpu_has_no_cpu_reason() {
        let r = RunsOn::whisper(vk(), true, false);
        assert_eq!((r.cpu_reason, r.cpu_why.as_deref()), (None, None));
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["backend"], "Vulkan");
        assert!(j.get("cpu_reason").is_none() && j.get("cpu_why").is_none());
    }

    #[test]
    fn cpu_reason_forced() {
        // The plugin forced to the CPU reports CPU with no error, like a PC
        // without a GPU; the env var tells them apart.
        let r = RunsOn::whisper(WhisperBackend::cpu(), true, true);
        assert_eq!(r.cpu_reason, Some("forced"));
        assert_eq!(
            r.cpu_why.as_deref(),
            Some("the CPU is forced (MURMUR_WHISPER_DEVICE=cpu)")
        );
        // Forced also wins without the plugin.
        let r = RunsOn::whisper(WhisperBackend::cpu(), false, true);
        assert_eq!(r.cpu_reason, Some("forced"));
    }

    #[test]
    fn cpu_reason_plugin_missing() {
        let r = RunsOn::whisper(WhisperBackend::cpu(), false, false);
        assert_eq!(r.cpu_reason, Some("no_plugin"));
        let want = format!(
            "the graphics chip plugin ({}) is missing",
            murmur_core::whisper_plugin::GPU_PLUGIN_FILE
        );
        assert_eq!(r.cpu_why.as_deref(), Some(want.as_str()));
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["cpu_reason"], "no_plugin");
        assert_eq!(j["backend"], "CPU");
    }

    #[test]
    fn cpu_reason_no_vulkan_device() {
        let r = RunsOn::whisper(WhisperBackend::cpu(), true, false);
        assert_eq!(r.cpu_reason, Some("no_gpu"));
        assert_eq!(r.cpu_why.as_deref(), Some("no Vulkan graphics chip found"));
    }

    #[test]
    fn cpu_reason_gpu_init_error_is_short() {
        let b = WhisperBackend {
            gpu_error: Some("vk::Device::create failed: ErrorOutOfDeviceMemory\nstack: …".into()),
            ..WhisperBackend::cpu()
        };
        let r = RunsOn::whisper(b.clone(), true, false);
        assert_eq!(r.cpu_reason, Some("gpu_error"));
        assert_eq!(
            r.cpu_why.as_deref(),
            Some("the graphics chip failed (vk::Device::create failed: ErrorOutOfDeviceMemory)")
        );
        // The full error stays in `gpu_error`.
        assert!(r.backend.gpu_error.unwrap().contains("stack"));
        // The plugin failing outright (built-in engine took over) is the same reason.
        assert_eq!(
            RunsOn::whisper(b, false, false).cpu_reason,
            Some("gpu_error")
        );
        let long = "x".repeat(300);
        let s = short_error(&long);
        assert_eq!(s.chars().count(), 100);
        assert!(s.ends_with('…'));
        assert_eq!(short_error("\n  \n"), "unknown error");
    }

    #[test]
    fn sherpa_engines_give_no_cpu_reason() {
        let r = RunsOn::plain(WhisperBackend::cpu());
        assert_eq!((r.cpu_reason, r.cpu_why), (None, None));
    }

    #[test]
    fn whisper_probe_view_says_why_the_cpu() {
        use murmur_core::whisper_plugin::WhisperPluginError;
        let p = || PathBuf::from("C:/app/murmur_whisper_vulkan.dll");
        let gpu = whisper_backend_view(Ok((p(), vk())), false);
        assert!(gpu.gpu && gpu.cpu_why.is_none());
        let why = |v: LlmBackendView| v.cpu_why.unwrap();
        assert_eq!(
            why(whisper_backend_view(
                Ok((p(), WhisperBackend::cpu())),
                false
            )),
            "no Vulkan graphics chip found"
        );
        assert!(
            why(whisper_backend_view(Ok((p(), WhisperBackend::cpu())), true)).contains("forced")
        );
        let gone = || {
            Err(WhisperPluginError::PluginNotFound {
                tried: vec!["x: gone".into()],
            })
        };
        assert!(why(whisper_backend_view(gone(), false)).contains("plugin"));
        assert!(why(whisper_backend_view(gone(), true)).contains("forced"));
        let bad = whisper_backend_view(Err(WhisperPluginError::Backend("bad ABI".into())), false);
        assert_eq!(why(bad), "the graphics chip failed (bad ABI)");
    }

    #[test]
    fn backend_probe_view() {
        use murmur_core::llama::{LlamaLoadError, LlmBackend};
        let gpu = LlmBackendView::from_probe(Ok((
            PathBuf::from("C:/app/murmur_llm_vulkan.dll"),
            LlmBackend {
                backend: "Vulkan".into(),
                device: "Intel(R) Arc(TM) 140V GPU".into(),
                gpu_error: None,
            },
        )));
        assert!(gpu.gpu);
        assert_eq!(gpu.device, "Intel(R) Arc(TM) 140V GPU");
        assert_eq!(gpu.plugin.as_deref(), Some("C:/app/murmur_llm_vulkan.dll"));
        let cpu = LlmBackendView::from_probe(Ok((
            PathBuf::from("C:/app/murmur_llm.dll"),
            LlmBackend {
                backend: "CPU".into(),
                device: "CPU".into(),
                gpu_error: None,
            },
        )));
        assert!(!cpu.gpu && cpu.error.is_none());
        let none = LlmBackendView::from_probe(Err(LlamaLoadError::PluginNotFound {
            tried: vec!["x: gone".into()],
        }));
        assert!(!none.gpu && none.plugin.is_none());
        assert!(none.error.unwrap().contains("plugin not found"));
        // A missing plugin is reported, not cached as "CPU".
        let v = llm_backend_probe(Some("/nonexistent/murmur_llm_vulkan.dll"));
        assert!(!v.gpu && v.plugin.is_none() && v.error.is_some());
        let j = serde_json::to_value(&gpu).unwrap();
        assert_eq!(j["gpu"], true);
        assert!(j.get("error").is_none());
    }

    #[test]
    fn ready_status_says_where_cleanup_runs() {
        let st = LlmStatus::Ready {
            path: "m.gguf".into(),
            plugin: "murmur_llm_vulkan.dll".into(),
            load_ms: 3,
            backend: Some(Box::new(murmur_core::llama::LlmBackend {
                backend: "Vulkan".into(),
                device: "iGPU".into(),
                gpu_error: None,
            })),
        };
        let j = serde_json::to_value(&st).unwrap();
        assert_eq!(j["backend"]["backend"], "Vulkan");
        assert_eq!(j["backend"]["device"], "iGPU");
        let old = LlmStatus::Ready {
            path: "m.gguf".into(),
            plugin: "murmur_llm.dll".into(),
            load_ms: 3,
            backend: None,
        };
        assert!(serde_json::to_value(&old).unwrap().get("backend").is_none());
    }

    #[test]
    fn llm_off_means_raw_transcript() {
        let a = MurmurCoreAdapter::with_llm_loader(fake_loader(0, None));
        a.load_now(&ModelSpec::Mock {
            text: SPEECH.into(),
        });
        assert_eq!(a.load_llm_now(None), LlmStatus::Off);
        assert_eq!(dictate(&a).status, CommitStatus::RawTranscript);
    }

    #[test]
    fn llm_joins_a_running_core_and_can_leave_again() {
        let a = MurmurCoreAdapter::with_llm_loader(fake_loader(0, None));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        a.on_llm_status(move |st| s2.lock().unwrap().push(st.clone()));
        a.load_now(&ModelSpec::Mock {
            text: SPEECH.into(),
        });
        assert_eq!(dictate(&a).status, CommitStatus::RawTranscript);
        let st = a.load_llm_now(Some(spec()));
        assert!(st.is_ready(), "{st:?}");
        let r = dictate(&a);
        assert_eq!(r.status, CommitStatus::Formatted, "{r:?}");
        assert!(r.final_text.starts_with("Please send"), "{r:?}");
        assert_eq!(r.asr_text, SPEECH, "raw kept for undo-AI-edit");
        a.load_llm_now(None);
        assert_eq!(dictate(&a).status, CommitStatus::RawTranscript);
        let seen = seen.lock().unwrap();
        assert!(seen.iter().any(|s| matches!(s, LlmStatus::Loading { .. })));
        assert_eq!(seen.last(), Some(&LlmStatus::Off));
    }

    #[test]
    fn llm_ready_before_asr_is_used_once_asr_lands() {
        let a = MurmurCoreAdapter::with_llm_loader(fake_loader(0, None));
        a.load_llm_now(Some(spec()));
        a.load_now(&ModelSpec::Mock {
            text: SPEECH.into(),
        });
        assert_eq!(dictate(&a).status, CommitStatus::Formatted);
    }

    #[test]
    fn llm_failure_never_blocks_dictation() {
        let missing = LlmStatus::PluginMissing {
            path: "/m/qwen.gguf".into(),
            message: "llm plugin not found (x)".into(),
        };
        let a = MurmurCoreAdapter::with_llm_loader(fake_loader(0, Some(missing.clone())));
        a.load_now(&ModelSpec::Mock {
            text: SPEECH.into(),
        });
        assert_eq!(a.load_llm_now(Some(spec())), missing);
        assert!(a
            .llm_status()
            .problem()
            .unwrap()
            .contains(llm_plugin_file()));
        assert_eq!(dictate(&a).status, CommitStatus::RawTranscript);
        assert!(a.status().is_ready());
    }

    #[test]
    fn superseded_llm_load_does_not_win() {
        let a = MurmurCoreAdapter::with_llm_loader(fake_loader(150, None));
        a.load_now(&ModelSpec::Mock {
            text: SPEECH.into(),
        });
        a.load_llm(Some(spec()));
        assert!(matches!(a.llm_status(), LlmStatus::Loading { .. }));
        a.load_llm(None); // user unticks while it loads
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(a.llm_status(), LlmStatus::Off);
        assert_eq!(dictate(&a).status, CommitStatus::RawTranscript);
    }

    #[test]
    fn real_loader_reports_missing_model_and_missing_plugin() {
        let load = llama_loader();
        let Err(st) = load(&LlmSpec {
            model_path: PathBuf::from("/nonexistent/qwen.gguf"),
            ..spec()
        }) else {
            panic!("loaded a nonexistent model")
        };
        assert!(matches!(st, LlmStatus::Missing { .. }), "{st:?}");
        assert!(st.problem().unwrap().contains("Nothing is downloaded"));
        let Err(st) = load(&LlmSpec {
            model_path: PathBuf::from(env!("CARGO_MANIFEST_PATH")),
            lib_path: Some(PathBuf::from("/nonexistent/libmurmur_llm.so")),
            threads: Some(1),
        }) else {
            panic!("loaded a nonexistent plugin")
        };
        assert!(matches!(st, LlmStatus::PluginMissing { .. }), "{st:?}");
    }

    #[test]
    fn default_llm_is_the_1_5b_unless_only_the_old_0_5b_is_there() {
        let dir = std::env::temp_dir().join(format!("murmur-default-llm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Nothing there: the 1.5B (what the "not found" message names).
        assert_eq!(default_llm_in(&dir), dir.join(DEFAULT_LLM_FILE));
        // Only the 0.5B (the default before): keep using it.
        std::fs::write(dir.join(LEGACY_LLM_FILE), b"x").unwrap();
        assert_eq!(default_llm_in(&dir), dir.join(LEGACY_LLM_FILE));
        // Both: the 1.5B.
        std::fs::write(dir.join(DEFAULT_LLM_FILE), b"x").unwrap();
        assert_eq!(default_llm_in(&dir), dir.join(DEFAULT_LLM_FILE));
        assert!(LEGACY_LLM_FILE.contains("0.5b") && DEFAULT_LLM_FILE.contains("1.5b"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn llm_spec_follows_prefs() {
        let mut p = crate::prefs::Prefs::default();
        assert_eq!(
            LlmSpec::from_prefs(&p, Some("/ad")),
            None,
            "D5: off by default"
        );
        p.llm_enabled = true;
        let s = LlmSpec::from_prefs(&p, Some("/ad")).unwrap();
        assert!(s.model_path.ends_with(DEFAULT_LLM_FILE));
        assert_eq!(s.lib_path, None);
        let mut q = p.clone();
        q.llm_lib_path = Some("  ".into());
        assert!(!needs_llm_reload(&p, &q), "blank lib path = default lookup");
        q.llm_model_path = Some("/m/qwen2.5-1.5b.gguf".into());
        assert!(needs_llm_reload(&p, &q));
        assert!(!needs_reload(&p, &q), "LLM change never reloads whisper");
        q.llm_enabled = false;
        q.llm_timeout_ms = 3000;
        assert!(needs_llm_reload(&p, &q));
    }

    #[test]
    fn llm_timeout_reaches_the_core() {
        let c = to_core_session(&SessionConfig {
            llm_timeout_ms: 2500,
            ..SessionConfig::default()
        });
        assert_eq!(c.llm_timeout_ms, 2500);
        let c = to_core_session(&SessionConfig::default());
        assert_eq!(c.llm_timeout_ms, 1500, "0 = core default");
    }

    #[test]
    fn parakeet_pref_selects_the_model_directory() {
        let p = crate::prefs::Prefs {
            asr_engine: crate::prefs::AsrEngineChoice::Parakeet,
            ..Default::default()
        };
        let spec = ModelSpec::from_prefs(&p, Some("/ad"));
        let ModelSpec::Parakeet { dir, .. } = &spec else {
            panic!("{spec:?}")
        };
        assert!(dir.ends_with(DEFAULT_PARAKEET_DIR));
        assert_eq!(spec.model_config().asr_backend, fc::AsrBackend::Parakeet);
        assert!(needs_reload(&crate::prefs::Prefs::default(), &p));
        let a = MurmurCoreAdapter::new();
        let st = a.load_now(&ModelSpec::Parakeet {
            dir: PathBuf::from("/nonexistent/parakeet"),
            threads: None,
            decoding: fc::ParakeetDecoding::Auto,
        });
        assert!(
            matches!(&st, ModelStatus::Missing { engine, .. } if engine == "parakeet"),
            "{st:?}"
        );
        assert!(st.problem().unwrap().contains("Parakeet model folder"));
    }

    #[test]
    fn parakeet_decoding_pref_reaches_the_model_config_and_reloads() {
        let mut p = crate::prefs::Prefs {
            asr_engine: crate::prefs::AsrEngineChoice::Parakeet,
            ..Default::default()
        };
        // Desktop default: auto (omitted from the core's JSON).
        let cfg = ModelSpec::from_prefs(&p, None).model_config();
        assert_eq!(cfg.parakeet_decoding, fc::ParakeetDecoding::Auto);
        let old = p.clone();
        p.developer.parakeet_decoding = fc::ParakeetDecoding::Greedy;
        let cfg = ModelSpec::from_prefs(&p, None).model_config();
        assert_eq!(cfg.parakeet_decoding, fc::ParakeetDecoding::Greedy);
        assert!(needs_reload(&old, &p), "recognizer set changes");
        // Whisper ignores it: no reload.
        let mut w = crate::prefs::Prefs::default();
        let w0 = w.clone();
        w.developer.parakeet_decoding = fc::ParakeetDecoding::Greedy;
        assert!(!needs_reload(&w0, &w));
    }

    #[test]
    fn session_flags_reach_the_core() {
        let c = to_core_session(&SessionConfig {
            spoken_cleanup: false,
            vad: false,
            ..SessionConfig::default()
        });
        assert!(!c.spoken_cleanup && !c.vad);
        assert!(c.hallucination_guard && c.llm_prefill);
    }

    #[test]
    fn core_p1_result_fields_survive_mapping() {
        let a = MurmurCoreAdapter::new();
        a.load_now(&ModelSpec::Mock {
            text: "ship it press enter".into(),
        });
        let r = dictate(&a);
        assert_eq!(
            r.segments.last(),
            Some(&crate::core_api::PasteSegment::Key {
                key: crate::core_api::PasteKey::Enter
            })
        );
        assert!(!r.plain_text.is_empty());
        a.start_session(session()).unwrap();
        a.push_audio(&[0; 16_000]);
        let r = a.commit();
        assert_eq!(r.status, CommitStatus::Empty);
        assert_eq!(r.empty_reason.as_deref(), Some("no_speech"), "{r:?}");
    }

    #[test]
    fn segment_pause_reaches_the_core_config() {
        let p = crate::prefs::Prefs::default();
        let on = to_core_session(&p.session_config());
        assert_eq!(on.segment_pause_ms, Some(800));
        assert_eq!(on.segment_min_ms, None, "core default");
        assert_eq!(on.segment_soft_max_ms, None, "core default");
        let j = serde_json::to_value(&on).unwrap();
        assert_eq!(j["segment_pause_ms"], 800);
    }

    #[test]
    fn d22_result_fields_map_and_default_to_zero() {
        let mut r: murmur_core::CommitResult = serde_json::from_value(serde_json::json!({
            "status": "FORMATTED", "asr_text": "a", "final_text": "a", "language": null,
            "press_enter": false, "fallback_reason": null, "truncated": false, "error": null,
            "timings": {"audio_ms": 1, "asr_ms": 2, "llm_ms": 0, "postprocess_ms": 0,
                        "total_ms": 3, "dropped_samples": 0},
            "route": {"engine": "local"}
        }))
        .unwrap();
        let s = from_core_result(r.clone());
        assert_eq!(
            (s.timings.wait_ms, s.timings.segments, s.timings.pre_asr_ms),
            (0, 0, 0)
        );
        assert_eq!(s.route.unwrap().client_ms, None);
        r.timings.wait_ms = 7;
        r.timings.segments = 2;
        r.timings.pre_asr_ms = 900;
        r.route.as_mut().unwrap().client_ms = Some(450);
        let j = serde_json::to_value(&r).unwrap();
        let back: murmur_core::CommitResult = serde_json::from_value(j).unwrap();
        let s = from_core_result(back);
        assert_eq!(
            (s.timings.wait_ms, s.timings.segments, s.timings.pre_asr_ms),
            (7, 2, 900)
        );
        assert_eq!(s.route.unwrap().client_ms, Some(450));
    }

    fn mock_lang(text: &str, path: &str) -> LanguageSpec {
        LanguageSpec {
            language: HEBREW.into(),
            model: fc::LanguageModel {
                asr_backend: fc::AsrBackend::Mock { text: text.into() },
                asr_path: path.into(),
                ..fc::LanguageModel::default()
            },
            lid_path: None,
        }
    }

    fn dictate_in(a: &MurmurCoreAdapter, languages: &[&str]) -> CommitResult {
        a.start_session(SessionConfig {
            languages: languages.iter().map(|l| l.to_string()).collect(),
            ..session()
        })
        .unwrap();
        a.push_audio(&[3000; 16_000]);
        a.commit()
    }

    #[test]
    fn hebrew_choice_becomes_the_languages_he_route() {
        use crate::prefs::{HebrewModel, Prefs};
        let mut p = Prefs {
            asr_engine: crate::prefs::AsrEngineChoice::Parakeet,
            ..Prefs::default()
        };
        assert_eq!(
            p.hebrew_model,
            HebrewModel::Zipformer,
            "recommended default"
        );
        let cfg = model_config(&p, Some("C:/AppData"));
        assert_eq!(
            cfg.asr_backend,
            fc::AsrBackend::Parakeet,
            "default model unchanged"
        );
        let he = &cfg.languages["he"];
        assert_eq!(he.asr_backend, fc::AsrBackend::SherpaOnline);
        assert!(Path::new(&he.asr_path)
            .ends_with(Path::new("Murmur").join("models").join(ZIPFORMER_HE_DIR)));
        assert_eq!(cfg.language_route(Some("he-IL")), Some("he"));
        assert_eq!(cfg.language_route(Some("en")), None);
        // The same JSON murmur-core / murmur-server read.
        let j = serde_json::to_value(&cfg).unwrap();
        assert_eq!(j["languages"]["he"]["asr_backend"], "sherpa_online");
        p.hebrew_model = HebrewModel::ParakeetHe;
        let he = model_config(&p, None).languages["he"].clone();
        assert_eq!(he.asr_backend, fc::AsrBackend::Parakeet);
        assert!(he.asr_path.ends_with(PARAKEET_HE_DIR));
        p.hebrew_model = HebrewModel::None;
        assert!(model_config(&p, None).languages.is_empty());
        assert!(serde_json::to_value(model_config(&p, None))
            .unwrap()
            .get("languages")
            .is_none());
        // Old prefs files get the recommended model.
        let old: Prefs = serde_json::from_str(r#"{"asr_engine":"parakeet"}"#).unwrap();
        assert_eq!(old.hebrew_model, HebrewModel::Zipformer);
        let j = serde_json::to_value(&p).unwrap();
        assert_eq!(j["hebrew_model"], "none");
    }

    #[test]
    fn language_id_is_set_only_when_its_model_is_there() {
        use crate::prefs::{HebrewModel, Prefs};
        let appdata = std::env::temp_dir().join(format!("murmur-lid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&appdata);
        let ad = appdata.display().to_string();
        let mut p = Prefs::default();
        // No tiny model: auto-detect stays on the default model (before H6).
        let cfg = model_config(&p, Some(&ad));
        assert_eq!(cfg.lid_path, None);
        assert_eq!(cfg.lid_model(), None);
        let dir = models_dir(Some(&ad));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(LID_FILE), b"x").unwrap();
        let cfg = model_config(&p, Some(&ad));
        assert!(cfg.lid_path.as_deref().unwrap().ends_with(LID_FILE));
        assert_eq!(
            cfg.lid_model(),
            cfg.lid_path.as_deref(),
            "on: a Hebrew route exists"
        );
        let spec = LanguageSpec::from_prefs(&p, Some(&ad)).unwrap();
        assert_eq!(spec.lid_path, cfg.lid_path);
        // No Hebrew model chosen: no route, no language ID.
        p.hebrew_model = HebrewModel::None;
        assert_eq!(model_config(&p, Some(&ad)).lid_model(), None);
        let _ = std::fs::remove_dir_all(&appdata);
    }

    /// D113: a fresh install is Automatic, whatever the keyboard layout;
    /// with the Hebrew model and the language-ID model the PC's config has
    /// both, and the core then decodes Hebrew speech on the Hebrew model.
    #[test]
    fn automatic_default_sends_hebrew_speech_to_the_hebrew_model() {
        use crate::keyboard_language::{resolve, Source};
        use murmur_core::asr::MockAsr;
        use murmur_core::lid::MockLid;
        let p = crate::prefs::Prefs::default();
        let (languages, source) = resolve(&p.languages, p.keyboard_language, Some("en"));
        assert_eq!((languages.as_slice(), source), (&[][..], Source::Auto));

        let appdata = std::env::temp_dir().join(format!("murmur-auto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&appdata);
        let ad = appdata.display().to_string();
        let dir = models_dir(Some(&ad));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(LID_FILE), b"x").unwrap();
        let cfg = model_config(&p, Some(&ad));
        let _ = std::fs::remove_dir_all(&appdata);
        assert!(cfg.lid_model().is_some(), "language ID on");
        assert_eq!(cfg.language_route(Some("he")), Some("he"));

        let he = Arc::new(MockAsr::new("שלום עולם"));
        let core = murmur_core::MurmurCore::from_language_engines_with_lid(
            Arc::new(MockAsr::new("hello there")),
            vec![("he".into(), he.clone())],
            Some(Arc::new(MockLid::new("he"))),
            None,
        );
        core.start_session(fc::SessionConfig {
            languages,
            ..Default::default()
        })
        .unwrap();
        let speech: Vec<i16> = (0..800 * 16)
            .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
            .collect();
        for c in speech.chunks(640) {
            core.push_audio(c);
        }
        let r = core.commit();
        assert!(r.asr_text.contains("שלום עולם"), "{r:?}");
        assert!(he.calls() >= 1);
    }

    #[test]
    fn hebrew_dictations_decode_on_the_hebrew_model_next_to_the_default() {
        let a = MurmurCoreAdapter::new();
        a.load_now(&ModelSpec::Mock {
            text: "hello there".into(),
        });
        assert_eq!(a.language_status(), None);
        let st = a.load_language_now(Some(mock_lang("שלום עולם", "mock-he")));
        assert!(matches!(st, Some(ModelStatus::Ready { .. })), "{st:?}");
        assert!(dictate_in(&a, &["he"]).final_text.contains("שלום עולם"));
        assert!(dictate_in(&a, &["en"])
            .final_text
            .to_lowercase()
            .contains("hello there"));
        // Auto-detect stays on the default model (D33 decision 6).
        assert!(dictate_in(&a, &[])
            .final_text
            .to_lowercase()
            .contains("hello there"));
        // Dropping the route sends Hebrew back to the default model.
        assert_eq!(a.load_language_now(None), None);
        assert!(dictate_in(&a, &["he"])
            .final_text
            .to_lowercase()
            .contains("hello there"));
    }

    #[test]
    fn a_missing_hebrew_folder_never_blocks_the_default_model() {
        let a = MurmurCoreAdapter::new();
        a.load_now(&ModelSpec::Mock {
            text: "fine".into(),
        });
        let mut spec = mock_lang("x", "/nonexistent/zipformer-he");
        spec.model.asr_backend = fc::AsrBackend::SherpaOnline;
        let st = a.load_language_now(Some(spec.clone()));
        assert!(
            matches!(st, Some(ModelStatus::Missing { ref path, .. }) if path.contains("zipformer-he")),
            "{st:?}"
        );
        assert!(a.status().is_ready());
        assert!(dictate_in(&a, &["he"]).final_text.contains("fine"));
        // Saving prefs again retries a missing model (it may have been
        // downloaded since); a loaded one with the same choice is left alone.
        let mut p = crate::prefs::Prefs {
            hebrew_model: crate::prefs::HebrewModel::None,
            ..Default::default()
        };
        assert!(needs_language_reload(&a, &p, None), "choice changed");
        a.load_language_now(LanguageSpec::from_prefs(&p, None));
        assert!(!needs_language_reload(&a, &p, None));
        p.hebrew_model = crate::prefs::HebrewModel::Zipformer;
        a.load_language_now(LanguageSpec::from_prefs(&p, None));
        assert!(matches!(
            a.language_status(),
            Some(ModelStatus::Missing { .. })
        ));
        assert!(needs_language_reload(&a, &p, None), "missing = retry");
    }

    #[test]
    fn reload_needed_only_for_model_prefs() {
        let a = crate::prefs::Prefs::default();
        let mut b = a.clone();
        b.enable_sounds = false;
        assert!(!needs_reload(&a, &b));
        b.model_path = Some("C:/m/ggml-small.bin".into());
        assert!(needs_reload(&a, &b));
    }
}
