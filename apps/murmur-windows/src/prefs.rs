//! `prefs.json` in `%APPDATA%\Murmur\`. Unknown/missing fields fall back to defaults so old files
//! keep loading; a corrupt file is moved aside rather than silently lost.

pub use crate::core_api::DictEntry;
use crate::core_api::{CleanupLevel, SessionConfig, StyleBucket, Styles};
use crate::dictation::Policy;
use crate::hotkeys::{Bindings, Chord, Key};
use murmur_core::actions::{Action, StepKind, Trigger, VoiceActions};
use murmur_core::files::{write_atomic, write_unsynced};
use murmur_core::plugins_file::{from_server, Choice, Row};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, RwLock};

pub const APP_DIR: &str = "Murmur";
pub const FILE_NAME: &str = "prefs.json";

/// `prefs.json` schema revision ([`Prefs::migrate`]); a file without
/// `prefs_rev` is 0. Each rev moves values that were still the old default;
/// the reasons are in docs/DECISIONS.md.
/// * 1 (D22): hands-free auto-stop 2000 → 1500 ms.
/// * 2 (D24): server connect timeout 800 → 2500 ms.
/// * 3 (D27): chat styles casual, LLM budget 1500 → 3000 ms, cleanup None → No AI.
/// * 4 (D37): keyboard language on for "Detect automatically" (undone by rev 8).
/// * 5 (D57): push to talk Ctrl+Win → Right Alt.
/// * 6 (D109): built-in transform shortcuts Win+Alt+1/2 → Win+Shift+Q/W.
/// * 7 (D110): learn-from-edits re-read 1000 → 250 ms.
/// * 8 (D113): Automatic language is the default again.
/// * 9 (D114): `developer.decode_while_speaking` is no longer read.
/// * 10 (D105): the webhook setting becomes a voice action
///   ([`Prefs::take_legacy_webhook`], on every load).
/// * 11 (D130): Verbatim cleanup becomes Rules only (D199 then drops `spoken_cleanup`).
/// * 12 (D134): Style per app rows of `other` for AI apps / terminals dropped.
/// * 13 (D138): fixed-value settings are no longer read; `developer.server.tls`
///   becomes a `wss://` scheme
///   ([`crate::dev_settings::ServerSettings::migrate_tls`], on every load).
/// * 14 (D189): transforms become selected-text plugins
///   ([`Prefs::take_legacy_transforms`]).
/// * 15 (D217): plugins that start when a meeting ends are switched off: an
///   older build imported them as they were in the file.
pub const PREFS_REV: u32 = 15;

/// The learn-from-edits re-read interval before D110 (rev ≤ 6).
const OLD_LEARN_POLL_MS: u64 = 1_000;

/// The LLM budget default before D27 (rev ≤ 2): it timed out on nearly
/// every dictation (docs/findings/2026-10-23-server-llm-cleanup-cost.md).
const OLD_LLM_TIMEOUT_MS: u64 = 1500;
/// D27: Android's budget; prompt v2 + Qwen2.5-1.5B p50 ≈ 1.3 s.
pub const DEFAULT_LLM_TIMEOUT_MS: u64 = 3000;

/// The summary prompt this install starts from (D216): Murmur's. One from an
/// organization setup is saved as the person's own (D222).
pub fn default_summary_prompt() -> String {
    murmur_core::summary::default_prompt()
}

/// D27 layer 1: chats casual (no stiff final period), email and
/// everything else formal.
pub fn default_styles() -> Styles {
    Styles {
        personal: "casual".into(),
        work: "casual".into(),
        email: "formal".into(),
        other: "formal".into(),
    }
}

/// The pre-D27 default: every bucket formal.
fn all_formal(s: &Styles) -> bool {
    [&s.personal, &s.work, &s.email, &s.other]
        .iter()
        .all(|x| x.as_str() == "formal")
}

/// The hands-free auto-stop default before D22 (rev 0).
const OLD_HANDS_FREE_SILENCE_MS: u32 = 2000;

fn rev_zero() -> u32 {
    0
}

/// A prefs file without `onboarded` predates first-run setup: that user
/// already set the app up.
fn yes() -> bool {
    true
}

/// A prefs file without `theme` was written before the pref (0.7.1 and
/// earlier shipped without it): that install followed Windows and keeps
/// doing so (D104). Only a fresh install starts Dark.
fn theme_before_pref() -> Theme {
    Theme::System
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteMethod {
    #[default]
    CtrlV,
    ShiftInsert,
    /// KEYEVENTF_UNICODE typing (no clipboard involvement at all).
    Type,
}

/// How long History keeps a dictation. JSON: `keep` (forever), `days_30`,
/// `days_7`, `day` (24 h, the pre-redesign option, kept so old files load
/// unchanged) and `never` (don't keep; wipes existing rows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Retention {
    #[default]
    Keep,
    #[serde(rename = "days_30")]
    Days30,
    #[serde(rename = "days_7")]
    Days7,
    Day,
    Never,
}

/// App colour scheme (design: Settings → Appearance and app). `system`
/// follows the Windows light/dark setting. A fresh install starts Dark
/// (D104).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Light,
    #[default]
    Dark,
}

/// Local speech engine (D4/D12). Parakeet is English-only and needs a
/// build with the `parakeet` feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsrEngineChoice {
    Parakeet,
    /// Also any saved engine this build does not know (`serde(other)` must
    /// be the last variant).
    #[default]
    #[serde(other)]
    Whisper,
}

/// The Hebrew model (D33 `languages.he`, docs/proposals/hebrew-stt.md):
/// dictations with the language set to Hebrew decode on it, everything
/// else on the default model. It loads next to the default model when its
/// folder is there (Windows keeps both, decision 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HebrewModel {
    /// ivrit-ai zipformer2-66m-streaming-he int8 (72 MB, sherpa online).
    #[default]
    Zipformer,
    /// Parakeet-TDT-0.6B-v3-he int8 (673 MB, the Parakeet engine).
    ParakeetHe,
    /// ivrit-ai whisper-large-v3-turbo q5_0 (574 MB file, the whisper
    /// engine): the most accurate, for a PC with a GPU (Vulkan,
    /// `murmur_whisper_vulkan.dll`); slow on a CPU. With `hebrew_model_dir`
    /// set it is any whisper file from the server's library.
    IvritTurbo,
    /// No Hebrew route: Hebrew dictations use the default model.
    None,
}

/// Where catalogue model downloads come from while a server is set (D79).
/// Without a server they always come from Hugging Face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSource {
    /// The server's model library (D41): works with no internet.
    #[default]
    Server,
    /// Hugging Face (D31), as with no server.
    #[serde(rename = "huggingface")]
    HuggingFace,
}

/// Recordings kept for retry by default (the newest history rows).
pub const DEFAULT_RETRY_AUDIO_KEEP: u32 = 20;
/// Most recordings the setting accepts.
pub const MAX_RETRY_AUDIO_KEEP: u32 = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub shortcuts: Bindings,
    /// Input device name; `None` = system default.
    pub microphone: Option<String>,
    /// Empty = auto-detect.
    pub languages: Vec<String>,
    /// D37 "Keyboard language": each dictation uses the language of the
    /// foreground window's keyboard layout (Hebrew layout → Hebrew model);
    /// an unknown layout falls back to `languages` ([`crate::keyboard_language`]).
    pub keyboard_language: bool,
    /// D90: the language the Translate shortcut pastes in (`he`, `en`, …);
    /// empty = automatic: the other installed keyboard language (D58).
    pub translate_to: String,
    /// Read aloud's Reading speed, 0.5–2.0 (1.0 = normal; out of range is
    /// held to it when read, [`crate::tts::speaking_rate`]).
    pub read_aloud_speed: f32,
    /// Read aloud's voice: an installed voice's id, "" = automatic by the
    /// selection's language.
    pub read_aloud_voice: String,
    /// Read aloud on the own AI server: its speech model ("" = off, the
    /// system voice reads) and voice ("" = the server's default).
    pub read_aloud_server_model: String,
    pub read_aloud_server_voice: String,
    /// D105's webhook URL, read from an older file only: moved into a
    /// voice action and cleared ([`Prefs::take_legacy_webhook`]).
    #[serde(rename = "webhook_url", skip_serializing_if = "String::is_empty")]
    pub legacy_webhook_url: String,
    pub enable_sounds: bool,
    /// Mute other apps while dictating (on by default).
    pub mute_audio_while_dictating: bool,
    pub launch_at_login: bool,
    /// `system` / `light` / `dark`; Dark on a fresh install, System for a
    /// file from before the pref ([`theme_before_pref`]).
    #[serde(default = "theme_before_pref")]
    pub theme: Theme,
    /// First-run setup finished (or skipped). False only on a fresh
    /// install: a file from before this field reads as true.
    #[serde(default = "yes")]
    pub onboarded: bool,
    /// "What's new in Murmur 2.0" still to show (D181): a file from 1.x
    /// (without this field) reads as true; a fresh install has nothing new.
    #[serde(default = "yes")]
    pub whats_new_2: bool,
    /// AI cleanup strength; `None` = "Rules only" (no AI). A fresh install
    /// starts at Medium; every released file holds the key, so only a
    /// hand-made file without it gets Medium. The setup UI's
    /// `DEFAULT_LEVEL` (`ui/src/lib/setup-cleanup.ts`) must match.
    pub cleanup_level: CleanupLevel,
    pub raw_mode: bool,
    pub styles: Styles,
    /// "Style per app": exe stem (`slack`, lowercase, no `.exe`) or web
    /// host (`mail.example.com`) → bucket, over the built-in lists.
    pub app_buckets: BTreeMap<String, StyleBucket>,
    pub dictionary: Vec<DictEntry>,
    /// The server's team dictionary (`crate::team_dictionary`): the last
    /// list fetched or cached for the saved server, empty without one. In
    /// memory only (never in `prefs.json` or the page's prefs); merged under
    /// `dictionary` by [`Prefs::dictation_dictionary`].
    #[serde(skip)]
    pub team_dictionary: Vec<DictEntry>,
    pub paste_method: PasteMethod,
    pub restore_clipboard: bool,
    /// Override for the wait between Ctrl+V and clipboard restore; `None` =
    /// per-app default (500 ms, 3 s Outlook/Word/WhatsApp, 5 s remote viewers).
    pub paste_restore_delay_ms: Option<u64>,
    /// Texts at most this long use KEYEVENTF_UNICODE when the clipboard
    /// can't be opened.
    pub type_fallback_max_chars: usize,
    pub retention: Retention,
    /// Retry (DECISIONS D35): keep the recordings of this many newest
    /// history rows so they can be re-transcribed (0 = keep none).
    pub retry_audio_keep: u32,
    pub max_dictation_minutes: u64,
    /// Whisper ggml model; `None` = `%APPDATA%\Murmur\models\ggml-base.bin`.
    /// Never downloaded automatically (DECISIONS D9).
    pub model_path: Option<String>,
    /// ASR threads; `None` = core default (half the logical CPUs).
    pub asr_threads: Option<usize>,
    /// Which local engine `model_path` / `parakeet_model_dir` feed.
    pub asr_engine: AsrEngineChoice,
    /// Parakeet model directory; `None` = `%APPDATA%\Murmur\models\`
    /// `sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8`. Never downloaded.
    pub parakeet_model_dir: Option<String>,
    /// Model for dictations in Hebrew (`%APPDATA%\Murmur\models\<folder>`,
    /// see [`HebrewModel`]); downloaded only from Settings → Speech to text.
    pub hebrew_model: HebrewModel,
    /// A Hebrew model folder from the server's library (D41) in place of
    /// the catalogue folder of `hebrew_model` (which still picks the engine:
    /// `zipformer` = sherpa online, `parakeet_he` = Parakeet, `ivrit_turbo`
    /// = whisper, and then this is the model file). `None` = the catalogue
    /// folder. Choosing a catalogue Hebrew model clears it.
    pub hebrew_model_dir: Option<String>,
    /// Where model downloads come from while a server is set (D79);
    /// ignored without one (Hugging Face then).
    pub model_source: ModelSource,
    /// Language-ID whisper model (H6/D34) from the server's library (D41);
    /// `None` = `ggml-tiny-q5_1.bin` in the models folder, when there.
    pub lid_model_path: Option<String>,
    /// Show the live partial transcript above the pill. Off by default:
    /// a fresh install shows no words while you speak.
    pub live_preview: bool,
    pub live_preview_interval_ms: u32,
    /// Hands-free dictation stops by itself after this much silence
    /// following speech (D19; 300-10000 ms, 0 = never). Push-to-talk is
    /// never ended by silence. A fresh install starts at 0 (D104); every
    /// released file holds the key and keeps its value.
    pub hands_free_silence_ms: u32,
    /// Local LLM cleanup (llama.cpp via the `murmur_llm` plugin). Off by
    /// default (DECISIONS D5): deterministic post-processing always runs.
    pub llm_enabled: bool,
    /// GGUF instruct model; `None` = `%APPDATA%\Murmur\models\`
    /// `qwen2.5-1.5b-instruct-q4_k_m.gguf`, or the older 0.5B default when
    /// only that file is there (D11). Never downloaded automatically.
    pub llm_model_path: Option<String>,
    /// Cleanup budget per dictation before falling back to RAW_TRANSCRIPT.
    pub llm_timeout_ms: u64,
    /// The one-time "AI cleanup timed out" pill was shown (set by the
    /// controller; a settings save keeps it).
    pub cleanup_timeout_hinted: bool,
    /// Watch the field after a paste and suggest dictionary words from the
    /// user's corrections. Suggestions are never auto-added.
    pub learn_from_edits: bool,
    /// How long to watch after a paste.
    pub learn_window_ms: u64,
    /// Re-read interval while watching (D110: 250 ms; never below 250).
    pub learn_poll_ms: u64,
    /// Notetaker meeting detection (D48): off (default), ask before
    /// recording a Zoom / Webex / Jabber call, or record it automatically.
    pub meeting_detection: crate::meetings::detect::Mode,
    /// D216: the user's own summary prompt; "" = not edited, so later
    /// versions of the default reach them ([`Prefs::summary_prompt`]).
    pub summary_prompt: String,
    /// Developer settings: engine routing (local / self-hosted server).
    pub developer: crate::dev_settings::DevSettings,
    /// D201: the Local API switch and port (Settings › Apps saves them on
    /// their own; a page's prefs save keeps them). Its keys are not here.
    pub local_api: crate::local_api::ApiPrefs,
    /// D189: the retired Transforms (D32) as an older file saved them,
    /// never read after rev 14's migration turned them into selected-text
    /// plugins; kept with no shortcuts so a downgrade still reads them
    /// ([`crate::transforms`]).
    #[serde(rename = "transforms", skip_serializing_if = "Option::is_none")]
    pub legacy_transforms: Option<serde_json::Value>,
    /// D189: what the transforms' migration tells the user once (a dropped
    /// shortcut, auto apply gone, more plugins than the editor's limit),
    /// shown on the Plugins page until dismissed (`None` = nothing).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugins_notice: Option<String>,
    /// Voice actions (`crate::voice_actions`): hold a shortcut, speak, and
    /// the dictation goes where the action says. Webhook URLs are user
    /// config, not secrets, but a query string may hold a token: show and
    /// log them only through `webhook::redact`.
    pub voice_actions: murmur_core::actions::VoiceActions,
    /// Schema revision ([`PREFS_REV`]); missing = 0 (a pre-D22 file).
    #[serde(default = "rev_zero")]
    pub prefs_rev: u32,
}

