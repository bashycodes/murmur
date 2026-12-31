package dev.murmur.service

import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.bubble.BubblePresence
import dev.murmur.bubble.BubbleStatus
import dev.murmur.core.CommitResult
import dev.murmur.core.CommitStatus
import dev.murmur.core.RouteInfo
import dev.murmur.core.Timings
import dev.murmur.data.DevSettings
import dev.murmur.data.FailReason
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.LastDictation
import dev.murmur.data.Retention
import dev.murmur.debug.InsertOutcome
import dev.murmur.session.DictationController
import dev.murmur.session.Recording
import dev.murmur.ui.UiTestKit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** D241: what the service saves of a dictation that timed out. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class FailedRowServiceTest {
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())

    @After fun clear() { app.history.clear(); app.lastRoute.value = null }

    private fun <T> field(o: Any, name: String): T {
        @Suppress("UNCHECKED_CAST")
        return o.javaClass.getDeclaredField(name).apply { isAccessible = true }.get(o) as T
    }

    /** Hands the timeout to the service's own host, and waits until it is saved. */
    private fun timeOut(retention: Retention) {
        app.settings.save(app.settings.load().copy(retention = retention, retryAudioKeep = 5))
        val c = Robolectric.buildService(MurmurService::class.java).create()
        val host = field<DictationController.Host>(field(c.get(), "controller"), "host")
        val jobs = field<CoroutineScope>(c.get(), "scope").coroutineContext.job
        val before: Set<Job> = jobs.children.toSet()
        host.recordHistory(
            CommitResult(CommitStatus.ERROR, error = "no result", timings = Timings(audioMs = 1_000), fallbackReason = FailReason.TIMEOUT),
            false, "com.example.notes", InsertOutcome.ERROR, Recording(ShortArray(16_000) { 1 }, null), null, null,
        )
        runBlocking { jobs.children.filter { it !in before }.forEach { it.join() } }
        c.destroy()
    }

    @Test fun itIsARowWithItsReasonLengthAndRecording() {
        val cloud = LastDictation.of(CommitResult(CommitStatus.FORMATTED, route = RouteInfo("cloud")), 1)
        app.lastRoute.value = cloud
        timeOut(Retention.KEEP)
        val row = app.history.recent().single()
        assertEquals(Triple("ERROR", FailReason.TIMEOUT, 1_000L), Triple(row.status, row.fallbackReason, row.audioMs))
        assertTrue(app.history.hasAudio(row.id))
        assertEquals("no route: the bubble keeps the last one", cloud, app.lastRoute.value)
    }

    /** An open Home reloads on [MurmurApp.historyRevision]. */
    @Test fun openScreensHearOfANewRow() {
        val before = app.historyRevision.value
        timeOut(Retention.KEEP)
        assertEquals(before + 1, app.historyRevision.value)
    }

    /** Hands [r] to the service's own host, and waits until it is saved. */
    private fun MurmurService.record(r: CommitResult) {
        val host = field<DictationController.Host>(field(this, "controller"), "host")
        val jobs = field<CoroutineScope>(this, "scope").coroutineContext.job
        val before: Set<Job> = jobs.children.toSet()
        host.recordHistory(r, false, "com.example.notes", null, null, null, null)
        runBlocking { jobs.children.filter { it !in before }.forEach { it.join() } }
    }

    @Test fun aFailedServerDictationIsRememberedUntilAGoodOne() {
        app.dev.save(DevSettings.defaults().copy(host = "murmur.example.com", functions = mapOf(Fn.SPEECH to Engine.SERVER)))
        val c = Robolectric.buildService(MurmurService::class.java).create()
        c.get().record(CommitResult(CommitStatus.ERROR, error = "x", fallbackReason = FailReason.OTHER))
        assertEquals(Engine.SERVER to FailReason.OTHER, app.failures.speech.value?.let { it.engine to it.reason })
        c.get().record(CommitResult(CommitStatus.RAW_TRANSCRIPT, asrText = "hello", finalText = "hello", route = RouteInfo("remote")))
        assertNull(app.failures.speech.value)
        c.destroy()
    }

    /** The phone's language ID heard Hebrew, and the re-run in it failed on Hebrew's own place. */
    @Test fun aFailedRerunAsHebrewIsHebrewSpeechs() {
        app.dev.save(DevSettings.defaults().copy(host = "murmur.example.com", functions = mapOf(Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.SERVER)))
        val c = Robolectric.buildService(MurmurService::class.java).create()
        val host = field<DictationController.Host>(field(c.get(), "controller"), "host")
        host.sessionConfig()
        host.languageDetected("he")
        c.get().record(CommitResult(CommitStatus.ERROR, error = "x", fallbackReason = FailReason.OTHER))
        assertEquals(Fn.HEBREW_SPEECH to Engine.SERVER, app.failures.speech.value?.let { it.fn to it.engine })
        app.failures.clear(Engine.SERVER)
        app.lidHeard = null
        c.destroy()
    }

    @Test fun screensSeeTheBubbleStartSleepAndStop() {
        assertEquals(BubbleStatus(), app.bubbleStatus.value)
        val c = Robolectric.buildService(MurmurService::class.java).create()
        UiTestKit.idle()
        assertEquals(BubbleStatus(running = true, repair = true), app.bubbleStatus.value)
        val presence = field<BubblePresence>(c.get(), "presence")
        // Accessibility is off in a test, and a bubble that asks for repair can't be dragged away.
        presence.repair = false
        val hide = MurmurService::class.java.getDeclaredMethod("snooze", Boolean::class.java).apply { isAccessible = true }
        val from = System.currentTimeMillis()
        assertEquals(true, hide.invoke(c.get(), true))
        UiTestKit.idle()
        assertTrue(app.bubbleStatus.value.snoozedUntilMs!! >= from + BubblePresence.SNOOZE_MS)
        presence.unsnooze()
        UiTestKit.idle()
        assertEquals(BubbleStatus(running = true, repair = true), app.bubbleStatus.value)
        hide.invoke(c.get(), true)
        c.destroy()
        assertEquals(BubbleStatus(), app.bubbleStatus.value)
    }

    @Test fun withHistoryOffNothingIsSaved() {
        timeOut(Retention.NEVER)
        assertTrue(app.history.recent().isEmpty())
        assertEquals(emptySet<Long>(), app.history.audio.ids())
    }
}
