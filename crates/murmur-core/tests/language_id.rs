//! H6 / D34: auto-detect sessions identify their language and take the
//! language route, against MockAsr engines and a MockLid (no model).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use murmur_core::asr::MockAsr;
use murmur_core::config::{AsrBackend, LanguageModel, ModelConfig, SessionConfig};
use murmur_core::lid::{MockLid, LID_SAMPLES};
use murmur_core::{CommitResult, CoreError, MurmurCore};

fn speech(ms: usize) -> Vec<i16> {
    (0..ms * 16)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect()
}

fn dictate_ms(core: &MurmurCore, cfg: SessionConfig, ms: usize) -> CommitResult {
    core.start_session(cfg).unwrap();
    for c in speech(ms).chunks(640) {
        core.push_audio(c);
    }
    core.commit()
}

fn dictate(core: &MurmurCore, cfg: SessionConfig) -> CommitResult {
    dictate_ms(core, cfg, 800)
}

fn lang(l: &str) -> SessionConfig {
    SessionConfig {
        languages: vec![l.into()],
        ..Default::default()
    }
}

struct Rig {
    core: MurmurCore,
    en: Arc<MockAsr>,
    he: Arc<MockAsr>,
    lid: Arc<MockLid>,
}

fn rig(heard: &str) -> Rig {
    let (en, he) = (
        Arc::new(MockAsr::new("hello there")),
        Arc::new(MockAsr::new("שלום לכולם")),
    );
    let lid = Arc::new(MockLid::new(heard));
    let core = MurmurCore::from_language_engines_with_lid(
        en.clone(),
        vec![("he".into(), he.clone())],
        Some(lid.clone()),
        None,
    );
    Rig { core, en, he, lid }
}

#[test]
fn auto_hebrew_speech_routes_to_the_hebrew_engine() {
    let r = rig("he");
    for cfg in [SessionConfig::default(), lang("auto")] {
        let out = dictate(&r.core, cfg);
        assert_eq!(out.asr_text, "שלום לכולם", "{out:?}");
        assert_eq!(out.language.as_deref(), Some("he"));
        assert!(out.timings.lid_ms > 0, "{:?}", out.timings);
    }
    assert_eq!((r.en.calls(), r.he.calls(), r.lid.calls()), (0, 2, 2));
    // A short dictation is identified from all of its speech, at commit,
    // between English (the default) and the routes.
    for (n, cands) in r.lid.heard() {
        assert!(n > 0 && n <= 800 * 16, "{n}");
        assert_eq!(cands, ["en", "he"]);
    }
}

#[test]
fn auto_english_speech_stays_on_the_default_engine() {
    let r = rig("en");
    let out = dictate(&r.core, SessionConfig::default());
    assert_eq!(out.asr_text, "hello there");
    assert_eq!((r.en.calls(), r.he.calls(), r.lid.calls()), (1, 0, 1));
}

#[test]
fn english_auto_result_is_byte_identical_apart_from_lid_ms() {
    let text = "um so the meeting is at three thirty comma right new line thanks";
    let plain = MurmurCore::from_language_engines(
        Arc::new(MockAsr::new(text)),
        vec![("he".into(), Arc::new(MockAsr::new("שלום")))],
        None,
    );
    let lid = MurmurCore::from_language_engines_with_lid(
        Arc::new(MockAsr::new(text)),
        vec![("he".into(), Arc::new(MockAsr::new("שלום")))],
        Some(Arc::new(MockLid::new("en"))),
        None,
    );
    let mut a = dictate(&plain, SessionConfig::default());
    let mut b = dictate(&lid, SessionConfig::default());
    assert_eq!(a.timings.lid_ms, 0);
    assert!(b.timings.lid_ms > 0);
    a.timings = Default::default();
    b.timings = Default::default();
    assert_eq!(a, b);
}

#[test]
fn forced_languages_skip_language_id() {
    let r = rig("he");
    assert_eq!(dictate(&r.core, lang("en")).asr_text, "hello there");
    assert_eq!(dictate(&r.core, lang("he-IL")).asr_text, "שלום לכולם");
    let out = dictate(&r.core, lang("de"));
    assert_eq!(out.asr_text, "hello there");
    assert_eq!(out.timings.lid_ms, 0);
    assert_eq!(r.lid.calls(), 0);
}

