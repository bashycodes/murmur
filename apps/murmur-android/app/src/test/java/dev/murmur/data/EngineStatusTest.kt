package dev.murmur.data

import dev.murmur.data.EngineStatus.Badge
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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

    @Test fun spokenNamesTheCauseOnlyForAnError() {
        assertEquals("OpenRouter, Error: key rejected", EngineStatus.spoken("OpenRouter", Badge.ERROR, "key rejected"))
        assertEquals("Murmur server, Connected", EngineStatus.spoken("Murmur server", Badge.CONNECTED, "stale"))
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
}
