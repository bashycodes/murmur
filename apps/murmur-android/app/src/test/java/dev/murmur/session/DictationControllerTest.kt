package dev.murmur.session

import dev.murmur.core.CommitResult
import dev.murmur.core.FakeMurmurCore
import dev.murmur.core.FieldContext
import dev.murmur.core.MurmurCore
import dev.murmur.core.SessionConfig
import dev.murmur.session.DictationState.ErrorKind
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class DictationControllerTest {
    private class FakeAudio : AudioSource {
        var sink: ((ShortArray, Int) -> Unit)? = null
        var startOk = true
        var starts = 0; var stops = 0
        var onError: (() -> Unit)? = null
        var label = "mic"
        override val source: String get() = label
        override fun start(onFrame: (ShortArray, Int) -> Unit): Boolean {
            starts++
            if (!startOk) return false
            sink = onFrame; return true
        }
        override fun start(onFrame: (ShortArray, Int) -> Unit, onError: () -> Unit): Boolean =
            start(onFrame).also { if (it) this.onError = onError }
        override fun stop() { stops++; sink = null }
        fun speak(ms: Int = 1000) { repeat(ms / 100) { sink?.invoke(ShortArray(1600) { 3000 }, 1600) } }
    }

    private class Recorder : DictationController.Host {
        val events = mutableListOf<FeedbackEvent>()
        val inserted = mutableListOf<String>()
        val history = mutableListOf<Pair<CommitResult, Boolean>>()
        var insertOk = true
        var insertGate: CompletableDeferred<Unit>? = null
        var micGranted = true
        var context: FieldContext? = FieldContext(appId = "com.example.notes", before = "Hi ")
        var recordingActive = mutableListOf<Boolean>()
        /** The one-time timeout hint is still due. */
        var timeoutHintDue = true
        override fun takeCleanupTimeoutHint() = timeoutHintDue.also { timeoutHintDue = false }
        override fun feedback(e: FeedbackEvent) { events += e }
        override suspend fun insert(text: String): Boolean { insertGate?.await(); inserted += text; return insertOk }
        val keys = mutableListOf<dev.murmur.core.PasteKey>()
        override suspend fun sendKey(key: dev.murmur.core.PasteKey): Boolean { keys += key; inserted += "<${key.wire}>"; return true }
        val outcomes = mutableListOf<String?>()
        override fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?) { history += result to inserted; outcomes += outcome }
        var keepRetry = false
        override fun keepRetryAudio() = keepRetry
        /** D35: the recording handed over with each History row (null = not kept). */
        val recordings = mutableListOf<Recording?>()
        override fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?, recording: Recording?) {
            recordings += recording
            recordHistory(result, inserted, appId, outcome)
        }
        override fun hasMicPermission() = micGranted
        override fun captureContext() = context
        var config = SessionConfig(languages = listOf("en"))
        override fun sessionConfig() = config
        override fun onRecordingActive(active: Boolean) { recordingActive += active }
        var endpointMs: Int? = 2000
        override fun endpointSilenceMs() = endpointMs
        var target = InsertTarget.OK
        var explicitTarget = InsertTarget.OK
        override fun insertTarget(explicit: Boolean) = if (explicit) explicitTarget else target
        val notInserted = mutableListOf<Pair<String, String>>()
        override fun onNotInserted(text: String, outcome: String) { notInserted += text to outcome }
        val traces = mutableListOf<dev.murmur.debug.DictationTrace>()
        override fun onDictationTrace(trace: dev.murmur.debug.DictationTrace) { traces += trace }
        val insertedFor = mutableListOf<Triple<String, FieldContext?, Boolean>>()
        override fun onInserted(pasted: String, context: FieldContext?, sentKey: Boolean) { insertedFor += Triple(pasted, context, sentKey) }
        val loadingNotices = mutableListOf<String>()
        override fun engineLoading(message: String) { loadingNotices += message }
        /** D58: the keyboard's languages at the stop; null = the language does not follow the keyboard. */
        var keyboardAtStop: List<String>? = null
        var prepared = 0
        override fun followsKeyboard() = keyboardAtStop != null
        override fun stopLanguage() = keyboardAtStop?.let { DictationController.StopLanguage(it, "keyboard") }
        override fun prepareStopLanguage() { prepared++ }
        /** D119: what the phone's language ID reported. */
        val detected = mutableListOf<String>()
        override fun languageDetected(language: String) { detected += language }
    }

    /** advanceUntilIdle ignores backgroundScope work, where the controller lives. */
    private fun TestScope.settle() { advanceTimeBy(1_000); runCurrent() }

    private val audio = FakeAudio()
    private val host = Recorder()
    private val core = FakeMurmurCore(transcript = "hello world")

    private fun TestScope.controller(
        c: MurmurCore? = core,
        err: String = "no engine",
        dispatcher: kotlinx.coroutines.CoroutineDispatcher? = null,
    ): DictationController {
        val d = dispatcher ?: StandardTestDispatcher(testScheduler)
        return DictationController(
            scope = backgroundScope, audio = audio, host = host,
            core = { c ?: throw dev.murmur.core.CoreException(err) },
            commitDispatcher = d, now = { currentTime },
        ).also { it.onFieldFocusChanged(true) }
    }

    @Test fun startsIdleAndBecomesReadyOnFocus() = runTest {
        val c = DictationController(backgroundScope, audio, host, { core }, StandardTestDispatcher(testScheduler)) { currentTime }
        assertEquals(DictationState.Idle, c.state.value)
        c.onFieldFocusChanged(true)
        assertEquals(DictationState.Ready, c.state.value)
        c.onFieldFocusChanged(false)
        assertEquals(DictationState.Idle, c.state.value)
    }

    @Test fun tapStartsRecordingThenTapSubmitsAndInserts() = runTest {
        val c = controller()
        c.toggle(hold = false)
        assertTrue(c.state.value is DictationState.Recording)
        assertEquals(listOf(true), host.recordingActive)
        assertTrue(FeedbackEvent.StartSound in host.events)
        assertEquals("en", core.lastConfig!!.languages.single())
        assertEquals("context captured at start", "Hi ", core.lastContext!!.before)
        audio.speak()
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals(DictationState.Ready, c.state.value)
        assertTrue(FeedbackEvent.StopSound in host.events)
        assertEquals(1, audio.stops)
        assertEquals(listOf(true, false), host.recordingActive)
        assertTrue(host.history.single().second)
    }

    /** D58: the keyboard active when the recording stops decides; the whole recording is transcribed again in it. */
    @Test fun keyboardSwitchedMidRecordingUsesTheStopLanguage() = runTest {
        host.keyboardAtStop = listOf("en")
        val c = controller()
        c.toggle(hold = false)
        assertEquals("en", core.lastConfig!!.languages.single())
        audio.speak()
        host.keyboardAtStop = listOf("he") // the keyboard switched while recording
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals("he", core.lastConfig!!.languages.single())
        assertEquals("the whole recording, again", 16_000, core.samplesPushed)
        assertEquals(1, host.prepared)
        val t = host.traces.single()
        assertEquals(listOf("en", "he", "he"), listOf(t.startLanguage, t.stopLanguage, t.language))
    }

    @Test fun sameKeyboardAtTheStopTranscribesOnceWithoutAReload() = runTest {
        host.keyboardAtStop = listOf("en")
        val c = controller()
        c.toggle(hold = false)
        audio.speak()
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals(0, host.prepared)
        val t = host.traces.single()
        assertEquals(listOf("en", "en", "en"), listOf(t.startLanguage, t.stopLanguage, t.language))
    }

    /** D58: a hands-free endpoint is a stop too; the replay itself has no endpoint. */
    @Test fun aHandsFreeEndpointStopUsesTheStopLanguage() = runTest {
        host.keyboardAtStop = listOf("en")
        core.endpointAfterSamples = 16_000
        val c = controller()
        c.toggle(hold = false)
        audio.speak(500)
        host.keyboardAtStop = listOf("he")
        audio.speak(600)
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        assertTrue("the endpoint stopped it", FeedbackEvent.StopSound in host.events)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals("he", core.lastConfig!!.languages.single())
        assertEquals(null, core.lastConfig!!.endpointSilenceMs)
        assertEquals(17_600, core.samplesPushed)
        assertEquals("he", host.traces.single().stopLanguage)
        assertEquals("keyboard", host.traces.single().languageSource)
    }

    /** A core whose re-run session (the [hookAt]-th start) calls [onPush] at its first chunk. */
    private class Hooked(val inner: FakeMurmurCore, val hookAt: Int) : MurmurCore by inner {
        @Volatile var starts = 0
        @Volatile var pushesToHooked = 0
        @Volatile var commitsToHooked = 0
        var onPush: () -> Unit = {}
        /** Runs inside the hooked session's commit; that commit then returns [lateText]. */
        var onCommit: (() -> Unit)? = null
        val lateText = "a late sentence"
        override fun startSession(cfg: SessionConfig) { starts++; inner.startSession(cfg) }
        override fun startSessionInfo(cfg: SessionConfig): dev.murmur.core.StartInfo { startSession(cfg); return dev.murmur.core.StartInfo() }
        override fun startSessionLocal(cfg: SessionConfig) = startSessionInfo(cfg)
        override fun pushAudio(pcm: ShortArray, length: Int): Boolean {
            if (starts == hookAt) { pushesToHooked++; if (pushesToHooked == 1) onPush() }
            return inner.pushAudio(pcm, length)
        }
        override fun commit(): CommitResult {
            if (starts != hookAt) return inner.commit()
            commitsToHooked++
            val hook = onCommit ?: return inner.commit()
            hook()
            return CommitResult(
                dev.murmur.core.CommitStatus.RAW_TRANSCRIPT, asrText = lateText, finalText = lateText,
                segments = listOf(dev.murmur.core.PasteSegment.Text(lateText)), plainText = lateText,
            )
        }
    }

    /** Runs the scheduler until [done] holds, polling in real time: for work on a real thread. */
    private fun TestScope.until(done: () -> Boolean) {
        val end = System.currentTimeMillis() + 5_000
        while (!done() && System.currentTimeMillis() < end) { runCurrent(); Thread.sleep(5) }
        runCurrent()
        assertTrue("timed out waiting", done())
    }

    /** Starts a dictation on [c], speaks a second, switches the keyboard to Hebrew and stops it. */
    private fun TestScope.dictateAndSwitch(c: DictationController) {
        host.keyboardAtStop = listOf("en")
        c.toggle(hold = false)
        audio.speak()
        host.keyboardAtStop = listOf("he")
        advanceTimeBy(600)
        c.toggle(hold = false)
    }

    /**
     * D58 review 2: a re-run that times out stops feeding its session, though the processing
     * job (its parent) stays active while it waits for the stuck child.
     */
    @Test fun aTimedOutReRunStopsItsReplay() = runTest {
        val hooked = Hooked(core, hookAt = 2)
        val gate = java.util.concurrent.CountDownLatch(1)
        hooked.onPush = { gate.await(5, java.util.concurrent.TimeUnit.SECONDS) }
        val pool = java.util.concurrent.Executors.newCachedThreadPool()
        try {
            val c = controller(hooked, dispatcher = pool.asCoroutineDispatcherForTest())
            dictateAndSwitch(c)
            until { hooked.pushesToHooked == 1 }
            advanceTimeBy(DictationController.RETRY_TIMEOUT_MS + 1); runCurrent()
            assertEquals(DictationState.Error(ErrorKind.FailedToTranscribe), c.state.value)
            gate.countDown()
            pool.shutdown()
            assertTrue(pool.awaitTermination(5, java.util.concurrent.TimeUnit.SECONDS))
            assertEquals("no chunk after the timeout", 1, hooked.pushesToHooked)
            assertEquals("no commit after the timeout", 0, hooked.commitsToHooked)
        } finally { pool.shutdownNow() }
    }

    /**
     * D58 review 2: an abandoned re-run whose push returns after a new dictation started must
     * not cancel that dictation's session on the shared core.
     */
    @Test fun aLateReplayPushDoesNotCancelTheNextDictation() = runTest {
        val hooked = Hooked(core, hookAt = 2)
        val gate = java.util.concurrent.CountDownLatch(1)
        hooked.onPush = { gate.await(5, java.util.concurrent.TimeUnit.SECONDS) }
        val pool = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            val c = controller(hooked, dispatcher = pool.asCoroutineDispatcherForTest())
            dictateAndSwitch(c)
            until { hooked.pushesToHooked == 1 }
            advanceTimeBy(DictationController.RETRY_TIMEOUT_MS + 1); runCurrent()
            assertEquals(DictationState.Error(ErrorKind.FailedToTranscribe), c.state.value)
            host.keyboardAtStop = listOf("en")
            advanceTimeBy(DictationController.TOGGLE_DEBOUNCE_MS)
            c.toggle(hold = false)
            assertTrue(c.state.value is DictationState.Recording)
            gate.countDown()
            pool.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS) // the stale replay has returned
            audio.speak()
            advanceTimeBy(600)
            c.toggle(hold = false)
            until { host.inserted.isNotEmpty() }
            assertEquals(listOf("hello world"), host.inserted)
        } finally { pool.shutdownNow() }
    }

    /**
     * D58 review 2: a hung native commit of the re-run is abandoned at the timeout: a new
     * dictation can start, and the late result reaches nothing.
     */
    @Test fun aHungReRunIsAbandonedAtTheTimeoutAndItsLateResultDropped() = runTest {
        val hooked = Hooked(core, hookAt = 2)
        val gate = java.util.concurrent.CountDownLatch(1)
        hooked.onCommit = { gate.await(5, java.util.concurrent.TimeUnit.SECONDS) }
        val pool = java.util.concurrent.Executors.newCachedThreadPool()
        try {
            val c = controller(hooked, dispatcher = pool.asCoroutineDispatcherForTest())
            dictateAndSwitch(c)
            until { hooked.commitsToHooked == 1 }
            advanceTimeBy(DictationController.RETRY_TIMEOUT_MS + 1); runCurrent()
            assertEquals(DictationState.Error(ErrorKind.FailedToTranscribe), c.state.value)
            advanceTimeBy(DictationController.TOGGLE_DEBOUNCE_MS)
            c.toggle(hold = false)
            assertTrue("a new dictation starts", c.state.value is DictationState.Recording)
            gate.countDown()
            pool.shutdown()
            assertTrue(pool.awaitTermination(5, java.util.concurrent.TimeUnit.SECONDS))
            runCurrent()
            assertTrue(host.inserted.isEmpty())
            assertEquals("D241: the timeout's row only", "It took too long.", host.history.single().first.fallbackReason)
            assertTrue(c.state.value is DictationState.Recording)
        } finally { pool.shutdownNow() }
    }

    /** D241: a re-run whose start is refused keeps the error's kind, so the bubble and the row say why. */
    @Test fun aReRunThatCannotStartSaysWhy() = runTest {
        var starts = 0
        core.onStart = { if (++starts == 2) throw dev.murmur.core.CoreException("Speech engine was unloaded, try again in a moment.", "local_not_ready") }
        val c = controller()
        dictateAndSwitch(c)
        until { c.state.value is DictationState.Error }
        assertEquals(2, starts)
        assertEquals(DictationState.Error(ErrorKind.EngineUnavailable("On-device speech model is not ready")), c.state.value)
        assertEquals("On-device speech model is not ready.", host.history.single().first.fallbackReason)
    }

    /** D171: a start that fails on its one engine is never lost: an error History row with the recording for Retry. */
    @Test fun aFailedStartKeepsTheDictationForRetry() = runTest {
        host.keepRetry = true
        val gate = java.util.concurrent.CountDownLatch(1)
        core.onStart = {
            gate.await(5, java.util.concurrent.TimeUnit.SECONDS)
            throw dev.murmur.core.CoreException("server_unavailable: Speech to text is set to the Murmur server, which can't be reached.", "server_unavailable")
        }
        val pool = java.util.concurrent.Executors.newCachedThreadPool()
        try {
            val c = DictationController(
                backgroundScope, audio, host, { core }, StandardTestDispatcher(testScheduler), SessionCap(), { currentTime },
                pool.asCoroutineDispatcherForTest(),
            ).also { it.onFieldFocusChanged(true) }
            c.toggle(hold = false); runCurrent()
            audio.speak(500); runCurrent()
            gate.countDown()
            until { c.state.value is DictationState.Error }
            val (row, inserted) = host.history.single()
            assertEquals(dev.murmur.core.CommitStatus.ERROR, row.status)
            assertEquals("Speech to text is set to the Murmur server, which can't be reached.", row.error)
            assertEquals("D241", row.error, row.fallbackReason)
            assertFalse(inserted)
            assertEquals(8_000, host.recordings.single()!!.pcm.size)
        } finally { pool.shutdownNow() }
    }

    /** D58 review 2: a start that used up the re-run's whole budget fails as a timeout, with no re-run. */
    @Test fun aReRunWithNoBudgetLeftFailsAsATimeout() = runTest {
        val gate = java.util.concurrent.CountDownLatch(1)
        var starts = 0
        core.onStart = { if (++starts == 1) gate.await(5, java.util.concurrent.TimeUnit.SECONDS) }
        val pool = java.util.concurrent.Executors.newCachedThreadPool()
        try {
            val c = DictationController(
                backgroundScope, audio, host, { core }, StandardTestDispatcher(testScheduler), SessionCap(), { currentTime },
                pool.asCoroutineDispatcherForTest(),
            ).also { it.onFieldFocusChanged(true) }
            dictateAndSwitch(c)
            assertTrue(c.state.value is DictationState.Processing)
            advanceTimeBy(DictationController.RERUN_TIMEOUT_MS + 1)
            gate.countDown()
            until { c.state.value is DictationState.Error }
            assertEquals(DictationState.Error(ErrorKind.FailedToTranscribe), c.state.value)
            assertEquals("no re-run session", 1, starts)
            val t = host.traces.single()
            assertEquals(dev.murmur.debug.InsertOutcome.TIMEOUT, t.insert.outcome)
            assertEquals("no result after ${DictationController.RERUN_TIMEOUT_MS} ms", t.error)
        } finally { pool.shutdownNow() }
    }

    /** D58: X during the re-run stops its replay at the next chunk; nothing of it reaches the next dictation. */
    @Test fun cancelDuringTheReRunStopsItAndTheNextDictationGetsOnlyItsOwnAudio() = runTest {
        host.keyboardAtStop = listOf("en")
        val hooked = Hooked(core, hookAt = 2)
        val c = controller(hooked)
        hooked.onPush = { c.cancel() }
        c.toggle(hold = false)
        audio.speak()
        host.keyboardAtStop = listOf("he")
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals("the replay stopped after the chunk in flight", 1, hooked.pushesToHooked)
        assertTrue(host.inserted.isEmpty())
        // The next dictation (no switch): its own second only, inserted once.
        host.keyboardAtStop = listOf("en")
        advanceTimeBy(DictationController.TOGGLE_DEBOUNCE_MS)
        c.toggle(hold = false)
        assertEquals(3, hooked.starts)
        audio.speak()
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(16_000, core.samplesPushed)
        assertEquals(listOf("hello world"), host.inserted)
    }

    /** D119: a core with language ID whose first session wants [pollWant] while recording, or [commitWant] at its commit. */
    private class LidCore(val inner: FakeMurmurCore, val pollWant: String? = null, val commitWant: String? = null) : MurmurCore by inner {
        @Volatile var starts = 0
        @Volatile var cancels = 0
        override fun startSession(cfg: SessionConfig) { inner.startSession(cfg); starts++ }
        override fun startSessionInfo(cfg: SessionConfig) = inner.startSessionInfo(cfg).also { starts++ }
        override fun startSessionLocal(cfg: SessionConfig) = startSessionInfo(cfg)
        override fun poll() = inner.poll().let { if (starts == 1) it.copy(languageWanted = pollWant) else it }
        override fun commit() = inner.commit().let { if (starts == 1) it.copy(languageWanted = commitWant) else it }
        override fun cancel() { cancels++; inner.cancel() }
    }

    /** D119: Automatic with language ID: the session detects (no language), the recording is kept. */
    private fun automaticWithLid() {
        host.config = SessionConfig(languages = emptyList())
        host.keyboardAtStop = emptyList()
    }

    /** D119: heard mid-recording: the load starts at once, the stop re-runs the recording in that language. */
    @Test fun languageHeardWhileRecordingSwitchesAndReRunsInIt() = runTest {
        automaticWithLid()
        val lid = LidCore(core, pollWant = "he")
        val c = controller(lid)
        c.toggle(hold = false)
        audio.speak(500)
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        assertEquals("the load started while recording", listOf("he"), host.detected)
        assertEquals(1, lid.cancels)
        audio.speak(500)
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals(2, lid.starts)
        assertEquals("he", core.lastConfig!!.languages.single())
        assertEquals("the whole recording, again", 16_000, core.samplesPushed)
        assertEquals(listOf("he"), host.detected)
        val t = host.traces.single()
        assertEquals(listOf("auto", "he", "lid"), listOf(t.startLanguage, t.stopLanguage, t.languageSource))
    }

    /** D119: a dictation under the 3 s hold is identified at its commit, then re-run in that language. */
    @Test fun aShortDictationIdentifiedAtCommitIsReRunInThatLanguage() = runTest {
        automaticWithLid()
        val lid = LidCore(core, commitWant = "he")
        val c = controller(lid)
        c.toggle(hold = false)
        audio.speak()
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals("inserted once, from the re-run", listOf("hello world"), host.inserted)
        assertEquals(listOf("he"), host.detected)
        assertEquals(2, lid.starts)
        assertEquals("he", core.lastConfig!!.languages.single())
        assertEquals(16_000, core.samplesPushed)
        assertEquals("lid", host.traces.single().languageSource)
    }

    /**
     * D119: the default model is wanted (e.g. Spanish heard on the Hebrew model): the re-run keeps
     * the session's own languages (auto-detect), never forced English; mid-recording and at commit.
     */
    @Test fun aSwitchToTheDefaultModelReRunsInTheSessionsOwnLanguages() = runTest {
        for (atCommit in listOf(false, true)) {
            automaticWithLid()
            host.detected.clear()
            host.inserted.clear()
            val lid = if (atCommit) LidCore(core, commitWant = "en") else LidCore(core, pollWant = "en")
            val c = controller(lid)
            c.toggle(hold = false)
            audio.speak(500)
            advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
            audio.speak(500)
            advanceTimeBy(600)
            c.toggle(hold = false)
            settle()
            assertEquals("atCommit=$atCommit", listOf("hello world"), host.inserted)
            assertEquals(listOf("en"), host.detected)
            assertEquals(2, lid.starts)
            assertEquals("atCommit=$atCommit: auto, not English", emptyList<String>(), core.lastConfig!!.languages)
            assertTrue("its text is final", core.lastConfig!!.lidRerun)
            assertEquals(listOf("en", "lid"), host.traces.last().let { listOf(it.stopLanguage, it.languageSource) })
        }
    }

    /**
     * D119 + D54 "Keep both languages loaded": the core routes each dictation itself and never asks,
     * so a Hebrew dictation needs no reload and no re-run: one session, one output.
     */
    @Test fun keepBothLanguagesLoadedSwitchesWithoutAReload() = runTest {
        automaticWithLid()
        val lid = LidCore(core)
        val c = controller(lid)
        c.toggle(hold = false)
        audio.speak(500)
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        audio.speak(500)
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals("a single output", listOf("hello world"), host.inserted)
        assertEquals("no reload asked", emptyList<String>(), host.detected)
        assertEquals(0, host.prepared)
        assertEquals("no re-run", 1, lid.starts)
        assertEquals(0, lid.cancels)
        assertEquals(emptyList<String>(), core.lastConfig!!.languages)
    }

    /** D119: no language-ID model: the core never asks, so the dictation runs exactly once, as before. */
    @Test fun withoutLanguageIdAutomaticTranscribesOnce() = runTest {
        automaticWithLid()
        val lid = LidCore(core)
        val c = controller(lid)
        c.toggle(hold = false)
        audio.speak()
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals(1, lid.starts)
        assertEquals(emptyList<String>(), host.detected)
        assertEquals(0, host.prepared)
    }

    /** D119: no recording kept (the language does not follow the keyboard or language ID): the first text stands. */
    @Test fun aWantedLanguageWithoutAKeptRecordingKeepsTheFirstText() = runTest {
        val lid = LidCore(core, pollWant = "he", commitWant = "he")
        val c = controller(lid)
        c.toggle(hold = false)
        audio.speak(500)
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        audio.speak(500)
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals(1, lid.starts)
        assertEquals(emptyList<String>(), host.detected)
    }

    /** D119: after a switch mid-recording no core endpoints the session; a hands-free dictation ends on silence here. */
    @Test fun aHandsFreeDictationEndsOnSilenceAfterTheSwitch() = runTest {
        automaticWithLid()
        host.endpointMs = 500
        val lid = LidCore(core, pollWant = "he")
        val c = controller(lid)
        c.toggle(hold = false)
        audio.speak(500)
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        assertEquals(listOf("he"), host.detected)
        repeat(6) { audio.sink?.invoke(ShortArray(1600), 1600) } // 600 ms of silence
        settle()
        assertTrue("the silence stopped it", FeedbackEvent.StopSound in host.events)
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals("he", core.lastConfig!!.languages.single())
    }

    @Test fun aLanguageNotFollowingTheKeyboardIsNotReadAtTheStop() = runTest {
        val c = controller()
        c.toggle(hold = false)
        audio.speak()
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals(null, host.traces.single().stopLanguage)
    }

    @Test fun aSuccessfulInsertStartsTheEditWatchWithTheStartContext() = runTest {
        val c = controller()
        c.toggle(hold = false)
        audio.speak()
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertEquals(listOf(Triple("hello world", host.context, false)), host.insertedFor)
    }

    @Test fun aFailedInsertStartsNoEditWatch() = runTest {
        host.insertOk = false
        val c = controller()
        c.toggle(hold = false)
        audio.speak()
        advanceTimeBy(600)
        c.toggle(hold = false)
        settle()
        assertTrue(host.insertedFor.isEmpty())
    }

    @Test fun holdStartsAndReleaseSubmitsWithoutDebounce() = runTest {
        val c = controller()
        c.toggle(hold = true)
        audio.speak(200)
        advanceTimeBy(100) // release well inside 500 ms debounce
        c.release()
        settle()
        assertEquals(listOf("hello world"), host.inserted)
    }

    /** D179: the power key over the lock screen ends a tap recording with release(): undebounced, the text and its History row kept. */
    @Test fun screenOffReleaseKeepsATapDictation() = runTest {
        val c = controller()
        c.toggle(hold = false)
        audio.speak(200)
        advanceTimeBy(100)
        c.release()
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertTrue(host.history.single().second)
    }

    @Test fun tapsWithin500msAreDebounced() = runTest {
        val c = controller()
        c.toggle(hold = false)
        advanceTimeBy(200)
        c.toggle(hold = false)
        assertTrue("second tap ignored", c.state.value is DictationState.Recording)
    }

    @Test fun silenceCommitsEmptyAndInsertsNothing() = runTest {
        val c = controller()
        c.toggle(false); advanceTimeBy(600); c.toggle(false); settle()
        assertTrue(host.inserted.isEmpty())
        assertEquals(DictationState.Ready, c.state.value)
        assertFalse(host.history.single().second)
    }

    @Test fun blankTranscriptIsTreatedAsEmpty() = runTest {
        core.transcript = "   "
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertTrue(host.inserted.isEmpty())
    }

    @Test fun insertFailureShowsFailedToPasteAndPasteRetries() = runTest {
        host.insertOk = false
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(DictationState.Error(ErrorKind.FailedToPaste("hello world")), c.state.value)
        host.insertOk = true
        c.pasteRetry()
        settle()
        assertEquals(listOf("hello world", "hello world"), host.inserted)
        assertEquals(DictationState.Ready, c.state.value)
    }

    @Test fun pasteRetryFailureToastsAndStaysInError() = runTest {
        host.insertOk = false
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        c.pasteRetry(); settle()
        assertTrue(FeedbackEvent.PasteRetryFailed in host.events)
        assertTrue(c.state.value is DictationState.Error)
    }

    @Test fun cancelDiscardsAudioAndReturnsReady() = runTest {
        val c = controller()
        c.toggle(false); audio.speak()
        c.cancel()
        settle()
        assertTrue(host.inserted.isEmpty())
        assertEquals(DictationState.Ready, c.state.value)
        assertTrue(FeedbackEvent.CancelHaptic in host.events)
        assertEquals(listOf(true, false), host.recordingActive)
    }

    @Test fun toggleDuringProcessingIsIgnored() = runTest {
        host.insertGate = CompletableDeferred()
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false)
        runCurrent()
        assertTrue(c.state.value is DictationState.Processing)
        advanceTimeBy(600)
        c.toggle(false)
        assertTrue(c.state.value is DictationState.Processing)
        assertEquals(1, audio.starts)
        host.insertGate!!.complete(Unit)
        settle()
    }

    @Test fun capWarnsAt239sAndAutoSubmitsAt299s() = runTest {
        val c = controller()
        c.toggle(false); audio.speak()
        advanceTimeBy(239_001)
        assertTrue(FeedbackEvent.CapWarning in host.events)
        assertTrue(c.state.value is DictationState.Recording)
        advanceTimeBy(60_000)
        settle()
        assertTrue(FeedbackEvent.CapReached in host.events)
        assertEquals(listOf("hello world"), host.inserted)
    }

    @Test fun maxSamplesPassedToCoreMatchesCap() = runTest {
        val c = controller()
        c.toggle(false)
        assertEquals(300L * 16_000, core.lastConfig!!.maxSamples)
        c.cancel()
    }

    @Test fun noMicPermissionAsksForItInsteadOfRecording() = runTest {
        host.micGranted = false
        val c = controller()
        c.toggle(false)
        assertEquals(DictationState.Ready, c.state.value)
        assertTrue(FeedbackEvent.NeedMicPermission in host.events)
        assertEquals(0, audio.starts)
    }

    @Test fun engineUnavailableIsAnErrorStateNotACrash() = runTest {
        val c = controller(c = null, err = "libmurmur_ffi.so missing")
        c.toggle(false)
        assertEquals(DictationState.Error(ErrorKind.EngineUnavailable("libmurmur_ffi.so missing")), c.state.value)
        assertEquals(0, audio.starts)
    }

    /** A core that is still loading until [loading] goes false (EngineHolder.current() while Loading). */
    private fun TestScope.loadingController(state: () -> Boolean): DictationController =
        DictationController(
            backgroundScope, audio, host,
            { if (state()) throw dev.murmur.core.CoreException("Loading the synthetic model…", dev.murmur.core.CoreException.KIND_LOADING) else core },
            StandardTestDispatcher(testScheduler),
        ) { currentTime }.also { it.onFieldFocusChanged(true) }

    @Test fun aStillLoadingModelShowsLoadingNotAnEngineError() = runTest {
        val c = loadingController { true }
        c.toggle(false)
        assertEquals(DictationState.Error(ErrorKind.EngineLoading("Loading the synthetic model…")), c.state.value)
        assertEquals(listOf("Loading the synthetic model…"), host.loadingNotices)
        assertEquals(0, audio.starts)
    }

    @Test fun theLoadingStateClearsItselfOnceTheModelIsReady() = runTest {
        var loading = true
        val c = loadingController { loading }
        c.toggle(false)
        loading = false
        c.engineSettled(failure = null)
        assertEquals("back to normal without a tap", DictationState.Ready, c.state.value)
    }

    @Test fun aLoadFailureTurnsTheLoadingStateIntoTheRealError() = runTest {
        val c = loadingController { true }
        c.toggle(false)
        c.engineSettled(failure = "Speech model file is missing")
        assertEquals(DictationState.Error(ErrorKind.EngineUnavailable("Speech model file is missing")), c.state.value)
    }

    @Test fun engineSettledLeavesOtherStatesAlone() = runTest {
        val c = controller()
        c.engineSettled(failure = "boom")
        assertEquals(DictationState.Ready, c.state.value)
        c.toggle(false)
        c.engineSettled(failure = null)
        assertTrue(c.state.value is DictationState.Recording)
    }

    @Test fun eachTapWhileLoadingChecksAgainAndStartsOnceReady() = runTest {
        var loading = true
        val c = loadingController { loading }
        c.toggle(false)
        advanceTimeBy(600)
        c.toggle(false)
        assertEquals("the second tap says it is still loading too", 2, host.loadingNotices.size)
        assertTrue(c.state.value is DictationState.Error)
        loading = false
        advanceTimeBy(600)
        c.toggle(false)
        assertTrue(c.state.value is DictationState.Recording)
    }

    @Test fun losingTheFieldWhileLoadingHidesTheLoadingBubble() = runTest {
        val c = loadingController { true }
        c.toggle(false)
        c.onFieldFocusChanged(false)
        assertEquals(DictationState.Idle, c.state.value)
    }

    @Test fun micStartFailureCancelsSession() = runTest {
        audio.startOk = false
        val c = controller()
        c.toggle(false)
        assertEquals(DictationState.Error(ErrorKind.MicUnavailable), c.state.value)
    }

    @Test fun processingTimeoutAfter20sIsFailedToTranscribe() = runTest {
        val hung = HangingCore(core)
        host.keepRetry = true
        // A hung native commit blocks a real thread; the controller must abandon it, not wait.
        val c = controller(c = hung, dispatcher = kotlinx.coroutines.Dispatchers.IO)
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false)
        advanceTimeBy(20_001)
        runCurrent()
        assertEquals(DictationState.Error(ErrorKind.FailedToTranscribe), c.state.value)
        assertTrue(hung.cancelled)
        // D241: it goes to History as a failure, with its reason, instead of nowhere.
        val row = host.history.single().first
        assertEquals(dev.murmur.core.CommitStatus.ERROR to "It took too long.", row.status to row.fallbackReason)
        assertEquals("kept for Retry", 16_000, host.recordings.single()!!.pcm.size)
        assertEquals("its length", 1_000L, row.timings.audioMs)
        hung.release.complete(Unit)
    }

    @Test fun cancelDuringProcessingDropsTheLateResult() = runTest {
        val hung = HangingCore(core)
        val c = controller(c = hung, dispatcher = kotlinx.coroutines.Dispatchers.IO)
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false)
        runCurrent()
        assertTrue(c.state.value is DictationState.Processing)
        c.cancel()
        assertTrue(hung.cancelled)
        assertEquals(DictationState.Ready, c.state.value)
        Thread.sleep(50) // let the IO-thread commit return
        settle()
        assertTrue(host.inserted.isEmpty())
        assertEquals(DictationState.Ready, c.state.value)
    }

    @Test fun focusLossWhileRecordingKeepsRecordingAndEndsIdle() = runTest {
        val c = controller()
        c.toggle(false); audio.speak()
        c.onFieldFocusChanged(false)
        assertTrue(c.state.value is DictationState.Recording)
        advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(DictationState.Idle, c.state.value)
    }

    @Test fun levelFollowsAudio() = runTest {
        val c = controller()
        c.toggle(false)
        audio.sink!!.invoke(ShortArray(1600) { 100 }, 1600)
        audio.sink!!.invoke(ShortArray(1600) { 20000 }, 1600)
        assertEquals(1f, c.level.value, 0.01f)
        c.cancel()
        assertEquals(0f, c.level.value, 0f)
    }

    // ---- live preview + silence hints (leading-silence threshold, partials) ----

    private fun silence(ms: Int) { repeat(ms / 100) { audio.sink?.invoke(ShortArray(1600), 1600) } }

    @Test fun partialsArePolledWhileRecordingAndClearedOnSubmit() = runTest {
        host.config = host.config.copy(partialIntervalMs = 1000)
        val c = controller()
        c.toggle(false); audio.speak()
        core.partialText = "hello wor"
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        assertEquals("hello wor", c.partial.value)
        advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(null, c.partial.value)
    }

    @Test fun partialsNotPolledWhenPreviewOff() = runTest {
        val c = controller()
        c.toggle(false); audio.speak()
        core.partialText = "hello"
        advanceTimeBy(2_000); runCurrent()
        assertEquals(null, c.partial.value)
        c.cancel()
    }

    @Test fun cancelClearsPartial() = runTest {
        host.config = host.config.copy(partialIntervalMs = 1000)
        val c = controller()
        c.toggle(false); audio.speak(); core.partialText = "abc"
        advanceTimeBy(1_000); runCurrent()
        c.cancel()
        assertEquals(null, c.partial.value)
    }

    @Test fun threeSecondsOfLeadingSilenceShowsCantHearYou() = runTest {
        val c = controller()
        c.toggle(false)
        silence(2_900)
        assertEquals(null, c.hint.value)
        silence(200)
        assertEquals(DictationHint.NoSpeechYet, c.hint.value)
        audio.speak(200)
        assertEquals(null, c.hint.value)
        c.cancel()
    }

    @Test fun emptyResultShowsNoSpeechDetectedThenClears() = runTest {
        val c = controller()
        c.toggle(false); silence(1_000); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(DictationHint.NoSpeechDetected, c.hint.value)
        assertTrue(FeedbackEvent.NoSpeech in host.events)
        advanceTimeBy(DictationController.HINT_MS + 1); runCurrent()
        assertEquals(null, c.hint.value)
    }

    @Test fun newRecordingClearsOldHint() = runTest {
        val c = controller()
        c.toggle(false); silence(500); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(DictationHint.NoSpeechDetected, c.hint.value)
        advanceTimeBy(600)
        c.toggle(false)
        assertEquals(null, c.hint.value)
        c.cancel()
    }

    private fun TestScope.dictate(result: CommitResult): DictationController {
        val c = controller(ScriptedCore(core, result))
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        return c
    }

    @Test fun pastesSegmentsInOrderWithKeysAndBreakPause() = runTest {
        val r = CommitResult(
            dev.murmur.core.CommitStatus.FORMATTED, finalText = "@foo{{TAB}} bar", pressEnter = true, plainText = "@foo bar",
            segments = listOf(
                dev.murmur.core.PasteSegment.Text("@foo"), dev.murmur.core.PasteSegment.Key(dev.murmur.core.PasteKey.TAB),
                dev.murmur.core.PasteSegment.Text(" bar"), dev.murmur.core.PasteSegment.Key(dev.murmur.core.PasteKey.BREAK),
                dev.murmur.core.PasteSegment.Key(dev.murmur.core.PasteKey.ENTER),
            ),
        )
        val c = dictate(r)
        assertEquals("press_enter is not acted on twice", listOf("@foo", "<Tab>", " bar", "<Enter>"), host.inserted)
        assertEquals("the edit watch knows Enter was sent", listOf(Triple("@foo bar", host.context, true)), host.insertedFor)
        assertEquals(DictationState.Ready, c.state.value)
        assertTrue(host.history.single().second)
    }

    @Test fun failedRunReportsTheRemainingText() = runTest {
        host.insertOk = false
        val r = CommitResult(
            dev.murmur.core.CommitStatus.RAW_TRANSCRIPT, finalText = "a{{BREAK}}b",
            segments = listOf(dev.murmur.core.PasteSegment.Text("a"), dev.murmur.core.PasteSegment.Key(dev.murmur.core.PasteKey.BREAK), dev.murmur.core.PasteSegment.Text("b")),
        )
        val c = dictate(r)
        assertEquals(DictationState.Error(ErrorKind.FailedToPaste("ab")), c.state.value)
    }

    @Test fun onlyFillerShowsItsOwnHint() = runTest {
        val c = dictate(CommitResult(dev.murmur.core.CommitStatus.EMPTY, emptyReason = "only_filler"))
        assertEquals(DictationHint.OnlyFiller, c.hint.value)
        assertTrue(host.inserted.isEmpty())
    }

    @Test fun aCleanupTimeoutHintsOnceAfterTheInsert() = runTest {
        fun r(why: String) = CommitResult(dev.murmur.core.CommitStatus.RAW_TRANSCRIPT, finalText = "Send it.", fallbackReason = why)
        val c = dictate(r("llm_error: provider_error"))
        assertEquals("no hint for other failures", null, c.hint.value)
        assertTrue(host.timeoutHintDue)
        val d = dictate(r("llm_timeout"))
        assertEquals(listOf("Send it.", "Send it."), host.inserted)
        assertEquals(DictationHint.CleanupTimedOut, d.hint.value)
        assertFalse(host.timeoutHintDue)
    }

    @Test fun aFailedCleanupEngineIsNamedAfterTheInsert() = runTest {
        // D167: no other engine stepped in, so the bar says which one failed.
        val c = dictate(CommitResult(dev.murmur.core.CommitStatus.RAW_TRANSCRIPT, finalText = "Send it.", fallbackReason = "llm_error: connect_failed", fallbackEngine = "server"))
        assertEquals(DictationHint.CleanupFailed("server"), c.hint.value)
        assertEquals("AI cleanup: the Murmur server failed — rules only", dev.murmur.bubble.PreviewContent.line(DictationState.Ready, null, c.hint.value, enabled = false)!!.text)
    }

    @Test fun aSpeechEngineFailureShowsTheSentenceNamingIt() = runTest {
        // D171: no fallback; the router's sentence names speech to text's engine.
        val sentence = "Speech to text is set to the Murmur server, which can't be reached."
        val c = dictate(CommitResult(dev.murmur.core.CommitStatus.ERROR, error = "server_unavailable: $sentence"))
        val s = c.state.value as DictationState.Error
        assertEquals(ErrorKind.EngineUnavailable(sentence), s.kind)
        assertEquals("D241: kept with the row", sentence, host.history.single().first.fallbackReason)
    }

    /** D241: an engine's own words (they may hold an address or text) are not kept, a plain reason is. */
    @Test fun anUnknownFailureKeepsAPlainReason() = runTest {
        dictate(CommitResult(dev.murmur.core.CommitStatus.ERROR, error = "http://user:pw@example.com said no"))
        assertEquals("The speech engine stopped with an error.", host.history.single().first.fallbackReason)
    }

    @Test fun bothTogglesOffIsAClearErrorAtStart() = runTest {
        val refusing = object : MurmurCore by core {
            override fun startSession(cfg: SessionConfig) = throw dev.murmur.core.CoreException("no_engine_enabled: both off", "no_engine_enabled")
            override fun startSessionInfo(cfg: SessionConfig) = startSession(cfg).let { dev.murmur.core.StartInfo() }
        }
        val c = controller(refusing)
        c.toggle(false)
        assertEquals(
            DictationState.Error(ErrorKind.EngineUnavailable(dev.murmur.core.RouterErrors.userMessage("no_engine_enabled", ""))),
            c.state.value,
        )
        // The mic opens before the (off-Main) start answers; a refused start closes it again.
        assertEquals(1, audio.starts)
        assertEquals(1, audio.stops)
        assertEquals(listOf(true, false), host.recordingActive)
    }

    // ---- Hands-free endpointing, live route, off-Main start, cancel ----

    @Test fun handsFreeSendsEndpointSilenceAndPushToTalkDoesNot() = runTest {
        val c = controller()
        c.toggle(hold = false)
        assertEquals(2000, core.lastConfig!!.endpointSilenceMs)
        c.cancel(); advanceTimeBy(600)
        c.toggle(hold = true)
        assertEquals(null, core.lastConfig!!.endpointSilenceMs)
    }

    @Test fun endpointReachedRunsTheNormalFinishPath() = runTest {
        core.endpointAfterSamples = 16_000
        val c = controller()
        c.toggle(hold = false)
        audio.speak(500)
        advanceTimeBy(DictationController.PARTIAL_POLL_MS * 2); runCurrent()
        assertTrue("not yet", c.state.value is DictationState.Recording)
        audio.speak(600)
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        assertTrue(FeedbackEvent.StopSound in host.events)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
        assertEquals(DictationState.Ready, c.state.value)
    }

    @Test fun endpointIsIgnoredForPushToTalk() = runTest {
        core.endpointAfterSamples = 1
        val c = controller()
        c.toggle(hold = true)
        audio.speak(1000)
        advanceTimeBy(2_000); runCurrent()
        assertTrue(c.state.value is DictationState.Recording)
    }

    @Test fun liveRouteShownAtStartAndUpdatedOnFailover() = runTest {
        core.route = dev.murmur.core.SessionRoute("remote", server = "100.64.0.10:7313")
        val c = controller()
        c.toggle(false)
        assertEquals("start route before the first poll", "remote", c.route.value!!.engine)
        audio.speak(300)
        core.route = dev.murmur.core.SessionRoute("local", fallback = "disconnected")
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        assertEquals(dev.murmur.core.SessionRoute("local", fallback = "disconnected"), c.route.value)
        core.route = null // dead session mid-recording: keep the last label
        advanceTimeBy(DictationController.PARTIAL_POLL_MS + 1); runCurrent()
        assertEquals("local", c.route.value!!.engine)
        advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(null, c.route.value)
    }

    @Test fun cancelledCommitInsertsNothingAndLeavesNoHistory() = runTest {
        val cancelled = object : MurmurCore by core {
            override fun startSessionInfo(cfg: SessionConfig) = core.startSessionInfo(cfg)
            override fun commit() = CommitResult(dev.murmur.core.CommitStatus.ERROR, error = "cancelled")
        }
        val c = controller(cancelled)
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertTrue(host.inserted.isEmpty())
        assertTrue(host.history.isEmpty())
        assertEquals(DictationState.Ready, c.state.value)
    }

    /** StrictMode-style: the blocking start never runs on the caller's (Main) thread. */
    @Test fun sessionStartRunsOffTheCallerThreadAndKeepsEarlyAudio() = runTest {
        val caller = Thread.currentThread()
        val startThreads = java.util.Collections.synchronizedList(mutableListOf<Thread>())
        val gate = java.util.concurrent.CountDownLatch(1)
        core.onStart = { startThreads += Thread.currentThread(); gate.await(5, java.util.concurrent.TimeUnit.SECONDS) }
        val pool = java.util.concurrent.Executors.newSingleThreadExecutor()
        val io = pool.asCoroutineDispatcherForTest()
        try {
            val c = DictationController(
                backgroundScope, audio, host, { core }, StandardTestDispatcher(testScheduler), SessionCap(), { currentTime }, io,
            ).also { it.onFieldFocusChanged(true) }
            c.toggle(false)
            assertTrue("recording while the start connects", c.state.value is DictationState.Recording)
            audio.speak(500) // captured before the session exists
            gate.countDown()
            val until = System.currentTimeMillis() + 5_000
            while (core.samplesPushed < 8_000 && System.currentTimeMillis() < until) { runCurrent(); Thread.sleep(5) }
            assertEquals("early frames replayed", 8_000, core.samplesPushed)
            assertTrue(startThreads.isNotEmpty() && startThreads.none { it === caller })
            audio.speak(200)
            assertEquals(11_200, core.samplesPushed)
        } finally { pool.shutdownNow() }
    }

    /** The guard itself: an inline (Main) start is reported, the IO start is not. */
    @Test fun blockingCallGuardFlagsAStartOnTheCallerThread() = runTest {
        val caller = Thread.currentThread()
        val violations = java.util.Collections.synchronizedList(mutableListOf<String>())
        dev.murmur.core.BlockingCalls.isMainThread = { Thread.currentThread() === caller }
        dev.murmur.core.BlockingCalls.onViolation = { violations += it }
        val pool = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            controller().toggle(false) // Unconfined start = on the caller thread
            assertEquals(listOf("startSession"), violations.toList())
            violations.clear()
            core.cancel()
            val ioStarts = java.util.concurrent.atomic.AtomicInteger()
            core.onStart = { ioStarts.incrementAndGet() }
            val c = DictationController(
                backgroundScope, FakeAudio(), host, { core }, StandardTestDispatcher(testScheduler), SessionCap(), { currentTime },
                pool.asCoroutineDispatcherForTest(),
            ).also { it.onFieldFocusChanged(true) }
            c.toggle(false)
            val until = System.currentTimeMillis() + 5_000
            while (ioStarts.get() == 0 && System.currentTimeMillis() < until) Thread.sleep(5)
            assertEquals(1, ioStarts.get())
            assertTrue(violations.toList().toString(), violations.isEmpty())
        } finally {
            pool.shutdownNow()
            dev.murmur.core.BlockingCalls.isMainThread = { false }
            dev.murmur.core.BlockingCalls.onViolation = {}
        }
    }

    @Test fun cancelWhileStartingCancelsTheLateSession() = runTest {
        val gate = java.util.concurrent.CountDownLatch(1)
        core.onStart = { gate.await(5, java.util.concurrent.TimeUnit.SECONDS) }
        val pool = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            val c = DictationController(
                backgroundScope, audio, host, { core }, StandardTestDispatcher(testScheduler), SessionCap(), { currentTime },
                pool.asCoroutineDispatcherForTest(),
            ).also { it.onFieldFocusChanged(true) }
            c.toggle(false)
            c.cancel()
            assertEquals(DictationState.Ready, c.state.value)
            gate.countDown()
            val until = System.currentTimeMillis() + 5_000
            while (core.lastConfig == null && System.currentTimeMillis() < until) Thread.sleep(5)
            Thread.sleep(50); runCurrent()
            assertFalse("late session cancelled", core.pushAudio(ShortArray(10), 10))
            advanceTimeBy(600); c.toggle(false); runCurrent()
            assertTrue(c.state.value is DictationState.Recording)
        } finally { pool.shutdownNow() }
    }

    @Test fun focusMovedDuringProcessingInsertsNothingUntilPaste() = runTest {
        host.target = InsertTarget.CHANGED
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertTrue(host.inserted.isEmpty())
        assertTrue(FeedbackEvent.TargetChanged in host.events)
        assertEquals(DictationState.Error(ErrorKind.FailedToPaste("hello world")), c.state.value)
        assertFalse(host.history.single().second)
        c.pasteRetry(); settle()
        assertEquals("explicit Paste goes into the field focused now", listOf("hello world"), host.inserted)
    }

    /** 41-word dictation lost on target_changed: the text always stays recoverable. */
    @Test fun targetChangedKeepsTheTextRecoverable() = runTest {
        host.target = InsertTarget.CHANGED
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(listOf("hello world" to "target_changed"), host.notInserted)
        assertEquals("history keeps the text", "hello world", host.history.single().first.historyText)
        // Dismissing the bubble or starting the next dictation must not be the only copy.
        c.dismissError()
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals(1, host.notInserted.size)
    }

    @Test fun failedPasteAndProtectedTargetAlsoKeepTheTextRecoverable() = runTest {
        host.insertOk = false
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(listOf("hello world" to "paste_failed"), host.notInserted)
        host.notInserted.clear(); host.insertOk = true
        host.target = InsertTarget.PROTECTED; host.explicitTarget = InsertTarget.PROTECTED
        advanceTimeBy(600); c.dismissError()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(listOf("hello world" to "target_protected"), host.notInserted)
    }

    @Test fun insertedOrEmptyDictationsAreNotOffered() = runTest {
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        advanceTimeBy(600)
        c.toggle(false); advanceTimeBy(600); c.toggle(false); settle() // silence → EMPTY
        assertTrue(host.notInserted.isEmpty())
    }

    /** D35: the recording goes with the History row, styled bucket included. */
    @Test fun aDictationKeepsItsRecordingForRetry() = runTest {
        host.keepRetry = true
        host.context = FieldContext(appId = "com.example.notes", appCategory = "document")
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        val rec = host.recordings.single()!!
        assertEquals(16_000, rec.pcm.size)
        assertEquals("document", rec.appCategory)
    }

    @Test fun noRecordingWhenOffOrForAProtectedTarget() = runTest {
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(listOf<Recording?>(null), host.recordings)
        host.keepRetry = true
        host.target = InsertTarget.PROTECTED; host.explicitTarget = InsertTarget.PROTECTED
        advanceTimeBy(600)
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals("target_protected", host.outcomes.last())
        assertEquals(null, host.recordings.last())
    }

    /** D35: the recording runs again with the settings active now; nothing is inserted. */
    @Test fun retryRerunsTheRecordingWithTheSettingsActiveNow() = runTest {
        val c = controller()
        host.config = SessionConfig(languages = listOf("de"))
        core.transcript = "hallo welt"
        val ctx = FieldContext(appId = "com.example.mail", appCategory = "email")
        val out = c.retry(ShortArray(16_000) { 3000 }, ctx)
        assertEquals("hallo welt", (out as RetryOutcome.Done).result.historyText)
        assertEquals("de", core.lastConfig!!.languages.single())
        assertEquals(null, core.lastConfig!!.endpointSilenceMs)
        assertEquals(ctx, core.lastContext)
        assertEquals(16_000, core.samplesPushed)
        assertTrue("never inserts", host.inserted.isEmpty())
        assertTrue("no new History row from the controller", host.history.isEmpty())
        assertEquals(DictationState.Ready, c.state.value)
        assertFalse(c.retrying)
    }

    @Test fun theCrossDropsARetryOnTheBubble() = runTest {
        val c = controller()
        core.onStart = { assertTrue("${c.state.value}", c.state.value is DictationState.Processing); c.cancel() }
        assertEquals(RetryOutcome.Failed("Cancelled"), c.retry(ShortArray(16_000) { 3000 }, null, onBubble = true))
        assertEquals("no error, no text", DictationState.Ready, c.state.value)
        assertFalse(c.retrying)
    }

    /** The place that failed depends on the language, also when no engine was there to start on. */
    @Test fun aFailedRetrySaysWhatItWasSentAs() = runTest {
        val c = controller(c = null)
        host.config = SessionConfig(languages = listOf("he"))
        assertEquals("he", (c.retry(ShortArray(16_000) { 3000 }, null) as RetryOutcome.Failed).language)
    }

    @Test fun retryWaitsItsTurnAndSaysWhy() = runTest {
        val c = controller()
        assertEquals(RetryOutcome.Failed(dev.murmur.data.RetryLogic.EMPTY), c.retry(ShortArray(16_000), null))
        assertEquals(RetryOutcome.Failed(dev.murmur.data.RetryLogic.GONE), c.retry(ShortArray(0), null))
        c.toggle(false)
        assertEquals(RetryOutcome.Failed(dev.murmur.data.RetryLogic.BUSY), c.retry(ShortArray(16_000) { 3000 }, null))
        c.cancel()
    }

    /** blank_asr diagnostics: the core's VAD speech + peak level reach the D21 trace. */
    @Test fun traceCarriesSpeechAndPeakFromTheResult() = runTest {
        val r = CommitResult(
            dev.murmur.core.CommitStatus.EMPTY, emptyReason = "blank_asr",
            timings = dev.murmur.core.Timings(audioMs = 3800, speechMs = 1200, peakDbfs = -31),
        )
        val c = controller(ScriptedCore(core, r))
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        val t = host.traces.single()
        assertEquals(1200L, t.speechMs)
        assertEquals(-31, t.peakDbfs)
    }

    /** Debug "WAV as microphone": the trace names the audio source the dictation ran on. */
    @Test fun traceNamesTheAudioSource() = runTest {
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        audio.label = "wav"
        advanceTimeBy(600); c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertEquals(listOf("mic", "wav"), host.traces.map { it.source })
    }

    /** History stores why a dictation did not go in (HistoryPages.reason reads it). */
    @Test fun historyGetsTheInsertOutcome() = runTest {
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        host.target = InsertTarget.CHANGED
        advanceTimeBy(600); c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        c.dismissError(); host.target = InsertTarget.OK; host.insertOk = false
        advanceTimeBy(600); c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        c.dismissError(); host.insertOk = true
        advanceTimeBy(600); c.toggle(false); advanceTimeBy(600); c.toggle(false); settle() // silence
        assertEquals(listOf("inserted", "target_changed", "paste_failed", "empty"), host.outcomes)
        assertEquals(listOf(true, false, false, false), host.history.map { it.second })
    }

    /** The notification copies exactly what History saved (line breaks included), not the bare text runs. */
    @Test fun notInsertedTextIsTheHistoryText() = runTest {
        host.target = InsertTarget.CHANGED
        val r = CommitResult(
            dev.murmur.core.CommitStatus.FORMATTED, finalText = "1. eggs{{BREAK}}2. milk", plainText = "1. eggs\n2. milk",
            segments = listOf(dev.murmur.core.PasteSegment.Text("1. eggs"), dev.murmur.core.PasteSegment.Key(dev.murmur.core.PasteKey.BREAK), dev.murmur.core.PasteSegment.Text("2. milk")),
        )
        dictate(r)
        assertEquals(listOf("1. eggs\n2. milk" to "target_changed"), host.notInserted)
        assertEquals(host.history.single().first.historyText, host.notInserted.single().first)
    }

    /** History → "Insert with the bubble": arms the bubble's ✓ insert with a saved text. */
    @Test fun offerInsertArmsTheBubblePasteIntoTheFieldFocusedNow() = runTest {
        val c = controller()
        assertTrue(c.offerInsert("saved text"))
        assertEquals(DictationState.Error(ErrorKind.FailedToPaste("saved text")), c.state.value)
        assertTrue("nothing typed until ✓", host.inserted.isEmpty())
        host.target = InsertTarget.CHANGED // explicit paste goes where the user is now
        c.pasteRetry(); settle()
        assertEquals(listOf("saved text"), host.inserted)
        assertEquals(DictationState.Ready, c.state.value)
    }

    @Test fun offerInsertNeverInterruptsADictationOrTakesBlankText() = runTest {
        val c = controller()
        assertFalse(c.offerInsert("   "))
        c.toggle(false)
        assertFalse(c.offerInsert("saved text"))
        assertTrue(c.state.value is DictationState.Recording)
    }

    @Test fun offerInsertNeverTypesIntoAProtectedField() = runTest {
        host.explicitTarget = InsertTarget.PROTECTED
        val c = controller()
        assertTrue(c.offerInsert("saved text"))
        c.pasteRetry(); settle()
        assertTrue(host.inserted.isEmpty())
        assertTrue(FeedbackEvent.TargetProtected in host.events)
    }

    @Test fun protectedFieldIsNeverInsertedEvenOnPaste() = runTest {
        host.target = InsertTarget.PROTECTED
        host.explicitTarget = InsertTarget.PROTECTED
        val c = controller()
        c.toggle(false); audio.speak(); advanceTimeBy(600); c.toggle(false); settle()
        assertTrue(FeedbackEvent.TargetProtected in host.events)
        c.pasteRetry(); settle()
        assertTrue(host.inserted.isEmpty())
        assertTrue(c.state.value is DictationState.Error)
    }

    @Test fun micErrorSubmitsWhatWasHeardAndIgnoresLateFrames() = runTest {
        val c = controller()
        c.toggle(false); audio.speak(500)
        val sink = audio.sink!!
        audio.onError!!.invoke(); runCurrent()
        assertTrue(FeedbackEvent.MicLost in host.events)
        assertTrue(c.state.value is DictationState.Processing || c.state.value == DictationState.Ready)
        val before = core.samplesPushed
        sink(ShortArray(1600) { 3000 }, 1600) // tail of the dead capture thread
        assertEquals(before, core.samplesPushed)
        settle()
        assertEquals(listOf("hello world"), host.inserted)
    }
}

/** A core whose commit blocks until [release] — simulates a hung ASR worker. */
class HangingCore(private val inner: FakeMurmurCore) : MurmurCore by inner {
    val release = CompletableDeferred<Unit>()
    @Volatile var cancelled = false
    override fun commit(): CommitResult {
        kotlinx.coroutines.runBlocking { release.await() }
        return inner.commit()
    }
    override fun cancel() { cancelled = true; release.complete(Unit); inner.cancel() }
}

/** Returns [result] from commit (after the inner fake has seen the audio). */
class ScriptedCore(private val inner: FakeMurmurCore, private val result: CommitResult) : MurmurCore by inner {
    override fun commit(): CommitResult { inner.commit(); return result }
}

private fun java.util.concurrent.ExecutorService.asCoroutineDispatcherForTest() = asCoroutineDispatcher()
