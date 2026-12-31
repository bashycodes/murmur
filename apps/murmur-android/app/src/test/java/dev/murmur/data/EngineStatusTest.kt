package dev.murmur.data

import dev.murmur.data.EngineStatus.Badge
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EngineStatusTest {
    @Test fun notSetUpWinsThenTheLastTest() {
        assertEquals(Badge.NOT_SET_UP, EngineStatus.of(false, true))
        assertEquals(Badge.NOT_TESTED, EngineStatus.of(true, null))
        assertEquals(Badge.CONNECTED, EngineStatus.of(true, true))
        assertEquals(Badge.ERROR, EngineStatus.of(true, false))
        assertEquals(Badge.READY, EngineStatus.phone(true))
        assertEquals(Badge.NOT_SET_UP, EngineStatus.phone(false))
    }

    @Test fun onlyAPlaceThatDidNotAnswerCantBeReached() {
        fun said(error: String, e: Functions.Engine = Functions.Engine.SERVER) = EngineStatus.sentence(e, error)
        assertEquals("Can't reach the Murmur server.", said("connect_failed"))
        assertEquals("Can't reach the AI server.", said("timeout", Functions.Engine.OWN_AI))
        assertEquals("OpenRouter isn't answering.", said("timeout", Functions.Engine.OPENROUTER))
        assertEquals("This phone doesn't trust the server's certificate.", said("cert_untrusted"))
        assertEquals("The app and the server don't match: update the older one.", said("proto_mismatch"))
        assertEquals("The Murmur server is busy. Try again.", said("busy"))
        assertEquals("OpenRouter is out of credit.", said("quota_exceeded", Functions.Engine.OPENROUTER))
        assertEquals("OpenRouter gave an error.", said("provider_error", Functions.Engine.OPENROUTER))
        assertNull("no list of models: it may still work", said("provider_error", Functions.Engine.OWN_AI))
        for (nothingAsked in listOf("", "server_not_configured", "cloud_not_configured")) assertNull(nothingAsked, said(nothingAsked))
    }

    @Test fun aTestCountsOnlyForTheSetupItRanAgainst() {
        val t = EngineStatus.Tests()
        t.record("own", "http://a|no key", false, "Failed: server not reachable")
        assertEquals(false, t.result("own", "http://a|no key"))
        assertEquals("Failed: server not reachable", t.cause("own", "http://a|no key"))
        assertNull("other settings saved since", t.result("own", "http://b|no key"))
        t.record("own", "http://a|no key", true)
        assertNull(t.cause("own", "http://a|no key"))
        t.forget("own")
        assertNull(t.result("own", "http://a|no key"))
    }

    /** D207: opening Engines checks quietly; the result shows without a Test and is reused for a while. */
    @Test fun aQuietCheckShowsConnectedWithoutATest() {
        val t = EngineStatus.Tests()
        val setup = "sk-or-…1234"
        assertTrue(t.stale("or", setup, 1_000))
        var seen: Badge? = null
        assertTrue(t.quietly("or") {
            seen = EngineStatus.of(true, t.result("or", setup), t.checking("or"))
            t.record("or", setup, true, atMs = 1_000)
        })
        assertEquals("nothing known yet while it runs", Badge.CHECKING, seen)
        assertEquals(Badge.CONNECTED, EngineStatus.of(true, t.result("or", setup), t.checking("or")))
        assertFalse("reopening soon reuses it", t.stale("or", setup, 1_000 + EngineStatus.CHECK_MAX_AGE_MS))
        assertTrue("then it asks again", t.stale("or", setup, 1_001 + EngineStatus.CHECK_MAX_AGE_MS))
        assertTrue("another key is not known", t.stale("or", "sk-or-…9999", 1_000))
    }

    @Test fun anUnreachableEngineShowsTheRealReason() {
        val t = EngineStatus.Tests()
        t.quietly("own") { t.record("own", "http://a|no key", false, "Failed: server not reachable") }
        assertEquals(Badge.ERROR, EngineStatus.of(true, t.result("own", "http://a|no key")))
        assertEquals("Failed: server not reachable", t.cause("own", "http://a|no key"))
        assertEquals("a known result wins over Checking", Badge.ERROR, EngineStatus.of(true, false, checking = true))
    }

    /** D235: Settings' Engines row, which checks only the Murmur server itself. */
    @Test fun aFailuresCodeCountsWhileItIsRecent() {
        val t = EngineStatus.Tests()
        assertNull("never checked", t.error("own", "a", 1_000))
        t.record("own", "a", false, "Failed: key rejected", "auth_failed", atMs = 1_000)
        assertEquals("auth_failed", t.error("own", "a", 1_000 + EngineStatus.CHECK_MAX_AGE_MS))
        assertNull("it may work again by now", t.error("own", "a", 1_001 + EngineStatus.CHECK_MAX_AGE_MS))
        assertNull("of another setup", t.error("own", "b", 1_000))
        t.record("own", "a", false, atMs = 2_000)
        assertEquals("a failure without a code is still one", "", t.error("own", "a", 2_000))
        t.record("own", "a", true, atMs = 3_000)
        assertNull(t.error("own", "a", 3_000))
    }

    @Test fun oneQuietCheckPerEngineAtATime() {
        val t = EngineStatus.Tests()
        var inner = true
        assertTrue(t.quietly("srv") { inner = t.quietly("srv") {} })
        assertFalse("a second open while one runs", inner)
        assertFalse(t.checking("srv"))
        assertTrue("a failing check frees it", runCatching { t.quietly("srv") { error("boom") } }.isFailure && !t.checking("srv"))
    }
}
