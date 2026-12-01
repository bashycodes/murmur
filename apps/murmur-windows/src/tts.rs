//! Read aloud (Command Mode): the system voice speaks the selection.
//! Windows: WinRT `SpeechSynthesizer` → `MediaPlayer`, on this PC, nothing
//! downloaded. The whole selection becomes one stream (no length cap, so a
//! long one is read fully); Pause / Resume hold that player where it is. The controller reaches it through `Platform::speak` /
//! `Platform::stop_speech` (tests fake those), so only the voice choice
//! here is pure.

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
pub use win::Tts;

#[cfg(windows)]
mod win {
    use crate::controller::SpeechDone;
    use std::sync::{Arc, Mutex};
    use windows::core::HSTRING;
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::SpeechSynthesis::SpeechSynthesizer;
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

    impl Tts {
        /// Speak `text` (synthesised on a worker thread); returns at once.
        pub fn speak(&self, text: &str, lang: &str, done: SpeechDone) {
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
            let (slot, text, lang) = (self.slot.clone(), text.to_string(), lang.to_string());
            let f = finish.clone();
            let spawned = std::thread::Builder::new()
                .name("murmur-tts".into())
                .spawn(move || {
                    // No CoUninitialize: the player outlives this thread
                    // and needs the multithreaded apartment kept alive.
                    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    if let Err(e) = play(&slot, generation, &text, &lang, f.clone()) {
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

    /// Use the installed voice for `lang`. An error here keeps the
    /// default voice rather than failing the read.
    fn choose_voice(synth: &SpeechSynthesizer, lang: &str) -> windows::core::Result<()> {
        let voices = SpeechSynthesizer::AllVoices()?;
        let langs: Vec<String> = (0..voices.Size()?)
            .map(|i| {
                voices
                    .GetAt(i)
                    .and_then(|v| v.Language())
                    .map(|l| l.to_string())
                    .unwrap_or_default()
            })
            .collect();
        if let Some(i) = super::pick_voice(&langs, lang) {
            synth.SetVoice(&voices.GetAt(i as u32)?)?;
        }
        Ok(())
    }

    fn play(
        slot: &Arc<Mutex<Slot>>,
        generation: u64,
        text: &str,
        lang: &str,
        finish: Finish,
    ) -> windows::core::Result<()> {
        let synth = SpeechSynthesizer::new()?;
        let _ = choose_voice(&synth, lang);
        let stream = synth
            .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
            .get()?;
        let source = MediaSource::CreateFromStream(&stream, &stream.ContentType()?)?;
        let player = MediaPlayer::new()?;
        player.SetSource(&source)?;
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
    use super::pick_voice;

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