#[test]
fn no_language_engines_means_no_language_id() {
    let lid = Arc::new(MockLid::new("he"));
    let core = MurmurCore::from_language_engines_with_lid(
        Arc::new(MockAsr::new("hello there")),
        Vec::new(),
        Some(lid.clone()),
        None,
    );
    let out = dictate(&core, SessionConfig::default());
    assert_eq!(out.asr_text, "hello there");
    assert_eq!((lid.calls(), out.timings.lid_ms), (0, 0));
}

#[test]
fn a_listed_language_set_is_what_the_identifier_chooses_from() {
    let r = rig("he");
    let out = dictate(
        &r.core,
        SessionConfig {
            languages: vec!["en-US".into(), "iw".into(), "fr".into()],
            ..Default::default()
        },
    );
    assert_eq!(out.asr_text, "שלום לכולם");
    assert_eq!(r.lid.heard()[0].1, ["en", "he", "fr"]);
}

#[test]
fn a_long_dictation_is_identified_while_recording_from_its_first_seconds() {
    let r = rig("he");
    r.core.start_session(SessionConfig::default()).unwrap();
    for c in speech(5000).chunks(640) {
        r.core.push_audio(c);
    }
    let t = std::time::Instant::now();
    while r.lid.calls() == 0 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.lid.calls(), 1, "identified before commit");
    let out = r.core.commit();
    assert_eq!(out.asr_text, "שלום לכולם");
    assert_eq!(r.lid.calls(), 1);
    assert_eq!(r.lid.heard()[0].0, LID_SAMPLES);
    assert_eq!(
        r.en.calls(),
        0,
        "nothing decoded on English before the switch"
    );
}

#[test]
fn silence_is_not_identified() {
    let r = rig("he");
    r.core.start_session(SessionConfig::default()).unwrap();
    r.core.push_audio(&vec![0i16; 16_000]);
    let out = r.core.commit();
    assert_eq!(out.empty_reason.as_deref(), Some("no_speech"), "{out:?}");
    assert_eq!(r.lid.calls(), 0);
}

fn mock_config(lid_path: Option<&str>, with_he: bool) -> ModelConfig {
    let mut languages = BTreeMap::new();
    if with_he {
        languages.insert(
            "he".to_string(),
            LanguageModel {
                asr_backend: AsrBackend::Mock {
                    text: "מילים".into(),
                },
                ..Default::default()
            },
        );
    }
    ModelConfig {
        asr_backend: AsrBackend::Mock {
            text: "english words".into(),
        },
        languages,
        lid_path: lid_path.map(str::to_string),
        ..Default::default()
    }
}

