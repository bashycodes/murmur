package dev.murmur.data

import dev.murmur.core.DictEntry
import dev.murmur.core.ParakeetDecoding.BEAM
import dev.murmur.core.ParakeetDecoding.GREEDY
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** D68: the phone's Parakeet search follows the dictionary (no Developer override any more). */
class ParakeetDecodingTest {
    private fun pick(vararg d: DictEntry) = EnginePlan.parakeetDecoding(d.toList())

    @Test fun anEmptyDictionaryKeepsTodaysGreedyPath() {
        assertEquals(GREEDY, pick())
        assertEquals("snippets give no hotwords", GREEDY, pick(DictEntry("addr", "1 Example Road", isSnippet = true)))
        assertEquals("a blank word gives no hotwords", GREEDY, pick(DictEntry("  ")))
    }

    @Test fun aDictionaryWordSwitchesToBeamSearch() {
        assertEquals(BEAM, pick(DictEntry("Zorblax")))
        assertEquals("a replacement's target is the hotword", BEAM, pick(DictEntry("zorb lax", "Zorblax")))
    }

    /** An override an older build stored is dropped on load and changes nothing. */
    @Test fun aStoredOverrideIsIgnored() {
        val kv = MemKV()
        kv.edit { putString("parakeet_decoding", "greedy") }
        DevStore(kv, SecretVault("t", FakeVaultKeys())).load()
        assertFalse(kv.contains("parakeet_decoding"))
        assertEquals(BEAM, pick(DictEntry("Zorblax")))
    }
}
