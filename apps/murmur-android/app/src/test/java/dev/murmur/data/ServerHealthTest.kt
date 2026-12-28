package dev.murmur.data

import dev.murmur.core.HealthReport
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ServerHealthTest {
    private val saved = DevSettings.defaults().copy(host = "100.64.0.10", token = "tok_test")
    private val ok = HealthReport(ok = true)

    @Test fun aTestConnectionShowsOnTheSavedServerAtOnce() {
        // Owner report: right after a passing Test connection, Settings → Murmur server didn't know it.
        val cache = ServerHealth()
        assertNull(cache.latest(saved, null))
        cache.record(saved, ok, 1_000)
        assertEquals(ServerHealth.Probe(ok, 1_000), cache.latest(saved, null))
        // Fields that do not change which server is reached keep the result (Save raises the connect timeout).
        assertEquals(ok, cache.latest(saved.copy(connectTimeoutMs = saved.connectTimeoutMs * 2), null)?.report)
        // A failure is shared too.
        val down = HealthReport(ok = false, error = "connect_failed")
        cache.record(saved, down, 2_000)
        assertEquals(down, cache.latest(saved, null)?.report)
    }

    @Test fun anotherServersProbeDoesNotCountAndAnOldOneIsRepeated() {
        val cache = ServerHealth()
        cache.record(saved, ok, 1_000)
        assertNull(cache.latest(saved.copy(host = "100.64.0.11"), null))
        assertNull(cache.latest(saved.copy(port = saved.port + 1), null))
        assertNull(cache.latest(saved.copy(token = "tok_other"), null))
        val p = cache.latest(saved, null)
        assertEquals(false, ServerHealth.needsProbe(p, 1_500))
        assertEquals(true, ServerHealth.needsProbe(p, 1_000 + ServerHealth.MAX_AGE_MS + 1))
        // A clock that went backwards is not "fresh".
        assertEquals(true, ServerHealth.needsProbe(p, 500))
    }

    @Test fun theRoutersContactWinsWhateverTheClocks() {
        val down = HealthReport(ok = false, error = "connect_failed", checkedAtMs = 500)
        val cache = ServerHealth()
        cache.record(saved, ok, 1_000)
        assertEquals("a dictation failed since, though the clock went back", ServerHealth.Probe(down, 500), cache.latest(saved, down))
        assertNull("the older probe doesn't come back when the router reloads", cache.latest(saved, null))
        // Another server's Test is kept: the router says nothing about it.
        val other = saved.copy(host = "100.64.0.11")
        cache.record(other, ok, 1_000)
        assertEquals(down, cache.latest(saved, down)?.report)
        assertEquals(ok, cache.latest(other, null)?.report)
        assertNull(ServerHealth().latest(saved, null))
    }

    @Test fun aFailureIsAskedAgainButNotInsideALockout() {
        val down = HealthReport(ok = false, error = "connect_failed", checkedAtMs = 1_000)
        assertEquals("a dictation just failed: a brief drop may be over", true, ServerHealth.needsProbe(ServerHealth.Probe(down, 1_000), 1_001))
        // The router keeps the lockout's wait on a later failure of another kind.
        val locked = ServerHealth.Probe(down.copy(retryAfterS = 300), 1_000)
        assertEquals(false, ServerHealth.needsProbe(locked, 1_000 + 299_000))
        assertEquals(true, ServerHealth.needsProbe(locked, 1_000 + 300_001))
        assertEquals(false, ServerHealth.needsProbe(ServerHealth.Probe(ok, 1_000), 1_001))
    }

    @Test fun sameServerIgnoresTimeouts() {
        assertEquals(true, ServerHealth.sameServer(saved, saved.copy(connectTimeoutMs = saved.connectTimeoutMs + 5)))
        assertEquals(false, ServerHealth.sameServer(saved, saved.copy(host = HostRules.withTls(saved.host, !saved.tls))))
    }
}
