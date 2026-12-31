//! Notetaker (D45): meeting recording, detection (D48) and their pages.

use super::*;

/// The microphone (the user's pick) and WASAPI loopback of the default
/// playback device. No loopback (no playback device, driver refuses) is
/// not fatal: the meeting records the microphone only, with a warning.
pub(super) struct WinSources {
    prefs: Arc<RwLock<Prefs>>,
}

impl meetings::AudioSources for WinSources {
    fn start(
        &self,
        mic: meetings::record::Sink,
        system: meetings::record::Sink,
        on_error: meetings::OnError,
    ) -> Result<Box<dyn Send>, String> {
        let device = self.prefs.read().unwrap().microphone.clone();
        let e = on_error.clone();
        let mic = Capture::start(device, mic, Arc::new(move |m| e(m)))?;
        let e = on_error.clone();
        let sys = match Capture::start_loopback(system, Arc::new(move |m| e(m))) {
            Ok(c) => Some(c),
            Err(err) => {
                on_error(format!(
                    "Recording your microphone only: system audio is unavailable ({err})"
                ));
                None
            }
        };
        Ok(Box::new((mic, sys)))
    }
}

/// Never wait longer than this for a dictation before running the next
/// meeting chunk anyway.
pub(super) const MEETING_MAX_YIELD: Duration = Duration::from_secs(600);

/// Build the Notetaker: its jobs run on their own router and on-device
/// slot (the meeting route order, D47), yield to a running dictation,
/// and see the user's languages and dictionary.
pub(super) fn setup_meetings(
    app: &AppHandle,
    dictating: Arc<std::sync::atomic::AtomicBool>,
    runner: crate::action_run::Runner,
) -> Arc<Meetings> {
    let st = app.state::<AppState>();
    let prefs = st.prefs.clone();
    let appdata = st.appdata.clone();
    let creds = st.creds.clone();
    let summary_busy = dictating.clone();
    let models = crate::core_adapter::models_dir(st.appdata.as_deref());
    let busy = dictating.clone();
    let find_speakers: meetings::transcript::FindSpeakers =
        Arc::new(move |wav, stop, on_progress| {
            meetings::speakers::find(&models, wav, &busy, stop, on_progress)
        });
    let h = app.clone();
    let llm_loading: meetings::plugins::Loading = Arc::new(move || {
        let st = h.state::<AppState>();
        st.router.get().is_some_and(|r| r.local_llm_loading())
    });
    let plugins = meetings::plugins::AppPlugins::new(
        prefs.clone(),
        runner,
        (dictating.clone(), MEETING_MAX_YIELD),
        (llm_loading, SUMMARY_LLM_WAIT),
    );
    let p = prefs.clone();
    let h = app.clone();
    let engine: meetings::EngineFactory = Arc::new(move || {
        let prefs = p.read().unwrap().clone();
        // D47: the meeting route order, not dictation's.
        let plan = router_adapter::meeting_plan(&prefs.developer, BuildCaps::current())?;
        let local = plan.local.then(|| router_adapter::MeetingLocal {
            spec: ModelSpec::from_prefs(&prefs, appdata.as_deref()).background(),
            lang: LanguageSpec::from_prefs(&prefs, appdata.as_deref()),
            warm: plan.warm,
        });
        let e = router_adapter::MeetingEngine::new(
            plan.cfg,
            local,
            router_adapter::remote_factory(),
            Some(&*creds),
            // One monthly budget with dictation: checked per chunk against,
            // and the spend saved to, the same total.
            h.state::<AppState>().router.get().cloned().map(|m| {
                let h = h.clone();
                let usage = m.router().cloud_usage_handle();
                let save: Box<dyn Fn() + Send + Sync> =
                    Box::new(move || persist_usage(&h.state::<AppState>(), &m));
                (usage, save)
            }),
        );
        Ok(Arc::new(meetings::YieldToDictation::new(
            e,
            dictating.clone(),
            MEETING_MAX_YIELD,
        ))
            as Arc<
                dyn murmur_router::meeting::ChunkTranscriber + Send + Sync,
            >)
    });
    let p = prefs.clone();
    let lang = prefs.clone();
    let mono_start = Instant::now();
    let m = Arc::new(Meetings::new(meetings::Options {
        dir: meetings::store::default_dir(st.appdata.as_deref()),
        sources: Arc::new(WinSources {
            prefs: prefs.clone(),
        }),
        engine,
        session: Arc::new(move || meetings::session_config(&p.read().unwrap())),
        language: Arc::new(move || meetings::default_language(&lang.read().unwrap())),
        wall: Arc::new(murmur_core::clock::now_unix_ms),
        mono: Arc::new(move || mono_start.elapsed().as_millis() as u64),
        params: Default::default(),
        keep_audio: meetings::store::KEEP_AUDIO,
        find_speakers: Some(find_speakers),
        summaries: Some(meetings::Summaries {
            engine: summary_engine(app),
            prompt: Arc::new(move || prefs.read().unwrap().summary_prompt()),
            options: murmur_core::summary::Options {
                yield_to: Some(summary_busy),
                max_yield: MEETING_MAX_YIELD,
                ..Default::default()
            },
        }),
        plugins: Some(Arc::new(plugins)),
    }));
    let h = app.clone();
    m.on_change(move |v| show_meeting_view(&h, v));
    m.recover();
    m
}

