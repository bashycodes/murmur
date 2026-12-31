package dev.murmur.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LanguageRowsTest {
    private fun first(stored: String, keyboard: List<String> = listOf("en", "iw"), phone: String? = "fr") =
        SettingsPages.languageRows(stored, keyboard, phone).first.map { it.second }

    @Test fun theLikelyOnesComeFirst() {
        assertEquals(listOf("Automatic", "English", "Hebrew", "French"), first("auto"))
        assertEquals("the stored one stays", listOf("Automatic", "English", "Hebrew", "French", "Welsh"), first("cy"))
        assertEquals("each once", listOf("Automatic", "English"), first("en", listOf("en"), "en"))
        assertEquals(listOf("Automatic"), first("auto", emptyList(), null))
        assertEquals("not a language speech models know", listOf("Automatic"), first("auto", listOf("xx"), null))
    }

    @Test fun keyboardAndPhoneLanguageOnlyWhileStored() {
        assertTrue("Keyboard language" in first(Settings.LANGUAGE_KEYBOARD))
        assertTrue("Phone language" in first(Settings.LANGUAGE_UNSET))
        assertFalse(first("auto").any { it == "Keyboard language" || it == "Phone language" })
    }

    @Test fun theRestIsEveryOtherLanguageByName() {
        val r = SettingsPages.languageRows("auto", listOf("en"), "en")
        assertEquals(LanguageDefault.WHISPER_LANGUAGES - "en", r.rest.map { it.first }.toSet())
        assertEquals(LanguageDefault.WHISPER_LANGUAGES.size - 1, r.rest.size)
        assertEquals(r.rest.map { it.second }.sorted(), r.rest.map { it.second })
    }
}
