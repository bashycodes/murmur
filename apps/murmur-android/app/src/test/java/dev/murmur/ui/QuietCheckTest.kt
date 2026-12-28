package dev.murmur.ui

import dev.murmur.core.CloudKeyInfo
import dev.murmur.core.CustomModels
import dev.murmur.core.HealthReport
import dev.murmur.data.DevSettings
import dev.murmur.data.EngineStatus
import dev.murmur.data.EngineStatus.Badge
import dev.murmur.data.OpenRouter
import dev.murmur.data.ServerHealth
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** D207: Engines' quiet checks, with fake calls in place of the network. */
class QuietCheckTest {
    private val server = DevSettings.defaults().copy(host = "100.64.0.10")

    private class Fake(var saved: DevSettings?) : QuietCheck.Probes {
        var engineLoaded = false
        var serverReply = HealthReport(ok = true)
        var models = CustomModels(models = listOf("m"))
        var key = CloudKeyInfo()
        var orSetup: String? = "••••1234"
        val calls = ArrayList<String>()
        override fun ready() = engineLoaded
        override fun savedServer() = saved
        var router: HealthReport? = null
        override fun routerHealth() = router
        override fun server(d: DevSettings) = serverReply.also { calls += "server" }
        override fun ownUrl() = "http://10.0.0.5:4000"
        override fun ownSetup() = "http://10.0.0.5:4000|no key"
        override fun ownKeyStored() = false
        override fun ownModels(url: String) = models.also { calls += "models" }
        override fun openRouterSetup() = orSetup
        override fun keyInfo() = key.also { calls += "key" }
    }

    private var now = 1_000_000L
    private val tests = EngineStatus.Tests()
    private val health = ServerHealth()
    private val fake = Fake(server)
    private val queued = ArrayList<() -> Unit>()
    /** [sync]: checks run inline; else they wait in [queued]. */
    private fun checks(sync: Boolean = true) = QuietCheck(tests, health, fake, { now }, { f -> if (sync) f() else queued += f })

    private fun or() = EngineStatus.of(fake.orSetup != null, tests.result(OpenRouter.NAME, fake.orSetup.orEmpty()), tests.checking(OpenRouter.NAME))
    private fun own() = EngineStatus.of(true, tests.result(EnginesActivity.OWN_AI, fake.ownSetup()), tests.checking(EnginesActivity.OWN_AI))
    private fun srv() = EngineStatus.of(true, health.latest(server, null)?.report?.ok)

    @Test fun coldStartChecksWhatItCanThenTheRestOnceTheEngineLoads() {
        val c = checks()
        assertTrue("OpenRouter waits for the engine", c.start {})
        assertEquals(listOf("server", "models"), fake.calls)
        assertEquals(Badge.CONNECTED, srv())
        assertEquals(Badge.CONNECTED, own())
        assertEquals(Badge.NOT_TESTED, or())
        fake.engineLoaded = true
        assertFalse(c.start {})
        assertEquals("only the one still due", listOf("server", "models", "key"), fake.calls)
        assertEquals(Badge.CONNECTED, or())
    }

    @Test fun unreachableEnginesShowTheirReason() {
        fake.engineLoaded = true
        fake.serverReply = HealthReport(ok = false, error = "connect_failed")
        fake.models = CustomModels(error = "connect_failed")
        fake.key = CloudKeyInfo(error = "auth_failed")
        checks().start {}
        assertEquals(Badge.ERROR, srv())
        assertEquals(Badge.ERROR, own())
        assertTrue(tests.cause(EnginesActivity.OWN_AI, fake.ownSetup())!!.isNotBlank())
        assertEquals(Badge.ERROR, or())
        assertTrue(tests.cause(OpenRouter.NAME, fake.orSetup!!)!!.isNotBlank())
        assertEquals("connect_failed", tests.error(EnginesActivity.OWN_AI, fake.ownSetup(), now))
        assertEquals("auth_failed", tests.error(OpenRouter.NAME, fake.orSetup!!, now))
    }

    @Test fun freshResultsAreReusedThenCheckedAgain() {
        fake.engineLoaded = true
        val c = checks()
        c.start {}
        fake.calls.clear()
        now += ServerHealth.MAX_AGE_MS
        c.start {}
        assertEquals("reopening soon asks nothing", emptyList<String>(), fake.calls)
        now += EngineStatus.CHECK_MAX_AGE_MS
        c.start {}
        assertEquals(listOf("server", "models", "key"), fake.calls)
    }

    @Test fun aFailedDictationDoesNotSkipTheCheckAndWaitingDoesNotRepeatIt() {
        fake.orSetup = null
        fake.router = HealthReport(ok = false, error = "connect_failed", checkedAtMs = now - 1)
        val c = checks()
        c.start {}
        assertEquals(listOf("server", "models"), fake.calls)
        // Polling for the engine doesn't ask a server that is down each second.
        c.start(again = true) {}
        assertEquals(listOf("server", "models"), fake.calls)
        // A lockout: nothing asks (D112).
        fake.calls.clear()
        fake.router = fake.router!!.copy(error = "throttled", retryAfterS = 300)
        c.start {}
        assertEquals(emptyList<String>(), fake.calls)
    }

    @Test fun checkingShowsOnlyWhileNothingIsKnown() {
        fake.engineLoaded = true
        fake.saved = null
        val c = checks(sync = false)
        val seen = ArrayList<Badge>()
        c.start { seen += or() }
        queued.forEach { it() }
        assertEquals(listOf(Badge.CHECKING, Badge.CONNECTED), seen.distinct().takeLast(2))
    }

    @Test fun anOlderCheckNeverReplacesANewerResult() {
        fake.engineLoaded = true
        fake.saved = null
        val c = checks(sync = false)
        c.start {}
        // A Test that started later fails first; the quiet check that started earlier lands after it.
        c.keyResult(fake.orSetup!!, now + 1, CloudKeyInfo(error = "auth_failed"))
        queued.forEach { it() }
        assertEquals(Badge.ERROR, or())
        // A key saved while a check ran: its result was for the old key.
        queued.clear(); now += EngineStatus.CHECK_MAX_AGE_MS + 10
        c.start {}
        val old = fake.orSetup
        fake.orSetup = "••••9999"
        queued.forEach { it() }
        assertEquals(Badge.NOT_TESTED, or())
        assertEquals("the old key keeps its old result", false, tests.result(OpenRouter.NAME, old!!))
    }
}
