//! Read aloud (Command Mode): the system voice speaks the selection.
//! Windows: WinRT `SpeechSynthesizer` → `MediaPlayer`, on this PC, nothing
//! downloaded. The whole selection becomes one stream (no length cap, so a
//! long one is read fully); Pause / Resume hold that player where it is. The controller reaches it through `Platform::speak` /
//! `Platform::stop_speech` (tests fake those), so only the voice choice
//! and the speaking rate here are pure. With the own AI server's speech
//! model set, the controller fetches its MP3 and `play_audio` plays it
//! through the same player (the system voice reads when that fails).
//! D137: without that setting, a murmur-server whose hello lists `tts`
//! reads instead (its WAV, the same way), unless a voice of this PC is
//! chosen; [`source`] decides.

use serde::Serialize;

/// An installed voice (Settings → Read aloud lists them; `id` is saved).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VoiceInfo {
    pub id: String,
    pub name: String,
    pub lang: String,
}

/// `read_aloud_voice` prefix of a murmur-server voice (D137):
/// `server:F1`.
pub const SERVER_VOICE: &str = "server:";

/// Where Read aloud's audio comes from (D137).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// This PC's voice.
    System,
    /// The own AI server's speech model (its setting is filled in).
    OwnAiServer,
    /// murmur-server's voice of that name.
    Server(String),
}

/// The source for the Voice setting `chosen` (`""` = automatic, a
/// [`SERVER_VOICE`] id, or a voice of this PC), the own AI server's speech
/// `own_model` (`""` = unset) and the voices murmur-server offers now
/// (`Router::server_tts_voices`; empty = none). Automatic and a server
/// voice read on the server while it offers voices (a voice it no longer
/// has = its default), else on this PC; a PC voice always reads here.
pub fn source(chosen: &str, own_model: &str, server: &[String]) -> Source {
    if !own_model.trim().is_empty() {
        return Source::OwnAiServer;
    }
    let Some(default) = server.first() else {
        return Source::System;
    };
    match chosen.strip_prefix(SERVER_VOICE) {
        Some(v) => Source::Server(server.iter().find(|s| *s == v).unwrap_or(default).clone()),
        None if chosen.is_empty() => Source::Server(default.clone()),
        None => Source::System,
    }
}

/// Settings → Read aloud: murmur-server's voices, listed before this PC's.
pub fn server_voice_infos(server: &[String]) -> Vec<VoiceInfo> {
    server
        .iter()
        .map(|v| VoiceInfo {
            id: format!("{SERVER_VOICE}{v}"),
            name: format!("{v} (your server)"),
            lang: String::new(),
        })
        .collect()
}

/// The MIME type of server audio: WAV from murmur-server, else MP3.
pub fn audio_type(audio: &[u8]) -> &'static str {
    if audio.starts_with(b"RIFF") {
        "audio/wav"
    } else {
        "audio/mpeg"
    }
}

/// The Reading speed setting's range (1.0 = normal).
pub const SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;

/// `SpeechSynthesizer.Options.SpeakingRate` for Reading speed `speed`:
/// the same multiple (Windows reads `rate` times as fast, so a sentence
/// takes 1/`rate` as long), held to [`SPEED_RANGE`]; not a number = 1.0.
pub fn speaking_rate(speed: f32) -> f64 {
    if speed.is_finite() {
        speed.clamp(*SPEED_RANGE.start(), *SPEED_RANGE.end()) as f64
    } else {
        1.0
    }
}

/// The voice to read `lang` with: the `chosen` voice (an id; "" =
/// automatic) when it is installed, else the one for `lang`
/// ([`pick_voice`]). No voice for `lang` = `None` (the default voice)
/// and the pill's notice ("No Hebrew voice installed").
pub fn choose_voice(
    voices: &[VoiceInfo],
    chosen: &str,
    lang: &str,
) -> (Option<usize>, Option<String>) {
    if let Some(i) = voices
        .iter()
        .position(|v| !chosen.is_empty() && v.id == chosen)
    {
        return (Some(i), None);
    }
    let langs: Vec<String> = voices.iter().map(|v| v.lang.clone()).collect();
    match pick_voice(&langs, lang) {
        Some(i) => (Some(i), None),
        None if lang.trim().is_empty() => (None, None),
        None => (
            None,
            Some(format!(
                "No {} voice installed",
                murmur_core::config::language_name(lang)
            )),
        ),
    }
}