/// How long a summary job (and a plugin's AI step after it, D217) waits for
/// this PC's AI model to finish loading (right after the app starts) before
/// running without it.
pub(super) const SUMMARY_LLM_WAIT: Duration = Duration::from_secs(120);

/// D53: a meeting summary runs on the dictation's AI cleanup order (this
/// PC's LLM shared with dictation, which pre-empts it; the server; the
/// cloud under its consent), read when the job starts.
pub(super) fn summary_engine(app: &AppHandle) -> meetings::SummaryEngine {
    let h = app.clone();
    Arc::new(move || {
        h.state::<AppState>()
            .router
            .get()
            .and_then(|r| r.summary_cleaner(SUMMARY_LLM_WAIT))
    })
}

/// The recording indicator: tray line + tooltip, the pill's chip, and the
/// Meetings page.
pub(super) fn show_meeting_view(app: &AppHandle, v: &meetings::View) {
    let st = app.state::<AppState>();
    let recording = v.recording.is_some();
    if let Some(item) = st.meeting_item.get() {
        let _ = item.set_text(if recording {
            "■ Stop meeting recording"
        } else {
            "Start meeting recording"
        });
    }
    if let Some(t) = app.tray_by_id("main") {
        let _ = t.set_tooltip(Some(if recording {
            "Murmur — recording a meeting".to_string()
        } else {
            st.prefs.read().unwrap().tray_tip()
        }));
    }
    // The pill carries the chip, so it shows while recording even when
    // the resting pill is hidden. Decided on the UI thread from the state
    // at that moment, like the controller's shows: deciding here and
    // hiding later could hide a bar a dictation had just shown.
    let _ = app.emit_to(OVERLAY, "meeting:recording", v.recording.as_ref());
    sync_overlay(app, false);
    let _ = app.emit_to(SETTINGS, "meetings:changed", v);
}

pub(super) fn toggle_meeting(app: &AppHandle, front: Option<String>) {
    let st = app.state::<AppState>();
    let Some(m) = st.meetings.get() else { return };
    if let Err(e) = m.toggle(front) {
        eprintln!("[meetings] {e}");
        show_settings(app);
        let _ = app.emit_to(SETTINGS, "settings:tab", "meetings");
    }
}

/// [`meetings::detect::AutoDetect`]'s side in the shell: the Notetaker
/// records, the prompt is a small window above the taskbar.
pub(super) struct DetectHost {
    app: AppHandle,
    meetings: Arc<Meetings>,
}

impl meetings::detect::Host for DetectHost {
    fn recording(&self) -> Option<String> {
        self.meetings.view().recording.map(|r| r.id)
    }

    fn start(&self, app: meetings::detect::App) -> Result<String, String> {
        self.meetings.start(Some(app.label().to_string()))
    }

    fn stop(&self, id: &str) -> Result<(), String> {
        if self.recording().as_deref() != Some(id) {
            return Err("that recording already stopped".into());
        }
        self.meetings.stop().map(|_| ())
    }

    fn prompt(&self, app: Option<meetings::detect::App>) {
        show_meeting_prompt(&self.app, app);
    }

    fn log(&self, what: &str) {
        eprintln!("[meeting-detect] {what}");
        debug_log::event("meeting-detect", what);
    }
}

/// Watch for Zoom / Webex / Jabber calls while the setting is on.
pub(super) fn setup_meeting_detection(app: &AppHandle, m: Arc<Meetings>) {
    let st = app.state::<AppState>();
    let host = Arc::new(DetectHost {
        app: app.clone(),
        meetings: m,
    });
    let auto = Arc::new(meetings::detect::AutoDetect::new(
        host,
        meetings::detect::Tuning::default(),
    ));
    let _ = st.meeting_detect.set(auto.clone());
    let prefs = st.prefs.clone();
    meetings::detect::spawn_watcher(
        auto,
        Box::new(meetings::detect::win::WinProbe),
        Arc::new(move || prefs.read().unwrap().meeting_detection),
    );
}

/// The prompt's buttons (and its timeout = `false`). Recording starts off
/// the main thread (opening the devices takes time).
#[tauri::command]
pub(super) fn meeting_prompt_answer(state: tauri::State<'_, AppState>, record: bool) {
    if let Some(d) = state.meeting_detect.get() {
        let d = d.clone();
        let _ = std::thread::Builder::new()
            .name("murmur-meeting-answer".into())
            .spawn(move || d.answer(record));
    }
}

pub(super) fn meetings_of(state: &AppState) -> Result<&Arc<Meetings>, String> {
    if !meetings::NOTETAKER_ENABLED {
        return Err(meetings::NOTETAKER_OFF_MSG.to_string());
    }
    state
        .meetings
        .get()
        .ok_or_else(|| "meetings are not ready yet".to_string())
}

