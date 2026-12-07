package dev.murmur.session

import dev.murmur.core.CommitResult
import dev.murmur.core.FakeMurmurCore
import dev.murmur.core.FieldContext
import dev.murmur.core.SessionConfig
import dev.murmur.debug.InsertOutcome
import dev.murmur.session.DictationState.ErrorKind
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Bubble everywhere: a tap with no text field focused dictates into the answer card (Copy), not a paste. */
@OptIn(ExperimentalCoroutinesApi::class)
class NoFieldDictationTest {
    private class FakeAudio : AudioSource {
        var sink: ((ShortArray, Int) -> Unit)? = null
        override fun start(onFrame: (ShortArray, Int) -> Unit): Boolean { sink = onFrame; return true }
        override fun stop() { sink = null }
        fun speak(ms: Int = 1000) { repeat(ms / 100) { sink?.invoke(ShortArray(1600) { 3000 }, 1600) } }
    }

    private class Host : DictationController.Host {
        val inserted = mutableListOf<String>()
        val history = mutableListOf<Pair<CommitResult, String?>>()
        val notInserted = mutableListOf<String>()
        override fun feedback(e: FeedbackEvent) = Unit
        override suspend fun insert(text: String): Boolean { inserted += text; return true }
        override fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?) { history += result to outcome }
        override fun hasMicPermission() = true
        override fun captureContext(): FieldContext = FieldContext(appId = "com.example.reader")
        override fun sessionConfig() = SessionConfig(languages = listOf("en"))
        override fun onRecordingActive(active: Boolean) = Unit
        override fun onNotInserted(text: String, outcome: String) { notInserted += text }
    }

    private val audio = FakeAudio()
    private val host = Host()
    private val core = FakeMurmurCore(transcript = "Buy oat milk")

    private fun TestScope.controller() = DictationController(
        scope = backgroundScope, audio = audio, host = host, core = { core },
        commitDispatcher = StandardTestDispatcher(testScheduler), now = { currentTime },
    )

    private fun TestScope.dictate(c: DictationController) {
        c.toggle(hold = false)
        audio.speak(); advanceTimeBy(600)
        c.toggle(hold = false)
        advanceTimeBy(1_000); runCurrent()
    }

    @Test fun aTapWithNoFieldShowsTheTextInTheAnswerCard() = runTest {
        val c = controller()
        assertEquals(DictationState.Idle, c.state.value)
        dictate(c)
        assertEquals(DictationState.Error(ErrorKind.CommandAnswer("Buy oat milk")), c.state.value)
        assertTrue("nothing is pasted", host.inserted.isEmpty())
        assertTrue("no not-inserted notification: the card is the result", host.notInserted.isEmpty())
        assertEquals(InsertOutcome.NO_FIELD, host.history.single().second)
    }

    @Test fun aTapWithAFieldStillPastes() = runTest {
        val c = controller().also { it.onFieldFocusChanged(true) }
        dictate(c)
        assertEquals(listOf("Buy oat milk"), host.inserted)
        assertEquals(DictationState.Ready, c.state.value)
    }
}
