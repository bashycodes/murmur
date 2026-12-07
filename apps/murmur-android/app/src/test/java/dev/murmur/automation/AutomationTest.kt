package dev.murmur.automation

import dev.murmur.data.Backup
import dev.murmur.data.FakeVaultKeys
import dev.murmur.data.MemKV
import dev.murmur.data.PluginRow
import dev.murmur.data.SecretVault
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** D155 automation intent: the switch, the key at rest, extras, the plugin lookup and the receiver's decision. */
class AutomationTest {
    private val kv = MemKV()
    private val store = AutomationStore(kv, SecretVault("t", FakeVaultKeys()))
    private val notes = PluginRow("va_1", "Notes", true, "webhook", host = "hooks.example.com")
    private val card = PluginRow("va_2", "Ask", true, "popup")
    private val rows = listOf(notes, card, PluginRow("va_3", "Off one", false, "popup"))

    @Test fun offByDefaultAndTheFirstSwitchOnMakesAKeySealedAtRest() {
        assertFalse(store.enabled)
        assertNull(store.key())
        store.enabled = true
        val k = store.key()!!
        assertEquals(Automation.KEY_LENGTH, k.length)
        assertTrue(k.all { it.isLetterOrDigit() })
        assertFalse("only ciphertext at rest", kv.m.values.any { it == k })
        assertFalse("never in a backup", Backup.exportable(Backup.DEV_PREFS, AutomationStore.SEALED))
        store.enabled = false; store.enabled = true
        assertEquals("off and on keeps the key", k, store.key())
        assertNotEquals("Regenerate replaces it", k, store.regenerate())
    }

    @Test fun aRestoredSwitchWithoutItsKeyStaysOff() {
        kv.m[AutomationStore.ENABLED] = true
        assertFalse(store.enabled)
    }

    @Test fun theKeyMustMatchExactly() {
        assertTrue(Automation.keyMatches("abc", "abc"))
        for (g in listOf(null, "", "ab", "abcd", "ABC")) assertFalse(g.toString(), Automation.keyMatches("abc", g))
        assertFalse(Automation.keyMatches(null, "abc"))
    }

    @Test fun keyCompareIsConstantTimeMessageDigestIsEqual() {
        // The compare is MessageDigest.isEqual (constant time since Java 6u17); a source check keeps it so.
        val src = java.io.File("src/main/java/dev/murmur/automation/Automation.kt").readText()
        assertTrue(src.contains("MessageDigest.isEqual(stored.toByteArray(), given.toByteArray())"))
        assertFalse("no == on the key", Regex("""stored\s*==\s*given""").containsMatchIn(src))
    }

    @Test fun extrasAreTrimmedTextBlankIsNoTextAndAppIsCut() {
        val e = mapOf("key" to "k", "plugin" to "  Notes ", "text" to "  ", "app" to "x".repeat(150))
        val c = Automation.call { e[it] }
        assertEquals("Notes", c.plugin)
        assertNull("blank text = speak", c.text)
        assertEquals(100, c.app.length)
        assertEquals("", Automation.call { null }.app)
        assertEquals(" hi ", Automation.call { if (it == "text") " hi " else null }.text)
        assertFalse("never prints the extras", c.toString().contains("Notes") || c.toString().contains("k"))
    }

    @Test fun pluginByIdThenByNameIgnoringCase() {
        assertEquals(notes, Automation.resolve(rows, "va_1").getOrThrow())
        assertEquals(card, Automation.resolve(rows, "ask").getOrThrow())
        assertEquals("No plugin called Off one is on", Automation.resolve(rows, "Off one").exceptionOrNull()!!.message)
        val twin = rows + PluginRow("va_9", "notes ", true, "popup")
        assertEquals("Two plugins are called Notes", Automation.resolve(twin, "Notes").exceptionOrNull()!!.message)
    }

    private fun decide(
        enabled: Boolean = true, key: String? = "k", text: String? = null, now: Long = 10_000, last: Long = 0,
        running: Boolean = true, mic: Boolean = true, locked: Boolean = false, plugin: String = "Notes",
    ) = Automation.decide(enabled, { "k" }, AutomationCall(key, plugin, text, "tasker"), { rows }, now, last, running, mic, locked)

    @Test fun switchOffOrWrongKeyRunsNothing() {
        assertEquals(Verdict.Off, decide(enabled = false))
        assertEquals(Verdict.WrongKey, decide(key = "nope"))
        assertEquals(Verdict.WrongKey, decide(key = null))
        // Switch off: neither the key (a Keystore decrypt) nor the plugin list is read.
        assertEquals(Verdict.Off, Automation.decide(false, { error("key read") }, AutomationCall("k", "Notes", null, ""), { error("read") }, 0, 0, true, true, false))
    }

    @Test fun switchOffNeverOpensTheVault() {
        val sealed = AutomationStore(kv, SecretVault("t", FakeVaultKeys())).apply { enabled = true; enabled = false }
        val noVault = AutomationStore(kv, object : dev.murmur.data.SecretBox {
            override fun seal(plain: String) = error("seal")
            override fun open(sealed: String): String? = error("open")
        })
        assertFalse(noVault.enabled)
        assertTrue(sealed.key() != null)
    }

    @Test fun theServiceRefusesASpeakingAutomationRunWhileLocked() {
        assertFalse(Automation.mayRun(automation = true, text = null, locked = true))
        assertTrue(Automation.mayRun(automation = true, text = "hi", locked = true))
        assertTrue(Automation.mayRun(automation = true, text = null, locked = false))
        assertTrue("the editor's Test run is not automation", Automation.mayRun(automation = false, text = null, locked = true))
    }

    @Test fun textRunsWithoutTheMicAndEvenLocked() {
        assertEquals(Verdict.Run(notes, "hi", "tasker"), decide(text = "hi", mic = false, locked = true))
        assertEquals("no service: wait for a tap", Verdict.TapToRun(notes, "hi", "tasker"), decide(text = "hi", running = false))
    }

    @Test fun speakingNeedsTheMicTypeAndAnUnlockedPhone() {
        assertEquals(Verdict.Run(notes, null, "tasker"), decide())
        assertEquals(Verdict.TapToRun(notes, null, "tasker"), decide(mic = false))
        assertEquals(Verdict.TapToRun(notes, null, "tasker"), decide(running = false))
        assertEquals("never opens the mic on a locked phone", Verdict.TapToRun(notes, null, "tasker"), decide(locked = true))
    }

    @Test fun repeatedCallsAreDebounced() {
        assertEquals(Verdict.Debounced, decide(now = 10_500, last = 10_000))
        assertEquals(Verdict.Run(notes, null, "tasker"), decide(now = 11_000, last = 10_000))
        assertEquals(Verdict.Failed("No plugin called Nope is on"), decide(plugin = "Nope"))
    }

    @Test fun theTaskerBlockNamesTheReceiver() {
        val b = Automation.taskerBlock("KEY", "Notes")
        for (w in listOf("Action: dev.murmur.action.RUN_PLUGIN", "Package: dev.murmur", "Class: dev.murmur.automation.PluginIntentReceiver",
            "Target: Broadcast Receiver", "key:KEY", "plugin:Notes", "text:%SMSRB")) assertTrue(w, w in b)
    }
}
