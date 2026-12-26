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

    @Test fun theNewerOfTheSharedAndTheRouterProbeWins() {
        // Review: a 60 s old "Connected" must not hide the router's newer failure, nor the reverse.
        val shared = ServerHealth.Probe(ok, 1_000)
        val routerDown = HealthReport(ok = false, error = "connect_failed", checkedAtMs = 2_000)
        assertEquals(ServerHealth.Probe(routerDown, 2_000), ServerHealth.newer(shared, routerDown))
        val routerOld = routerDown.copy(checkedAtMs = 500)
        assertEquals(shared, ServerHealth.newer(shared, routerOld))
        assertEquals(shared, ServerHealth.newer(shared, routerDown.copy(checkedAtMs = null)))
        assertEquals(ServerHealth.Probe(routerDown, 2_000), ServerHealth.newer(null, routerDown))
        assertNull(ServerHealth.newer(null, null))
        assertEquals(true, ServerHealth.isFresh(2_000, 2_500))
        assertEquals(false, ServerHealth.isFresh(null, 2_500))
    }

    @Test fun sameServerIgnoresTimeouts() {
        assertEquals(true, ServerHealth.sameServer(saved, saved.copy(connectTimeoutMs = saved.connectTimeoutMs + 5)))
        assertEquals(false, ServerHealth.sameServer(saved, saved.copy(host = HostRules.withTls(saved.host, !saved.tls))))
    }
}
