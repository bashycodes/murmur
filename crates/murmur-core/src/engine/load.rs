//! Loading the models a core is built from, with their timings.

use super::*;

#[cfg(any(feature = "whisper", feature = "llm"))]
fn require_file(path: &str) -> Result<(), CoreError> {
    if std::path::Path::new(path).is_file() {
        Ok(())
    } else {
        Err(CoreError::ModelNotFound { path: path.into() })
    }
}

/// Parakeet's `asr_path` is a model directory, not a file.
#[cfg(feature = "parakeet")]
fn require_dir(path: &str) -> Result<(), CoreError> {
    if std::path::Path::new(path).is_dir() {
        Ok(())
    } else {
        Err(CoreError::ModelNotFound { path: path.into() })
    }
}

/// Phases a sherpa engine reported, as [`Phase`]s.
#[cfg(feature = "parakeet")]
fn sherpa_phases(p: &[murmur_asr_sherpa::LoadPhase]) -> Vec<Phase> {
    p.iter()
        .map(|p| Phase {
            name: p.name,
            ms: p.ms,
        })
        .collect()
}

/// A loaded engine and how long its load took.
type WithTiming<T> = (T, ModelTiming);

/// Build the engine for one model. `language` is the language the model
/// is configured for (`None` = the default model), reported by engines
/// that cannot tell (Parakeet, sherpa online). Adding a backend = one arm here (see
/// `config::AsrBackend`).
// `language` is used by the sherpa backends only, `threads` by the model backends.
#[cfg_attr(not(feature = "parakeet"), allow(unused_variables))]
pub(super) fn load_asr(
    m: &LanguageModel,
    cfg: &ModelConfig,
    language: Option<&str>,
) -> Result<WithTiming<Arc<dyn AsrEngine>>, CoreError> {
    use crate::config::AsrBackend;
    let t = Instant::now();
    let threads = m.threads.unwrap_or(cfg.threads).max(1);
    #[cfg_attr(not(feature = "whisper"), allow(unused_mut))]
    let mut runs_on = None;
    let (engine, backend, phases): (Arc<dyn AsrEngine>, LoadBackend, Vec<Phase>) = match &m
        .asr_backend
    {
        AsrBackend::Mock { text } => (
            Arc::new(crate::asr::MockAsr::new(text)),
            LoadBackend::Mock,
            Vec::new(),
        ),
        #[cfg(feature = "whisper")]
        AsrBackend::Whisper => {
            let (w, r) = load_whisper(&m.asr_path, cfg, threads)?;
            runs_on = r;
            (w, LoadBackend::Whisper, Vec::new())
        }
        #[cfg(not(feature = "whisper"))]
        AsrBackend::Whisper => {
            return Err(CoreError::Load(
                "built without the `whisper` feature".into(),
            ))
        }
        #[cfg(feature = "parakeet")]
        AsrBackend::Parakeet => {
            require_dir(&m.asr_path)?;
            let p =
                crate::parakeet::ParakeetAsr::load_with(&m.asr_path, threads, m.parakeet_decoding)
                    .map_err(|e| CoreError::Load(e.to_string()))?
                    .with_language(language.unwrap_or("en"));
            let phases = sherpa_phases(p.load_phases());
            (Arc::new(p), LoadBackend::Parakeet, phases)
        }
        #[cfg(feature = "parakeet")]
        AsrBackend::SherpaOnline => {
            require_dir(&m.asr_path)?;
            let z = crate::sherpa_online::SherpaOnlineAsr::load(&m.asr_path, threads, language)
                .map_err(|e| CoreError::Load(e.to_string()))?;
            let phases = sherpa_phases(z.load_phases());
            (Arc::new(z), LoadBackend::SherpaOnline, phases)
        }
        #[cfg(not(feature = "parakeet"))]
        AsrBackend::Parakeet | AsrBackend::SherpaOnline => {
            return Err(CoreError::Load(
                "built without the `parakeet` feature".into(),
            ))
        }
    };
    let timing = ModelTiming {
        kind: ModelKind::Asr,
        language: language.map(str::to_string),
        backend,
        ms: ms_since(t),
        phases,
        reused: false,
        runs_on,
    };
    Ok((engine, timing))
}