/// The voice for BCP-47 `lang` among the installed voices' languages: the
/// exact tag, else the same base language (`he` finds `he-IL`). `None` =
/// the default voice (`lang` empty or no such voice).
pub fn pick_voice(voices: &[String], lang: &str) -> Option<usize> {
    let norm = |t: &str| t.trim().replace('_', "-").to_ascii_lowercase();
    let lang = norm(lang);
    if lang.is_empty() {
        return None;
    }
    let base = |t: &str| t.split('-').next().unwrap_or_default().to_string();
    let voices: Vec<String> = voices.iter().map(|v| norm(v)).collect();
    voices
        .iter()
        .position(|v| *v == lang)
        .or_else(|| voices.iter().position(|v| base(v) == base(&lang)))
}

#[cfg(windows)]
pub use win::{voices, Tts};

#[cfg(windows)]
mod win {
    use crate::controller::SpeechDone;
    use std::sync::{Arc, Mutex};
    use windows::core::HSTRING;
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// `done`, callable from either player event, runs once.
    type Finish = Arc<dyn Fn(Result<(), String>) + Send + Sync>;

    /// One voice at a time: a new `speak` or a `stop` silences the last.
    #[derive(Default)]
    pub struct Tts {
        slot: Arc<Mutex<Slot>>,
    }

    #[derive(Default)]
    struct Slot {
        /// Bumped by every speak / stop: a synthesis that finishes after
        /// it was stopped never plays.
        generation: u64,
        player: Option<MediaPlayer>,
        /// Paused: a voice still being synthesised waits for Resume.
        paused: bool,
    }

    impl Slot {
        fn silence(&mut self) {
            self.generation += 1;
            self.paused = false;
            if let Some(p) = self.player.take() {
                let _ = p.Pause();
                let _ = p.Close();
            }
        }

        /// The voice of `generation` ended: let its player go.
        fn ended(&mut self, generation: u64) {
            if self.generation == generation {
                if let Some(p) = self.player.take() {
                    let _ = p.Close();
                }
            }
        }
    }

    /// A readable reason, also when Windows gives no message.
    fn why(e: &windows::core::Error) -> String {
        let m = e.message();
        if m.trim().is_empty() {
            format!("Couldn't read aloud (error {:#010x})", e.code().0)
        } else {
            format!("Couldn't read aloud: {}", m.trim())
        }
    }