#[tauri::command]
pub(super) fn meeting_state(state: tauri::State<'_, AppState>) -> Result<meetings::View, String> {
    Ok(meetings_of(&state)?.view())
}

/// Start / stop from the Meetings page (no app in front to name).
#[tauri::command]
pub(super) async fn meeting_toggle(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    let m = meetings_of(&state)?.clone();
    tauri::async_runtime::spawn_blocking(move || m.toggle(None))
        .await
        .map_err(|e| e.to_string())?
}

/// The Meetings list, or the meetings that contain `query`. Off the main
/// thread: it reads every meeting file.
#[tauri::command]
pub(super) async fn meeting_list(
    state: tauri::State<'_, AppState>,
    query: String,
) -> Result<Vec<meetings::store::MeetingMeta>, String> {
    let m = meetings_of(&state)?.clone();
    tauri::async_runtime::spawn_blocking(move || m.list(&query))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(super) fn meeting_get(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<MeetingPage, String> {
    let all = meetings_of(&state)?;
    let mut meeting = all
        .get(&id)
        .ok_or_else(|| "this meeting no longer exists".to_string())?;
    // What the page shows: the user's title or the default one.
    meeting.title = Some(meetings::store::title_of(&meeting)).filter(|t| !t.is_empty());
    Ok(MeetingPage {
        has_audio: all.store().has_audio(&id),
        meeting,
    })
}

/// A meeting as its page shows it.
#[derive(serde::Serialize)]
pub(super) struct MeetingPage {
    #[serde(flatten)]
    meeting: meetings::store::Meeting,
    /// Its recording is still there, so it can be transcribed again.
    has_audio: bool,
}

/// W25: the title typed on the meeting's page ("" = the default again).
#[tauri::command]
pub(super) async fn meeting_rename(
    state: tauri::State<'_, AppState>,
    id: String,
    title: String,
) -> Result<(), String> {
    let m = meetings_of(&state)?.clone();
    blocking(move || m.rename(&id, &title)).await
}

/// D226: the name typed on speaker `voice`'s label ("" = its number again).
#[tauri::command]
pub(super) async fn meeting_name_speaker(
    state: tauri::State<'_, AppState>,
    id: String,
    voice: u8,
    name: String,
) -> Result<(), String> {
    let m = meetings_of(&state)?.clone();
    blocking(move || m.name_speaker(&id, voice, &name)).await
}

/// D221: the text of the meeting's Context box ("" = none).
#[tauri::command]
pub(super) async fn meeting_set_context(
    state: tauri::State<'_, AppState>,
    id: String,
    context: String,
) -> Result<(), String> {
    let m = meetings_of(&state)?.clone();
    blocking(move || m.set_context(&id, &context)).await
}

/// The transcript as "[m:ss] Me: …" lines, on the clipboard.
#[tauri::command]
pub(super) fn meeting_copy(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    paste::win::copy_text(&meetings_of(&state)?.text(&id)?)
}

#[tauri::command]
pub(super) async fn meeting_delete(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    let m = meetings_of(&state)?.clone();
    blocking(move || m.delete(&id)).await
}

#[tauri::command]
pub(super) async fn meeting_retry(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let m = meetings_of(&state)?.clone();
    blocking(move || m.retry(&id)).await
}

/// D215: transcribe the meeting again in `language` (`auto`, `mixed`, a code).
#[tauri::command]
pub(super) async fn meeting_set_language(
    state: tauri::State<'_, AppState>,
    id: String,
    language: String,
) -> Result<(), String> {
    let m = meetings_of(&state)?.clone();
    blocking(move || m.set_language(&id, &language)).await
}

/// D216: what the "Summary prompt" setting starts from and Reset brings back.
#[tauri::command]
pub(super) fn summary_prompt_default() -> String {
    crate::prefs::default_summary_prompt()
}

/// D229: ask about the meeting; the saved question with its answer, or `null`
/// when it was cancelled. Takes as long as the engine does.
#[tauri::command]
pub(super) async fn meeting_ask(
    state: tauri::State<'_, AppState>,
    id: String,
    question: String,
) -> Result<Option<meetings::store::Question>, String> {
    let m = meetings_of(&state)?.clone();
    tauri::async_runtime::spawn_blocking(move || m.ask(&id, &question))
        .await
        .map_err(|e| e.to_string())?
}

/// D229: stop the question being answered.
#[tauri::command]
pub(super) fn meeting_ask_cancel(state: tauri::State<'_, AppState>) -> Result<(), String> {
    meetings_of(&state)?.cancel_question();
    Ok(())
}

/// D229: delete the question answered at `at_ms`.
#[tauri::command]
pub(super) async fn meeting_question_delete(
    state: tauri::State<'_, AppState>,
    id: String,
    at_ms: u64,
) -> Result<(), String> {
    let m = meetings_of(&state)?.clone();
    blocking(move || m.delete_question(&id, at_ms)).await
}

/// D53 Regenerate: make the meeting's summary again.
#[tauri::command]
pub(super) async fn meeting_summarise(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let m = meetings_of(&state)?.clone();
    blocking(move || m.summarise(&id)).await
}