/// The import preview's note on a script plugin (D155).
pub const RUNS_PROGRAM: &str = "Runs a program on this PC: arrives off";
/// The same on one that starts when a meeting ends (D217).
pub const RUNS_AFTER_MEETINGS: &str = "Runs by itself after your meetings: arrives off";
/// And when a saved one that is on would be replaced.
const REPLACING_IS_OFF: &str = "replacing switches yours off";
/// One that differs in more than its icon, shortcut or layout (D224).
pub const CHECK_IT: &str = "Replacing switches yours off: check it first";
/// An update of a plugin from the server that was changed here (D224).
pub const UNDOES_EDITS: &str = "Replaces your changes";
/// A plugin from the server (D224): new here, and one without an update.
const ARRIVES_OFF: &str = "Arrives off";
const ADDED: &str = "Added";

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            shortcuts: Bindings::default(),
            microphone: None,
            languages: Vec::new(),
            // D113: Automatic (empty `languages`, language ID routes Hebrew).
            keyboard_language: false,
            translate_to: String::new(),
            read_aloud_speed: 1.0,
            read_aloud_voice: String::new(),
            read_aloud_server_model: String::new(),
            read_aloud_server_voice: String::new(),
            legacy_webhook_url: String::new(),
            enable_sounds: true,
            mute_audio_while_dictating: true,
            launch_at_login: false,
            theme: Theme::default(),
            onboarded: false,
            whats_new_2: false,
            cleanup_level: CleanupLevel::Medium,
            raw_mode: false,
            styles: default_styles(),
            app_buckets: BTreeMap::new(),
            dictionary: Vec::new(),
            team_dictionary: Vec::new(),
            paste_method: PasteMethod::CtrlV,
            restore_clipboard: true,
            paste_restore_delay_ms: None,
            type_fallback_max_chars: 200,
            retention: Retention::Keep,
            retry_audio_keep: DEFAULT_RETRY_AUDIO_KEEP,
            max_dictation_minutes: 20,
            model_path: None,
            asr_threads: None,
            asr_engine: AsrEngineChoice::Whisper,
            parakeet_model_dir: None,
            hebrew_model: HebrewModel::Zipformer,
            hebrew_model_dir: None,
            model_source: ModelSource::Server,
            lid_model_path: None,
            live_preview: false,
            live_preview_interval_ms: 1500,
            hands_free_silence_ms: 0,
            llm_enabled: false,
            llm_model_path: None,
            llm_timeout_ms: DEFAULT_LLM_TIMEOUT_MS,
            cleanup_timeout_hinted: false,
            learn_from_edits: true,
            learn_window_ms: 45_000,
            learn_poll_ms: crate::learn::DEFAULT_POLL_MS,
            meeting_detection: crate::meetings::detect::Mode::Off,
            summary_prompt: String::new(),
            developer: crate::dev_settings::DevSettings::default(),
            local_api: Default::default(),
            legacy_transforms: None,
            plugins_notice: None,
            voice_actions: Default::default(),
            prefs_rev: PREFS_REV,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    Loaded,
    Missing,
    /// File was unparsable and moved to the contained path.
    Corrupt(PathBuf),
}

impl Prefs {
    /// `%APPDATA%\Murmur\prefs.json` (falls back to the CWD).
    pub fn default_path(appdata: Option<&str>) -> PathBuf {
        let base = appdata.map(PathBuf::from).unwrap_or_default();
        base.join(APP_DIR).join(FILE_NAME)
    }

    /// Whether the app opens its window by itself at start: while first-run
    /// setup is not finished. A missing file is a fresh install, and setup
    /// saves each step as it goes, so a file can exist before setup is done.
    pub fn opens_window_at_start(&self) -> bool {
        !self.onboarded
    }

    pub fn load(path: &Path) -> (Prefs, LoadOutcome) {
        // Taken for empty while another program holds it, it would be saved over.
        let read = match crate::backup::patiently(|| std::fs::read_to_string(path)) {
            Ok(t) => serde_json::from_str::<Prefs>(&t).ok(),
            // Not UTF-8: damaged, not missing.
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => None,
            Err(_) => return (Prefs::default(), LoadOutcome::Missing),
        };
        match read {
            Some(mut p) => {
                p.migrate();
                (p, LoadOutcome::Loaded)
            }
            None => {
                let bak = path.with_extension("json.corrupt");
                let _ = std::fs::rename(path, &bak);
                // The app was set up before; don't replay first-run setup.
                let p = Prefs {
                    onboarded: true,
                    ..Prefs::default()
                };
                (p, LoadOutcome::Corrupt(bak))
            }
        }
    }

    /// Bring a file of an older [`PREFS_REV`] up to date. The shell saves
    /// every field, so a pre-D22 file always holds the hands-free value:
    /// exactly the old default (2000) is taken as "never changed" and moves
    /// to the new one; any other value is the user's and stays. From rev 1
    /// on, 2000 is an explicit choice and is kept.
    pub fn migrate(&mut self) {
        if self.prefs_rev < 1 && self.hands_free_silence_ms == OLD_HANDS_FREE_SILENCE_MS {
            self.hands_free_silence_ms = murmur_core::endpoint::RECOMMENDED_SILENCE_MS;
        }
        // D24: 800 ms was the default and is too tight over a VPN relay.
        if self.prefs_rev < 2
            && self.developer.server.connect_timeout_ms == murmur_router::LEGACY_CONNECT_TIMEOUT_MS
        {
            self.developer.server.connect_timeout_ms = murmur_router::DEFAULT_CONNECT_TIMEOUT_MS;
        }
        if self.prefs_rev < 3 {
            // D27. Untouched old defaults move to the new ones; anything the
            // user chose stays. Behaviour the user had is kept: "None —
            // exactly what you said" is Rules only (D130, D199: the rules
            // always run), `raw_mode` only ever skipped the LLM (now "No AI").
            if self.llm_timeout_ms == OLD_LLM_TIMEOUT_MS {
                self.llm_timeout_ms = DEFAULT_LLM_TIMEOUT_MS;
            }
            if all_formal(&self.styles) {
                self.styles = default_styles();
            }
            if self.raw_mode {
                self.cleanup_level = CleanupLevel::None;
            }
            self.raw_mode = false;
        }
        if self.prefs_rev < 4 {
            // D37 moved "Detect automatically" (the old default) to the
            // keyboard; D113 made Automatic the default again, so a pre-D37
            // file stays as it was: no keyboard language.
            self.keyboard_language = false;
        }
        if self.prefs_rev < 5 && self.shortcuts.ptt == Chord::new([Key::Ctrl, Key::Win]) {
            // D57: every field is saved, so a pre-D57 Ctrl+Win is the old
            // default as often as a choice; it moves once. A Right Alt the
            // owner gave another shortcut keeps Ctrl+Win.
            let old = std::mem::replace(&mut self.shortcuts.ptt, Bindings::default().ptt);
            if !self.shortcuts_distinct() {
                self.shortcuts.ptt = old;
            }
        }
        // D36: the cleanup order holds all three engines (idempotent, so
        // not tied to a revision: an older shell may have saved over it).
        // An upgrade from "No AI", or from no AI engine on (this PC's model
        // off and no cloud cleanup), keeps AI cleanup off: server starts off.
        let cleanup_was_on = self.cleanup_level != CleanupLevel::None
            && (self.llm_enabled
                || self
                    .developer
                    .cleanup_on(murmur_router::CleanupRoute::Cloud));
        self.developer.migrate_d36(cleanup_was_on);
        if self.prefs_rev < 7 && self.learn_poll_ms == OLD_LEARN_POLL_MS {
            // D110: every field is saved, so 1000 is the untouched default.
            self.learn_poll_ms = crate::learn::DEFAULT_POLL_MS;
        }
        if self.prefs_rev < 8 && self.keyboard_language {
            // D113: Keyboard language was the default since rev 4 and every
            // field is saved, so it moves to Automatic once. Its `languages`
            // were only the unknown-layout fallback (the picker leaves them
            // empty), so they go too.
            self.keyboard_language = false;
            self.languages.clear();
        }
        if self.prefs_rev < 12 {
            use crate::core_api::AppKind;
            self.app_buckets.retain(|k, b| {
                let k = crate::context::bucket_key(k);
                let kind = if k.contains('.') {
                    crate::context::app_kind("", Some(&k))
                } else {
                    crate::context::app_kind(&k, None)
                };
                !(*b == StyleBucket::Other && matches!(kind, AppKind::Ai | AppKind::Terminal))
            });
        }
        // An id that can't be one (`author//model`) was saved by a looser rule.
        // The router now refuses all of the settings with it, dictation included.
        use murmur_router::cloud::{valid_model_id, DEFAULT_CLEANUP_MODEL, DEFAULT_STT_MODEL};
        let or = &mut self.developer.cloud.openrouter;
        for (model, default) in [
            (&mut or.stt.model, DEFAULT_STT_MODEL),
            (&mut or.cleanup.model, DEFAULT_CLEANUP_MODEL),
        ] {
            if !valid_model_id(model) {
                *model = default.into();
            }
        }
        self.developer.server.migrate_tls();
        self.take_legacy_webhook();
        if self.prefs_rev < 14 {
            self.take_legacy_transforms();
        }
        if self.prefs_rev < 15 {
            // Builds before D217 knew no such trigger, so nobody switched
            // one on here: it came on from a file.
            let items = self.voice_actions.items.iter_mut();
            for a in items.filter(|a| a.trigger == Trigger::MeetingEnd) {
                a.enabled = false;
            }
        }
        // D133: one output per plugin. Not tied to a revision: a page or an
        // older build may save several again; one-shot once saved.
        self.voice_actions.split_sinks();
        // Never lower it: a file a newer build wrote keeps its revision, so
        // after a downgrade and upgrade the newer migrations don't run again.
        self.prefs_rev = self.prefs_rev.max(PREFS_REV);
    }

    /// Rev 10: D105's webhook URL and shortcut become one voice action (on
    /// only when both were set, as D105 installed it only then) and are
    /// cleared, so a downgrade loses the webhook. Idempotent, and not tied
    /// to a revision: a page or an older build may send them again. A
    /// shortcut another one took meanwhile is dropped (the action is off).
    /// Kept even past `MAX_ACTIONS`, the editor's limit only (D133).
    pub fn take_legacy_webhook(&mut self) {
        let url = std::mem::take(&mut self.legacy_webhook_url);
        let chord = self.shortcuts.legacy_webhook.take();
        let chord = chord.filter(|c| !self.all_shortcuts().contains(c));
        let Some(mut a) = crate::voice_actions::from_legacy_webhook(&url, chord.as_ref()) else {
            return;
        };
        let taken: Vec<&str> = self
            .voice_actions
            .items
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        let base = a.id.clone();
        let mut k = 2;
        while taken.contains(&a.id.as_str()) {
            a.id = format!("{base}_{k}");
            k += 1;
        }
        self.voice_actions.items.push(a);
    }

    /// Rev 14 (D189): each transform becomes a selected-text plugin after
    /// the plugins already saved (D109's move of an untouched Win+Alt+1 / 2
    /// first, for a file from before rev 6); a chord another shortcut holds
    /// is dropped and [`Self::plugins_notice`] says so. One whose plugin
    /// exists is skipped, so a rev 13 an older build saved after a
    /// downgrade adds nothing twice. The transforms stay in the file with
    /// no shortcuts, for a downgrade.
    pub fn take_legacy_transforms(&mut self) {
        let taken: Vec<String> = self
            .voice_actions
            .items
            .iter()
            .map(|a| a.id.clone())
            .collect();
        let all = self.all_shortcuts();
        let free = |c: &Chord| !all.contains(c);
        let mut m = crate::transforms::to_plugins(
            self.legacy_transforms.as_ref(),
            self.prefs_rev < 6,
            &taken,
            &free,
        );
        self.legacy_transforms = self
            .legacy_transforms
            .take()
            .map(crate::transforms::without_shortcuts);
        if m.plugins.is_empty() {
            return;
        }
        self.voice_actions.items.append(&mut m.plugins);
        let n = self.voice_actions.items.len();
        if n > murmur_core::actions::MAX_ACTIONS {
            m.notes.push(format!(
                "You have {n} plugins, more than the {} you can make: delete some to add another",
                murmur_core::actions::MAX_ACTIONS
            ));
        }
        let mut notice = String::from(
            "Your transforms are plugins now: select text and press the same shortcut.",
        );
        for note in &m.notes {
            notice.push(' ');
            notice.push_str(note);
            notice.push('.');
        }
        self.plugins_notice = Some(notice);
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        write_json(path, self)
    }

