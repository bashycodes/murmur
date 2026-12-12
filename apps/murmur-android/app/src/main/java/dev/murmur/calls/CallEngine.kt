package dev.murmur.calls

import dev.murmur.MurmurApp
import dev.murmur.core.CleanupLevel
import dev.murmur.core.CoreException
import dev.murmur.core.MurmurCoreLoader
import dev.murmur.core.MeetingJob
import dev.murmur.core.NativeMurmurCore
import dev.murmur.core.NativeMeeting
import dev.murmur.core.SessionConfig
import dev.murmur.data.EnginePlan
import dev.murmur.data.HebrewModels
import dev.murmur.data.ParakeetFiles
import dev.murmur.data.Settings
import java.io.File

/**
 * D46: the engine a call transcription runs on. Its own on-device core, loaded for the job and
 * freed with it: never the dictation router (one session at a time, D44) and never the server
 * or a cloud provider (call audio stays on the phone, in every flavour). The model is the one a
 * dictation in the call's language would load (the Hebrew model for `he` when installed, else the
 * selected engine), without the LLM: chunks are transcribed raw, with the dictionary.
 * D197 Automatic: with the language-ID model both models load, and the core picks one for each
 * chunk, so a call may mix languages; without it the keyboard decides for the whole call, as for
 * dictation ([dev.murmur.data.LanguageDefault.resolve]).
 */
object CallEngine {
    /** The dictation settings of a call in [language] (`he`, `en` or `auto`). */
    fun settings(app: MurmurApp, language: String): Settings =
        app.settings.load().copy(language = language, llmEnabled = false, mockEngine = false)

    fun plan(app: MurmurApp, s: Settings): EnginePlan.Plan {
        val lid = app.engine.lidPath(s)
        val hebrew = app.engine.hebrewLanguageModel()
        val threads = (Runtime.getRuntime().availableProcessors() / 2).coerceIn(1, 4)
        return EnginePlan.plan(
            s, app.settings.modelPath, null, { File(it).isFile }, threads,
            parakeetPath = app.settings.parakeetPath, isModelDir = { ParakeetFiles.isModelDir(File(it)) },
            // D68: calls stay greedy (plan()'s default; the dictionary beam is measured on dictation only).
            language = app.resolveLanguage(s).language, hebrew = hebrew,
            // Chunks can't ask for the other model and run again, as a dictation does (D119).
            keepBoth = lid != null, lidPath = lid,
        )
    }

    /** The session every chunk runs with (`murmur_core::meeting::chunk_session` opens its limits). */
    fun session(s: Settings, dictionary: List<dev.murmur.core.DictEntry>, language: String): SessionConfig =
        s.toSessionConfig(dictionary, language = language).copy(
            cleanupLevel = CleanupLevel.NONE, rawMode = true, partialIntervalMs = null, segmentPauseMs = null, endpointSilenceMs = null,
        )

    /** Blocking (model load): the job's engine + meeting transcriber. @throws CoreException */
    fun open(app: MurmurApp, language: String, loader: MurmurCoreLoader = NativeMurmurCore): MeetingJob {
        runCatching { android.system.Os.setenv("TMPDIR", app.cacheDir.path, true) }
        val s = settings(app, language)
        val p = when (val plan = plan(app, s)) {
            is EnginePlan.Plan.Native -> plan
            is EnginePlan.Plan.Missing -> throw CoreException(plan.message, "model_not_found")
            EnginePlan.Plan.Mock -> throw CoreException("The mock engine can't transcribe recordings.")
        }
        val loaded = EnginePlan.load(p, loader)
        val core = loaded.core as? NativeMurmurCore ?: throw CoreException(loaded.error ?: "The speech model failed to load")
        return NativeMeeting.open(core, session(s, app.dictationDictionary(), app.resolveLanguage(s).language))
    }

    /** The page's default language: Automatic when dictation's is, else Hebrew when dictation is in Hebrew, else English. */
    fun defaultLanguage(app: MurmurApp): String {
        val s = app.settings.load()
        if (s.language == Settings.LANGUAGE_AUTO) return Settings.LANGUAGE_AUTO
        return if (HebrewModels.isHebrew(app.effectiveLanguage(s))) HebrewModels.LANGUAGE else "en"
    }
}
