package dev.murmur

import dev.murmur.core.CoreException
import dev.murmur.core.FakeMurmurCore
import dev.murmur.core.MurmurCore
import dev.murmur.core.MurmurCoreLoader
import dev.murmur.core.ModelConfig
import dev.murmur.core.AsrEngine
import dev.murmur.core.ParakeetDecoding
import dev.murmur.data.LoadSet
import dev.murmur.data.LoadedAsr
import dev.murmur.core.CommitResult
import dev.murmur.core.FieldContext
import dev.murmur.core.SessionConfig
import dev.murmur.server.Slot
import dev.murmur.session.AudioSource
import dev.murmur.session.DictationController
import dev.murmur.session.FeedbackEvent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assume.assumeTrue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * D37 language switch while a model loads: the engine builds run through [EngineHolder]'s test
 * seams (a fake core per route, each held at a latch), so the real load sequencing is exercised.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class EngineHolderTest {
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())

    @Volatile private var want: LoadSet = LoadSet.Language("he")
    private val gates = ConcurrentHashMap<String, CountDownLatch>()
    private val built = CopyOnWriteArrayList<String>()
    private val cores = ConcurrentHashMap<String, FakeMurmurCore>()
    /** Per build: was every earlier engine already let go of when it started (one model in RAM)? */
    private val othersFreedAtStart = ConcurrentHashMap<String, Boolean>()

    private fun key(set: LoadSet) = when (set) {
        LoadSet.Default -> "default"
        is LoadSet.Language -> set.code
        LoadSet.Both -> "both"
    }

    /** Load 3: `releaseKeptLlm` calls. */
    private val releases = java.util.concurrent.atomic.AtomicInteger()
    private val loader = object : MurmurCoreLoader {
        override fun loadModels(cfg: ModelConfig): MurmurCore = error("the builder seam loads")
        override fun releaseKeptLlm() { releases.incrementAndGet() }
    }

    /** Load 3: every `keepLlm` call, as (engine, was it still loaded). */
    private fun keeps() = cores.flatMap { (k, c) -> c.keepLlmCalls.map { k to it } }

    /** The next build of [k] fails (the speech model did not load). */
    private val failing = ConcurrentHashMap.newKeySet<String>()

    private fun holder(decodingProbe: (() -> ParakeetDecoding?)? = null) = EngineHolder(app, loader = loader, setProbe = { want }, decodingProbe = decodingProbe, builder = { set ->
        val k = key(set)
        othersFreedAtStart[k] = cores.values.all { it.unloaded }
        built += k
        gates[k]?.await(5, TimeUnit.SECONDS)
        if (failing.remove(k)) EngineHolder.State.Failed("no $k model", "model_not_found")
        else {
            val c = FakeMurmurCore(k, hasLlm = true)
            cores[k] = c
            EngineHolder.State.Ready(c, "fake $k", asr = LoadedAsr(AsrEngine.WHISPER, "$k.bin"))
        }
    })

    private fun waitFor(what: String, cond: () -> Boolean) {
        val until = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (!cond()) {
            if (System.nanoTime() > until) fail("timed out waiting for $what")
            Thread.sleep(5)
        }
    }

    private fun loadingMessage(h: EngineHolder): String {
        try { h.current() } catch (e: CoreException) {
            assertEquals(CoreException.KIND_LOADING, e.kind)
            return e.message!!
        }
        fail("engine is not loading"); throw AssertionError()
    }

    @Test fun aLoadingEngineSaysWhichModelWithTheLoadingKind() {
        gates["he"] = CountDownLatch(1)
        val h = holder()
        h.ensureLoaded()
        waitFor("hebrew build") { "he" in built }
        assertEquals(EngineHolder.HEBREW_LOADING, loadingMessage(h))
        gates["he"]!!.countDown()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
    }

    @Test fun switchingToEnglishWhileTheHebrewModelLoadsLoadsTheDefaultModelNext() {
        gates["he"] = CountDownLatch(1)
        gates["default"] = CountDownLatch(1)
        val h = holder()
        h.ensureLoaded()
        waitFor("hebrew build") { "he" in built }

        want = LoadSet.Default // the keyboard switched to English
        h.ensureLanguage()
        assertEquals("names the model the dictation now needs", EngineHolder.DEFAULT_LOADING, loadingMessage(h))

        gates["he"]!!.countDown()
        waitFor("default build") { "default" in built }
        assertTrue("the Hebrew engine was let go of before the default one loads", othersFreedAtStart["default"]!!)
        assertTrue("still loading, never Ready with the Hebrew model", h.state.value is EngineHolder.State.Loading)
        assertEquals(EngineHolder.DEFAULT_LOADING, loadingMessage(h))

        gates["default"]!!.countDown()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        assertEquals("fake default", (h.state.value as EngineHolder.State.Ready).description)
        assertEquals(listOf("he", "default"), built.toList())
    }

    @Test fun switchingBackBeforeTheLoadEndsKeepsTheModelLoading() {
        gates["he"] = CountDownLatch(1)
        val h = holder()
        h.ensureLoaded()
        waitFor("hebrew build") { "he" in built }
        want = LoadSet.Default; h.ensureLanguage()
        want = LoadSet.Language("he"); h.ensureLanguage()
        assertEquals(EngineHolder.HEBREW_LOADING, loadingMessage(h))
        gates["he"]!!.countDown()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        assertEquals("fake he", (h.state.value as EngineHolder.State.Ready).description)
        assertEquals(listOf("he"), built.toList())
    }

    /**
     * D68: the dictionary's first word changes the Parakeet search: one reload of the same model
     * set, keeping the on-device LLM (like a language switch); an edit that keeps the search
     * reloads nothing.
     */
    @Test fun aDecodingChangeReloadsOnceAndKeepsTheLlm() {
        want = LoadSet.Default
        var decoding: ParakeetDecoding? = ParakeetDecoding.GREEDY
        val h = holder(decodingProbe = { decoding })
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        h.ensureLanguage() // a dictionary edit that keeps the search
        assertEquals(listOf("default"), built.toList())
        val first = cores["default"]!!

        decoding = ParakeetDecoding.BEAM // the first word was added
        h.ensureLanguage()
        waitFor("reloaded") { built.size == 2 && h.state.value is EngineHolder.State.Ready }
        assertEquals("the old engine's LLM was kept while it was loaded", listOf(true), first.keepLlmCalls.toList())
        assertTrue(first.unloaded)
        h.ensureLanguage()
        assertEquals(listOf("default", "default"), built.toList())
    }

    /** D68: a dictionary save never frees the core under a running dictation; the switch waits for it to end. */
    @Test fun aDictionaryChangeWaitsForTheDictationToEnd() {
        want = LoadSet.Default
        var decoding: ParakeetDecoding? = ParakeetDecoding.GREEDY
        val h = holder(decodingProbe = { decoding })
        val first: FakeMurmurCore
        app.dictationBusy.value = true // before the load ends: right after it, the engine is checked once more
        try {
            h.ensureLoaded()
            waitFor("ready") { h.state.value is EngineHolder.State.Ready }
            first = cores["default"]!!
            decoding = ParakeetDecoding.BEAM
            h.dictionaryChanged()
            Thread.sleep(200)
            assertEquals("no reload while dictating", listOf("default"), built.toList())
            assertFalse(first.unloaded)
            assertSame(first, (h.state.value as EngineHolder.State.Ready).core)
        } finally {
            app.dictationBusy.value = false
        }
        waitFor("reloaded after the dictation") { built.size == 2 && h.state.value is EngineHolder.State.Ready }
        assertTrue(first.unloaded)
        assertEquals(listOf(true), first.keepLlmCalls.toList())
    }

    /** The same for a new model: a download or an import ends whenever it does. */
    @Test fun aNewModelWaitsForTheDictationToEnd() {
        want = LoadSet.Default
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        val first = cores["default"]!!
        val new = File(app.filesDir, "new.bin")
        app.dictationBusy.value = true
        try {
            h.dictateWith(Slot.STT_WHISPER, new)
            assertEquals("the next dictation's", new.absolutePath, app.settings.modelPath)
            Thread.sleep(200)
            assertEquals("no reload while dictating", listOf("default"), built.toList())
            assertFalse(first.unloaded)
        } finally {
            app.dictationBusy.value = false
        }
        waitFor("reloaded after the dictation") { built.size == 2 && h.state.value is EngineHolder.State.Ready }
        assertTrue(first.unloaded)
    }

    @Test fun withBothLoadedAKeyboardSwitchNeverReloadsAndTogglingReloadsOnce() {
        want = LoadSet.Both
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        // A switch to English and back: the wanted set stays both, so nothing reloads.
        repeat(3) { h.ensureLanguage() }
        assertEquals(listOf("both"), built.toList())
        assertTrue(h.state.value is EngineHolder.State.Ready)
        // "Keep both languages loaded" turned off with the keyboard on Hebrew: one reload, to the Hebrew model.
        want = LoadSet.Language("he")
        h.ensureLanguage()
        waitFor("hebrew build") { (h.state.value as? EngineHolder.State.Ready)?.description == "fake he" }
        h.ensureLanguage()
        assertEquals(listOf("both", "he"), built.toList())
    }

    /**
     * D58 + D54: with both languages kept loaded, a keyboard switch while recording re-runs the
     * recording in the stop language on the loaded engine: the real [EngineHolder.ensureLanguage]
     * path, and no load.
     */
    @Test fun withBothLoadedAStopLanguageSwitchReRunsWithoutALoad() {
        want = LoadSet.Both
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        var keyboard = listOf("en")
        var sink: ((ShortArray, Int) -> Unit)? = null
        val inserted = CopyOnWriteArrayList<String>()
        val host = object : DictationController.Host {
            override fun feedback(e: FeedbackEvent) = Unit
            override suspend fun insert(text: String): Boolean { inserted += text; return true }
            override fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?) = Unit
            override fun hasMicPermission() = true
            override fun captureContext(): FieldContext? = null
            override fun sessionConfig() = SessionConfig(languages = listOf("en"))
            override fun onRecordingActive(active: Boolean) = Unit
            override fun followsKeyboard() = true
            override fun stopLanguage() = DictationController.StopLanguage(keyboard, "keyboard")
            override fun prepareStopLanguage() = h.ensureLanguage()
        }
        val mic = object : AudioSource {
            override fun start(onFrame: (ShortArray, Int) -> Unit): Boolean { sink = onFrame; return true }
            override fun stop() { sink = null }
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val c = DictationController(scope, mic, host, { h.current() }, Dispatchers.IO, now = System::currentTimeMillis)
            c.onFieldFocusChanged(true)
            c.toggle(hold = true)
            repeat(10) { sink?.invoke(ShortArray(1600) { 3000 }, 1600) }
            keyboard = listOf("he")
            c.release()
            waitFor("inserted") { inserted.isNotEmpty() }
            assertEquals(listOf("both"), inserted.toList())
            assertEquals("no load", listOf("both"), built.toList())
            assertEquals(listOf("he"), cores["both"]!!.lastConfig!!.languages)
        } finally {
            scope.cancel()
        }
    }

    @Test fun aLowMemoryUnloadReloadsBothModelsAtTheNextLoad() {
        want = LoadSet.Both
        gates["both"] = CountDownLatch(1)
        val h = holder()
        h.ensureLoaded()
        waitFor("both build") { "both" in built }
        assertEquals(EngineHolder.BOTH_LOADING, loadingMessage(h))
        gates["both"]!!.countDown()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        h.unload() // MurmurService.onTrimMemory
        assertTrue(cores["both"]!!.unloaded)
        h.ensureLoaded()
        waitFor("ready again") { h.state.value is EngineHolder.State.Ready }
        assertEquals(listOf("both", "both"), built.toList())
    }

    @Test fun aSwitchFromTheReadyHebrewModelNamesTheDefaultModel() {
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        gates["default"] = CountDownLatch(1)
        want = LoadSet.Default
        h.ensureLanguage()
        waitFor("default build") { "default" in built }
        assertEquals(EngineHolder.DEFAULT_LOADING, loadingMessage(h))
        gates["default"]!!.countDown()
        waitFor("ready") { (h.state.value as? EngineHolder.State.Ready)?.description == "fake default" }
    }

    @Test fun aLanguageSwitchKeepsTheLlmOfTheEngineItFrees() {
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        assertEquals("a first load keeps nothing", emptyList<Pair<String, Boolean>>(), keeps())
        want = LoadSet.Default
        h.ensureLanguage()
        waitFor("default ready") { (h.state.value as? EngineHolder.State.Ready)?.description == "fake default" }
        // The Hebrew engine's own LLM, kept while it was still loaded; what the load did not take is freed after it.
        assertEquals(listOf("he" to true), keeps())
        assertEquals(1, releases.get())
        assertTrue(cores["he"]!!.unloaded)
    }

    @Test fun aFailedLoadLeavesTheKeptLlmForTheRetry() {
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        failing += "default"
        want = LoadSet.Default
        h.ensureLanguage()
        waitFor("failed") { h.state.value is EngineHolder.State.Failed }
        assertEquals("still kept for the retry", 0, releases.get())
        h.ensureLoaded() // retry
        waitFor("default ready") { (h.state.value as? EngineHolder.State.Ready)?.description == "fake default" }
        assertEquals(1, releases.get())
    }

    @Test fun aLowMemoryUnloadFreesAKeptLlm() {
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        failing += "default"
        want = LoadSet.Default
        h.ensureLanguage()
        waitFor("failed") { h.state.value is EngineHolder.State.Failed }
        h.unload() // MurmurService.onTrimMemory
        waitFor("released") { releases.get() == 1 }
    }

    @Test fun aLowMemoryUnloadOrASettingsReloadKeepsNoLlm() {
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        h.unload() // MurmurService.onTrimMemory
        h.ensureLoaded()
        waitFor("ready again") { h.state.value is EngineHolder.State.Ready }
        h.reload() // a model or developer setting changed
        waitFor("reloaded") { built.size == 3 && h.state.value is EngineHolder.State.Ready }
        assertEquals(emptyList<Pair<String, Boolean>>(), keeps())
        assertEquals(0, releases.get())
    }

    // ---- D55: a dictation records while the engine loads ----

    /** Runs [LoadWait.await] off the test thread, so the builds' latches can be released meanwhile. */
    private fun startWaiting(w: dev.murmur.session.LoadWait) =
        kotlinx.coroutines.CoroutineScope(Dispatchers.Default).async { withTimeout(5_000) { w.await() } }

    /** A holder whose one build returns [ready] once [gates]"x" opens. */
    private fun holderBuilding(ready: () -> EngineHolder.State) = EngineHolder(app, loader = loader, setProbe = { want }, builder = {
        built += "x"
        gates["x"]?.await(5, TimeUnit.SECONDS)
        ready()
    })

    @Test fun aWaitIsOfferedWhileLoadingAndRightAfterButNotForAFailedLoad() {
        val h = holder()
        gates["he"] = CountDownLatch(1)
        h.ensureLoaded()
        waitFor("hebrew build") { "he" in built }
        assertEquals(EngineHolder.HEBREW_LOADING, h.loadWait()!!.label)
        gates["he"]!!.countDown()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        // The load ended between the dictation's "still loading" and its wait: picked up at once.
        val got = runBlocking { h.loadWait()!!.await() }
        assertEquals(cores["he"], got.core)
        failing += "he"
        h.reload()
        waitFor("failed") { h.state.value is EngineHolder.State.Failed }
        assertNull("a failed load is refused as before", h.loadWait())
    }

    @Test fun aDictationWaitingForTheLoadGetsThePhoneEngineOnceLoaded() {
        gates["he"] = CountDownLatch(1)
        val h = holder()
        h.ensureLoaded()
        waitFor("hebrew build") { "he" in built }
        val got = startWaiting(h.loadWait()!!)
        Thread.sleep(50)
        assertTrue("waits for the load", got.isActive)
        gates["he"]!!.countDown()
        val engine = runBlocking { got.await() }
        assertEquals(cores["he"], engine.core)
        assertTrue("a phone model loaded: transcribed on the phone only", engine.phoneOnly)
    }

    @Test fun aLanguageSwitchDuringTheWaitHandsOverTheModelLoadedLast() {
        gates["he"] = CountDownLatch(1)
        gates["default"] = CountDownLatch(1)
        val h = holder()
        h.ensureLoaded()
        waitFor("hebrew build") { "he" in built }
        val got = startWaiting(h.loadWait()!!)
        want = LoadSet.Default
        h.ensureLanguage()
        gates["he"]!!.countDown()
        waitFor("default build") { "default" in built }
        Thread.sleep(50)
        assertTrue("never the dropped Hebrew engine", got.isActive)
        gates["default"]!!.countDown()
        val engine = runBlocking { got.await() }
        assertEquals(cores["default"], engine.core)
    }

    /**
     * D37 / D55: a load re-reads the keyboard when it ends, so a dictation that waits for the
     * default model while the keyboard switches to Hebrew is handed the Hebrew model (the
     * pre-D58 way a mid-recording switch changed the result; D58's stop read then agrees).
     */
    @Test fun keyboardSwitchedWhileARecordingWaitsGetsTheNewLanguagesModel() {
        want = LoadSet.Default
        gates["default"] = CountDownLatch(1)
        gates["he"] = CountDownLatch(1)
        val h = holder()
        h.ensureLoaded()
        waitFor("default build") { "default" in built }
        val got = startWaiting(h.loadWait()!!)
        want = LoadSet.Language("he") // the keyboard switched mid-recording
        gates["default"]!!.countDown()
        waitFor("hebrew build") { "he" in built }
        Thread.sleep(50)
        assertTrue("never the dropped default engine", got.isActive)
        gates["he"]!!.countDown()
        val engine = runBlocking { got.await() }
        assertEquals(cores["he"], engine.core)
    }

    @Test fun aFailedLoadFailsTheWait() {
        gates["he"] = CountDownLatch(1)
        failing += "he"
        val h = holder()
        h.ensureLoaded()
        waitFor("hebrew build") { "he" in built }
        val got = startWaiting(h.loadWait()!!)
        gates["he"]!!.countDown()
        val e = runBlocking { runCatching { got.await() }.exceptionOrNull() }
        assertEquals("no he model", (e as CoreException).message)
    }

    @Test fun aPlannedPhoneModelThatDidNotLoadFailsTheWaitInsteadOfUsingTheServer() {
        gates["x"] = CountDownLatch(1)
        // The router opened with the server only: the phone model the plan wanted failed to load.
        val h = holderBuilding { EngineHolder.State.Ready(FakeMurmurCore("x"), "server", clientNote = "No speech model imported.", localPlanned = true) }
        h.ensureLoaded()
        val got = startWaiting(h.loadWait()!!)
        gates["x"]!!.countDown()
        val e = runBlocking { runCatching { got.await() }.exceptionOrNull() }
        assertEquals("The phone speech model did not load: No speech model imported.", e?.message)
        assertEquals(dev.murmur.data.FailReason.NOT_LOADED, dev.murmur.data.FailReason.of(null, e?.message))
    }

    @Test fun theOnDemandRouteWaitsForTheRouterAndStartsOnItsNormalRoute() {
        gates["x"] = CountDownLatch(1)
        // D24 keep warm off, server first: no phone model loads before the router opens.
        val core = FakeMurmurCore("x")
        val h = holderBuilding {
            EngineHolder.State.Ready(core, "server → phone on demand", onDemandAsr = LoadedAsr(AsrEngine.WHISPER, "he.bin"))
        }
        h.ensureLoaded()
        val got = startWaiting(assertNotNullOf(h.loadWait()))
        gates["x"]!!.countDown()
        val engine = runBlocking { got.await() }
        assertEquals(core, engine.core)
        assertFalse("the server may take it", engine.phoneOnly)
    }

    @Test fun aWaitGivesUpAfterRepeatedUnloads() {
        // Every load ends unloaded (e.g. low memory): the wait restarts it a bounded number of times.
        val h = holderBuilding { EngineHolder.State.NotLoaded }
        gates["x"] = CountDownLatch(1)
        h.ensureLoaded()
        val got = startWaiting(h.loadWait()!!)
        gates["x"]!!.countDown()
        val e = runBlocking { runCatching { got.await() }.exceptionOrNull() }
        assertEquals("The speech model was unloaded while loading. Try again.", e?.message)
        assertEquals(1 + EngineHolder.MAX_LOAD_RESTARTS, built.size)
    }

    // ---- D265: one load at a time ----

    /** What a build reads when it starts, as the real one does the settings. */
    @Volatile private var setting = "old"
    /** The engine of each build, in order; build n ends once `ends[n]` opens. */
    private val loads = CopyOnWriteArrayList<FakeMurmurCore>()
    private var ends = emptyList<CountDownLatch>()
    private val running = java.util.concurrent.atomic.AtomicInteger()
    private val mostAtOnce = java.util.concurrent.atomic.AtomicInteger()

    /** A holder whose first load has started. */
    private fun loadingHolder(): EngineHolder {
        loads.clear(); setting = "old"; ends = List(3) { CountDownLatch(1) }
        return EngineHolder(app, loader = loader, setProbe = { want }, builder = {
            val c = FakeMurmurCore(setting, hasLlm = true)
            mostAtOnce.accumulateAndGet(running.incrementAndGet(), ::maxOf)
            val n = synchronized(loads) { loads += c; loads.size - 1 }
            ends[n].await(5, TimeUnit.SECONDS)
            running.decrementAndGet()
            EngineHolder.State.Ready(c, c.transcript)
        }).also { it.ensureLoaded(); waitFor("the first load") { loads.size == 1 } }
    }

    private fun waitForReady(h: EngineHolder, description: String) =
        waitFor("the $description engine") { running.get() == 0 && (h.state.value as? EngineHolder.State.Ready)?.description == description }

    private fun inMemory() = loads.filter { !it.unloaded }.map { it.transcript }

    @Test fun aReloadDuringALoadLeavesOneEngineWithTheNewSettings() {
        val h = loadingHolder()
        setting = "new"
        h.reload()
        assertTrue(h.state.value is EngineHolder.State.Loading)
        ends[0].countDown()
        waitFor("the second load") { loads.size == 2 }
        ends[1].countDown()
        waitForReady(h, "new")
        assertEquals("the first one was freed", listOf("new"), inMemory())
        assertEquals("loads at once", 1, mostAtOnce.get())
        assertEquals("a settings reload keeps no LLM", emptyList<Boolean>(), loads.flatMap { it.keepLlmCalls })
    }

    @Test fun anUnloadDuringALoadEndsUnloaded() {
        val h = loadingHolder()
        h.reload()
        h.unload()
        ends[0].countDown()
        waitFor("the engine freed") { h.state.value == EngineHolder.State.NotLoaded && loads.all { it.unloaded } }
        Thread.sleep(100)
        assertEquals("not loaded again", 1, loads.size)
        assertEquals(EngineHolder.State.NotLoaded, h.state.value)
        // The next one loads as ever.
        ends[1].countDown()
        h.ensureLoaded()
        waitForReady(h, "old")
        assertEquals(listOf("old"), inMemory())
    }

    /** By the service, or by a dictation that asks for the engine. */
    @Test fun anEngineNeededAgainDuringTheLoadStaysLoaded() {
        for (need in listOf<(EngineHolder) -> Unit>({ it.ensureLoaded() }, { loadingMessage(it) })) {
            val h = loadingHolder()
            h.unload()
            need(h)
            ends[0].countDown()
            waitForReady(h, "old")
            assertEquals("one load was enough", 1, loads.size)
            assertEquals(listOf("old"), inMemory())
        }
    }

    /** An unload that is taken back does not take back the reload before it, nor one after it. */
    @Test fun aReloadIsNotLostToAnUnload() {
        for (change in listOf<(EngineHolder) -> Unit>({ it.reload(); it.unload(); it.ensureLoaded() }, { it.unload(); it.reload() })) {
            val h = loadingHolder()
            setting = "new"
            change(h)
            ends.forEach { it.countDown() }
            waitForReady(h, "new")
            assertEquals(2, loads.size)
            assertEquals(listOf("new"), inMemory())
        }
    }

    @Test fun aDictationWaitsThroughAReloadForTheNewSettings() {
        val h = loadingHolder()
        val got = startWaiting(h.loadWait()!!)
        setting = "new"
        h.applyDevSettings(app.dev.load())
        ends[0].countDown()
        waitFor("the second load") { loads.size == 2 }
        Thread.sleep(50)
        assertTrue("never the first engine", got.isActive)
        ends[1].countDown()
        assertSame(loads[1], runBlocking { got.await() }.core)
    }

    /** A settings page, an organization setup whose network step ends, a download: whenever they come. */
    @Test fun aReloadUnderADictationWaitsForItsEndAndLoadsOnce() {
        val h = loadingHolder()
        ends.forEach { it.countDown() }
        waitForReady(h, "old")
        app.dictationBusy.value = true
        setting = "new"
        h.reload()
        h.applyDevSettings(app.dev.load())
        h.use(Slot.STT_WHISPER, File(app.filesDir, "new.bin"))
        Thread.sleep(100)
        assertEquals("the dictation's engine", listOf("old"), inMemory())
        assertSame(loads[0], h.current())
        app.dictationBusy.value = false
        waitForReady(h, "new")
        Thread.sleep(100)
        assertEquals("one load for all of them", 2, loads.size)
        assertEquals(listOf("new"), inMemory())
    }

    /** One of History's, which the dictation's state doesn't show; then a dictation. */
    @Test fun aSettingOrADictionaryChangeWaitsForARetry() {
        val h = loadingHolder()
        app.retrying.value = setOf(7)
        ends.forEach { it.countDown() }
        waitForReady(h, "old")
        setting = "new"; want = LoadSet.Default
        h.reload()
        h.dictionaryChanged()
        Thread.sleep(100)
        app.dictationBusy.value = true
        app.retrying.value = emptySet()
        Thread.sleep(100)
        assertEquals("their engine", listOf("old"), inMemory())
        app.dictationBusy.value = false
        waitForReady(h, "new")
        Thread.sleep(100)
        assertEquals(2, loads.size)
        assertEquals(listOf("new"), inMemory())
    }

    // ---- D265: the bubble is turned off ----

    @After fun bubbleOn() { app.settings.serviceStoppedByUser = false; app.dictationBusy.value = false; app.retrying.value = emptySet() }

    /** MurmurService's ACTION_STOP. */
    private fun stop(h: EngineHolder) { app.settings.serviceStoppedByUser = true; h.unload() }

    @Test fun aReloadAfterStopLoadsNothingUntilTheEngineIsNeeded() {
        val h = loadingHolder()
        ends.forEach { it.countDown() }
        waitForReady(h, "old")
        stop(h)
        setting = "new"
        h.reload()
        h.applyDevSettings(app.dev.load())
        Thread.sleep(100)
        assertEquals(EngineHolder.State.NotLoaded, h.state.value)
        assertEquals(1, loads.size)
        assertTrue(runCatching { h.current() }.exceptionOrNull() is CoreException) // a plugin's test, a share
        waitForReady(h, "new")
        setting = "newest"
        h.reload()
        assertEquals("nor is the one that was needed kept", emptyList<String>(), inMemory())
        Thread.sleep(100)
        assertEquals(2, loads.size)
    }

    @Test fun aReloadAfterStopDuringALoadDoesNotTakeTheUnloadBack() {
        val h = loadingHolder()
        stop(h)
        h.reload()
        ends.forEach { it.countDown() }
        waitFor("the engine freed") { h.state.value == EngineHolder.State.NotLoaded && loads.all { it.unloaded } }
        Thread.sleep(100)
        assertEquals(1, loads.size)
    }

    @Test fun aReloadThatWaitedForTheDictationDoesNotLoadAfterStop() {
        val h = loadingHolder()
        ends.forEach { it.countDown() }
        waitForReady(h, "old")
        app.dictationBusy.value = true
        h.use(Slot.STT_WHISPER, File(app.filesDir, "new.bin"))
        stop(h)
        app.dictationBusy.value = false
        Thread.sleep(100)
        assertEquals(EngineHolder.State.NotLoaded, h.state.value)
        assertEquals(1, loads.size)
    }

    @Test fun aReloadDuringAFailingLanguageSwitchFreesTheKeptLlm() {
        val h = holder()
        h.ensureLoaded()
        waitFor("ready") { h.state.value is EngineHolder.State.Ready }
        gates["default"] = CountDownLatch(1)
        failing += "default"
        want = LoadSet.Default
        h.ensureLanguage()
        waitFor("default build") { "default" in built }
        h.reload()
        gates["default"]!!.countDown()
        waitFor("default ready") { (h.state.value as? EngineHolder.State.Ready)?.description == "fake default" }
        waitFor("released") { releases.get() == 1 }
        assertEquals(listOf("he" to true), keeps())
    }

    private fun <T : Any> assertNotNullOf(v: T?): T { assertNotNull(v); return v!! }
}
