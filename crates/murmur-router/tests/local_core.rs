//! The router over a real `MurmurCore` (MockAsr): the local path behaves like
//! MurmurCore itself, and a fallback replay loses no samples.

use std::sync::Arc;
use std::time::Instant;

use murmur_core::asr::MockAsr;
use murmur_core::MurmurCore;
use murmur_router::*;

fn speech(ms: usize) -> Vec<i16> {
    (0..ms * 16)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect()
}

fn local_cfg() -> RouterConfig {
    RouterConfig {
        allow_server: false,
        ..Default::default()
    }
}

fn session() -> SessionConfig {
    SessionConfig {
        dictionary: serde_json::from_str(r#"[{"word":"zephyr","replacement":"Zephyr"}]"#).unwrap(),
        ..Default::default()
    }
}

#[test]
fn local_route_equals_murmurcore_directly() {
    let asr_text = "um so zephyr is great press enter";
    let direct = MurmurCore::from_engines(Arc::new(MockAsr::new(asr_text)), None);
    direct.start_session(session()).unwrap();
    direct.set_context(FieldContext::default());
    direct.push_audio(&speech(1000));
    let want = direct.commit();

    let core = Arc::new(MurmurCore::from_engines(
        Arc::new(MockAsr::new(asr_text)),
        None,
    ));
    let r = Router::new(local_cfg(), Some(core as Arc<dyn Backend>), None);
    r.start_session(session()).unwrap();
    r.set_context(FieldContext::default());
    assert!(r.push_audio(&speech(1000)));
    let mut got = r.commit();
    let route = got.route.take().unwrap();
    assert_eq!(route.engine, "local");
    assert_eq!(route.fallback, None);
    let strip = |mut c: CommitResult| {
        c.timings = Default::default();
        c
    };
    assert_eq!(strip(got), strip(want));
}

/// D24: audio pushed while the phone's model loads on demand is replayed
/// into the real core, even past its default 30 s ring.
#[test]
fn replay_of_a_long_buffer_after_a_load_drops_nothing() {
    let asr = Arc::new(MockAsr::new("hello"));
    let core = Arc::new(MurmurCore::from_engines(asr.clone(), None));
    let loader: LocalLoader = Arc::new(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        Ok(core.clone() as Arc<dyn Backend>)
    });
    let r = Router::new(local_cfg(), None, None).with_local_loader(loader);
    let s = SessionConfig {
        vad: false,
        ..Default::default()
    };
    r.start_session(s).unwrap();
    let one_s = speech(1000);
    for _ in 0..60 {
        for c in one_s.chunks(1600) {
            assert!(r.push_audio(c));
        }
    }
    let res = r.commit();
    let route = res.route.clone().unwrap();
    assert_eq!(route.engine, "local");
    assert_eq!(res.timings.dropped_samples, 0);
    assert_eq!(
        asr.last_len(),
        16_000 * 60,
        "every pushed sample reached ASR"
    );
    assert!(res.final_text.to_lowercase().contains("hello"), "{res:?}");
}

/// D119: a one-model phone core's language ID reaches the shell through the
/// router: in the poll while recording and in the commit result.
#[test]
fn local_language_wanted_passes_through_the_router() {
    let core = Arc::new(MurmurCore::from_resident_engine_with_lid(
        Arc::new(MockAsr::new("hello")),
        None,
        vec!["he".into()],
        Arc::new(murmur_core::lid::MockLid::new("he")),
        None,
    ));
    let r = Router::new(local_cfg(), Some(core as Arc<dyn Backend>), None);
    r.start_session(SessionConfig::default()).unwrap();
    assert!(r.push_audio(&speech(3500)));
    let t = Instant::now();
    let mut seen = None;
    while seen.is_none() && t.elapsed().as_secs() < 5 {
        seen = r.poll().session.language_wanted;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(seen.as_deref(), Some("he"));
    let got = r.commit();
    assert_eq!(got.language_wanted.as_deref(), Some("he"), "{got:?}");
}
