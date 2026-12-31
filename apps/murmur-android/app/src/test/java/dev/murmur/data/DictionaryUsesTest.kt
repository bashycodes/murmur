package dev.murmur.data

import dev.murmur.TestMurmurApp
import dev.murmur.core.DictEntry
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** D213: use counts persist, survive an edit, and never fire the engine's dictionary reload. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class DictionaryUsesTest {
    @Test fun recordUseCountsTheNamedEntriesAndPersists() {
        val ctx = RuntimeEnvironment.getApplication()
        val store = DictionaryStore(ctx)
        store.replaceAll(listOf(DictEntry("q4z"), DictEntry("Vellmar"), DictEntry("cue for zed", "q4z")))
        var changes = 0
        store.onChange = { changes++ }
        store.recordUse { listOf(0, 2) }
        store.recordUse { listOf(0) }
        store.recordUse { emptyList() }
        assertEquals(0, changes)
        assertEquals(listOf(2, 0, 1), DictionaryStore(ctx).all().map { it.uses })
        // An edit through the editor keeps the word's count.
        store.upsert(DictEntry("Q4Z"))
        assertEquals(2, store.all().single { it.word == "Q4Z" }.uses)
        store.remove("Vellmar")
        assertEquals(mapOf("cue for zed" to 1, "Q4Z" to 2), store.all().associate { it.word to it.uses })
    }
}