    /// The installed voices (none when Windows can't list them).
    pub fn voices() -> Vec<super::VoiceInfo> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        installed()
            .map(|v| v.into_iter().map(|(info, _)| info).collect())
            .unwrap_or_default()
    }

    /// One listing of the installed voices: each with its WinRT object, so
    /// a choice made on the list is applied to that same voice.
    fn installed() -> windows::core::Result<Vec<(super::VoiceInfo, VoiceInformation)>> {
        let all = SpeechSynthesizer::AllVoices()?;
        (0..all.Size()?)
            .map(|i| {
                let v = all.GetAt(i)?;
                let info = super::VoiceInfo {
                    id: v.Id()?.to_string(),
                    name: v.DisplayName()?.to_string(),
                    lang: v.Language()?.to_string(),
                };
                Ok((info, v))
            })
            .collect()
    }

    impl Tts {
        /// Speak `text` (synthesised on a worker thread) with `voice` (an
        /// id, "" = by `lang`) at SpeakingRate `rate`; returns at once.
        pub fn speak(&self, text: &str, lang: &str, voice: &str, rate: f64, done: SpeechDone) {
            let (text, lang, voice) = (text.to_string(), lang.to_string(), voice.to_string());
            self.begin(done, move |slot, generation, f| {
                let synth = SpeechSynthesizer::new()?;
                let _ = choose_voice(&synth, &lang, &voice);
                // The seam the Reading speed test covers (`speaking_rate`).
                let _ = synth.Options().and_then(|o| o.SetSpeakingRate(rate));
                let stream = synth
                    .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
                    .get()?;
                let source = MediaSource::CreateFromStream(&stream, &stream.ContentType()?)?;
                play(slot, generation, &source, f)
            });
        }

        /// Play `audio` (MP3 from the own AI server, WAV from
        /// murmur-server) like [`Self::speak`].
        pub fn play_audio(&self, audio: Vec<u8>, done: SpeechDone) {
            self.begin(done, move |slot, generation, f| {
                let stream = InMemoryRandomAccessStream::new()?;
                let w = DataWriter::CreateDataWriter(&stream)?;
                w.WriteBytes(&audio)?;
                w.StoreAsync()?.get()?;
                w.DetachStream()?;
                stream.Seek(0)?;
                let source = MediaSource::CreateFromStream(
                    &stream,
                    &HSTRING::from(super::audio_type(&audio)),
                )?;
                play(slot, generation, &source, f)
            });
        }

        /// Silence the last voice and run `job` (which makes and starts the
        /// player) on a worker thread; returns at once.
        fn begin(
            &self,
            done: SpeechDone,
            job: impl FnOnce(&Arc<Mutex<Slot>>, u64, Finish) -> windows::core::Result<()>
                + Send
                + 'static,
        ) {
            let generation = {
                let mut s = self.slot.lock().unwrap();
                s.silence();
                s.generation
            };
            let once = Mutex::new(Some(done));
            let finish: Finish = Arc::new(move |r| {
                if let Some(f) = once.lock().unwrap().take() {
                    f(r)
                }
            });
            let slot = self.slot.clone();
            let f = finish.clone();
            let spawned = std::thread::Builder::new()
                .name("murmur-tts".into())
                .spawn(move || {
                    // No CoUninitialize: the player outlives this thread
                    // and needs the multithreaded apartment kept alive.
                    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    if let Err(e) = job(&slot, generation, f.clone()) {
                        f(Err(why(&e)));
                    }
                });
            if let Err(e) = spawned {
                finish(Err(format!("Couldn't read aloud: {e}")));
            }
        }

        /// Hold the voice where it is (`paused`) or go on from there.
        pub fn pause(&self, paused: bool) {
            let mut s = self.slot.lock().unwrap();
            s.paused = paused;
            if let Some(p) = &s.player {
                let _ = if paused { p.Pause() } else { p.Play() };
            }
        }

        /// Silence the voice now (the mic may open right after).
        pub fn stop(&self) {
            self.slot.lock().unwrap().silence();
        }
    }

    /// Use the chosen voice, else the installed one for `lang`
    /// ([`super::choose_voice`]). An error here keeps the default voice
    /// rather than failing the read.
    fn choose_voice(
        synth: &SpeechSynthesizer,
        lang: &str,
        voice: &str,
    ) -> windows::core::Result<()> {
        let mut all = installed()?;
        let infos: Vec<super::VoiceInfo> = all.iter().map(|(info, _)| info.clone()).collect();
        if let (Some(i), _) = super::choose_voice(&infos, voice, lang) {
            synth.SetVoice(&all.swap_remove(i).1)?;
        }
        Ok(())
    }

    /// Play `source` as the voice of `generation` (unless stopped since).
    fn play(
        slot: &Arc<Mutex<Slot>>,
        generation: u64,
        source: &MediaSource,
        finish: Finish,
    ) -> windows::core::Result<()> {
        let player = MediaPlayer::new()?;
        player.SetSource(source)?;
        let (f, s) = (finish.clone(), slot.clone());
        player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            s.lock().unwrap().ended(generation);
            f(Ok(()));
            Ok(())
        }))?;
        let s = slot.clone();
        player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            s.lock().unwrap().ended(generation);
            finish(Err("Couldn't read aloud".into()));
            Ok(())
        }))?;
        let mut s = slot.lock().unwrap();
        if s.generation != generation {
            // Stopped (Esc, a new dictation) while it was synthesised.
            let _ = player.Close();
            return Ok(());
        }
        if !s.paused {
            player.Play()?;
        }
        s.player = Some(player);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        audio_type, choose_voice, pick_voice, server_voice_infos, source, speaking_rate, Source,
        VoiceInfo,
    };

    fn offered(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_server_voice_reads_while_the_server_offers_one() {
        let srv = offered(&["F1", "M1"]);
        assert_eq!(
            source("", "", &srv),
            Source::Server("F1".into()),
            "automatic"
        );
        assert_eq!(source("server:M1", "", &srv), Source::Server("M1".into()));
        assert_eq!(
            source("server:gone", "", &srv),
            Source::Server("F1".into()),
            "a voice it no longer has = its default"
        );
        assert_eq!(
            source("voice-en-US", "", &srv),
            Source::System,
            "a PC voice stays here"
        );
    }

    #[test]
    fn without_a_server_voice_this_pc_reads() {
        assert_eq!(source("", "", &[]), Source::System);
        assert_eq!(source("server:F1", "", &[]), Source::System, "fallback");
    }

    #[test]
    fn the_own_ai_server_setting_wins() {
        assert_eq!(
            source("server:F1", "tts-1", &offered(&["F1"])),
            Source::OwnAiServer
        );
        assert_eq!(source("", " ", &[]), Source::System, "blank = unset");
    }

    #[test]
    fn server_voices_are_listed_with_their_ids_and_wav_plays_as_wav() {
        let v = server_voice_infos(&offered(&["F1"]));
        assert_eq!(
            (v[0].id.as_str(), v[0].name.as_str()),
            ("server:F1", "F1 (your server)")
        );
        assert_eq!(audio_type(b"RIFF\0\0\0\0WAVE"), "audio/wav");
        assert_eq!(audio_type(b"ID3"), "audio/mpeg");
    }

    fn installed(langs: &[&str]) -> Vec<VoiceInfo> {
        langs
            .iter()
            .map(|l| VoiceInfo {
                id: format!("voice-{l}"),
                name: format!("Voice {l}"),
                lang: l.to_string(),
            })
            .collect()
    }

    /// A fixed sentence's length at SpeakingRate `rate`: Windows reads
    /// `rate` times as fast as normal (1.0).
    fn sentence_ms(rate: f64) -> f64 {
        const NORMAL_MS: f64 = 3_200.0;
        NORMAL_MS / rate
    }

    #[test]
    fn speed_two_halves_a_sentence() {
        let normal = sentence_ms(speaking_rate(1.0));
        let fast = sentence_ms(speaking_rate(2.0));
        assert!(
            (fast / (normal / 2.0) - 1.0).abs() <= 0.15,
            "{fast} vs {normal}"
        );
        assert_eq!(speaking_rate(0.5), 0.5);
        assert_eq!(speaking_rate(9.0), 2.0, "held to the setting's range");
        assert_eq!(speaking_rate(0.1), 0.5);
        assert_eq!(speaking_rate(f32::NAN), 1.0);
    }

    #[test]
    fn a_chosen_voice_wins_else_the_language_picks() {
        let v = installed(&["en-US", "he-IL"]);
        assert_eq!(choose_voice(&v, "voice-en-US", "he"), (Some(0), None));
        assert_eq!(choose_voice(&v, "", "he"), (Some(1), None));
        assert_eq!(
            choose_voice(&v, "gone", "he"),
            (Some(1), None),
            "an uninstalled voice = automatic"
        );
        assert_eq!(choose_voice(&v, "", ""), (None, None));
    }

    #[test]
    fn no_voice_for_the_language_reads_with_the_default_and_says_so() {
        let v = installed(&["en-US"]);
        assert_eq!(
            choose_voice(&v, "", "he"),
            (None, Some("No Hebrew voice installed".into()))
        );
        assert_eq!(
            choose_voice(&v, "", "de-AT").1.as_deref(),
            Some("No German voice installed")
        );
    }

    fn voices() -> Vec<String> {
        ["en-US", "en-GB", "he-IL", "de-DE"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn an_exact_tag_wins_else_the_base_language() {
        assert_eq!(pick_voice(&voices(), "en-GB"), Some(1));
        assert_eq!(pick_voice(&voices(), "he"), Some(2));
        assert_eq!(pick_voice(&voices(), "DE_at"), Some(3));
        assert_eq!(pick_voice(&voices(), "en"), Some(0));
    }

    #[test]
    fn no_tag_or_no_such_voice_is_the_default_voice() {
        assert_eq!(pick_voice(&voices(), ""), None);
        assert_eq!(pick_voice(&voices(), " "), None);
        assert_eq!(pick_voice(&voices(), "fr"), None);
        assert_eq!(pick_voice(&[], "en"), None);
    }
}
