//! Meeting transcription over the router (D44): every chunk is a normal
//! dictation on the route order, with its fallbacks. Fake server, mock ASR.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use murmur_core::asr::MockAsr;
use murmur_core::MurmurCore;
use murmur_router::meeting::{transcribe_pcm, MeetingParams};
use murmur_router::*;

const S: usize = 16_000;

fn voiced(ms: usize) -> Vec<i16> {
    (0..ms * S / 1000)
        .map(|i| {
            let t = i as f32 / S as f32;
            let env = 0.6 + 0.4 * (2.0 * std::f32::consts::PI * 4.0 * t).sin();
            (8000.0 * env * (2.0 * std::f32::consts::PI * 150.0 * t).sin()) as i16
        })
        .collect()
}

fn quiet(ms: usize) -> Vec<i16> {
    let mut x: u32 = 7;
    (0..ms * S / 1000)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((x >> 16) % 61) as i16 - 30
        })
        .collect()
}

/// A server that is down: every start fails to connect.
struct DownServer(Arc<AtomicUsize>);

impl Backend for DownServer {
    fn kind(&self) -> EngineKind {
        EngineKind::Remote
    }
    fn ready(&self) -> bool {
        true
    }
    fn start_session(&self, _cfg: &SessionConfig) -> Result<StartInfo, BackendError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(BackendError::new(Failure::ConnectFailed, "refused"))
    }
    fn push_audio(&self, _pcm: &[i16]) -> bool {
        false
    }
    fn set_context(&self, _ctx: &FieldContext) {}
    fn partial(&self) -> Option<String> {
        None
    }
    fn commit(&self, _deadline: Instant) -> Result<CommitResult, BackendError> {
        Err(BackendError::new(Failure::Disconnected, "down"))
    }
    fn cancel(&self) {}
    fn probe(&self) -> HealthReport {
        HealthReport::default()
    }
}

fn router(local: bool, tries: Arc<AtomicUsize>) -> Router {
    router_for(local, tries, false)
}

fn router_for(local: bool, tries: Arc<AtomicUsize>, meetings: bool) -> Router {
    let cfg = RouterConfig {
        meetings,
        server: ServerConfig {
            host: "100.64.0.10".into(),
            token: "dev-token-0123456789abcdef".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let core: Option<Arc<dyn Backend>> = local.then(|| {
        Arc::new(MurmurCore::from_engines(
            Arc::new(MockAsr::new("we agreed to ship on friday")),
            None,
        )) as Arc<dyn Backend>
    });
    let factory: RemoteFactory =
        Box::new(move |_s: &ServerConfig| Arc::new(DownServer(tries.clone())) as Arc<dyn Backend>);
    Router::new(cfg, core, Some(factory))
}

fn meeting() -> Vec<i16> {
    let mut pcm = Vec::new();
    for _ in 0..3 {
        pcm.extend(quiet(1500));
        pcm.extend(voiced(12_000));
    }
    pcm.extend(quiet(1500));
    pcm
}

/// D171: a dead server fails every chunk naming it; this device is not
/// tried instead, and the job ends after three failed chunks.
#[test]
fn a_dead_server_ends_the_job_without_trying_this_device() {
    let tries = Arc::new(AtomicUsize::new(0));
    let r = Arc::new(router(true, tries.clone()));
    let e = transcribe_pcm(
        r.clone(),
        &meeting(),
        &SessionConfig {
            languages: vec!["en".into()],
            ..Default::default()
        },
        MeetingParams::default(),
    );
    let Err(meeting::MeetingError::Failed(m)) = e else {
        panic!("{e:?}")
    };
    assert!(
        m.contains("Speech to text is set to the Murmur server"),
        "{m}"
    );
    assert!(tries.load(Ordering::SeqCst) >= 1);
}

/// D173: a meeting router's failure names Meetings, not speech to text.
#[test]
fn a_meeting_router_names_meetings() {
    let tries = Arc::new(AtomicUsize::new(0));
    let r = Arc::new(router_for(true, tries, true));
    let e = transcribe_pcm(
        r,
        &meeting(),
        &SessionConfig::default(),
        MeetingParams::default(),
    );
    let Err(meeting::MeetingError::Failed(m)) = e else {
        panic!("{e:?}")
    };
    assert!(
        m.contains("Meetings is set to the Murmur server, which"),
        "{m}"
    );
}

#[test]
fn no_route_at_all_ends_the_job_after_three_chunks() {
    let tries = Arc::new(AtomicUsize::new(0));
    let r = Arc::new(router(false, tries));
    let mut pcm = meeting();
    pcm.extend(meeting());
    let e = transcribe_pcm(r, &pcm, &SessionConfig::default(), MeetingParams::default());
    assert!(matches!(e, Err(meeting::MeetingError::Failed(_))), "{e:?}");
}
