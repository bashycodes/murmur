package dev.murmur.data

import java.util.Locale

/**
 * Model import screens (ui/ModelImportActivity) in the Settings look: status card (active model,
 * size, engine), Import as the primary action, recommended files with their download links, and the
 * imported list; without a Murmur server the app's own downloads take the links' place (D238). The
 * import itself stays in [ModelFiles].
 */
object ModelPages {
    enum class Screen { WHISPER, PARAKEET, LLM, HEBREW }

    /** [model]: the row in the machine-class table ([ModelFit], D117) that marks it Recommended and fits / doesn't fit. */
    data class Recommended(val file: String, val sizeMb: Int, val speed: String, val quality: String, val note: String, val url: String, val model: ModelFit.Model? = null)

    private const val WHISPER = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main"
    private const val SHERPA = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models"
    private const val FROM = "Models download from huggingface.co."
    /** Pinned revisions (docs/findings/2026-10-30-hebrew-model-pins.md). */
    const val ZIPFORMER_HE = "https://huggingface.co/ivrit-ai/zipformer2-66m-streaming-he/tree/ee769a2a13b887f91572eec349458bfb0fe79e7a/sherpa-onnx"
    const val PARAKEET_HE = "https://huggingface.co/krut42/voice-parakeet-he-int8/tree/39de3b473bed626c7796c156d71adc66161ebfe1"

    fun recommended(s: Screen): List<Recommended> = when (s) {
        Screen.WHISPER -> listOf(
            Recommended("ggml-base.en-q5_1.bin", 60, "Fast", "Good quality", "English only", "$WHISPER/ggml-base.en-q5_1.bin", ModelFit.Model.WHISPER_BASE),
            Recommended("ggml-base-q5_1.bin", 60, "Fast", "Good quality", "Many languages (follows the phone language)", "$WHISPER/ggml-base-q5_1.bin", ModelFit.Model.WHISPER_BASE),
            Recommended("ggml-tiny.en-q5_1.bin", 32, "Fastest", "Basic quality", "English only", "$WHISPER/ggml-tiny.en-q5_1.bin", ModelFit.Model.WHISPER_TINY),
            Recommended("ggml-small.en-q5_1.bin", 190, "About 3× slower", "Better quality", "English only", "$WHISPER/ggml-small.en-q5_1.bin", ModelFit.Model.WHISPER_SMALL),
        )
        Screen.PARAKEET -> listOf(
            Recommended(
                "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8", 661, "Fast", "Best quality",
                "English only; most accurate",
                "$SHERPA/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8.tar.bz2", ModelFit.Model.PARAKEET,
            ),
        )
        Screen.HEBREW -> listOf(
            Recommended(
                "zipformer-he (ivrit-ai/zipformer2-66m-streaming-he)", 72, "Fastest", "Best Hebrew quality",
                "Hebrew only; most accurate. CC-BY-4.0, ivrit.ai",
                ZIPFORMER_HE, ModelFit.Model.ZIPFORMER_HE,
            ),
            Recommended(
                "parakeet-v3-he (krut42/voice-parakeet-he-int8)", 673, "Fast", "Good Hebrew quality",
                "Hebrew only. CC-BY-4.0",
                PARAKEET_HE, ModelFit.Model.PARAKEET_HE,
            ),
        )
        Screen.LLM -> ModelFiles.LLM_RECOMMENDATIONS.mapIndexed { i, r ->
            Recommended(r.file, r.sizeMb, if (i == 0) "Fastest" else "About 3× slower", if (i == 0) "Good quality" else "Best quality", r.note, r.url, r.model)
        }
    }

    /** The screen's model the table recommends for [p] (null: none on this screen, e.g. whisper when Parakeet is the pick). */
    fun pick(s: Screen, p: ModelFit.Picks): ModelFit.Model? = when (s) {
        Screen.WHISPER -> p.speech.takeIf { it == ModelFit.Model.WHISPER_TINY || it == ModelFit.Model.WHISPER_BASE }
        Screen.PARAKEET -> p.speech.takeIf { it == ModelFit.Model.PARAKEET }
        Screen.HEBREW -> p.hebrew
        Screen.LLM -> p.cleanup
    }

    /** The language to choose a model for: [language] when it is a fixed code, else (Automatic, Keyboard / Phone language) the phone's, [phone]. */
    fun language(language: String, phone: String): String? {
        val fixed = language.takeUnless { it == Settings.LANGUAGE_AUTO || it == Settings.LANGUAGE_KEYBOARD || it.isBlank() }
        return LanguageDefault.normalize(fixed ?: phone)?.substringBefore('-')?.substringBefore('_')
    }

