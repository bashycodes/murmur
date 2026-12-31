package dev.murmur.service

import dev.murmur.MurmurApp
import dev.murmur.core.CommitResult
import dev.murmur.core.CommitStatus
import dev.murmur.core.RouteInfo
import dev.murmur.core.Timings
import dev.murmur.data.FailReason
import dev.murmur.data.LastDictation
import dev.murmur.data.Retention
import dev.murmur.debug.InsertOutcome
import dev.murmur.session.DictationController
import dev.murmur.session.Recording
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** D241: what the service saves of a dictation that timed out. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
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

    @Test fun withHistoryOffNothingIsSaved() {
        timeOut(Retention.NEVER)
        assertTrue(app.history.recent().isEmpty())
        assertEquals(emptySet<Long>(), app.history.audio.ids())
    }
}
