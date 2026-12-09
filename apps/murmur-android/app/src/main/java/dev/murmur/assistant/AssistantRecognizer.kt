package dev.murmur.assistant

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.speech.RecognitionListener
import android.speech.RecognitionService
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer

/**
 * D172: the assistant declaration must name a speech recognizer, and the system makes it the phone's
 * default one while Murmur is the assistant. Murmur has no system-wide recognizer of its own, so each
 * request is passed on to another installed one ([pick]) and its answers relayed to the caller.
 * With none installed, the caller gets [SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE].
 * Nothing heard or recognized is read, kept or logged here (D21).
 */
class AssistantRecognizer : RecognitionService() {
    private var inner: SpeechRecognizer? = null

    override fun onStartListening(recognizerIntent: Intent?, listener: Callback?) = start(recognizerIntent, listener)
    override fun onStopListening(listener: Callback?) { inner?.stopListening() }
    override fun onCancel(listener: Callback?) { inner?.cancel() }

    override fun onDestroy() {
        inner?.destroy(); inner = null
        super.onDestroy()
    }

    internal fun start(intent: Intent?, cb: Callback?) {
        cb ?: return
        inner?.destroy(); inner = null
        val target = pick(installed(this), previous(this), packageName)
            ?: return run { runCatching { cb.error(SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE) } }
        inner = runCatching {
            SpeechRecognizer.createSpeechRecognizer(this, target).apply {
                setRecognitionListener(Relay(cb))
                startListening(intent ?: Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH))
            }
        }.getOrNull()
        if (inner == null) runCatching { cb.error(SpeechRecognizer.ERROR_CLIENT) }
    }

    /** The other recognizer's answers, to our caller; a caller gone away is ignored. */
    private class Relay(private val cb: Callback) : RecognitionListener {
        private fun send(f: Callback.() -> Unit) { runCatching { cb.f() } }
        override fun onReadyForSpeech(params: Bundle?) = send { readyForSpeech(params ?: Bundle()) }
        override fun onBeginningOfSpeech() = send { beginningOfSpeech() }
        override fun onRmsChanged(rmsdB: Float) = send { rmsChanged(rmsdB) }
        override fun onBufferReceived(buffer: ByteArray?) = send { bufferReceived(buffer ?: ByteArray(0)) }
        override fun onEndOfSpeech() = send { endOfSpeech() }
        override fun onError(error: Int) = send { error(error) }
        override fun onResults(results: Bundle?) = send { results(results ?: Bundle()) }
        override fun onPartialResults(partialResults: Bundle?) = send { partialResults(partialResults ?: Bundle()) }
        override fun onSegmentResults(segmentResults: Bundle) = send { segmentResults(segmentResults) }
        override fun onEndOfSegmentedSession() = send { endOfSegmentedSession() }
        override fun onEvent(eventType: Int, params: Bundle?) = Unit // no Callback counterpart
    }

    companion object {
        private const val SECURE_KEY = "voice_recognition_service"

        fun installed(c: Context): List<ComponentName> =
            c.packageManager.queryIntentServices(Intent(RecognitionService.SERVICE_INTERFACE), 0)
                .map { ComponentName(it.serviceInfo.packageName, it.serviceInfo.name) }

        /** The system's default recognizer, if readable (it is us while Murmur is the assistant). */
        fun previous(c: Context): ComponentName? =
            runCatching { Settings.Secure.getString(c.contentResolver, SECURE_KEY) }.getOrNull()?.let(ComponentName::unflattenFromString)

        /** Another app's recognizer: the system's default, else Google's, else Samsung's, else the first. */
        fun pick(candidates: List<ComponentName>, previous: ComponentName?, own: String): ComponentName? {
            val others = candidates.filter { it.packageName != own }
            return others.firstOrNull { it == previous }
                ?: others.firstOrNull { it.packageName.startsWith("com.google.") }
                ?: others.firstOrNull { it.packageName.startsWith("com.samsung.") }
                ?: others.firstOrNull()
        }
    }
}