#[test]
fn lid_path_is_ignored_without_language_models_and_omitted_when_unset() {
    // Not loaded (not even looked for) without a language model.
    let core = MurmurCore::load_models(&mock_config(Some("/nonexistent/ggml-tiny.bin"), false));
    assert!(core.is_ok());
    let j = serde_json::to_value(mock_config(None, true)).unwrap();
    assert!(j.get("lid_path").is_none(), "{j}");
    let c: ModelConfig = serde_json::from_str(r#"{"lid_path":"x.bin"}"#).unwrap();
    assert_eq!(c.lid_path.as_deref(), Some("x.bin"));
    assert_eq!(c.lid_model(), None);
}

#[test]
fn a_missing_lid_model_is_a_load_error() {
    let e = MurmurCore::load_models(&mock_config(Some("/nonexistent/ggml-tiny.bin"), true));
    match e {
        #[cfg(feature = "whisper")]
        Err(CoreError::ModelNotFound { path }) => assert_eq!(path, "/nonexistent/ggml-tiny.bin"),
        #[cfg(not(feature = "whisper"))]
        Err(CoreError::Load(m)) => assert!(m.contains("whisper"), "{m}"),
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn segmented_dictation_holds_its_pieces_until_identified() {
    let r = rig("he");
    r.core
        .start_session(SessionConfig {
            segment_pause_ms: Some(400),
            segment_min_ms: Some(500),
            ..Default::default()
        })
        .unwrap();
    // Speech, a pause the segmenter cuts at, more speech.
    let mut pcm = speech(1500);
    pcm.extend(std::iter::repeat_n(0i16, 16 * 900));
    pcm.extend(speech(3000));
    for c in pcm.chunks(640) {
        r.core.push_audio(c);
        std::thread::sleep(Duration::from_millis(2));
    }
    let out = r.core.commit();
    assert!(out.asr_text.contains("שלום לכולם"), "{out:?}");
    assert!(out.timings.segments >= 2, "{:?}", out.timings);
    assert_eq!(r.en.calls(), 0, "no piece decoded on English");
    assert_eq!(r.lid.calls(), 1);
}

/// D106: a rig whose identifier answers `heard[k]` for window `k`.
fn rig_seq(heard: &[&str]) -> Rig {
    rig_saying(heard, "hello there", "שלום לכולם")
}

/// [`rig_seq`] whose engines write `en` and `he` ("" = nothing).
fn rig_saying(heard: &[&str], en: &str, he: &str) -> Rig {
    let (en, he) = (Arc::new(MockAsr::new(en)), Arc::new(MockAsr::new(he)));
    let lid = Arc::new(MockLid::sequence(heard));
    let core = MurmurCore::from_language_engines_with_lid(
        en.clone(),
        vec![("he".into(), he.clone())],
        Some(lid.clone()),
        None,
    );
    Rig { core, en, he, lid }
}

/// `pieces` × (speech of `ms`, a pause the segmenter cuts at).
fn dictate_pieces(core: &MurmurCore, cfg: SessionConfig, pieces: usize, ms: usize) -> CommitResult {
    core.start_session(cfg).unwrap();
    for _ in 0..pieces {
        let mut pcm = speech(ms);
        pcm.extend(std::iter::repeat_n(0i16, 16 * 900));
        for c in pcm.chunks(640) {
            core.push_audio(c);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    core.commit()
}

#[test]
fn a_dictation_that_switches_to_hebrew_after_its_first_seconds_decodes_in_hebrew() {
    let r = rig_seq(&["en", "he"]);
    let out = dictate_ms(&r.core, SessionConfig::default(), 10_000);
    assert_eq!(out.asr_text, "שלום לכולם", "{out:?}");
    assert_eq!(out.language.as_deref(), Some("he"));
    assert_eq!(r.lid.calls(), 3, "every 3 s window of the 10 s");
    assert!(r.lid.heard().iter().all(|(n, _)| *n == LID_SAMPLES));
}

#[test]
fn a_dictation_that_switches_to_english_after_its_first_seconds_decodes_in_english() {
    let r = rig_seq(&["he", "en"]);
    let out = dictate_ms(&r.core, SessionConfig::default(), 10_000);
    assert_eq!(out.asr_text, "hello there", "{out:?}");
    assert_eq!(out.language.as_deref(), Some("en"));
}

#[test]
fn one_language_throughout_keeps_the_first_route_and_skips_a_tail_that_cannot_change_it() {
    let r = rig("he");
    let out = dictate_ms(&r.core, SessionConfig::default(), 7_000);
    assert_eq!(out.asr_text, "שלום לכולם");
    assert_eq!(r.en.calls(), 0);
    // Two full windows; the 1 s tail cannot outvote 6 s of Hebrew.
    assert_eq!(r.lid.calls(), 2);
}

#[test]
fn segmented_pieces_decoded_before_a_switch_are_decoded_again_on_the_new_engine() {
    let r = rig_seq(&["en", "he"]);
    let out = dictate_pieces(
        &r.core,
        SessionConfig {
            segment_pause_ms: Some(400),
            segment_min_ms: Some(500),
            ..Default::default()
        },
        4,
        2500,
    );
    assert!(out.asr_text.contains("שלום לכולם"), "{out:?}");
    assert!(!out.asr_text.contains("hello"), "{out:?}");
    assert_eq!(out.language.as_deref(), Some("he"));
}

#[test]
fn a_listed_language_set_stays_the_candidates_after_routing() {
    let r = rig_seq(&["he"]);
    dictate_ms(
        &r.core,
        SessionConfig {
            languages: vec!["en".into(), "he".into(), "fr".into()],
            ..Default::default()
        },
        10_000,
    );
    assert!(r.lid.heard().len() >= 2);
    assert!(r.lid.heard().iter().all(|(_, c)| c == &["en", "he", "fr"]));
}

#[test]
fn cancel_during_commit_time_language_id_returns_promptly() {
    // A slow identifier and a long dictation pushed at once (a History
    // retry): commit has ~20 windows left to score, and they never settle
    // (the answers alternate).
    let (en, he) = (
        Arc::new(MockAsr::new("hello there")),
        Arc::new(MockAsr::new("שלום לכולם")),
    );
    let answers: Vec<&str> = (0..40)
        .map(|k| if k % 2 == 0 { "en" } else { "he" })
        .collect();
    let lid = Arc::new(MockLid::sequence(&answers).with_delay(Duration::from_millis(150)));
    let core = Arc::new(MurmurCore::from_language_engines_with_lid(
        en,
        vec![("he".into(), he)],
        Some(lid.clone()),
        None,
    ));
    core.start_session(SessionConfig {
        ring_capacity_samples: 16_000 * 70,
        ..Default::default()
    })
    .unwrap();
    for c in speech(60_000).chunks(640) {
        core.push_audio(c);
    }
    let c2 = core.clone();
    let commit = std::thread::spawn(move || c2.commit());
    std::thread::sleep(Duration::from_millis(600));
    let t = std::time::Instant::now();
    core.cancel();
    let out = commit.join().unwrap();
    let after = t.elapsed();
    assert_eq!(out.error.as_deref(), Some("cancelled"), "{out:?}");
    assert!(after < Duration::from_millis(1000), "{after:?}");
    assert!(lid.calls() < 12, "{} windows scored", lid.calls());
}

/// D219: noisy Hebrew the identifier hears as English for most of its
/// windows, on an English model that writes nothing for it.
#[test]
fn a_blank_result_is_decoded_in_the_other_language_heard() {
    let r = rig_saying(&["en", "en", "he", "en"], "", "שלום לכולם");
    let out = dictate_ms(&r.core, SessionConfig::default(), 12_000);
    assert_eq!(out.asr_text, "שלום לכולם", "{out:?}");
    assert_eq!(out.language.as_deref(), Some("he"));
    assert_eq!((out.empty_reason, r.en.calls(), r.he.calls()), (None, 1, 1));
    // The other way round: the Hebrew model wrote nothing.
    let r = rig_saying(&["he", "he", "en", "he"], "hello there", "");
    let out = dictate_ms(&r.core, SessionConfig::default(), 12_000);
    assert_eq!(out.asr_text, "hello there", "{out:?}");
    // In pieces, as the apps dictate.
    let r = rig_saying(&["en", "en", "he", "en"], "", "שלום לכולם");
    let cfg = SessionConfig {
        segment_pause_ms: Some(400),
        segment_min_ms: Some(500),
        ..Default::default()
    };
    let out = dictate_pieces(&r.core, cfg, 4, 2500);
    assert!(out.asr_text.contains("שלום לכולם"), "{out:?}");
}

/// The tail skipped because it could not change the vote is heard too.
#[test]
fn a_blank_result_looks_for_another_language_in_all_of_the_speech() {
    let r = rig_saying(&["en", "en", "en", "he"], "", "שלום לכולם");
    let out = dictate_ms(&r.core, SessionConfig::default(), 12_000);
    assert_eq!(out.asr_text, "שלום לכולם", "{out:?}");
}

/// Noise is English to the identifier throughout, and the Hebrew model
/// writes a word for it: no other language heard, no second decode.
#[test]
fn a_blank_result_with_one_language_heard_stays_empty() {
    let r = rig_saying(&["en"], "", "אממ");
    let out = dictate_ms(&r.core, SessionConfig::default(), 12_000);
    assert_eq!(out.empty_reason.as_deref(), Some("blank_asr"), "{out:?}");
    assert_eq!((r.en.calls(), r.he.calls()), (1, 0));
    // A forced language is never second-guessed.
    let r = rig_saying(&["he"], "", "שלום לכולם");
    let out = dictate_ms(&r.core, lang("en"), 12_000);
    assert_eq!(out.empty_reason.as_deref(), Some("blank_asr"), "{out:?}");
    assert_eq!((r.he.calls(), r.lid.calls()), (0, 0));
    // Nor is one without a model of its own.
    let r = rig_saying(&["en", "fr"], "", "שלום לכולם");
    let cfg = SessionConfig {
        languages: vec!["en".into(), "fr".into(), "he".into()],
        ..Default::default()
    };
    dictate_ms(&r.core, cfg, 6_000);
    assert_eq!((r.en.calls(), r.he.calls()), (1, 0));
}
