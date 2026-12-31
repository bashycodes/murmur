package dev.murmur.data

import dev.murmur.MurmurApp
import dev.murmur.core.AsrEngine
import dev.murmur.server.ServerCatalog
import dev.murmur.server.Slot
import java.io.File

/** Which languages the speech models on this phone write: Parakeet and ".en" models only English, a Hebrew model only Hebrew. */
object PhoneLanguages {
    /** A speech model on this phone, and the [slot] it is used in. */
    internal class Model(val slot: Slot, val file: File, val name: String) {
        val hebrew get() = slot == Slot.HEBREW_ZIPFORMER || slot == Slot.HEBREW_PARAKEET
        val multilingual get() = slot == Slot.STT_WHISPER && LanguageDefault.isMultilingual(LoadedAsr(AsrEngine.WHISPER, file.name))

        fun runs(l: String?) = when {
            hebrew -> HebrewModels.isHebrew(l)
            multilingual -> l in LanguageDefault.WHISPER_LANGUAGES
            else -> l == "en"
        }
    }

    private fun model(slot: Slot, f: File) =
        Model(slot, f, ServerCatalog.ALL.firstOrNull { it.dest == f.name }?.title ?: SettingsSummary.shortModel(f.name) ?: f.name)

    /** The model for every language without its own, as [EnginePlan.plan] picks it: Parakeet while it is chosen and here, else Whisper. */
    internal fun current(app: MurmurApp): Model? {
        val parakeet = app.settings.parakeetPath?.let(::File)?.takeIf { app.settings.load().asrEngine == AsrEngine.PARAKEET && ParakeetFiles.isModelDir(it) }
        if (parakeet != null) return model(Slot.STT_PARAKEET, parakeet)
        return app.settings.modelPath?.let(::File)?.takeIf { it.isFile }?.let { model(Slot.STT_WHISPER, it) }
    }

    /** The phone can transcribe [code] with the models it uses now. */
    fun runs(app: MurmurApp, code: String): Boolean {
        val l = LanguageDefault.normalize(code)
        return app.settings.load().mockEngine || HebrewModels.isHebrew(l) && app.engine.hebrewModel() != null || current(app)?.runs(l) == true
    }

    /** The language the user chose, when speech in it runs on this phone and no model used now can: never for a language only guessed. */
    fun missing(app: MurmurApp): String? {
        val l = app.settings.load().language
        if (l == Settings.LANGUAGE_AUTO || l == Settings.LANGUAGE_KEYBOARD || l == Settings.LANGUAGE_UNSET) return null
        val fn = if (HebrewModels.isHebrew(l)) Functions.Fn.HEBREW_SPEECH else Functions.Fn.SPEECH
        return l.takeIf { Functions.engine(app.dev.load(), fn) == Functions.Engine.DEVICE && !runs(app, l) }
    }

    /** The name of a model that is on this phone and would run [code], but is not in use. */
    fun installedFor(app: MurmurApp, code: String): String? = unused(app, code)?.name

    /** [installedFor]'s model. For Hebrew only a Hebrew one: it replaces nothing, a Whisper model would replace Parakeet. */
    internal fun unused(app: MurmurApp, code: String): Model? {
        val l = LanguageDefault.normalize(code)
        val dirs = app.engine.modelDirs()
        fun files(d: File) = d.listFiles()?.filter { !it.name.endsWith(".part") }?.sortedBy { it.name }.orEmpty()
        val all = if (HebrewModels.isHebrew(l)) files(dirs.hebrew).mapNotNull { f ->
            HebrewModels.installed(f)?.let { Model(if (it.engine == AsrEngine.PARAKEET) Slot.HEBREW_PARAKEET else Slot.HEBREW_ZIPFORMER, f, it.label) }
        } else files(dirs.parakeet).filter(ParakeetFiles::isModelDir).map { model(Slot.STT_PARAKEET, it) } +
            // The Whisper model used last, then the largest.
            files(dirs.models).filter { it.isFile }.sortedWith(compareBy({ it.path != app.settings.modelPath }, { -it.length() })).map { model(Slot.STT_WHISPER, it) }
        val used = setOfNotNull(current(app)?.file?.path, app.engine.hebrewModel()?.first)
        return all.firstOrNull { it.runs(l) && it.file.path !in used }
    }
}
