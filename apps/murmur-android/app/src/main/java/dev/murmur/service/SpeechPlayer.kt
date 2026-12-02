package dev.murmur.service

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import java.text.BreakIterator
import java.util.Locale

/**
 * Read aloud on the system TextToSpeech, only with a voice installed on the phone: a voice that
 * needs the network would send the text off the device. One text at a time; [speak] replaces
 * what is playing. The text is queued as sentence chunks under the engine's maximum, so a long
 * selection is read fully and [pause] / resume go on from the sentence that was playing. Main thread.
 */
class SpeechPlayer(private val context: Context) : ReadAloud.Voice {
    private val main = Handler(Looper.getMainLooper())
    private var tts: TextToSpeech? = null
    private var done: ((String?) -> Unit)? = null
    private var parts: List<String> = emptyList()
    /** The chunk playing, where a resume starts again. */
    private var at = 0
    private var ready = false
    private var paused = false

    /**
     * Speak [text] in [lang] (BCP-47, "" = the engine's default language) at Reading speed [speed], with the
     * installed voice named [voiceName] ("" = by [lang], [choose]); [notice] and [done] as `Host.speak`.
     */
    override fun speak(text: String, lang: String, speed: Float, voiceName: String, notice: (String) -> Unit, done: (String?) -> Unit) {
        stop()
        this.done = done
        parts = chunks(text, TextToSpeech.getMaxSpeechInputLength())
        at = 0
        var up = false
        lateinit var engine: TextToSpeech
        // shortcut: rebinds TTS each read, reuse one engine if start lag is noticeable.
        engine = TextToSpeech(context.applicationContext) { status ->
            up = true
            if (tts !== engine) return@TextToSpeech
            if (status != TextToSpeech.SUCCESS) return@TextToSpeech finish(engine, UNAVAILABLE)
            val (voice, missing) = choose(voiceName, lang, engine.voices.orEmpty().toList(), engine.defaultVoice, Voice::getName, Voice::getLocale, ::offline)
            if (voice == null) return@TextToSpeech finish(engine, noVoice(lang))
            if (missing) notice(noVoice(lang))
            engine.voice = voice
            engine.setSpeechRate(rate(speed))
            engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
                override fun onStart(utteranceId: String?) {
                    val i = utteranceId?.removePrefix(UTTERANCE)?.toIntOrNull() ?: return
                    main.post { if (tts === engine) at = i }
                }
                override fun onDone(utteranceId: String?) {
                    if (utteranceId == UTTERANCE + parts.lastIndex) main.post { finish(engine, null) }
                }
                @Deprecated("Deprecated in Java")
                override fun onError(utteranceId: String?) { main.post { finish(engine, FAILED) } }
                override fun onError(utteranceId: String?, errorCode: Int) { main.post { finish(engine, FAILED) } }
            })
            ready = true
            if (!paused) queue(engine)
        }
        tts = engine
        // An engine that never binds would leave the card up: give up after INIT_TIMEOUT_MS.
        main.postDelayed({ if (!up) finish(engine, UNAVAILABLE) }, INIT_TIMEOUT_MS)
    }

    /** Pause ([hold]) or go on from the start of the chunk that was playing; TextToSpeech has no pause of its own. */
    override fun pause(hold: Boolean) {
        val t = tts ?: return
        paused = hold
        if (!ready) return
        if (hold) runCatching { t.stop() } else queue(t)
    }

    /** Queue the chunks from [at] on, each its own utterance ("id + index"). */
    private fun queue(t: TextToSpeech) {
        if (parts.isEmpty()) return finish(t, null)
        for (i in at until parts.size) {
            val mode = if (i == at) TextToSpeech.QUEUE_FLUSH else TextToSpeech.QUEUE_ADD
            if (t.speak(parts[i], mode, null, UTTERANCE + i) != TextToSpeech.SUCCESS) return finish(t, FAILED)
        }
    }

    /** Silence it now; its `done` is never called. */
    override fun stop() {
        val t = tts ?: return
        tts = null
        done = null
        ready = false
        paused = false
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

        /**
         * [text] as sentences of at most [max] chars (blank ones dropped); a longer sentence is cut at
         * its last whitespace under [max], else hard (never inside a surrogate pair, so at [max] 1 a
         * chunk may be one code point of 2 chars).
         */
        fun chunks(text: String, maxChars: Int): List<String> {
            val max = maxChars.coerceAtLeast(1)
            val out = mutableListOf<String>()
            val it = BreakIterator.getSentenceInstance(Locale.ROOT).apply { setText(text) }
            var start = it.first()
            var end = it.next()
            while (end != BreakIterator.DONE) {
                var s = text.substring(start, end).trim()
                while (s.length > max) {
                    var cut = (max downTo 1).firstOrNull { Character.isWhitespace(s[it]) } ?: max
                    // Keep a surrogate pair whole; at max 1 that chunk is one code point (2 chars) so the loop moves on.
                    if (Character.isHighSurrogate(s[cut - 1])) cut = if (cut > 1) cut - 1 else cut + 1
                    out += s.substring(0, cut).trim()
                    s = s.substring(cut).trim()
                }
                if (s.isNotEmpty()) out += s
                start = end
                end = it.next()
            }
            return out
        }

        /** The bar's pill when no voice reads [lang] ("No Hebrew voice installed"). */
        fun noVoice(lang: String): String {
            val name = Locale.forLanguageTag(lang).getDisplayLanguage(Locale.ENGLISH)
            return if (name.isEmpty()) "No voice installed for this language" else "No $name voice installed"
        }

        /** Installed on the phone: a voice that needs the network would send the text off the device. */
        fun offline(v: Voice): Boolean =
            !v.isNetworkConnectionRequired && TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in v.features.orEmpty()

        /**
         * `setSpeechRate` for Reading speed [speed]: the same multiple (the engine reads `rate` times as fast,
         * so a sentence takes 1/`rate` as long), held to 0.5-2.0; not a number = 1.
         */
        fun rate(speed: Float): Float = if (speed.isFinite()) speed.coerceIn(MIN_SPEED, MAX_SPEED) else 1f
        const val MIN_SPEED = 0.5f
        const val MAX_SPEED = 2f

        /**
         * The voice to read [lang] with: the [offline] voice named [chosen] ("" = automatic), else [pick] for
         * [lang], else (second = true: none speaks [lang], the pill says so) the default language's; null = none.
         */
        fun <V> choose(
            chosen: String, lang: String, voices: List<V>, default: V?,
            name: (V) -> String, locale: (V) -> Locale, offline: (V) -> Boolean,
        ): Pair<V?, Boolean> {
            voices.firstOrNull { chosen.isNotEmpty() && name(it) == chosen && offline(it) }?.let { return it to false }
            pick(lang, voices, default, locale, offline)?.let { return it to false }
            return if (lang.isBlank()) null to false else pick("", voices, default, locale, offline) to true
        }

        /** The installed voices' names and languages, sorted, on the main thread ([onReady]; empty = none or no engine). */
        fun installedVoices(context: Context, onReady: (List<Pair<String, Locale>>) -> Unit) {
            val main = Handler(Looper.getMainLooper())
            lateinit var engine: TextToSpeech
            engine = TextToSpeech(context.applicationContext) { status ->
                val list = if (status == TextToSpeech.SUCCESS) {
                    runCatching { engine.voices.orEmpty().filter(::offline).map { it.name to it.locale }.sortedBy { it.first } }.getOrDefault(emptyList())
                } else emptyList()
                runCatching { engine.shutdown() }
                main.post { onReady(list) }
            }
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
