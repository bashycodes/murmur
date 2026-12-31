package dev.murmur.data

import dev.murmur.core.DictEntry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class DictionaryEditTest {
    private val all = listOf(DictEntry("Tailscale"), DictEntry("brb", "be right back", true), DictEntry("kubectl", "kubectl"))

    @Test fun validation() {
        assertNotNull(DictionaryEdit.validate(all, null, DictEntry(" ")))
        assertNotNull(DictionaryEdit.validate(all, null, DictEntry("x".repeat(61))))
        assertNull(DictionaryEdit.validate(all, null, DictEntry("x".repeat(60))))
        assertNotNull(DictionaryEdit.validate(all, null, DictEntry("sig", null, isSnippet = true)))
        assertNotNull("duplicate", DictionaryEdit.validate(all, null, DictEntry("tailscale")))
        assertNull("editing itself is fine", DictionaryEdit.validate(all, "Tailscale", DictEntry("tailscale", "Tailscale")))
        assertNotNull("rename onto another", DictionaryEdit.validate(all, "Tailscale", DictEntry("BRB")))
    }

    @Test fun applyEditKeepsPositionAndRenames() {
        val out = DictionaryEdit.apply(all, "brb", DictEntry("brb2", "be right back!", true))
        assertEquals(listOf("Tailscale", "brb2", "kubectl"), out.map { it.word })
        assertEquals("be right back!", out[1].replacement)
    }

    @Test fun applyNewAppends() {
        val out = DictionaryEdit.apply(all, null, DictEntry("new"))
        assertEquals(4, out.size)
        assertEquals("new", out.last().word)
    }

    @Test fun filterByTabAndQuery() {
        assertEquals(listOf("kubectl", "Tailscale"), DictionaryEdit.filter(all, "", DictionaryEdit.Tab.WORDS).map { it.word })
        assertEquals(listOf("brb"), DictionaryEdit.filter(all, "", DictionaryEdit.Tab.SNIPPETS).map { it.word })
        assertEquals(listOf("brb"), DictionaryEdit.filter(all, "RIGHT", DictionaryEdit.Tab.ALL).map { it.word })
        assertEquals(listOf("Tailscale"), DictionaryEdit.filter(all, "tai", DictionaryEdit.Tab.ALL).map { it.word })
    }

    @Test fun normalizesWhitespaceAndSnippetWithoutTextIsAWord() {
        assertEquals(DictEntry("hi there", null, false), DictionaryEdit.normalize("  hi there ", "  ", true))
        assertEquals(DictEntry("sig", "Best,\nMe", true), DictionaryEdit.normalize("sig", "Best,\nMe", true))
    }
}