/// A whisper model's files exist; its VAD model, if any.
#[cfg(feature = "whisper")]
fn whisper_inputs<'a>(path: &str, cfg: &'a ModelConfig) -> Result<Option<&'a str>, CoreError> {
    require_file(path)?;
    let vad = cfg.vad_model_path.as_deref().filter(|v| !v.is_empty());
    if let Some(v) = vad {
        require_file(v)?;
    }
    Ok(vad)
}

/// A whisper ASR model: through the GPU plugin when
/// [`ModelConfig::whisper_lib`] names one (D84; the one seam,
/// [`crate::whisper_plugin::load_with_fallback`]), else, or when the plugin
/// does not load, on the built-in CPU whisper.cpp. Where it runs is
/// reported only when a plugin was asked for.
#[cfg(all(feature = "whisper", feature = "whisper-plugin"))]
fn load_whisper(
    path: &str,
    cfg: &ModelConfig,
    threads: usize,
) -> Result<(Arc<dyn AsrEngine>, Option<WhisperBackend>), CoreError> {
    use crate::whisper_plugin::{builtin, load_with_fallback, PluginOptions, PluginOutcome};
    let opts = PluginOptions {
        threads,
        fit_ctx: cfg.whisper_fit_ctx,
        vad_model: whisper_inputs(path, cfg)?.map(str::to_string),
    };
    let Some(lib) = cfg.whisper_lib.as_deref().filter(|l| !l.is_empty()) else {
        return Ok((builtin(path, &opts)?, None));
    };
    let w = load_with_fallback(path, &opts, Some(lib))?;
    let mut runs_on = w.backend;
    // Asked for by path, so a missing plugin is worth a reason too.
    if let PluginOutcome::NotFound(e) = w.plugin {
        runs_on.gpu_error = Some(e);
    }
    Ok((w.engine, Some(runs_on)))
}

#[cfg(all(feature = "whisper", not(feature = "whisper-plugin")))]
fn load_whisper(
    path: &str,
    cfg: &ModelConfig,
    threads: usize,
) -> Result<(Arc<dyn AsrEngine>, Option<WhisperBackend>), CoreError> {
    let vad = whisper_inputs(path, cfg)?;
    let mut w = crate::whisper::WhisperEngine::load(path, threads)
        .map_err(|e| CoreError::Load(e.to_string()))?
        .with_fit_ctx(cfg.whisper_fit_ctx);
    if let Some(v) = vad {
        w = w.with_silero_vad(v);
    }
    let runs_on = cfg
        .whisper_lib
        .as_deref()
        .filter(|l| !l.is_empty())
        .map(|_| WhisperBackend {
            gpu_error: Some(
                "whisper_lib is set, but this build has no `whisper-plugin` feature".into(),
            ),
            ..WhisperBackend::cpu()
        });
    Ok((Arc::new(w), runs_on))
}

/// The language identifier of `cfg` ([`ModelConfig::lid_model`]): `None`
/// unless `lid_path` is set and a language model is configured (D34).
pub(super) fn load_lid(
    cfg: &ModelConfig,
) -> Result<Option<WithTiming<Arc<dyn LanguageId>>>, CoreError> {
    let Some(path) = cfg.lid_model() else {
        return Ok(None);
    };
    #[cfg(feature = "whisper")]
    {
        require_file(path)?;
        let t = Instant::now();
        let lid = crate::lid::WhisperLid::load(path, cfg.threads, true).map_err(CoreError::Load)?;
        let timing = ModelTiming {
            kind: ModelKind::Lid,
            language: None,
            backend: LoadBackend::Whisper,
            ms: ms_since(t),
            phases: Vec::new(),
            reused: false,
            runs_on: None,
        };
        Ok(Some((Arc::new(lid), timing)))
    }
    #[cfg(not(feature = "whisper"))]
    {
        let _ = path;
        Err(CoreError::Load(
            "lid_path set but built without the `whisper` feature".into(),
        ))
    }
}

