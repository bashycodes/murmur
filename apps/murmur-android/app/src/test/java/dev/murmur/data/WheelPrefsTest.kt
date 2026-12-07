package dev.murmur.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The mode wheel's per-device state in the `dev` prefs (D154). */
class WheelPrefsTest {
    private val store = DevStore(MemKV(), SecretVault("t", FakeVaultKeys()))

    @Test fun pluginStartsAreCountedPerId() {
        assertEquals(emptyMap<String, Int>(), store.pluginUsage())
        store.countPluginRun("a"); store.countPluginRun("b"); store.countPluginRun("a")
        assertEquals(mapOf("a" to 2, "b" to 1), store.pluginUsage())
    }

    @Test fun theNoticeIsShownOnce() {
        assertTrue(store.takeWheelNotice())
        assertFalse(store.takeWheelNotice())
    }
}
