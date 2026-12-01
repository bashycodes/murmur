package dev.murmur.service

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import java.util.Locale

/**
 * Read aloud on the system TextToSpeech, only with a voice installed on the phone: a voice that
 * needs the network would send the text off the device. One text at a time; [speak] replaces
 * what is playing. Main thread.
 */
class SpeechPlayer(private val context: Context) {
    private val main = Handler(Looper.getMainLooper())
    private var tts: TextToSpeech? = null
    private var done: ((String?) -> Unit)? = null

    /** Speak [text] in [lang] (BCP-47, "" = the engine's default language); [done] as `Host.speak`. */
    fun speak(text: String, lang: String, done: (String?) -> Unit) {
        stop()
        this.done = done
        var up = false
        lateinit var engine: TextToSpeech
        // shortcut: rebinds TTS each read, reuse one engine if start lag is noticeable.
        engine = TextToSpeech(context.applicationContext) { status ->
            up = true
            if (tts !== engine) return@TextToSpeech
            if (status != TextToSpeech.SUCCESS) return@TextToSpeech finish(engine, UNAVAILABLE)
            val voice = pick(lang, engine.voices.orEmpty().toList(), engine.defaultVoice, Voice::getLocale) {
                !it.isNetworkConnectionRequired && TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in it.features.orEmpty()
            } ?: return@TextToSpeech finish(engine, noVoice(lang))
            engine.voice = voice
            engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
                override fun onStart(utteranceId: String?) = Unit
                override fun onDone(utteranceId: String?) { main.post { finish(engine, null) } }
                @Deprecated("Deprecated in Java")
                override fun onError(utteranceId: String?) { main.post { finish(engine, FAILED) } }
                override fun onError(utteranceId: String?, errorCode: Int) { main.post { finish(engine, FAILED) } }
            })
            if (engine.speak(text, TextToSpeech.QUEUE_FLUSH, null, UTTERANCE) != TextToSpeech.SUCCESS) finish(engine, FAILED)
        }
        tts = engine
        // An engine that never binds would leave the card up: give up after INIT_TIMEOUT_MS.
        main.postDelayed({ if (!up) finish(engine, UNAVAILABLE) }, INIT_TIMEOUT_MS)
    }

    /** Silence it now; its `done` is never called. */
    fun stop() {
        val t = tts ?: return
        tts = null
        done = null
        runCatching { t.stop(); t.shutdown() }
    }

    private fun finish(t: TextToSpeech, error: String?) {
        if (tts !== t) return
        val d = done
        stop()
        d?.invoke(error)
    }

    companion object {
        private const val UTTERANCE = "murmur-read-aloud"
        private const val INIT_TIMEOUT_MS = 5_000L
        const val UNAVAILABLE = "Read aloud: no text-to-speech engine on this phone"
        const val FAILED = "Read aloud stopped: the voice failed"

        fun noVoice(lang: String): String {
            val name = Locale.forLanguageTag(lang).getDisplayLanguage(Locale.ENGLISH).ifEmpty { "this language" }
            return "No offline $name voice installed"
        }

        /** Java's old codes for Hebrew, Indonesian and Yiddish: voices may report either. */
        private fun base(l: Locale): String = when (val c = l.language.lowercase()) {
            "iw" -> "he"
            "in" -> "id"
            "ji" -> "yi"
            else -> c
        }

        /**
         * The [offline] voice for [lang] ("" or not a language = [default]'s language, else the phone's): the default
         * voice when it speaks that language, then one with the exact tag, then any; null = none.
         */
        fun <V> pick(lang: String, voices: List<V>, default: V?, locale: (V) -> Locale, offline: (V) -> Boolean): V? {
            val asked = base(Locale.forLanguageTag(lang))
            val want = if (asked.isEmpty() || asked == "und") base(default?.let(locale) ?: Locale.getDefault()) else asked
            val same = voices.filter { offline(it) && base(locale(it)) == want }
            return same.firstOrNull { it == default }
                ?: same.firstOrNull { locale(it).toLanguageTag().equals(lang, ignoreCase = true) }
                ?: same.firstOrNull()
        }
    }
}