    /// Save the settings `in_use` with `edit` and use them; the settings
    /// before and after. `edit` gets what the last save left, so no save
    /// undoes another. It must not wait for a thread that saves settings.
    pub fn change(
        in_use: &RwLock<Self>,
        path: &Path,
        edit: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(Self, Self), String> {
        let _one = saving();
        let old = in_use.read().unwrap().clone();
        let mut new = old.clone();
        edit(&mut new)?;
        new.save(path).map_err(|e| e.to_string())?;
        let mut now = in_use.write().unwrap();
        // Set without a save, maybe while the disk worked: the server's list,
        // and what a dictation counts and shows.
        new.team_dictionary = std::mem::take(&mut now.team_dictionary);
        crate::dictionary::keep_uses(&mut new.dictionary, &now.dictionary);
        new.cleanup_timeout_hinted |= now.cleanup_timeout_hinted;
        *now = new.clone();
        Ok((old, new))
    }

    /// Save the settings `in_use`.
    pub fn save_shared(in_use: &RwLock<Self>, path: &Path) -> std::io::Result<()> {
        let _one = saving();
        let now = in_use.read().unwrap().clone();
        now.save(path)
    }

    /// Wait for a save under way.
    pub fn finish_save() {
        drop(saving());
    }

    /// Change the settings `in_use` alone, after a save that failed.
    pub fn change_unsaved(in_use: &RwLock<Self>, edit: impl FnOnce(&mut Self)) {
        let _one = saving();
        edit(&mut in_use.write().unwrap());
    }

    /// Lay `fields` over these settings: a page sends only what it changed.
    pub fn set_fields(
        &mut self,
        fields: serde_json::Map<String, serde_json::Value>,
    ) -> Result<(), String> {
        let mut all = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        all.as_object_mut()
            .ok_or("settings are not an object")?
            .extend(fields);
        *self = serde_json::from_value(all).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The prompt the next summary runs on (D216): the user's own, else
    /// [`default_summary_prompt`]. `None` = Murmur's, which every engine has.
    pub fn summary_prompt(&self) -> Option<String> {
        let prompt = match self.summary_prompt.as_str() {
            "" => default_summary_prompt(),
            own => own.to_string(),
        };
        (prompt != murmur_core::summary::default_prompt()).then_some(prompt)
    }

    /// What is saved when a page sends these prefs, with `current` in use.
    pub fn into_saved(mut self, current: &Prefs) -> Result<Prefs, String> {
        // The Developer tab saves its own section (dev_set); a General/AI save
        // from a page loaded earlier must not roll it back.
        self.developer = current.developer.clone();
        // Settings › Apps saves its own (local_api_set).
        self.local_api = current.local_api.clone();
        // Set by the controller, never by a page.
        self.cleanup_timeout_hinted |= current.cleanup_timeout_hinted;
        // Whatever the page sent, what is saved now is the current schema.
        self.prefs_rev = PREFS_REV;
        self.dictionary = crate::dictionary::normalize(self.dictionary);
        // D213: use counts are the controller's; a page's copy may be older.
        crate::dictionary::keep_uses(&mut self.dictionary, &current.dictionary);
        // D216: the default, sent back unedited or by Reset, is no edit.
        let prompt = self.summary_prompt.replace("\r\n", "\n");
        self.summary_prompt = match prompt.trim() {
            p if p == default_summary_prompt() => String::new(),
            p => p.to_string(),
        };
        // Rev 10: a page or an older build may still send D105's webhook fields.
        self.take_legacy_webhook();
        self.validate()?;
        Ok(self)
    }

    /// Reject shortcut sets the matcher can't serve sensibly.
    pub fn validate(&self) -> Result<(), String> {
        let s = &self.shortcuts;
        let check = |name: &str, c: &Chord| {
            Chord::parse_validated(&c.to_string())
                .map(|_| ())
                .map_err(|e| format!("{name} shortcut: {e}"))
        };
        check("push-to-talk", &s.ptt)?;
        check("hands-free", &s.hands_free)?;
        check("paste-last", &s.paste_last)?;
        check("copy-last", &s.copy_last)?;
        if let Some(c) = &s.scratchpad {
            check("scratchpad", c)?;
        }
        if let Some(c) = &s.new_note {
            check("new-note", c)?;
        }
        if let Some(c) = &s.meeting {
            check("meeting", c)?;
        }
        if let Some(c) = &s.auto {
            check("Auto", c)?;
        }
        check("command", &s.command)?;
        check("translate", &s.translate)?;
        let t = &self.translate_to;
        let code = (2..=3).contains(&t.len()) && t.chars().all(|c| c.is_ascii_lowercase());
        if !t.is_empty() && !code {
            return Err(format!(
                "translate to: \"{t}\" is not a language code (he, en, …)"
            ));
        }
        murmur_core::summary::check_prompt(&self.summary_prompt)?;
        crate::voice_actions::validate(&self.voice_actions)?;
        if !self.shortcuts_distinct() {
            return Err("shortcuts must differ from each other".into());
        }
        if let Some(k) = self
            .app_buckets
            .keys()
            .find(|k| k.trim().is_empty() || k.contains('='))
        {
            return Err(format!(
                "style per app: \"{k}\" is not an app (exe name like slack.exe, or a web host like mail.example.com)"
            ));
        }
        let hf = self.hands_free_silence_ms;
        if hf != 0 && !(300..=10_000).contains(&hf) {
            return Err("hands-free auto-stop must be 0.3-10 s of silence (or off)".into());
        }
        if self.retry_audio_keep > MAX_RETRY_AUDIO_KEEP {
            return Err(format!(
                "keep recordings for retry: at most {MAX_RETRY_AUDIO_KEEP} dictations"
            ));
        }
        Ok(())
    }

    /// No two shortcuts (plugins' included) are the same chord.
    fn shortcuts_distinct(&self) -> bool {
        let all = self.all_shortcuts();
        all.iter()
            .enumerate()
            .all(|(i, a)| !all[i + 1..].contains(a))
    }

    /// Every shortcut that is set: `shortcuts` and voice actions (on or
    /// off).
    fn all_shortcuts(&self) -> Vec<Chord> {
        let s = &self.shortcuts;
        let mut all = vec![
            &s.ptt,
            &s.hands_free,
            &s.paste_last,
            &s.copy_last,
            &s.command,
            &s.translate,
        ];
        all.extend(s.scratchpad.as_ref());
        all.extend(s.new_note.as_ref());
        all.extend(s.meeting.as_ref());
        all.extend(s.auto.as_ref());
        let mut all: Vec<Chord> = all.into_iter().cloned().collect();
        all.extend(crate::voice_actions::all_chords(&self.voice_actions));
        all
    }

    /// The import preview's note on plugin `a` of a file, whose row is `r`:
    /// why it can't be imported (`Can't import: …`; [`Self::import_plugins`]
    /// skips it) or never runs here, or why it arrives switched off; `""` =
    /// as in the file.
    fn import_note(&self, a: &Action, r: &Row) -> String {
        if let Some(e) = crate::voice_actions::refused(a) {
            return format!("Can't import: {e}");
        }
        if !a.runnable() {
            return crate::voice_actions::NEWER.into();
        }
        let mut taken = self.clone();
        taken.voice_actions.items.retain(|s| s.id != r.existing_id);
        let all = taken.all_shortcuts();
        if crate::voice_actions::chord(a).is_some_and(|c| all.contains(&c)) {
            return format!(
                "Its shortcut {} is taken here: arrives off, with no shortcut",
                a.trigger.chord().trim()
            );
        }
        if crate::voice_actions::phone_only(a) {
            return crate::voice_actions::PHONE_ONLY.into();
        }
        match (a.trigger == Trigger::MeetingEnd, r.switches_off) {
            (true, true) => return format!("{RUNS_AFTER_MEETINGS}; {REPLACING_IS_OFF}"),
            (true, false) => return RUNS_AFTER_MEETINGS.into(),
            (false, true) => return CHECK_IT.into(),
            (false, false) => {}
        }
        if crate::voice_actions::runs_program(a) && a.enabled {
            return RUNS_PROGRAM.into();
        }
        if a.enabled {
            let one = VoiceActions {
                items: vec![a.clone()],
                ..Default::default()
            };
            if let Err(e) = crate::voice_actions::validate(&one) {
                return format!("Arrives off: {e}");
            }
        }
        String::new()
    }

    /// The import preview's rows (`murmur_core::plugins_file::Row`), each with
    /// its `note` ([`Self::import_note`]), `targets` (the addresses,
    /// programs and files its steps use), the `plugin` and whether it needs a
    /// `newer` app; one that can't be imported offers only Skip.
    pub fn import_rows(&self, incoming: &VoiceActions) -> Vec<serde_json::Value> {
        let rows = murmur_core::plugins_file::preview(&self.voice_actions, incoming);
        rows.into_iter()
            .zip(&incoming.items)
            .map(|(mut r, a)| {
                let note = match (r.undoes_edits, self.import_note(a, &r)) {
                    (true, n) if n.is_empty() => UNDOES_EDITS.into(),
                    (true, n) => format!("{UNDOES_EDITS}. {n}"),
                    (false, n) => n,
                };
                let mut targets = Vec::new();
                for s in &a.steps {
                    match &s.kind {
                        StepKind::Webhook { url, .. } => targets.push(crate::webhook::redact(url)),
                        StepKind::Script { path } => targets.push(path.clone()),
                        _ => {}
                    }
                    // D197: the folders / files a script step points at.
                    targets.extend(crate::action_run::step_env(s).into_iter().map(|(_, v)| v));
                }
                if crate::voice_actions::refused(a).is_some() {
                    (r.choice, r.choices) = (Choice::Skip, vec![Choice::Skip]);
                }
                let mut v = serde_json::to_value(r).unwrap_or_default();
                v["note"] = note.into();
                v["targets"] = targets.into();
                v["plugin"] = serde_json::to_value(a).unwrap_or_default();
                v["newer"] = (!a.runnable()).into();
                v
            })
            .collect()
    }

    /// [`Self::import_rows`] of the server's plugins (D224), whose `plugin`
    /// goes back to [`Self::add_from_server`] as it is.
    pub fn server_rows(&self, catalogue: &VoiceActions) -> Vec<serde_json::Value> {
        let incoming = from_server(&self.voice_actions, catalogue);
        let mut rows = self.import_rows(&incoming);
        for (r, a) in rows.iter_mut().zip(&catalogue.items) {
            r["plugin"] = serde_json::to_value(a).unwrap_or_default();
            if crate::voice_actions::refused(a).is_some() {
                continue;
            }
            if r["choice"] == "skip" {
                r["note"] = ADDED.into();
            } else if r["note"] == "" && r["match"] != "same_id" {
                r["note"] = match crate::voice_actions::runs_program(a) {
                    true => RUNS_PROGRAM.into(),
                    false => ARRIVES_OFF.into(),
                };
            }
        }
        rows
    }

    /// Add `plugin`, one of the server's (D224), or update the saved one: as
    /// [`Self::import_plugins`], switched off.
    pub fn add_from_server(&mut self, plugin: Action, choice: Choice) -> Result<(), String> {
        let choices = [(plugin.id.clone(), choice)].into();
        let one = VoiceActions {
            items: vec![plugin],
            ..Default::default()
        };
        self.import_plugins(&from_server(&self.voice_actions, &one), &choices)
    }

    /// Import a plugins file (D155): merge `incoming` by `choices`
    /// (`murmur_core::plugins_file::merge`), so the result always saves. A
    /// plugin that can't be saved here is skipped ([`Self::import_note`]);
    /// an added one that runs a program arrives off; one whose shortcut is
    /// taken arrives off with none; one that is on but can't run yet (a
    /// phone plugin has no shortcut) arrives off, as a save would (D139). A
    /// replaced one keeps this PC's shortcut, and its switch when nothing else
    /// but its icon or layout changed (core's `merge`).
    pub fn import_plugins(
        &mut self,
        incoming: &VoiceActions,
        choices: &std::collections::BTreeMap<String, Choice>,
    ) -> Result<(), String> {
        let mut choices = choices.clone();
        for a in incoming
            .items
            .iter()
            .filter(|a| crate::voice_actions::refused(a).is_some())
        {
            choices.insert(a.id.clone(), Choice::Skip);
        }
        let (va, done) = murmur_core::plugins_file::merge(&self.voice_actions, incoming, &choices)?;
        self.voice_actions = va;
        for (id, how) in done {
            let Some(i) = self.voice_actions.items.iter().position(|a| a.id == id) else {
                continue;
            };
            if let Some(c) = crate::voice_actions::chord(&self.voice_actions.items[i]) {
                if self.all_shortcuts().iter().filter(|x| **x == c).count() > 1 {
                    let a = &mut self.voice_actions.items[i];
                    if let Trigger::Hold { chord } = &mut a.trigger {
                        chord.clear();
                    }
                    a.enabled = false;
                }
            }
            let a = &mut self.voice_actions.items[i];
            if how != Choice::Replace && crate::voice_actions::runs_program(a) {
                a.enabled = false;
            }
            if a.enabled {
                let one = VoiceActions {
                    items: vec![a.clone()],
                    ..Default::default()
                };
                a.enabled = crate::voice_actions::validate(&one).is_ok();
            }
        }
        self.validate()
    }

    /// The shortcuts the keyboard hook serves: `shortcuts` plus the
    /// voice action chords.
    pub fn hotkey_bindings(&self) -> Bindings {
        let mut b = self.shortcuts.clone();
        // A hidden Notetaker (D51) installs no meeting chord: a saved one
        // stays in prefs for when it comes back.
        if !crate::meetings::NOTETAKER_ENABLED {
            b.meeting = None;
        }
        b.legacy_webhook = None;
        b.actions = crate::voice_actions::chords(&self.voice_actions);
        // Auto (D170) is held like an action; its index is one past them.
        if let Some(c) = b.auto.take() {
            b.actions.push(Some(c));
        }
        b
    }

    /// `SessionConfig.endpoint_silence_ms` for a hands-free session
    /// (`None` = auto-stop off).
    pub fn hands_free_endpoint(&self) -> Option<u32> {
        (self.hands_free_silence_ms != 0).then(|| self.hands_free_silence_ms.clamp(300, 10_000))
    }

    /// Session config for a dictation started in `mode`: only hands-free
    /// sessions get the endpoint (D19). A Command Mode instruction skips
    /// the LLM cleanup pass (`raw_mode`): it is read by the command LLM,
    /// never pasted, so cleaning it would only add latency.
    pub fn session_config_for(&self, mode: crate::dictation::Mode) -> SessionConfig {
        use crate::dictation::Mode;
        let mut c = self.session_config();
        // D205: an app's dictation is hands-free too.
        if matches!(mode, Mode::Locked | Mode::Api) {
            c.endpoint_silence_ms = self.hands_free_endpoint();
        }
        // D90: a command or translation cleans in its own single call.
        c.raw_mode |= mode.is_one_call();
        c
    }

    pub fn policy(&self) -> Policy {
        let minutes = self.max_dictation_minutes.max(1);
        Policy {
            max_ms: minutes * 60_000,
            warn_ms: minutes.saturating_sub(1) * 60_000,
            // A longer "Give up after" than the default may run on each of
            // the three cleanup engines (PC, server, cloud) before the rules.
            processing_timeout_ms: (Policy::default().processing_timeout_ms
                + 3 * self.llm_timeout_ms.saturating_sub(DEFAULT_LLM_TIMEOUT_MS))
            .min(90_000),
            ..Policy::default()
        }
    }

    /// The tray tooltip: names the push-to-talk shortcut in use.
    pub fn tray_tip(&self) -> String {
        format!("Murmur — hold {} to dictate", self.shortcuts.ptt)
    }

    /// The dictionary dictation uses: the personal entries (blank words
    /// dropped, order kept), then the team entries no personal entry has
    /// (`murmur_core::dictionary::with_team`: a personal entry wins on the
    /// same word, case and spacing ignored; no team snippets).
    pub fn dictation_dictionary(&self) -> Vec<DictEntry> {
        let personal: Vec<DictEntry> = self
            .dictionary
            .iter()
            .filter(|e| !e.word.trim().is_empty())
            .cloned()
            .collect();
        if self.team_dictionary.is_empty() {
            return personal;
        }
        let team = crate::core_adapter::to_core_dict(&self.team_dictionary).entries;
        murmur_core::dictionary::with_team(
            &crate::core_adapter::to_core_dict(&personal).entries,
            &team,
        )
        .entries
        .into_iter()
        .map(|e| DictEntry {
            word: e.word,
            replacement: e.replacement,
            is_snippet: e.is_snippet,
            uses: e.uses,
        })
        .collect()
    }

    pub fn session_config(&self) -> SessionConfig {
        SessionConfig {
            languages: self.languages.clone(),
            dictionary: self.dictation_dictionary(),
            styles: self.styles.clone(),
            cleanup_level: self.cleanup_level,
            raw_mode: self.raw_mode,
            max_samples: self.policy().max_samples(),
            partial_interval_ms: self
                .live_preview
                .then_some(self.live_preview_interval_ms.max(250)),
            llm_timeout_ms: self.llm_timeout_ms.clamp(200, 30_000),
            // D199: the formatting rules always run; a saved `spoken_cleanup` is ignored.
            spoken_cleanup: true,
            // D22 live transcription, always on (D114), in both modes. The
            // core ignores it on the cloud route (D18), an older server too.
            segment_pause_ms: Some(murmur_core::segment::RECOMMENDED_PAUSE_MS),
            ..SessionConfig::default()
        }
    }

    pub fn watch_opts(&self) -> crate::learn::WatchOpts {
        let window_ms = self.learn_window_ms.clamp(1_000, 120_000);
        crate::learn::WatchOpts {
            window_ms,
            baseline_ms: 3_000.min(window_ms),
            poll_ms: self.learn_poll_ms.clamp(crate::learn::MIN_POLL_MS, 5_000),
        }
    }

    /// The GGUF to load when cleanup is enabled.
    pub fn resolved_llm_path(&self, appdata: Option<&str>) -> PathBuf {
        match self.llm_model_path.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => crate::core_adapter::default_llm_path(appdata),
        }
    }

    /// The Parakeet model directory when that engine is chosen.
    pub fn resolved_parakeet_dir(&self, appdata: Option<&str>) -> PathBuf {
        match self.parakeet_model_dir.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => crate::core_adapter::default_parakeet_dir(appdata),
        }
    }

    /// The Hebrew model folder (whisper: file): [`Prefs::hebrew_model_dir`]
    /// when set, else `<models>\<catalogue folder or file>`; `None` when no
    /// Hebrew model is chosen.
    pub fn resolved_hebrew_dir(&self, appdata: Option<&str>) -> Option<PathBuf> {
        let dir = match self.hebrew_model {
            HebrewModel::None => return None,
            HebrewModel::Zipformer => crate::core_adapter::ZIPFORMER_HE_DIR,
            HebrewModel::ParakeetHe => crate::core_adapter::PARAKEET_HE_DIR,
            HebrewModel::IvritTurbo => crate::core_adapter::IVRIT_TURBO_FILE,
        };
        Some(match self.hebrew_model_dir.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => crate::core_adapter::models_dir(appdata).join(dir),
        })
    }

    /// The Hebrew model the settings point at is on this PC, whole: a download
    /// that broke off leaves its folder, but only a catalogue model's is
    /// pointed at before it is.
    pub fn hebrew_model_present(&self, appdata: Option<&str>) -> bool {
        let Some(path) = self.resolved_hebrew_dir(appdata) else {
            return false;
        };
        let dir = crate::core_adapter::models_dir(appdata);
        let mut known = crate::model_download::CATALOG.iter();
        match known.find(|e| e.dest_path(&dir) == path) {
            Some(e) => e.installed(&dir),
            None => path.exists(),
        }
    }

    /// The language-ID model file: [`Prefs::lid_model_path`] when set and
    /// the file is there, else `<models>\ggml-tiny-q5_1.bin`. A stale
    /// override (its file gone) falls back to the models folder, so a
    /// catalogue download of the file reaches the engine and Settings.
    pub fn resolved_lid_path(&self, appdata: Option<&str>) -> PathBuf {
        match self.lid_model_path.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() && Path::new(p).is_file() => PathBuf::from(p),
            _ => crate::core_adapter::models_dir(appdata).join(crate::core_adapter::LID_FILE),
        }
    }

    /// The language-ID model is on disk, so auto-detect can route to the
    /// Hebrew model (D34); without it auto-detect stays English. Settings
    /// warns about that (`lid_model_present`).
    pub fn lid_model_present(&self, appdata: Option<&str>) -> bool {
        self.resolved_lid_path(appdata).is_file()
    }

    /// `%APPDATA%\Murmur\models\ggml-base.bin` unless overridden.
    pub fn resolved_model_path(&self, appdata: Option<&str>) -> PathBuf {
        match self.model_path.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => crate::core_adapter::default_model_path(appdata),
        }
    }

    /// The line for speech to text on this PC without its model.
    pub fn no_speech_model(&self, appdata: Option<&str>) -> Option<&'static str> {
        use murmur_core::engines::{Engine, Function};
        let model = match self.asr_engine {
            AsrEngineChoice::Whisper => self.resolved_model_path(appdata),
            AsrEngineChoice::Parakeet => self.resolved_parakeet_dir(appdata),
        };
        let on_pc = self.developer.functions.get(Function::Speech) == Some(Engine::Device);
        (on_pc && !model.exists())
            .then_some("No speech model yet. Add one in Settings → Functions → Speech to text.")
    }

    /// The line for Hebrew on this PC without a model of its own.
    pub fn no_hebrew_model(&self, appdata: Option<&str>) -> Option<&'static str> {
        use murmur_core::engines::{Engine, Function};
        let on_pc = self.developer.functions.get(Function::Speech) == Some(Engine::Device);
        (on_pc && self.languages.iter().any(|l| l == "he") && !self.hebrew_model_present(appdata))
            .then_some(
                "No Hebrew speech model yet. Add one in Settings → Functions → Speech to text.",
            )
    }

    /// The line for several languages on this PC, Hebrew with a model of its own,
    /// and nothing that tells them apart: all of it goes to the default model.
    pub fn no_language_id(&self, appdata: Option<&str>) -> Option<&'static str> {
        use murmur_core::engines::{Engine, Function};
        let on_pc = self.developer.functions.get(Function::Speech) == Some(Engine::Device);
        (on_pc
            && !self.keyboard_language
            && self.languages.len() != 1
            && self.hebrew_model_present(appdata)
            && !self.lid_model_present(appdata))
        .then_some(
            "Automatic can't tell Hebrew apart yet: pick the language in Settings → General.",
        )
    }
}

