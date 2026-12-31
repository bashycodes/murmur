package dev.murmur.data

import org.junit.Assert.assertEquals
import org.junit.Test

class ModelPagesTest {
    @Test fun sizes() {
        assertEquals("61 MB", ModelPages.size(61_000_000))
        assertEquals("1.1 GB", ModelPages.size(1_120_000_000))
        assertEquals("0 MB", ModelPages.size(0))
    }

    @Test fun theLanguageToChooseAModelForFollowsTheSetting() {
        assertEquals("en", ModelPages.language("en", "de"))
        assertEquals("de", ModelPages.language("de", "en"))
        assertEquals("en", ModelPages.language(Settings.LANGUAGE_AUTO, "en"))
        assertEquals("he", ModelPages.language(Settings.LANGUAGE_KEYBOARD, "iw"))
        assertEquals("fr", ModelPages.language("", "fr"))
    }
}
