package dev.murmur.data

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The Kotlin side of Plugins: parsing Rust's rows and outcomes, and the list's look (same as the PC's). */
class PluginsTest {
    private val fake = FakePluginsNative(FakePluginsNative.SAMPLE)
    private val before = Plugins.native.also { Plugins.native = fake }

    @After fun restore() { Plugins.native = before }

    @Test fun rowsComeFromTheSharedSummary() {
        val rows = Plugins.rows("").getOrThrow()
        assertEquals(FakePluginsNative.SAMPLE, rows)
    }

    @Test fun onlyAnOnRunnablePluginIsFound() {
        assertEquals("va_k3m9", Plugins.find("", "va_k3m9")?.id)
        assertNull("off", Plugins.find("", "va_0002"))
        assertNull("Windows only", Plugins.find("", "va_a7q2"))
        assertNull("gone", Plugins.find("", "va_none"))
    }

    @Test fun outcomesParse() {
        val s = PluginSend("{}", "Notes", "Hi.", "hi", "", 0)
        fake.reply = """{"outcome":"failed","message":"Webhook failed (HTTP 500)"}"""
        assertEquals(PluginOutcome.Failed("Webhook failed (HTTP 500)"), Plugins.run(s))
        fake.reply = """{"outcome":"popup","text":"Hi."}"""
        assertEquals(PluginOutcome.Popup("Hi."), Plugins.run(s))
        fake.reply = "not json"
        assertTrue(Plugins.run(s) is PluginOutcome.Failed)
    }

    @Test fun aSaveErrorChangesNothing() {
        fake.saveError = "the webhook URL must start with https:// or http://"
        assertEquals(fake.saveError, Plugins.save("old", Plugins.put(null, "X", true, "webhook", "ftp://x")).exceptionOrNull()?.message)
    }

    /** Vectors from the PC's `pluginAccent` (ui/src/lib/voice-actions.ts), so a plugin keeps its colour on both. */
    @Test fun accentMatchesThePc() {
        mapOf("va_k3m9" to Plugins.Accent.FATHOM, "va_t5x1" to Plugins.Accent.GLOW, "va_0001" to Plugins.Accent.DAWN, "va_abcd" to Plugins.Accent.DAWN, "va_zzzz" to Plugins.Accent.GLOW)
            .forEach { (id, a) -> assertEquals(id, a, Plugins.accent(id)) }
    }

    @Test fun theRowSaysWhatItDoesAndNeverTheQuery() {
        val (hook, popup, paste) = FakePluginsNative.SAMPLE
        assertEquals("Sends to hooks.example.com", Plugins.does(hook))
        assertEquals("Shows in a card", Plugins.does(popup))
        assertEquals("Pastes where you are", Plugins.does(paste))
        assertEquals("https://hooks.example.com/in?…", Plugins.redact(hook.url))
    }
}