    /** Whether whisper base means the English-only file. */
    fun englishWhisper(language: String, phone: String): Boolean = language(language, phone) == "en"

    /** The Hebrew page's row for an imported model's kind. */
    fun hebrewModel(k: HebrewModels.Kind): ModelFit.Model = when (k) {
        HebrewModels.Kind.ZIPFORMER -> ModelFit.Model.ZIPFORMER_HE
        HebrewModels.Kind.PARAKEET -> ModelFit.Model.PARAKEET_HE
    }

    /**
     * Whether [r] is already on the phone (its download then needs no disk): whisper and AI
     * cleanup by file name ([names]); the Parakeet page's one model by any imported folder; the
     * Hebrew rows by the kind of each imported model ([hebrew]), since their folders keep no
     * recognisable name.
     */
    fun installed(s: Screen, r: Recommended, names: List<String>, hebrew: Set<ModelFit.Model> = emptySet()): Boolean = when (s) {
        Screen.HEBREW -> r.model in hebrew
        Screen.PARAKEET -> names.isNotEmpty()
        Screen.WHISPER, Screen.LLM -> r.file in names
    }

    /** What a recommended row says about this phone: the Recommended badge and its fits / doesn't-fit line (D117). */
    data class RowFit(val recommended: Boolean, val fits: Boolean, val line: String)

    /**
     * [english]: the whisper page badges only one of base.en / base, the one [englishWhisper]
     * picks.
     */
    fun rowFit(s: Screen, r: Recommended, m: ModelFit.Machine, installed: Boolean = false, english: Boolean = true): RowFit? {
        val model = r.model ?: return null
        val f = ModelFit.fit(model, r.sizeMb * 1_000_000L, installed, m)
        val base = if (english) "ggml-base.en-q5_1.bin" else "ggml-base-q5_1.bin"
        val picked = model == pick(s, ModelFit.recommend(m)) && (model != ModelFit.Model.WHISPER_BASE || r.file == base)
        return RowFit(picked, f.fits, ModelFit.line(f))
    }

    fun subtitle(r: Recommended) = "~${r.sizeMb} MB · ${r.speed} · ${r.quality} · ${r.note}"

    fun size(bytes: Long): String =
        if (bytes >= 1_000_000_000) String.format(Locale.ROOT, "%.1f GB", bytes / 1e9) else "${bytes / 1_000_000} MB"

    /** Status card "Active model" value. */
    fun active(name: String?): String = name ?: "None imported"

    fun engine(s: Screen) = when (s) {
        Screen.WHISPER -> "whisper.cpp (ggml)"
        Screen.PARAKEET -> "Parakeet-TDT via sherpa-onnx"
        Screen.LLM -> "llama.cpp (GGUF)"
        Screen.HEBREW -> "sherpa-onnx (zipformer or Parakeet-TDT)"
    }

    /** The line under RECOMMENDED: where the files come from. */
    fun recommendedNote(folder: Boolean, server: Boolean): String {
        val what = if (folder) "folder" else "file"
        return if (server) "Download from the Murmur server, or copy the $what to the phone and import it."
        else "Download on a computer, then import the $what."
    }

    fun imported(bytes: Long, active: Boolean) = size(bytes) + if (active) " · In use" else ""

    fun importLabel(s: Screen, busy: Boolean) = when {
        busy -> "Importing…"
        s == Screen.PARAKEET || s == Screen.HEBREW -> "Import model folder…"
        else -> "Import model file…"
    }

    /** [server]: this build can also download from the set server's library (D41, hybrid / remote); [own]: it offers its own list (D238). */
    fun intro(s: Screen, server: Boolean = false, own: Boolean = false) = if (own) when (s) {
        Screen.PARAKEET -> "English only. $FROM"
        Screen.HEBREW -> "Used when you dictate in Hebrew. $FROM"
        else -> FROM
    } else when (s) {
        Screen.WHISPER -> if (server) "Import a whisper.cpp model, or download one from your own server."
        else "Import a whisper.cpp model (ggml-*.bin)."
        Screen.PARAKEET -> "English only. Import the unpacked model folder."
        Screen.HEBREW -> "Used when you dictate in Hebrew. Import its folder or .zip."
        Screen.LLM -> if (server) "Optional \"This phone\" cleanup model: a GGUF file, or one from your own server."
        else "Optional \"This phone\" cleanup model: a GGUF file."
    }
}