/// One [`MurmurCore`] load in progress: its timings, and the LLM a previous
/// engine kept for it ([`crate::llm_keep`]). That LLM is taken out first,
/// so a kept model that does not match is freed before anything loads; a
/// matching one goes back into the slot if the load fails before
/// [`Load::finish`] (a speech model that did not load), so a retry still
/// reuses it.
pub(super) struct Load<'s> {
    slot: &'s LlmSlot,
    started: Instant,
    models: Vec<ModelTiming>,
    kept_llm: Option<KeptLlm>,
}

impl<'s> Load<'s> {
    pub(super) fn start(slot: &'s LlmSlot, cfg: &ModelConfig) -> Self {
        Self {
            slot,
            started: Instant::now(),
            models: Vec::new(),
            kept_llm: slot.take(LlmKey::of(cfg).as_ref()),
        }
    }

    /// Record a loaded model's timing; returns the engine.
    pub(super) fn add<T>(&mut self, (engine, timing): WithTiming<T>) -> T {
        self.models.push(timing);
        engine
    }

    /// The LLM (kept or loaded), then the core.
    pub(super) fn finish(
        mut self,
        cfg: &ModelConfig,
        routes: AsrRoutes,
    ) -> Result<MurmurCore, CoreError> {
        let llm = match LlmKey::of(cfg) {
            None => None,
            Some(key) => Some(match self.kept_llm.take() {
                Some(kept) => {
                    self.models.push(llm_timing(0, Vec::new(), true));
                    kept
                }
                None => {
                    let t = Instant::now();
                    let (c, phases) = load_llm(cfg, &key.path)?;
                    self.models.push(llm_timing(ms_since(t), phases, false));
                    (key, c)
                }
            }),
        };
        let mut core = MurmurCore::from_routes(routes, llm.as_ref().map(|(_, c)| c.clone()));
        core.llm_key = llm.map(|(k, _)| k);
        core.load_timings = LoadTimings {
            total_ms: ms_since(self.started),
            models: std::mem::take(&mut self.models),
        };
        Ok(core)
    }
}

impl Drop for Load<'_> {
    fn drop(&mut self) {
        if let Some(kept) = self.kept_llm.take() {
            self.slot.keep(kept);
        }
    }
}

fn llm_timing(ms: u64, phases: Vec<Phase>, reused: bool) -> ModelTiming {
    ModelTiming {
        kind: ModelKind::Llm,
        language: None,
        backend: LoadBackend::Llama,
        ms,
        phases,
        reused,
        runs_on: None,
    }
}

/// Load the on-device LLM at `path`, with the plugin's own `model` and
/// `warm` (static prompt prefill) times.
#[cfg(feature = "llm")]
fn load_llm(cfg: &ModelConfig, path: &str) -> Result<(Arc<dyn Cleaner>, Vec<Phase>), CoreError> {
    use crate::llama::{LlamaCleaner, LlamaLoadError};
    require_file(path)?;
    let c = LlamaCleaner::load(path, cfg.threads, cfg.llm_lib.as_deref()).map_err(|e| match e {
        LlamaLoadError::PluginNotFound { tried } => CoreError::LlmLibNotFound { tried },
        e => CoreError::Load(e.to_string()),
    })?;
    if let Some(n) = cfg.llm_draft {
        c.set_draft(n);
    }
    let info: serde_json::Value = serde_json::from_str(&c.info).unwrap_or_default();
    let phases = [("model", "load_ms"), ("warm", "warm_ms")]
        .into_iter()
        .filter_map(|(name, field)| {
            Some(Phase {
                name,
                ms: info.get(field)?.as_u64()?,
            })
        })
        .collect();
    Ok((Arc::new(c), phases))
}

/// Asking for cleanup from a build that cannot do it is a config error, not
/// something to drop silently.
#[cfg(not(feature = "llm"))]
fn load_llm(_: &ModelConfig, _: &str) -> Result<(Arc<dyn Cleaner>, Vec<Phase>), CoreError> {
    Err(CoreError::Load(
        "llm_path set but built without the `llm` feature".into(),
    ))
}
