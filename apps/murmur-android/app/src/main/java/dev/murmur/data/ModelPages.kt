package dev.murmur.data

import java.util.Locale

/** The phone's models: their kinds, a size as every page says it, and the language to choose one for. */
object ModelPages {
    enum class Screen { WHISPER, PARAKEET, LLM, HEBREW }

    /** The language to choose a model for: [language] when it is a fixed code, else (Automatic, Keyboard / Phone language) the phone's, [phone]. */
    fun language(language: String, phone: String): String? {
        val fixed = language.takeUnless { it == Settings.LANGUAGE_AUTO || it == Settings.LANGUAGE_KEYBOARD || it.isBlank() }
        return LanguageDefault.normalize(fixed ?: phone)?.substringBefore('-')?.substringBefore('_')
    }

    fun size(bytes: Long): String =
        if (bytes >= 1_000_000_000) String.format(Locale.ROOT, "%.1f GB", bytes / 1e9) else "${bytes / 1_000_000} MB"
}