/// Held from reading the settings in use until their save is done and used:
/// a save in between would write older ones back.
fn saving() -> MutexGuard<'static, ()> {
    static SAVING: Mutex<()> = Mutex::new(());
    SAVING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Pretty JSON to `path` with [`write_atomic`].
pub fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    write_atomic(path, &json)
}

/// Pretty JSON to `path` with [`write_unsynced`]: counters and caches only.
pub fn write_json_unsynced<T: Serialize + ?Sized>(path: &Path, value: &T) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    write_unsynced(path, &json)
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("murmur-windows-prefs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// The notes of the import preview's rows.
    fn import_notes(p: &Prefs, file: &VoiceActions) -> Vec<String> {
        let rows = p.import_rows(file).into_iter();
        rows.map(|r| r["note"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn concurrent_write_json_leaves_valid_json() {
        let d = tmpdir("concurrent-json");
        let f = d.join("usage.json");
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let f = f.clone();
                std::thread::spawn(move || {
                    for i in 0..50 {
                        let _ = write_json(&f, &vec![t * 1000 + i; 200]);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let v: Vec<u32> = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert_eq!(v.len(), 200);
        assert!(
            v.iter().all(|x| *x == v[0]),
            "one write's content, not a mix"
        );
        let left = std::fs::read_dir(&d).unwrap().count();
        assert_eq!(left, 1, "no tmp files left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn plugins_file(items: &str) -> VoiceActions {
        murmur_core::plugins_file::read(&format!(
            r#"{{"format":"murmur-plugins","version":1,"voice_actions":{{"v":1,"items":[{items}]}}}}"#
        ))
        .unwrap()
    }

    fn plugin(id: &str, chord: &str, step: &str) -> String {
        format!(
            r#"{{"id":"{id}","name":"{id}","enabled":true,"trigger":{{"kind":"hold","chord":"{chord}"}},"entry":["s"],"steps":[{{"id":"s",{step},"next":[]}}]}}"#
        )
    }

    #[test]
    fn an_import_always_saves_and_says_what_arrives_off() {
        let mut p = Prefs::default();
        let ptt = p.shortcuts.ptt.to_string();
        p.import_plugins(
            &plugins_file(&plugin("va_mine", "Ctrl+Alt+N", r#""kind":"paste""#)),
            &Default::default(),
        )
        .unwrap();
        let file = plugins_file(
            &[
                plugin("va_phone", "", r#""kind":"paste""#),
                plugin("va_clash", "Ctrl+Alt+N", r#""kind":"paste""#),
                plugin("va_ptt", &ptt, r#""kind":"popup""#),
                plugin("va_rel", "", r#""kind":"script","path":"tools\\x.py""#),
                plugin("va_ok", "Ctrl+Alt+K", r#""kind":"paste""#),
                plugin("va_tasker", "", r#""kind":"tasker""#),
                plugin("va_cal", "", r#""kind":"system","action":"calendar""#),
                plugin("va_step", "", r#""kind":"beam""#),
                plugin("va_trigger", "", r#""kind":"paste""#).replace("hold", "wake_word"),
            ]
            .join(","),
        );
        let notes = import_notes(&p, &file);
        // D170: on with no shortcut: Auto runs it.
        assert_eq!(notes[0], "");
        assert!(
            notes[1].starts_with("Its shortcut Ctrl+Alt+N is taken here"),
            "{}",
            notes[1]
        );
        assert!(notes[2].contains("is taken here"), "{}", notes[2]);
        assert!(notes[3].starts_with("Can't import:"), "{}", notes[3]);
        assert_eq!(notes[4], "");
        assert_eq!(notes[5], crate::voice_actions::PHONE_ONLY);
        assert_eq!(notes[6], crate::voice_actions::PHONE_ONLY);
        assert_eq!(notes[7..], [crate::voice_actions::NEWER; 2]);
        p.import_plugins(&file, &Default::default()).unwrap();
        let by = |id: &str| p.voice_actions.items.iter().find(|a| a.id == id).cloned();
        assert!(
            by("va_mine").unwrap().enabled,
            "the saved one keeps its shortcut"
        );
        let clash = by("va_clash").unwrap();
        assert!(!clash.enabled && clash.trigger.chord().is_empty());
        assert!(!by("va_ptt").unwrap().enabled);
        assert!(by("va_phone").unwrap().enabled);
        assert!(by("va_rel").is_none(), "skipped, the rest imported");
        assert!(by("va_ok").unwrap().enabled);
        let tasker = serde_json::to_string(&by("va_tasker").unwrap()).unwrap();
        assert!(
            tasker.contains(r#""kind":"tasker""#),
            "kept as saved: {tasker}"
        );
    }

    #[test]
    fn an_imported_script_arrives_off_unless_it_replaces_one() {
        // A full path on this OS, so the script is valid where the test runs.
        let path = std::env::temp_dir()
            .join("x.py")
            .display()
            .to_string()
            .replace('\\', "\\\\");
        let step = format!(r#""kind":"script","path":"{path}""#);
        let mut p = Prefs::default();
        let file = plugins_file(&plugin("va_s", "Ctrl+Alt+S", &step));
        assert_eq!(import_notes(&p, &file), [RUNS_PROGRAM]);
        p.import_plugins(&file, &Default::default()).unwrap();
        assert!(!p.voice_actions.items[0].enabled);
        p.voice_actions.items[0].enabled = true;
        p.import_plugins(&file, &Default::default()).unwrap();
        assert!(
            p.voice_actions.items[0].enabled,
            "a replace keeps this PC's switch"
        );
    }

    /// D224, the ticket's rules on this PC: off on arrival, off again when
    /// more than its icon changes (by a file too), a word about edits, and
    /// none for one that is up to date.
    #[cfg(feature = "webhook")]
    #[test]
    fn a_plugin_from_the_server_arrives_off_and_says_what_an_update_does() {
        let hook = |url: &str| {
            let step = format!(r#""kind":"webhook","url":"https://hooks.example.com/{url}""#);
            plugin("va_h", "Ctrl+Alt+H", &step)
        };
        let cat = |hook: String| {
            let tasker = plugin("va_t", "", r#""kind":"tasker""#);
            let bad = plugin("va_rel", "", r#""kind":"script","path":"tools\\x.py""#);
            let newer = plugin("va_new", "", r#""kind":"beam""#);
            plugins_file(&[hook, tasker, bad, newer].join(","))
        };
        let first = cat(hook("in?token=abc123"));
        let mut p = Prefs::default();
        let rows = p.server_rows(&first);
        assert_eq!(rows[0]["note"], ARRIVES_OFF);
        assert_eq!(rows[0]["targets"][0], "https://hooks.example.com/in?…");
        assert_eq!(rows[1]["note"], crate::voice_actions::PHONE_ONLY);
        assert!(rows[2]["note"]
            .as_str()
            .unwrap()
            .starts_with("Can't import"));
        assert_eq!(rows[2]["choices"], serde_json::json!(["skip"]));
        assert_eq!(rows[3]["note"], crate::voice_actions::NEWER);
        let take = |p: &mut Prefs, cat: &VoiceActions| {
            let row = p.server_rows(cat).remove(0);
            let a = serde_json::from_value(row["plugin"].clone()).unwrap();
            let c = serde_json::from_value(row["choice"].clone()).unwrap();
            p.add_from_server(a, c).unwrap();
        };
        take(&mut p, &first);
        assert_eq!(p.voice_actions.items.len(), 1);
        assert!(!p.voice_actions.items[0].enabled);
        assert_eq!(p.server_rows(&first)[0]["note"], ADDED);

        let named = cat(hook("in?token=abc123").replace(r#""name":"va_h""#, r#""name":"Notes""#));
        let drawn = r#""name":"va_h","icon":"alarm""#;
        let drawn = cat(hook("in?token=abc123").replace(r#""name":"va_h""#, drawn));
        let moved = cat(hook("in?token=other"));
        for (new, note, stays_on) in [
            (&drawn, "", true),
            (&named, CHECK_IT, false),
            (&moved, CHECK_IT, false),
        ] {
            let mut p = p.clone();
            p.voice_actions.items[0].enabled = true;
            assert_eq!(p.server_rows(new)[0]["note"], note);
            assert_eq!(import_notes(&p, new)[0], note, "a file says the same");
            let mut by_file = p.clone();
            let skip = [("va_t".into(), Choice::Skip)].into();
            by_file.import_plugins(new, &skip).unwrap();
            assert_eq!(by_file.voice_actions.items[0].enabled, stays_on);
            take(&mut p, new);
            assert_eq!(p.voice_actions.items[0].enabled, stays_on);
            assert_eq!(p.server_rows(new)[0]["note"], ADDED);
        }
        // Changed here: nothing until the server's changes, and then it says so.
        p.voice_actions.items[0].name = "Mine".into();
        p.voice_actions.items[0].enabled = true;
        assert_eq!(p.server_rows(&first)[0]["note"], ADDED);
        let both = format!("{UNDOES_EDITS}. {CHECK_IT}");
        assert_eq!(p.server_rows(&moved)[0]["note"], both);
        p.voice_actions.items[0].enabled = false;
        assert_eq!(p.server_rows(&moved)[0]["note"], UNDOES_EDITS);
    }

    #[cfg(feature = "webhook")]
    #[test]
    fn an_imported_meeting_plugin_always_arrives_off() {
        let hook = plugin(
            "va_m",
            "",
            r#""kind":"webhook","url":"https://hooks.example.com/m""#,
        );
        let meeting = hook.replace(r#"{"kind":"hold","chord":""}"#, r#"{"kind":"meeting_end"}"#);
        let (hook, meeting) = (plugins_file(&hook), plugins_file(&meeting));
        assert_eq!(meeting.items[0].trigger, Trigger::MeetingEnd);
        let mut p = Prefs::default();
        assert_eq!(import_notes(&p, &meeting), [RUNS_AFTER_MEETINGS]);
        p.import_plugins(&meeting, &Default::default()).unwrap();
        assert!(!p.voice_actions.items[0].enabled);
        // Also over one that is on: a held plugin, or this one. The preview
        // says that yours goes off. A held one takes the trigger away (D224).
        let both = format!("{RUNS_AFTER_MEETINGS}; {REPLACING_IS_OFF}");
        for (saved, file, note) in [
            (&hook, &meeting, &both),
            (&meeting, &meeting, &both),
            (&meeting, &hook, &CHECK_IT.to_string()),
        ] {
            p.voice_actions = saved.clone();
            assert!(p.voice_actions.items[0].enabled);
            assert_eq!(import_notes(&p, file), [note.as_str()]);
            p.import_plugins(file, &Default::default()).unwrap();
            let a = &p.voice_actions.items[0];
            assert!(a.trigger == file.items[0].trigger && !a.enabled, "{a:?}");
            // Off already: nothing of yours changes.
            assert!(!import_notes(&p, file)[0].contains(REPLACING_IS_OFF));
        }
    }

    #[test]
    fn a_meeting_plugin_an_older_build_imported_is_switched_off_once() {
        let hook = r#""kind":"webhook","url":"https://hooks.example.com/m""#;
        let meeting = plugin("va_m", "", hook)
            .replace(r#"{"kind":"hold","chord":""}"#, r#"{"kind":"meeting_end"}"#);
        let held = plugin("va_h", "Ctrl+Alt+H", hook);
        let file = |rev: u32| {
            format!(r#"{{"prefs_rev":{rev},"voice_actions":{{"v":1,"items":[{meeting},{held}]}}}}"#)
        };
        let on =
            |p: &Prefs| -> Vec<bool> { p.voice_actions.items.iter().map(|a| a.enabled).collect() };
        let (p, _) = load_str("meeting_rev14", &file(14));
        assert_eq!(p.voice_actions.items[0].trigger, Trigger::MeetingEnd);
        assert_eq!(on(&p), [false, true], "only the one after meetings");
        // Switched on here since: it stays on.
        let (p, _) = load_str("meeting_rev15", &file(15));
        assert_eq!(on(&p), [true, true]);
    }

    #[test]
    fn default_path_uses_appdata() {
        let p = Prefs::default_path(Some(r"C:\Users\u\AppData\Roaming"));
        assert!(p.ends_with(Path::new(APP_DIR).join(FILE_NAME)));
        assert!(p.starts_with(r"C:\Users\u\AppData\Roaming"));
        assert_eq!(
            Prefs::default_path(None),
            PathBuf::from(APP_DIR).join(FILE_NAME)
        );
    }

    #[test]
    fn lid_model_present_follows_the_resolved_file() {
        let d = tmpdir("lid");
        let appdata = d.join("appdata");
        let ad = appdata.to_str();
        let models = crate::core_adapter::models_dir(ad);
        std::fs::create_dir_all(&models).unwrap();
        let f = d.join("server-lid.bin");
        let mut p = Prefs::default();
        p.lid_model_path = Some(f.display().to_string());
        assert!(!p.lid_model_present(ad));
        std::fs::write(&f, b"x").unwrap();
        assert!(p.lid_model_present(ad));
        assert_eq!(p.resolved_lid_path(ad), f);
        // A folder at that path is not the model.
        p.lid_model_path = Some(d.display().to_string());
        assert!(!p.lid_model_present(ad));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_stale_lid_override_falls_back_to_the_models_folder() {
        let d = tmpdir("lid-stale");
        let appdata = d.join("appdata");
        let ad = appdata.to_str();
        let models = crate::core_adapter::models_dir(ad);
        std::fs::create_dir_all(&models).unwrap();
        let mut p = Prefs::default();
        p.lid_model_path = Some(d.join("gone.bin").display().to_string());
        let catalogue = models.join(crate::core_adapter::LID_FILE);
        assert_eq!(p.resolved_lid_path(ad), catalogue);
        assert!(!p.lid_model_present(ad));
        // The catalogue download lands in the models folder: engine and
        // Settings both see it, without touching the override.
        std::fs::write(&catalogue, b"x").unwrap();
        assert!(p.lid_model_present(ad));
        let spec = crate::core_adapter::LanguageSpec::from_prefs(&p, ad).unwrap();
        assert_eq!(spec.lid_path, Some(catalogue.display().to_string()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let d = tmpdir("missing");
        let (p, o) = Prefs::load(&d.join(FILE_NAME));
        assert_eq!(p, Prefs::default());
        assert_eq!(o, LoadOutcome::Missing);
    }

    #[test]
    fn save_then_load_roundtrip_creates_dirs() {
        let d = tmpdir("roundtrip");
        let path = d.join("nested").join(FILE_NAME);
        let mut p = Prefs::default();
        p.microphone = Some("USB Mic".into());
        p.shortcuts.ptt = "Ctrl+Alt".parse().unwrap();
        p.save(&path).unwrap();
        let (q, o) = Prefs::load(&path);
        assert_eq!(o, LoadOutcome::Loaded);
        assert_eq!(q, p);
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1, "no tmp file");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn custom_cleanup_server_survives_save_and_load() {
        // Owner report (1.1.2): address typed, no model yet, then the key's
        // Save reloaded the settings. Saved through the page's edit, it
        // must come back with that address.
        let d = tmpdir("custom-cleanup");
        let path = d.join(FILE_NAME);
        let mut p = Prefs::default();
        crate::openrouter::apply_custom_cleanup(
            &mut p.developer,
            &crate::openrouter::CustomCleanupForm {
                base_url: "http://100.64.0.99:4100".into(),
                model: String::new(),
                timeout_ms: 4000,
                stt_model: None,
                key_withheld: false,
            },
            5,
        )
        .unwrap();
        p.save(&path).unwrap();
        let (q, o) = Prefs::load(&path);
        assert_eq!(o, LoadOutcome::Loaded);
        let c = &q.developer.cloud;
        assert_eq!(c.custom_cleanup.base_url, "http://100.64.0.99:4100/v1");
        assert_eq!(q.developer.cloud, p.developer.cloud);
        // With a model and consent too.
        let mut p = q;
        p.developer.cloud.custom_cleanup.model = "made-up-model".into();
        p.developer.cloud.custom_cleanup.consent_host = "100.64.0.99".into();
        p.developer.cloud.custom_cleanup.consent_at_ms = 1_700_000_000_000;
        p.save(&path).unwrap();
        assert_eq!(Prefs::load(&path).0.developer.cloud, p.developer.cloud);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn live_preview_defaults_off_and_a_saved_on_survives() {
        // A fresh install shows no words in the Murmur bar while you speak.
        assert!(!Prefs::default().live_preview);
        let d = tmpdir("live-preview-default");
        let path = d.join(FILE_NAME);
        assert!(!Prefs::load(&path).0.live_preview);
        // A file without the key (older or partial) also gets Off.
        let p: Prefs = serde_json::from_str("{}").unwrap();
        assert!(!p.live_preview);
        // An existing user's saved choice (On) is kept.
        let mut p = Prefs::default();
        p.live_preview = true;
        p.save(&path).unwrap();
        let (q, o) = Prefs::load(&path);
        assert_eq!(o, LoadOutcome::Loaded);
        assert!(q.live_preview);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn partial_file_fills_defaults() {
        let d = tmpdir("partial");
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join(FILE_NAME);
        std::fs::write(
            &path,
            r#"{"enable_sounds": false, "unknown_future_key": 1}"#,
        )
        .unwrap();
        let (p, o) = Prefs::load(&path);
        assert_eq!(o, LoadOutcome::Loaded);
        assert!(!p.enable_sounds);
        assert!(p.mute_audio_while_dictating);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn theme_defaults_to_dark_and_round_trips() {
        // D104: a fresh install (no file) starts Dark.
        assert_eq!(Prefs::default().theme, Theme::Dark);
        let (fresh, outcome) = Prefs::load(Path::new("no-such-dir/prefs.json"));
        assert_eq!(outcome, LoadOutcome::Missing);
        assert_eq!(fresh.theme, Theme::Dark);
        // A file from before the pref followed Windows and still does.
        let (old, _) = load_str("theme-old", r#"{"enable_sounds": true}"#);
        assert_eq!(old.theme, Theme::System, "files from before the pref");
        // A saved choice stays, System included.
        let (sys, _) = load_str("theme-system", r#"{"theme": "system"}"#);
        assert_eq!(sys.theme, Theme::System);
        let (light, _) = load_str("theme-light", r#"{"theme": "light"}"#);
        assert_eq!(light.theme, Theme::Light);
        // A fresh install's first save writes Dark down.
        let j = serde_json::to_value(Prefs::default()).unwrap();
        assert_eq!(j["theme"], "dark");
        let (dark, _) = load_str("theme-dark", r#"{"theme": "dark"}"#);
        assert_eq!(dark.theme, Theme::Dark);
        let j = serde_json::to_value(&dark).unwrap();
        assert_eq!(j["theme"], "dark");
    }

    #[test]
    fn meeting_detection_is_off_until_turned_on() {
        use crate::meetings::detect::Mode;
        assert_eq!(Prefs::default().meeting_detection, Mode::Off);
        let (old, _) = load_str("detect-old", r#"{"enable_sounds": true}"#);
        assert_eq!(
            old.meeting_detection,
            Mode::Off,
            "files from before the pref"
        );
        let (ask, _) = load_str("detect-ask", r#"{"meeting_detection": "ask"}"#);
        assert_eq!(ask.meeting_detection, Mode::Ask);
        let j = serde_json::to_value(&ask).unwrap();
        assert_eq!(j["meeting_detection"], "ask");
    }

    #[test]
    fn the_summary_prompt_is_murmurs_until_edited() {
        let (old, _) = load_str("prompt-old", r#"{"enable_sounds": true}"#);
        assert_eq!(old.summary_prompt(), None, "files from before the pref");
        let (own, _) = load_str("prompt-own", r#"{"summary_prompt": "Only risks."}"#);
        assert_eq!(own.summary_prompt().as_deref(), Some("Only risks."));
        let long = Prefs {
            summary_prompt: "a".repeat(murmur_core::summary::MAX_PROMPT_CHARS + 1),
            ..Prefs::default()
        };
        let e = long.validate().unwrap_err();
        assert!(e.contains("too long"), "{e}");
    }

    /// A model import and a change on a Settings page, at once; a dictation
    /// ends and the server's list comes while the disk works.
    #[test]
    fn overlapping_saves_keep_each_others_changes() {
        let path = tmpdir("overlap").join(FILE_NAME);
        let mut start = Prefs::default();
        start.dictionary = crate::dictionary::normalize(vec![DictEntry {
            word: "Tauri".into(),
            replacement: None,
            is_snippet: false,
            uses: 1,
        }]);
        let team = start.dictionary.clone();
        let in_use = RwLock::new(start);
        std::thread::scope(|s| {
            let mut page = None;
            Prefs::change(&in_use, &path, |p| {
                p.model_path = Some("imported.bin".into());
                page = Some(s.spawn(|| {
                    Prefs::change(&in_use, &path, |p| {
                        let sent = serde_json::json!({"enable_sounds": false});
                        p.set_fields(sent.as_object().unwrap().clone())
                    })
                    .unwrap()
                }));
                std::thread::sleep(std::time::Duration::from_millis(50));
                assert!(!page.as_ref().unwrap().is_finished(), "it waits");
                let mut now = in_use.write().unwrap();
                now.dictionary[0].uses = 2;
                now.cleanup_timeout_hinted = true;
                now.team_dictionary = team.clone();
                Ok(())
            })
            .unwrap();
            let (old, new) = page.unwrap().join().unwrap();
            assert_eq!((old.enable_sounds, new.enable_sounds), (true, false));
        });
        let now = in_use.into_inner().unwrap();
        assert_eq!(now.model_path.as_deref(), Some("imported.bin"));
        assert!(!now.enable_sounds);
        assert_eq!(now.dictionary[0].uses, 2);
        assert!(now.cleanup_timeout_hinted);
        assert_eq!(now.team_dictionary, team);
        let mut saved = Prefs::load(&path).0;
        saved.team_dictionary = team;
        assert_eq!(saved, now);
    }

    /// An edit that is refused, or a save that fails, changes nothing.
    #[test]
    fn a_change_that_fails_is_not_used() {
        let dir = tmpdir("change-fails");
        std::fs::create_dir_all(&dir).unwrap();
        let in_use = RwLock::new(Prefs::default());
        let edit = |p: &mut Prefs| {
            p.enable_sounds = false;
            Ok(())
        };
        // A folder is in the file's place.
        assert!(Prefs::change(&in_use, &dir, edit).is_err());
        let path = dir.join(FILE_NAME);
        let refused = |p: &mut Prefs| edit(p).and(Err("no".to_string()));
        assert_eq!(
            Prefs::change(&in_use, &path, refused).unwrap_err(),
            "no".to_string()
        );
        assert!(!path.exists());
        assert_eq!(in_use.into_inner().unwrap(), Prefs::default());
    }

    /// D216: the default sent back (unedited, or by Reset) or a blank field is
    /// saved as "not edited", and a save of other settings keeps what is there.
    #[test]
    fn the_default_summary_prompt_is_saved_as_not_edited() {
        let path = tmpdir("prompt-save").join(FILE_NAME);
        // A page's save: its JSON, through the code `set_prefs` runs, to disk.
        let save = |changed: serde_json::Value| {
            let (current, _) = Prefs::load(&path);
            let mut sent = current.clone();
            sent.set_fields(changed.as_object().unwrap().clone())
                .unwrap();
            sent.into_saved(&current).unwrap().save(&path).unwrap();
            let (saved, _) = Prefs::load(&path);
            saved.summary_prompt
        };
        let default = default_summary_prompt();
        for text in [
            default.clone(),
            format!("{default}\n"),
            default.replace('\n', "\r\n"),
            String::new(),
            " \n".into(),
        ] {
            let edit = save(serde_json::json!({"summary_prompt": " Only risks.\r\nBe brief. "}));
            assert_eq!(edit, "Only risks.\nBe brief.");
            let other = save(serde_json::json!({"enable_sounds": false}));
            assert_eq!(other, edit, "an edit survives other saves");
            assert_eq!(save(serde_json::json!({"summary_prompt": text})), "");
            assert_eq!(save(serde_json::json!({"enable_sounds": true})), "");
            assert_eq!(Prefs::load(&path).0.summary_prompt(), None);
        }
    }

    #[test]
    fn onboarded_false_only_for_fresh_installs() {
        let d = tmpdir("onboard-fresh");
        let (fresh, o) = Prefs::load(&d.join(FILE_NAME));
        assert_eq!(o, LoadOutcome::Missing);
        assert!(!fresh.onboarded, "no prefs file = first run");
        let (old, _) = load_str("onboard-old", r#"{"enable_sounds": true}"#);
        assert!(old.onboarded, "an upgrader skips first-run setup");
        let (mid, _) = load_str("onboard-mid", r#"{"onboarded": false}"#);
        assert!(!mid.onboarded, "setup left unfinished stays unfinished");
    }

    /// The window opens by itself at start exactly while setup is not
    /// finished: with no prefs file, and also with a file that setup saved
    /// before it was finished (a step's choice, then the app quit). Before
    /// this, only a missing file opened it, and an unfinished setup waited in a hidden window.
    #[test]
    fn window_opens_at_start_until_setup_is_finished() {
        let d = tmpdir("start-fresh");
        let (fresh, _) = Prefs::load(&d.join(FILE_NAME));
        assert!(fresh.opens_window_at_start(), "no prefs file");
        let (mid, o) = load_str(
            "start-mid",
            r#"{"onboarded": false, "asr_engine": "whisper"}"#,
        );
        assert_eq!(o, LoadOutcome::Loaded);
        assert!(mid.opens_window_at_start(), "setup saved a step, then quit");
        let (done, _) = load_str("start-done", r#"{"onboarded": true}"#);
        assert!(!done.opens_window_at_start(), "set up: starts in the tray");
        let (old, _) = load_str("start-old", r#"{"enable_sounds": true}"#);
        assert!(!old.opens_window_at_start(), "upgrader: starts in the tray");
        let (bad, _) = load_str("start-corrupt", "{not json");
        assert!(!bad.opens_window_at_start(), "corrupt file: set up before");
    }

    #[test]
    fn corrupt_file_is_moved_aside() {
        let d = tmpdir("corrupt");
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join(FILE_NAME);
        // Not JSON, and not UTF-8.
        for bytes in [&b"{not json"[..], b"{\"language\": \"\xff\"}"] {
            std::fs::write(&path, bytes).unwrap();
            let (p, o) = Prefs::load(&path);
            assert_eq!(
                p,
                Prefs {
                    onboarded: true,
                    ..Prefs::default()
                }
            );
            match o {
                LoadOutcome::Corrupt(bak) => {
                    assert_eq!(std::fs::read(&bak).unwrap(), bytes);
                    assert!(!path.exists());
                }
                other => panic!("{other:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn tray_tip_names_the_push_to_talk_shortcut() {
        let mut p = Prefs::default();
        assert_eq!(p.tray_tip(), "Murmur — hold Right Alt to dictate");
        p.shortcuts.ptt = "Ctrl+Win".parse().unwrap();
        assert_eq!(p.tray_tip(), "Murmur — hold Ctrl+Win to dictate");
    }

    #[test]
    fn policy_respects_max_minutes() {
        let mut p = Prefs::default();
        assert_eq!(p.policy().max_ms, 20 * 60_000);
        assert_eq!(p.policy().warn_ms, 19 * 60_000);
        p.max_dictation_minutes = 5;
        assert_eq!(p.policy().max_ms, 5 * 60_000);
        assert_eq!(p.policy().warn_ms, 4 * 60_000);
        p.max_dictation_minutes = 0;
        assert_eq!(p.policy().max_ms, 60_000, "clamped to ≥1 min");
    }

    #[test]
    fn processing_limit_grows_with_give_up_after() {
        let mut p = Prefs::default();
        assert_eq!(p.policy().processing_timeout_ms, 35_000);
        p.llm_timeout_ms = 1500;
        assert_eq!(p.policy().processing_timeout_ms, 35_000);
        // Each of the three engines may wait 12 s longer.
        p.llm_timeout_ms = 15_000;
        assert_eq!(p.policy().processing_timeout_ms, 71_000);
        p.llm_timeout_ms = 30_000;
        assert_eq!(p.policy().processing_timeout_ms, 90_000, "capped");
    }

    #[test]
    fn session_config_passes_dictionary_in_order() {
        let mut p = Prefs::default();
        p.languages = vec!["en".into()];
        p.dictionary = vec![
            DictEntry {
                word: "Korra".into(),
                replacement: None,
                is_snippet: false,
                uses: 0,
            },
            DictEntry {
                word: "gh".into(),
                replacement: Some("GitHub".into()),
                is_snippet: false,
                uses: 0,
            },
            DictEntry {
                word: "my address".into(),
                replacement: Some("1 Main St".into()),
                is_snippet: true,
                uses: 0,
            },
        ];
        p.dictionary.push(DictEntry {
            word: "  ".into(),
            replacement: None,
            is_snippet: false,
            uses: 0,
        });
        let c = p.session_config();
        assert_eq!(c.languages, vec!["en"]);
        assert_eq!(c.dictionary.len(), 3, "blank word dropped, order kept");
        assert_eq!(c.dictionary[0].word, "Korra");
        assert_eq!(c.dictionary[1].replacement.as_deref(), Some("GitHub"));
        assert!(c.dictionary[2].is_snippet);
        assert_eq!(c.partial_interval_ms, None, "live preview off by default");
        // The team list follows; a personal entry wins on the same word.
        let team = |w: &str, r: Option<&str>| DictEntry {
            word: w.into(),
            replacement: r.map(Into::into),
            is_snippet: false,
            uses: 0,
        };
        p.team_dictionary = vec![
            team("KORRA", Some("Korra Labs")),
            team("Quillon", None),
            team("acme corp", Some("AcmeCorp")),
        ];
        let words: Vec<String> = p
            .session_config()
            .dictionary
            .iter()
            .map(|e| e.word.clone())
            .collect();
        assert_eq!(words, ["Korra", "gh", "my address", "Quillon", "acme corp"]);
        assert_eq!(
            p.session_config().dictionary[4].replacement.as_deref(),
            Some("AcmeCorp")
        );
        // Never saved.
        assert!(!serde_json::to_string(&p).unwrap().contains("Quillon"));
        p.team_dictionary.clear();
        assert_eq!(c.max_samples, p.policy().max_samples());
        assert_eq!(c.cleanup_level, CleanupLevel::Medium);
        assert!(c.spoken_cleanup, "D199: the formatting rules always run");
        p.live_preview = true;
        assert_eq!(p.session_config().partial_interval_ms, Some(1500));
    }

    #[test]
    fn developer_section_round_trips_and_defaults() {
        let d = tmpdir("dev");
        let path = d.join(FILE_NAME);
        let mut p = Prefs::default();
        p.developer.server.host = "100.64.0.10".into();
        p.developer.token_dpapi = crate::secrets::protect("0123456789abcdef").unwrap();
        p.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"developer\""));
        assert!(!text.contains("0123456789abcdef"));
        let (q, _) = Prefs::load(&path);
        assert_eq!(q.developer, p.developer);
        assert_eq!(q.developer.token(), "0123456789abcdef");
        let old: Prefs = serde_json::from_str(r#"{"enable_sounds":true}"#).unwrap();
        assert_eq!(old.developer, crate::dev_settings::DevSettings::default());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_prefs_files_get_whisper() {
        let p: Prefs = serde_json::from_str(r#"{"model_path":"C:/m/x.bin"}"#).unwrap();
        assert_eq!(p.asr_engine, AsrEngineChoice::Whisper);
        let p: Prefs = serde_json::from_str(r#"{"asr_engine":"parakeet"}"#).unwrap();
        assert_eq!(p.asr_engine, AsrEngineChoice::Parakeet);
    }

    #[test]
    fn dict_entry_json_shape_matches_android() {
        let e: DictEntry =
            serde_json::from_str(r#"{"word":"a","replacement":"b","isSnippet":true}"#).unwrap();
        assert!(e.is_snippet);
    }

    #[test]
    fn hands_free_endpoint_only_for_locked_sessions() {
        use crate::dictation::Mode;
        let mut p = Prefs::default();
        // D104: a fresh install never ends a dictation on silence.
        assert_eq!(p.hands_free_silence_ms, 0);
        assert_eq!(p.session_config_for(Mode::Locked).endpoint_silence_ms, None);
        assert_eq!(p.validate(), Ok(()));
        let (fresh, outcome) = Prefs::load(Path::new("no-such-dir/prefs.json"));
        assert_eq!(outcome, LoadOutcome::Missing);
        assert_eq!(
            fresh.session_config_for(Mode::Locked).endpoint_silence_ms,
            None
        );
        p.hands_free_silence_ms = murmur_core::endpoint::RECOMMENDED_SILENCE_MS;
        assert_eq!(p.session_config_for(Mode::Ptt).endpoint_silence_ms, None);
        assert_eq!(
            p.session_config_for(Mode::Locked).endpoint_silence_ms,
            Some(1500)
        );
        // D205: an app's dictation stops on the same silence.
        assert_eq!(
            p.session_config_for(Mode::Api).endpoint_silence_ms,
            Some(1500)
        );
        p.hands_free_silence_ms = 100;
        assert!(p.validate().is_err());
        p.hands_free_silence_ms = 10_001;
        assert!(p.validate().is_err());
        // Every released file holds the field: its value stays, 1.5 s included.
        let (old, _) = load_str(
            "hf-1500",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"hands_free_silence_ms":1500}}"#),
        );
        assert_eq!(
            old.session_config_for(Mode::Locked).endpoint_silence_ms,
            Some(1500)
        );
        // A hand-made file without it: the new default.
        let (old, _) = load_str("nofield", "{}");
        assert_eq!(old.hands_free_silence_ms, 0);
    }

    #[test]
    fn an_unknown_engine_and_field_keep_the_other_settings() {
        let (p, o) = load_str(
            "unknown-engine",
            r#"{"asr_engine":"retired_engine","retired_model_dir":"m","enable_sounds":true,"parakeet_model_dir":"p"}"#,
        );
        assert!(matches!(o, LoadOutcome::Loaded), "{o:?}");
        assert_eq!(p.asr_engine, AsrEngineChoice::Whisper);
        assert!(p.enable_sounds);
        assert_eq!(p.parakeet_model_dir.as_deref(), Some("p"));
    }

    fn load_str(tag: &str, json: &str) -> (Prefs, LoadOutcome) {
        let d = tmpdir(tag);
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join(FILE_NAME);
        std::fs::write(&path, json).unwrap();
        Prefs::load(&path)
    }

    #[test]
    fn a_file_with_plugins_saves_back_unchanged() {
        // D132 renamed voice actions to Plugins in the UI only: the stored
        // `voice_actions` block (and the whole file) must not change.
        let fixture = r#"{"v":1,"items":[{"id":"va_1","name":"Run","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+R"},"entry":["s"],
            "steps":[{"id":"s","kind":"script","path":"C:\\tools\\note.py","next":[]}]}]}"#;
        let (p, _) = load_str(
            "plugins-a",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"voice_actions":{fixture}}}"#),
        );
        let d = tmpdir("plugins-b");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        let first = std::fs::read(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&first).unwrap();
        let want: serde_json::Value = serde_json::from_str(fixture).unwrap();
        assert_eq!(saved["voice_actions"], want);
        let (q, o) = Prefs::load(&path);
        assert_eq!(o, LoadOutcome::Loaded);
        q.save(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), first, "byte-identical");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_plugins_graph_layout_round_trips() {
        // The Plugins page saves each step's integer {x, y} in `layout`
        // (D124); prefs must load and save it unchanged. One output (D133),
        // so the split migration leaves the plugin alone.
        let fixture = r#"{"v":1,"items":[{"id":"va_1","name":"Run","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+R"},"entry":["s"],
            "layout":{"s":{"x":464,"y":80}},
            "steps":[{"id":"s","kind":"script","path":"C:\\tools\\note.py","next":[]}]}]}"#;
        let (p, _) = load_str(
            "plugins-layout-a",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"voice_actions":{fixture}}}"#),
        );
        assert_eq!(p.voice_actions.items.len(), 1);
        assert_eq!(
            p.voice_actions.items[0].layout["s"],
            serde_json::json!({"x": 464, "y": 80})
        );
        let d = tmpdir("plugins-layout-b");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let want: serde_json::Value = serde_json::from_str(fixture).unwrap();
        assert_eq!(saved["voice_actions"], want);
        let (q, o) = Prefs::load(&path);
        assert_eq!(o, LoadOutcome::Loaded);
        assert_eq!(q.voice_actions, p.voice_actions);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(tmpdir("plugins-layout-a"));
    }

    #[test]
    fn d113_automatic_is_the_default_and_saved_choices_stay() {
        let fresh = Prefs::default();
        assert!(
            !fresh.keyboard_language && fresh.languages.is_empty(),
            "new installs are Automatic"
        );
        // Pre-D37 files: the untouched "Detect automatically" stays Automatic.
        let (p, _) = load_str("kbl-auto", r#"{"prefs_rev":3,"languages":[]}"#);
        assert!(!p.keyboard_language && p.languages.is_empty());
        assert_eq!(p.prefs_rev, PREFS_REV);
        let (p, _) = load_str("kbl-none", r#"{"prefs_rev":3}"#);
        assert!(!p.keyboard_language);
        let (p, _) = load_str("kbl-en", r#"{"prefs_rev":3,"languages":["en"]}"#);
        assert!(!p.keyboard_language, "an explicit language stays");
        assert_eq!(p.languages, ["en"]);
        let (p, _) = load_str(
            "kbl-he",
            r#"{"prefs_rev":3,"languages":["he"],"keyboard_language":true}"#,
        );
        assert!(!p.keyboard_language);
        // After the migration both are the user's choice.
        let (p, _) = load_str(
            "kbl-off",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"languages":[],"keyboard_language":false}}"#),
        );
        assert!(
            !p.keyboard_language,
            "Detect automatically picked after D37"
        );
        let (p, _) = load_str(
            "kbl-on",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"keyboard_language":true}}"#),
        );
        assert!(p.keyboard_language, "Keyboard language picked after D113");
    }

    #[test]
    fn d113_saved_keyboard_language_moves_to_automatic_once() {
        let (p, _) = load_str(
            "d113-kb",
            r#"{"prefs_rev":7,"keyboard_language":true,"languages":[]}"#,
        );
        assert!(
            !p.keyboard_language && p.languages.is_empty(),
            "moved to Automatic"
        );
        assert_eq!(p.prefs_rev, PREFS_REV);
        let (p, _) = load_str(
            "d113-kb-fallback",
            r#"{"prefs_rev":7,"keyboard_language":true,"languages":["en"]}"#,
        );
        assert!(
            !p.keyboard_language && p.languages.is_empty(),
            "fallback cleared"
        );
        // Re-picked after the move: kept, also after another load.
        let d = tmpdir("d113-repick");
        let path = d.join(FILE_NAME);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(&path, r#"{"prefs_rev":7,"keyboard_language":true}"#).unwrap();
        let (mut p, _) = Prefs::load(&path);
        assert!(!p.keyboard_language);
        p.keyboard_language = true;
        p.save(&path).unwrap();
        assert!(Prefs::load(&path).0.keyboard_language, "re-pick survives");
        let _ = std::fs::remove_dir_all(&d);
        // Other picks stay.
        let (p, _) = load_str(
            "d113-en",
            r#"{"prefs_rev":7,"keyboard_language":false,"languages":["en"]}"#,
        );
        assert_eq!(
            (p.keyboard_language, p.languages.as_slice()),
            (false, &["en".to_string()][..])
        );
        let (p, _) = load_str(
            "d113-he",
            r#"{"prefs_rev":7,"keyboard_language":false,"languages":["he"]}"#,
        );
        assert_eq!(p.languages, ["he"]);
        let (p, _) = load_str(
            "d113-auto",
            r#"{"prefs_rev":7,"keyboard_language":false,"languages":[]}"#,
        );
        assert!(!p.keyboard_language && p.languages.is_empty());
    }

    #[test]
    fn d57_untouched_ctrl_win_moves_to_right_alt_once() {
        assert_eq!(
            Prefs::default().shortcuts.ptt.to_string(),
            "Right Alt",
            "fresh install"
        );
        let old = |tag: &str, shortcuts: &str| {
            load_str(
                tag,
                &format!(r#"{{"prefs_rev":4,"shortcuts":{{{shortcuts}}}}}"#),
            )
            .0
        };
        let p = old(
            "ptt-old",
            r#""ptt":"Ctrl+Win","hands_free":"Ctrl+Win+Space""#,
        );
        assert_eq!(p.shortcuts.ptt.to_string(), "Right Alt");
        assert_eq!(p.shortcuts.hands_free.to_string(), "Ctrl+Win+Space", "kept");
        assert_eq!(p.shortcuts.command.to_string(), "Ctrl+Win+Alt", "kept");
        assert_eq!(p.prefs_rev, PREFS_REV);
        assert_eq!(p.validate(), Ok(()));
        // Written either way ("win+ctrl" is the same chord).
        assert_eq!(
            old("ptt-order", r#""ptt":"win+ctrl""#)
                .shortcuts
                .ptt
                .to_string(),
            "Right Alt"
        );
        // A shortcut the owner chose stays.
        for chosen in [
            "Ctrl+Shift",
            "Left Ctrl+Win",
            "Right Ctrl+Win",
            "Ctrl+Alt",
            "F9+Ctrl",
        ] {
            let p = old("ptt-chosen", &format!(r#""ptt":"{chosen}""#));
            assert_eq!(p.shortcuts.ptt, chosen.parse().unwrap(), "{chosen}");
        }
        // Right Alt already taken by another shortcut: keep Ctrl+Win.
        let p = old("ptt-clash", r#""ptt":"Ctrl+Win","scratchpad":"Right Alt""#);
        assert_eq!(p.shortcuts.ptt.to_string(), "Ctrl+Win");
        assert_eq!(p.validate(), Ok(()));
        // A pre-D57 file from before shortcuts were saved: the new default.
        let (p, _) = load_str("ptt-none", r#"{"prefs_rev":4}"#);
        assert_eq!(p.shortcuts.ptt.to_string(), "Right Alt");
        // Ctrl+Win picked after D57 is a choice: kept, also after a save.
        let (p, _) = load_str(
            "ptt-new",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"shortcuts":{{"ptt":"Ctrl+Win"}}}}"#),
        );
        assert_eq!(p.shortcuts.ptt.to_string(), "Ctrl+Win");
        let d = tmpdir("ptt-rt");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        assert_eq!(Prefs::load(&path).0.shortcuts.ptt.to_string(), "Ctrl+Win");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn d109_untouched_transform_shortcuts_move_to_win_shift_once() {
        // D189: the transforms are plugins now; D109 still runs first.
        let keys = |p: &Prefs| -> Vec<String> {
            p.voice_actions
                .items
                .iter()
                .map(|a| a.trigger.chord().to_string())
                .collect()
        };
        assert!(
            Prefs::default().voice_actions.items.is_empty(),
            "fresh install: Polish and Prompt Builder are templates only"
        );
        let item = |id: &str, name: &str, shortcut: &str| {
            format!(
                r#"{{"transform":{{"id":"{id}","name":"{name}","description":"","instruction":"do it"}},"shortcut":"{shortcut}"}}"#
            )
        };
        let old = |tag: &str, rev: u32, polish: &str, prompt: &str, extra: &str| {
            let items = [
                item("polish", "Polish", polish),
                item("prompt_engineer", "Prompt Builder", prompt),
            ]
            .join(",");
            load_str(
                tag,
                &format!(r#"{{"prefs_rev":{rev},"transforms":{{"items":[{items}]}}{extra}}}"#),
            )
            .0
        };
        // Untouched old defaults move.
        let p = old("tf-old", 5, "Win+Alt+1", "Win+Alt+2", "");
        assert_eq!(keys(&p), ["Win+Shift+Q", "Win+Shift+W"]);
        assert_eq!(p.prefs_rev, PREFS_REV);
        assert_eq!(p.validate(), Ok(()));
        // A rev-5 file gets the 6 step and then the 7 step (D110 poll).
        let p = old(
            "tf-chain",
            5,
            "Win+Alt+1",
            "Win+Alt+2",
            r#","learn_poll_ms":1000"#,
        );
        assert_eq!(keys(&p), ["Win+Shift+Q", "Win+Shift+W"]);
        assert_eq!((p.learn_poll_ms, p.prefs_rev), (250, PREFS_REV));
        // One changed, one not: only the untouched one moves; a cleared
        // shortcut stays cleared.
        let p = old("tf-mixed", 5, "Ctrl+Alt+P", "Win+Alt+2", "");
        assert_eq!(keys(&p), ["Ctrl+Alt+P", "Win+Shift+W"]);
        let p = old("tf-cleared", 5, "", "Win+Alt+2", "");
        assert_eq!(keys(&p), ["", "Win+Shift+W"]);
        // The other built-in's old default is a choice, not a default.
        let p = old("tf-swapped", 5, "Win+Alt+2", "Win+Alt+1", "");
        assert_eq!(keys(&p), ["Win+Alt+2", "Win+Alt+1"]);
        // The new chord already taken by another shortcut: keep the old.
        let p = old(
            "tf-clash",
            5,
            "Win+Alt+1",
            "Win+Alt+2",
            r#","shortcuts":{"scratchpad":"Win+Shift+Q"}"#,
        );
        assert_eq!(keys(&p), ["Win+Alt+1", "Win+Shift+W"]);
        assert_eq!(p.validate(), Ok(()));
        // Win+Alt+1 picked after D109 is a choice: kept, also after a save.
        let p = old("tf-new", 13, "Win+Alt+1", "Win+Alt+2", "");
        assert_eq!(keys(&p), ["Win+Alt+1", "Win+Alt+2"]);
        let d = tmpdir("tf-rt");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        assert_eq!(keys(&Prefs::load(&path).0), ["Win+Alt+1", "Win+Alt+2"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn d189_transforms_become_selected_text_plugins_once() {
        // A rev-13 file (synthetic): a plugin, then two transforms, one on
        // a chord the plugin already holds, and auto apply.
        let file = r#"{"prefs_rev":13,
            "voice_actions":{"v":1,"items":[{"id":"va_1","name":"Notes","enabled":true,
                "trigger":{"kind":"hold","chord":"Ctrl+Alt+N"},"entry":["out"],
                "steps":[{"id":"out","kind":"paste"}]}]},
            "transforms":{"auto_apply":"polish","view_changes":"Win+Alt+O","items":[
                {"transform":{"id":"polish","name":"Polish","description":"","instruction":"Make it clearer."},
                 "shortcut":"Win+Shift+Q"},
                {"transform":{"id":"casual","name":"Casual","description":"","instruction":"Make it casual."},
                 "shortcut":"Ctrl+Alt+N"}]}}"#;
        let (p, _) = load_str("d189", file);
        let names: Vec<_> = p
            .voice_actions
            .items
            .iter()
            .map(|a| a.name.as_str())
            .collect();
        assert_eq!(names, ["Notes", "Polish", "Casual"]);
        let polish = &p.voice_actions.items[1];
        assert!(polish.runs_on == "selection" && polish.enabled);
        assert_eq!(polish.interpret().unwrap().0, "Make it clearer.");
        assert_eq!(polish.trigger.chord(), "Win+Shift+Q");
        assert_eq!(
            p.voice_actions.items[2].trigger.chord(),
            "",
            "the plugin keeps Ctrl+Alt+N"
        );
        assert_eq!(p.validate(), Ok(()));
        let b = p.hotkey_bindings();
        // D190: held like any plugin; a tap runs it on the selection.
        assert_eq!(b.actions[1].as_ref().unwrap().to_string(), "Win+Shift+Q");
        // The dropped chord and auto apply are told once, on the Plugins page.
        assert_eq!(
            p.plugins_notice.as_deref(),
            Some(
                "Your transforms are plugins now: select text and press the same shortcut. \
                 Casual has no shortcut: Ctrl+Alt+N is another shortcut's. \
                 Running a transform on every dictation is gone: plugins can't do that."
            )
        );
        // Saved: the transforms stay readable for a downgrade, with no
        // shortcut; loading again adds nothing (idempotent).
        let d = tmpdir("d189-rt");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        let j: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            j["transforms"]["items"][0]["shortcut"],
            serde_json::Value::Null
        );
        assert_eq!(j["transforms"]["view_changes"], "");
        let again = Prefs::load(&path).0;
        assert_eq!(again.voice_actions, p.voice_actions);
        // A downgrade: an older build saves the same file as rev 13, the
        // transforms kept; the next upgrade migrates again and adds none.
        let mut old = j.clone();
        old["prefs_rev"] = 13.into();
        std::fs::write(&path, old.to_string()).unwrap();
        let again = Prefs::load(&path).0;
        assert_eq!(again.voice_actions, p.voice_actions, "no duplicates");
        let _ = std::fs::remove_dir_all(&d);
        // A file with no transforms at rev 14 gets no plugins.
        let (p, _) = load_str("d189-new", &format!(r#"{{"prefs_rev":{PREFS_REV}}}"#));
        assert!(p.voice_actions.items.is_empty() && p.legacy_transforms.is_none());
    }

    #[test]
    fn a_newer_revision_is_kept_so_migrations_never_run_twice() {
        // A newer build wrote the file; this one loads and saves it.
        let newer = PREFS_REV + 1;
        let (p, _) = load_str(
            "rev-newer",
            &format!(
                r#"{{"prefs_rev":{newer},"hands_free_silence_ms":2000,"shortcuts":{{"ptt":"Ctrl+Win"}}}}"#
            ),
        );
        assert_eq!(p.prefs_rev, newer, "not lowered");
        assert_eq!(
            p.hands_free_silence_ms, OLD_HANDS_FREE_SILENCE_MS,
            "D22 not rerun"
        );
        assert_eq!(p.shortcuts.ptt.to_string(), "Ctrl+Win", "D57 not rerun");
        let d = tmpdir("rev-newer-rt");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        assert_eq!(Prefs::load(&path).0.prefs_rev, newer, "and survives a save");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_connect_timeout_default_migrates_once() {
        let (p, _) = load_str(
            "mig-ct-old",
            r#"{"prefs_rev":1,"developer":{"server":{"connect_timeout_ms":800}}}"#,
        );
        assert_eq!(p.developer.server.connect_timeout_ms, 2500);
        let (p, _) = load_str(
            "mig-ct-user",
            r#"{"prefs_rev":1,"developer":{"server":{"connect_timeout_ms":1200}}}"#,
        );
        assert_eq!(p.developer.server.connect_timeout_ms, 1200);
        let (p, _) = load_str(
            "mig-ct-new",
            &format!(
                r#"{{"prefs_rev":{PREFS_REV},"developer":{{"server":{{"connect_timeout_ms":800}}}}}}"#
            ),
        );
        assert_eq!(
            p.developer.server.connect_timeout_ms, 800,
            "chosen after D24"
        );
        assert_eq!(Prefs::default().developer.server.connect_timeout_ms, 2500);
    }

    #[test]
    fn old_learn_poll_default_migrates_once() {
        let (p, _) = load_str("mig-lp-old", r#"{"prefs_rev":6,"learn_poll_ms":1000}"#);
        assert_eq!(p.learn_poll_ms, 250);
        assert_eq!(p.watch_opts().poll_ms, 250);
        let (p, _) = load_str("mig-lp-user", r#"{"prefs_rev":6,"learn_poll_ms":2000}"#);
        assert_eq!(p.learn_poll_ms, 2000, "a value the user chose stays");
        let (p, _) = load_str(
            "mig-lp-new",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"learn_poll_ms":1000}}"#),
        );
        assert_eq!(p.learn_poll_ms, 1000, "chosen after D110");
        let (p, _) = load_str("mig-lp-none", r#"{"prefs_rev":5}"#);
        assert_eq!(p.learn_poll_ms, 250);
        // Cost bound: never more than one read per 250 ms.
        let p = Prefs {
            learn_poll_ms: 50,
            ..Prefs::default()
        };
        assert_eq!(p.watch_opts().poll_ms, 250);
    }

    #[test]
    fn old_hands_free_default_migrates_once_explicit_values_stay() {
        // A file from before D22 always holds 2000 (every field is saved),
        // so 2000 there is the old default: move it to 1500.
        let (p, o) = load_str("mig-old", r#"{"hands_free_silence_ms":2000}"#);
        assert_eq!(o, LoadOutcome::Loaded);
        assert_eq!(p.hands_free_silence_ms, 1500);
        assert_eq!(p.prefs_rev, PREFS_REV);
        // Any other pre-D22 value was chosen by the user.
        let (p, _) = load_str("mig-3000", r#"{"hands_free_silence_ms":3000}"#);
        assert_eq!(p.hands_free_silence_ms, 3000);
        let (p, _) = load_str("mig-off", r#"{"hands_free_silence_ms":0}"#);
        assert_eq!(p.hands_free_silence_ms, 0);
        // 2000 saved after the migration is an explicit choice: kept.
        let (p, _) = load_str(
            "mig-new",
            &format!(r#"{{"hands_free_silence_ms":2000,"prefs_rev":{PREFS_REV}}}"#),
        );
        assert_eq!(p.hands_free_silence_ms, 2000);
        // And it survives a save/load round trip.
        let d = tmpdir("mig-rt");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        let (q, _) = Prefs::load(&path);
        assert_eq!(q.hands_free_silence_ms, 2000);
        assert_eq!(Prefs::default().prefs_rev, PREFS_REV);
    }

    #[test]
    fn live_transcription_sets_segment_pause_in_every_mode() {
        use crate::dictation::Mode;
        let p = Prefs::default();
        for m in [Mode::Ptt, Mode::Locked] {
            assert_eq!(
                p.session_config_for(m).segment_pause_ms,
                Some(murmur_core::segment::RECOMMENDED_PAUSE_MS)
            );
        }
        assert_eq!(p.session_config().segment_pause_ms, Some(800));
    }

    #[test]
    fn rev_9_a_saved_live_transcription_off_loads_live_and_is_dropped() {
        // D114: the switch is gone; an explicit `false` from rev 8 (or a
        // pre-D22 file without it) loads without error and ends up live.
        for (name, dev) in [
            ("lt-off", r#"{"decode_while_speaking":false}"#),
            ("lt-on", r#"{"decode_while_speaking":true}"#),
            ("lt-none", "{}"),
        ] {
            let (p, outcome) = load_str(name, &format!(r#"{{"prefs_rev":8,"developer":{dev}}}"#));
            assert!(matches!(outcome, LoadOutcome::Loaded), "{name}");
            assert_eq!(p.prefs_rev, PREFS_REV);
            assert_eq!(p.session_config().segment_pause_ms, Some(800), "{name}");
            let j = serde_json::to_value(&p).unwrap();
            assert!(j["developer"].get("decode_while_speaking").is_none(), "{j}");
        }
    }

    #[test]
    fn d27_defaults_chats_casual_and_a_3_s_budget() {
        let p = Prefs::default();
        assert_eq!(p.styles.personal, "casual");
        assert_eq!(p.styles.work, "casual");
        assert_eq!(p.styles.email, "formal");
        assert_eq!(p.styles.other, "formal");
        assert_eq!(p.llm_timeout_ms, 3000);
        let c = p.session_config();
        assert_eq!(c.styles, default_styles());
        assert_eq!(c.llm_timeout_ms, 3000);
        assert!(p.app_buckets.is_empty());
    }

    #[test]
    fn d27_migration_moves_untouched_defaults_once() {
        let formal =
            r#""styles":{"personal":"formal","work":"formal","email":"formal","other":"formal"}"#;
        let (p, _) = load_str(
            "mig27-old",
            &format!(r#"{{"prefs_rev":2,"llm_timeout_ms":1500,{formal}}}"#),
        );
        assert_eq!(p.llm_timeout_ms, 3000);
        assert_eq!(p.styles, default_styles());
        assert_eq!(p.prefs_rev, PREFS_REV);
        // Chosen values stay.
        let (p, _) = load_str(
            "mig27-user",
            r#"{"prefs_rev":2,"llm_timeout_ms":2000,"styles":{"personal":"very_casual","work":"formal","email":"formal","other":"formal"}}"#,
        );
        assert_eq!(p.llm_timeout_ms, 2000);
        assert_eq!(p.styles.personal, "very_casual");
        assert_eq!(p.styles.work, "formal");
        // After the migration, 1500 and all-formal are explicit choices.
        let (p, _) = load_str(
            "mig27-new",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"llm_timeout_ms":1500,{formal}}}"#),
        );
        assert_eq!(p.llm_timeout_ms, 1500);
        assert!(all_formal(&p.styles));
    }

    #[test]
    fn fresh_install_cleans_at_medium_and_a_saved_level_stays() {
        let d = tmpdir("level-fresh");
        let (fresh, o) = Prefs::load(&d.join(FILE_NAME));
        assert_eq!(o, LoadOutcome::Missing);
        assert_eq!(fresh.cleanup_level, CleanupLevel::Medium);
        // Only the strength moved: this PC's AI still starts off.
        assert!(!fresh.llm_enabled);
        for (wire, level) in [
            ("light", CleanupLevel::Light),
            ("none", CleanupLevel::None),
            ("high", CleanupLevel::High),
        ] {
            let (p, _) = load_str(
                &format!("level-{wire}"),
                &format!(r#"{{"prefs_rev":{PREFS_REV},"cleanup_level":"{wire}"}}"#),
            );
            assert_eq!(p.cleanup_level, level, "a saved {wire} is kept");
        }
        // Every released prefs.json holds the key; a file without it is not
        // an upgrade and takes the new default, on purpose.
        let (p, _) = load_str(
            "level-nokey",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"onboarded":true}}"#),
        );
        assert_eq!(p.cleanup_level, CleanupLevel::Medium);
    }

    #[test]
    fn setup_ui_default_level_matches_the_prefs_default() {
        let ts = include_str!("../ui/src/lib/setup-cleanup.ts");
        let wire = serde_json::to_string(&Prefs::default().cleanup_level).unwrap();
        assert!(
            ts.contains(&format!("export const DEFAULT_LEVEL = {wire};")),
            "ui/src/lib/setup-cleanup.ts DEFAULT_LEVEL must be {wire}"
        );
    }

    #[test]
    fn d27_migration_keeps_what_none_and_raw_mode_did() {
        // "None — exactly what you said" is Rules only.
        let (p, _) = load_str("mig27-none", r#"{"prefs_rev":2,"cleanup_level":"none"}"#);
        assert_eq!(p.cleanup_level, CleanupLevel::None);
        // raw_mode only ever skipped the LLM: now "No AI".
        let (p, _) = load_str(
            "mig27-raw",
            r#"{"prefs_rev":2,"cleanup_level":"light","raw_mode":true}"#,
        );
        assert_eq!(p.cleanup_level, CleanupLevel::None);
        assert!(!p.raw_mode);
    }

    #[test]
    fn d199_a_saved_rules_off_still_runs_the_rules() {
        // Old files (Verbatim, or rules off at an AI level) still load; the key is dropped.
        for (name, level) in [("d199-none", "none"), ("d199-light", "light")] {
            let (p, _) = load_str(
                name,
                &format!(r#"{{"prefs_rev":10,"cleanup_level":"{level}","spoken_cleanup":false}}"#),
            );
            assert!(p.session_config().spoken_cleanup);
            assert!(!serde_json::to_string(&p)
                .unwrap()
                .contains("spoken_cleanup"));
        }
    }

    #[test]
    fn app_buckets_round_trip_and_reject_bad_keys() {
        let d = tmpdir("buckets");
        let path = d.join(FILE_NAME);
        let mut p = Prefs::default();
        p.app_buckets.insert("mychat".into(), StyleBucket::Personal);
        p.app_buckets
            .insert("mail.example.com".into(), StyleBucket::Email);
        p.app_buckets.insert("myterm".into(), StyleBucket::Code);
        p.save(&path).unwrap();
        let (q, _) = Prefs::load(&path);
        assert_eq!(q.app_buckets, p.app_buckets);
        assert_eq!(q.validate(), Ok(()));
        p.app_buckets
            .insert("rakuten viber".into(), StyleBucket::Personal);
        assert_eq!(p.validate(), Ok(()), "exe names may contain spaces");
        p.app_buckets.insert("a=b".into(), StyleBucket::Work);
        assert!(p.validate().unwrap_err().contains("a=b"));
        p.app_buckets.clear();
        p.app_buckets.insert(" ".into(), StyleBucket::Work);
        assert!(p.validate().is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rev_12_drops_other_rows_of_ai_apps_and_terminals() {
        let (p, _) = load_str(
            "buckets-rev12",
            r#"{"prefs_rev":11,"app_buckets":{"Code.exe":"other","pwsh":"other","claude.ai":"other","notepad":"other","cursor":"work","mychat":"personal"}}"#,
        );
        let keys: Vec<&str> = p.app_buckets.keys().map(String::as_str).collect();
        assert_eq!(keys, ["cursor", "mychat", "notepad"]);
        // A file already at rev 12 keeps a deliberate move out of Code.
        let (p, _) = load_str(
            "buckets-rev12-kept",
            &format!(r#"{{"prefs_rev":{PREFS_REV},"app_buckets":{{"pwsh":"other"}}}}"#),
        );
        assert_eq!(p.app_buckets["pwsh"], StyleBucket::Other);
    }

    #[test]
    fn app_buckets_from_the_text_box_era_load_and_save_unchanged() {
        // The old `app = group` box stored keys as typed (`.exe`, case);
        // the picker keeps them as they are, the matcher normalises.
        let (p, o) = load_str(
            "buckets-old",
            &format!(
                r#"{{"prefs_rev":{PREFS_REV},"app_buckets":{{"MyChat.exe":"work","mail.example.com":"email","notepad":"personal"}}}}"#
            ),
        );
        assert_eq!(o, LoadOutcome::Loaded);
        let keys: Vec<&str> = p.app_buckets.keys().map(String::as_str).collect();
        assert_eq!(keys, ["MyChat.exe", "mail.example.com", "notepad"]);
        assert_eq!(p.app_buckets["MyChat.exe"], StyleBucket::Work);
        let d = tmpdir("buckets-old-save");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        assert_eq!(Prefs::load(&path).0.app_buckets, p.app_buckets);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn right_alt_ptt_roundtrips_and_validates() {
        let d = tmpdir("ralt");
        let path = d.join(FILE_NAME);
        let mut p = Prefs::default();
        p.shortcuts.ptt = "RAlt".parse().unwrap();
        assert_eq!(p.validate(), Ok(()));
        p.save(&path).unwrap();
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(json.contains(r#""ptt": "Right Alt""#), "{json}");
        let (q, o) = Prefs::load(&path);
        assert_eq!(o, LoadOutcome::Loaded);
        assert_eq!(
            q.shortcuts.ptt,
            crate::hotkeys::Chord::new([crate::hotkeys::Key::RAlt])
        );
        assert_eq!(q, p);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_saved_model_id_that_cannot_be_one_becomes_the_default() {
        let mut p = Prefs::default();
        p.developer.cloud.openrouter.stt.model = "example/stt:free".into();
        p.developer.cloud.openrouter.cleanup.model = "example//chat".into();
        assert!(p.developer.cloud.validate().is_err());
        p.migrate();
        let or = &p.developer.cloud.openrouter;
        assert_eq!(or.stt.model, "example/stt:free");
        assert_eq!(
            or.cleanup.model,
            murmur_router::cloud::DEFAULT_CLEANUP_MODEL
        );
        assert_eq!(p.developer.cloud.validate(), Ok(()));
    }

    #[test]
    fn validate_accepts_defaults() {
        assert_eq!(Prefs::default().validate(), Ok(()));
    }

    #[test]
    fn retry_audio_keep_defaults_to_20_and_is_bounded() {
        let p: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p.retry_audio_keep, 20, "a file from before retry");
        let mut p = Prefs::default();
        p.retry_audio_keep = 0;
        assert_eq!(p.validate(), Ok(()), "0 = keep none");
        p.retry_audio_keep = MAX_RETRY_AUDIO_KEEP + 1;
        assert!(p.validate().unwrap_err().contains("retry"));
    }

    #[test]
    fn validate_rejects_modifierless_or_clashing_shortcuts() {
        let mut p = Prefs::default();
        p.shortcuts.ptt = "A".parse().unwrap();
        assert!(p.validate().unwrap_err().contains("push-to-talk"));
        let mut p = Prefs::default();
        p.shortcuts.hands_free = p.shortcuts.ptt.clone();
        assert!(p.validate().unwrap_err().contains("differ"));
        let mut p = Prefs::default();
        p.shortcuts.ptt = "Ctrl+Win+Alt+Shift".parse().unwrap();
        assert!(p.validate().unwrap_err().contains("max 3"));
        let mut p = Prefs::default();
        p.shortcuts.scratchpad = Some("N".parse().unwrap());
        assert!(p.validate().unwrap_err().contains("scratchpad"));
        let mut p = Prefs::default();
        p.shortcuts.scratchpad = Some(p.shortcuts.copy_last.clone());
        assert!(p.validate().unwrap_err().contains("differ"));
        let mut p = Prefs::default();
        p.shortcuts.scratchpad = Some("Ctrl+Alt+N".parse().unwrap());
        assert!(p.validate().is_ok());
        p.shortcuts.new_note = Some("M".parse().unwrap());
        assert!(p.validate().unwrap_err().contains("new-note"));
        p.shortcuts.new_note = p.shortcuts.scratchpad.clone();
        assert!(p.validate().unwrap_err().contains("differ"));
        p.shortcuts.new_note = Some("Ctrl+Alt+M".parse().unwrap());
        assert!(p.validate().is_ok());
        p.shortcuts.meeting = Some("R".parse().unwrap());
        assert!(p.validate().unwrap_err().contains("meeting"));
        p.shortcuts.meeting = p.shortcuts.new_note.clone();
        assert!(p.validate().unwrap_err().contains("differ"));
        p.shortcuts.meeting = Some("Ctrl+Alt+R".parse().unwrap());
        assert!(p.validate().is_ok());
        let mut p = Prefs::default();
        p.shortcuts.command = p.shortcuts.hands_free.clone();
        assert!(p.validate().unwrap_err().contains("differ"));
        let mut p = Prefs::default();
        p.shortcuts.command = "C".parse().unwrap();
        assert!(p.validate().unwrap_err().contains("command"));
    }

    /// A rev-9 file with D105's webhook fields (either may be `""`).
    fn d105_file(tag: &str, url: &str, chord: &str) -> Prefs {
        load_str(
            tag,
            &format!(
                r#"{{"prefs_rev":9,"webhook_url":"{url}","shortcuts":{{"webhook":"{chord}"}}}}"#
            ),
        )
        .0
    }

    #[test]
    fn a_d105_webhook_becomes_one_enabled_voice_action_and_the_old_fields_go() {
        let url = "https://hooks.example.com/in?token=abc";
        let p = d105_file("va-mig", url, "Ctrl+Alt+W");
        assert_eq!(p.prefs_rev, PREFS_REV);
        assert!(p.legacy_webhook_url.is_empty() && p.shortcuts.legacy_webhook.is_none());
        let [a] = &p.voice_actions.items[..] else {
            panic!("{:?}", p.voice_actions)
        };
        assert!(a.enabled);
        assert_eq!(a.trigger.chord(), "Ctrl+Alt+W");
        assert_eq!(
            a.sink().map(|s| &s.kind),
            Some(&murmur_core::actions::StepKind::Webhook {
                url: url.into(),
                body: String::new(),
                key_header: String::new(),
            })
        );
        assert_eq!(p.validate().is_ok(), crate::webhook::CAN_WEBHOOK);
        let b = p.hotkey_bindings();
        assert_eq!(
            b.actions,
            [crate::webhook::CAN_WEBHOOK.then(|| "Ctrl+Alt+W".parse().unwrap())]
        );
        // Saved without the old fields; loading again changes nothing.
        let d = tmpdir("va-mig-save");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("webhook_url") && !text.contains(r#""webhook": "Ctrl"#),
            "{text}"
        );
        assert_eq!(Prefs::load(&path).0, p);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_a_d105_url_or_only_its_shortcut_migrates_switched_off() {
        let p = d105_file("va-url", "https://hooks.example.com/in", "");
        let a = &p.voice_actions.items[0];
        assert!(!a.enabled && a.trigger.chord().is_empty());
        assert_eq!(p.hotkey_bindings().actions, [None]);
        assert_eq!(p.validate().is_ok(), crate::webhook::CAN_WEBHOOK);
        let p = d105_file("va-chord", "", "Ctrl+Alt+W");
        let a = &p.voice_actions.items[0];
        assert!(!a.enabled);
        assert_eq!(a.trigger.chord(), "Ctrl+Alt+W");
        assert_eq!(p.hotkey_bindings().actions, [None]);
        assert_eq!(p.validate(), Ok(()));
        // Neither set: nothing to migrate.
        let p = d105_file("va-none", "", "");
        assert!(p.voice_actions.items.is_empty());
    }

    #[test]
    fn a_d105_shortcut_another_action_took_meanwhile_is_dropped() {
        let mut p = d105_file("va-twice", "https://hooks.example.com/a", "Ctrl+Alt+W");
        // A downgrade sets the webhook again on the same keys.
        p.legacy_webhook_url = "https://hooks.example.com/b".into();
        p.shortcuts.legacy_webhook = Some("Ctrl+Alt+W".parse().unwrap());
        p.take_legacy_webhook();
        let [a, b] = &p.voice_actions.items[..] else {
            panic!("{:?}", p.voice_actions)
        };
        assert_ne!(a.id, b.id);
        assert!(a.enabled && !b.enabled && b.trigger.chord().is_empty());
        assert_eq!(p.validate().is_ok(), crate::webhook::CAN_WEBHOOK);
    }

    #[test]
    fn a_newer_builds_voice_action_keeps_every_other_setting_and_never_runs() {
        let (p, _) = load_str(
            "va-newer",
            r#"{"prefs_rev":10,"enable_sounds":false,"voice_actions":{"v":1,"items":[
                {"id":"va_1","name":"Wake","enabled":true,
                 "trigger":{"kind":"wake_word","phrase":"hey there"},"entry":["p"],
                 "steps":[{"id":"p","kind":"paste","next":[]}]}]}}"#,
        );
        assert!(!p.enable_sounds, "the file was read, not reset");
        assert_eq!(p.voice_actions.items.len(), 1);
        assert_eq!(p.validate(), Ok(()), "a save still works");
        assert!(p.hotkey_bindings().actions.iter().all(Option::is_none));
        let back = serde_json::to_value(&p.voice_actions.items[0]).unwrap();
        assert_eq!(back["trigger"]["phrase"], "hey there");
    }

    #[test]
    fn a_d105_webhook_is_kept_past_the_limit_and_never_loses_its_keys_to_an_old_clash() {
        let mut p = Prefs::default();
        p.voice_actions.items = (0..murmur_core::actions::MAX_ACTIONS)
            .map(|i| {
                let mut a =
                    crate::voice_actions::from_legacy_webhook("https://hooks.example.com/x", None)
                        .unwrap();
                a.id = format!("va_{i}");
                a
            })
            .collect();
        p.legacy_webhook_url = "https://hooks.example.com/in".into();
        p.shortcuts.legacy_webhook = Some("Ctrl+Alt+W".parse().unwrap());
        p.take_legacy_webhook();
        assert_eq!(
            p.voice_actions.items.len(),
            murmur_core::actions::MAX_ACTIONS + 1,
            "never dropped (D133)"
        );
        assert!(p.legacy_webhook_url.is_empty() && p.shortcuts.legacy_webhook.is_none());
        assert!(p.voice_actions.validate().is_ok(), "a save still works");

        // A clash between two other shortcuts doesn't cost the webhook its keys.
        let mut p = d105_file("va-clash", "https://hooks.example.com/a", "Ctrl+Alt+W");
        p.voice_actions.items.clear();
        p.shortcuts.translate = p.shortcuts.ptt.clone();
        p.legacy_webhook_url = "https://hooks.example.com/a".into();
        p.shortcuts.legacy_webhook = Some("Ctrl+Alt+W".parse().unwrap());
        p.take_legacy_webhook();
        assert_eq!(p.voice_actions.items[0].trigger.chord(), "Ctrl+Alt+W");
        assert!(p.voice_actions.items[0].enabled);
    }

    #[test]
    fn voice_action_chords_must_differ_from_each_other_and_every_shortcut() {
        let paste = |id: &str, chord: &str| {
            serde_json::from_str::<murmur_core::actions::Action>(&format!(
                r#"{{"id":"{id}","name":"{id}","enabled":true,
                    "trigger":{{"kind":"hold","chord":"{chord}"}},"entry":["p"],
                    "steps":[{{"id":"p","kind":"paste"}}]}}"#
            ))
            .unwrap()
        };
        let mut p = Prefs::default();
        p.voice_actions.items = vec![paste("a", "Ctrl+Alt+P"), paste("b", "Ctrl+Alt+Q")];
        assert_eq!(p.validate(), Ok(()));
        assert_eq!(p.hotkey_bindings().actions.iter().flatten().count(), 2);
        p.voice_actions.items[1] = paste("b", "Ctrl+Alt+P");
        assert!(p.validate().unwrap_err().contains("differ"));
        p.voice_actions.items[1] = paste("b", "Ctrl+Win+Space");
        assert!(p.validate().unwrap_err().contains("differ"), "hands-free's");
    }

    #[test]
    fn meeting_chord_is_installed_only_while_the_notetaker_is_on() {
        let mut p = Prefs::default();
        p.shortcuts.meeting = Some("Ctrl+Alt+R".parse().unwrap());
        let b = p.hotkey_bindings();
        assert_eq!(b.meeting.is_some(), crate::meetings::NOTETAKER_ENABLED);
        // The saved chord itself is kept either way.
        assert!(p.shortcuts.meeting.is_some());
    }

    #[test]
    fn transforms_without_items_are_the_builtins_and_round_trip() {
        let (p, _) = load_str("transforms-old", r#"{"enable_sounds": true}"#);
        assert!(
            p.voice_actions.items.is_empty(),
            "no transforms, no plugins"
        );
        assert!(p.legacy_transforms.is_none(), "nothing to keep");
        let (p, _) = load_str(
            "transforms-opt-out",
            r#"{"prefs_rev":13,"transforms":{"enabled":false,"auto_apply":"polish"}}"#,
        );
        assert_eq!(p.voice_actions.items.len(), 2, "the built-ins");
        assert!(
            p.voice_actions.items.iter().all(|a| !a.enabled),
            "the opt-in saved off: they arrive off"
        );
        let d = tmpdir("transforms-rt");
        let path = d.join(FILE_NAME);
        p.save(&path).unwrap();
        assert_eq!(Prefs::load(&path).0, p);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn command_default_and_old_prefs_without_it() {
        let p = Prefs::default();
        assert_eq!(p.shortcuts.command.to_string(), "Ctrl+Win+Alt");
        let q: Prefs = serde_json::from_str(r#"{"shortcuts":{"ptt":"Ctrl+Shift"}}"#).unwrap();
        assert_eq!(q.shortcuts.command, p.shortcuts.command);
        use crate::dictation::Mode;
        assert!(
            p.session_config_for(Mode::Command).raw_mode,
            "no LLM on the instruction"
        );
        assert!(!p.session_config_for(Mode::Ptt).raw_mode);
    }

    #[test]
    fn read_aloud_settings_default_and_survive_a_restart() {
        let old: Prefs = serde_json::from_str(r#"{"shortcuts":{"ptt":"Ctrl+Shift"}}"#).unwrap();
        assert_eq!(
            (old.read_aloud_speed, old.read_aloud_voice.as_str()),
            (1.0, "")
        );
        assert_eq!(
            (
                old.read_aloud_server_model.as_str(),
                old.read_aloud_server_voice.as_str()
            ),
            ("", ""),
            "the own AI server's voice is off by default"
        );
        let mut p = Prefs::default();
        p.read_aloud_speed = 1.5;
        p.read_aloud_voice = "voice-he-IL".into();
        p.read_aloud_server_model = "tts-1".into();
        p.read_aloud_server_voice = "alloy".into();
        let q: Prefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(
            (q.read_aloud_speed, q.read_aloud_voice.as_str()),
            (1.5, "voice-he-IL")
        );
        assert_eq!(
            (
                q.read_aloud_server_model.as_str(),
                q.read_aloud_server_voice.as_str()
            ),
            ("tts-1", "alloy")
        );
    }

    #[test]
    fn translate_defaults_and_its_target_language() {
        let p = Prefs::default();
        assert_eq!(p.shortcuts.translate.to_string(), "Ctrl+Win+Shift");
        assert_eq!(p.translate_to, "", "automatic");
        let q: Prefs = serde_json::from_str(r#"{"shortcuts":{"ptt":"Ctrl+Shift"}}"#).unwrap();
        assert_eq!(q.shortcuts.translate, p.shortcuts.translate, "old prefs");
        use crate::dictation::Mode;
        assert!(p.session_config_for(Mode::Translate).raw_mode);
        let mut q = p.clone();
        q.translate_to = "he".into();
        assert!(q.validate().is_ok());
        q.translate_to = "Hebrew".into();
        assert!(q.validate().is_err());
        let mut q = p.clone();
        q.shortcuts.translate = q.shortcuts.command.clone();
        assert!(q.validate().is_err(), "shortcuts must differ");
    }

    /// D191: what a page saves (`set_prefs` takes these fields as sent) keeps
    /// a valid plugin icon and reads one that can't be an id as none, by
    /// murmur_core's one rule, so no other device's editor is blocked by it.
    #[test]
    fn a_saved_plugin_icon_follows_the_core_rule() {
        let mut v = serde_json::to_value(Prefs::default()).unwrap();
        let plugin = |id: &str, icon: &str| {
            serde_json::json!({"id": id, "name": id, "enabled": true, "icon": icon,
                "trigger": {"kind": "hold", "chord": ""}, "entry": ["send"],
                "steps": [{"id": "send", "kind": "paste", "next": []}]})
        };
        v["voice_actions"] = serde_json::json!({"v": 1, "items": [plugin("va_a", "alarm"), plugin("va_b", "Alarm")]});
        let p: Prefs = serde_json::from_value(v).unwrap();
        let icons: Vec<&str> = p
            .voice_actions
            .items
            .iter()
            .map(|a| a.icon.as_str())
            .collect();
        assert_eq!(icons, ["alarm", ""]);
    }
}
