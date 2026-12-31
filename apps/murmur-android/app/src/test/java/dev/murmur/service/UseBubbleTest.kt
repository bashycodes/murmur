package dev.murmur.service

import android.Manifest
import android.app.Notification
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.TextView
import dev.murmur.AccessibilityBridge
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.audio.AudioSwitch
import dev.murmur.bubble.BubbleButton
import dev.murmur.bubble.BubblePositioner
import dev.murmur.bubble.PreviewContent
import dev.murmur.core.CommitResult
import dev.murmur.core.CommitStatus
import dev.murmur.core.FakeMurmurCore
import dev.murmur.core.ModelConfig
import dev.murmur.core.RouteInfo
import dev.murmur.core.Timings
import dev.murmur.data.Carousel
import dev.murmur.data.DevSettings
import dev.murmur.data.FailReason
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.LoadSet
import dev.murmur.data.Retention
import dev.murmur.data.SettingsPages
import dev.murmur.debug.InsertOutcome
import dev.murmur.session.AudioSource
import dev.murmur.session.DictationController
import dev.murmur.session.DictationState
import dev.murmur.session.DictationState.ErrorKind
import dev.murmur.session.Recording
import dev.murmur.ui.EnginesActivity
import dev.murmur.ui.FunctionsPage
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.util.ReflectionHelpers
import java.io.File
import java.time.Duration
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The bubble in use, on the real service with the mock engine: the recording row, a hold, an engine error's list, and
 * the one-time hint. Draws the error's steps to app/build/reports/screens/ux-bubble/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w390dp-h844dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class UseBubbleTest : LiveBubble() {
    private companion object { const val WHY = "Can't reach the Murmur server." }

    @Before fun ready() {
        shadowOf(ctx).grantPermissions(Manifest.permission.RECORD_AUDIO)
        app.settings.save(app.settings.load().copy(mockEngine = true, retention = Retention.KEEP, retryAudioKeep = 5, carousel = Carousel()))
        app.dev.save(DevSettings.defaults().copy(host = "murmur.example.com", functions = mapOf(Fn.SPEECH to Engine.SERVER)))
    }

    @After fun forget() {
        app.history.clear(); app.lastRoute.value = null
        app.failures.clear(Engine.SERVER)
        app.settings.bubblePosition.save(BubblePositioner.Saved(BubblePositioner.Side.RIGHT, BubblePositioner.DEFAULT_Y_INDEX))
        app.settings.save(app.settings.load().copy(mockEngine = false, carousel = Carousel(), language = dev.murmur.data.Settings().language))
    }

    private val MurmurService.controller get() = field<DictationController>(this, "controller")
    private val MurmurService.now get() = controller.state.value
    private val MurmurService.atRest get() = now == DictationState.Idle || now == DictationState.Ready

    /** Work on other threads (the engine, History) that ends on this one. */
    private fun until(what: String, done: () -> Boolean) {
        val end = System.currentTimeMillis() + 10_000
        while (!done()) { check(System.currentTimeMillis() < end) { "never: $what" }; Thread.sleep(5); looper.idle() }
    }

    /** A tap [x] px into the bubble, whose buttons are where it last drew them. */
    private fun tapBubble(s: MurmurService, x: Float? = null) {
        val v = s.overlay.view; val r = v.rootView
        r.measure(0, 0); r.layout(0, 0, r.measuredWidth, r.measuredHeight)
        r.draw(Canvas(Bitmap.createBitmap(r.width, r.height, Bitmap.Config.ARGB_8888)))
        val t = SystemClock.uptimeMillis()
        for (a in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val e = MotionEvent.obtain(t, t, a, x ?: (v.width / 2f), v.height / 2f, 0); v.dispatchTouchEvent(e); e.recycle()
        }
        looper.idle()
    }

    // ---- the recording row ----

    private fun record(s: MurmurService) {
        looper.idleFor(Duration.ofMillis(600)) // two starts can't be closer
        healthy(s); s.state(DictationState.Ready)
        field<AudioSwitch>(s, "audio").arm(object : AudioSource {
            override fun start(onFrame: (ShortArray, Int) -> Unit): Boolean { onFrame(ShortArray(1600) { 3000 }, 1600); return true }
            override fun stop() = Unit
        })
        healthy(s); s.state(DictationState.Ready)
        tapBubble(s)
        assertTrue("${s.now}", s.now is DictationState.Recording)
    }

    @Test fun everythingButTheCrossStopsAndTypesDockedLeftAndRight() {
        for (side in BubblePositioner.Side.entries) {
            app.settings.bubblePosition.save(BubblePositioner.Saved(side, 35))
            val s = start()
            until("engine") { app.engine.state.value is EngineHolder.State.Ready }
            record(s); looper.idleFor(Duration.ofMillis(600))
            val w = s.overlay.view.run { measure(0, 0); measuredWidth }; val button = 56 * ctx.resources.displayMetrics.density
            val cross = if (side == BubblePositioner.Side.LEFT) w - button / 2 else button / 2
            tapBubble(s, cross)
            assertTrue("$side, ✕: ${s.now}", s.atRest)
            for (x in listOf(2f, button * 1.2f, w / 2f, w - button * 1.2f, w - 2f)) {
                if (kotlin.math.abs(x - cross) <= button / 2) continue
                record(s); looper.idleFor(Duration.ofMillis(600))
                tapBubble(s, x)
                assertTrue("$side at $x of $w: ${s.now}", s.now !is DictationState.Recording)
                until("typed") { s.now !is DictationState.Processing }
                assertTrue("$side at $x: heard, not dropped: ${s.now}", (s.now as? DictationState.Error)?.kind.let { it is ErrorKind.CommandAnswer || it is ErrorKind.FailedToPaste })
            }
            service!!.destroy(); service = null
        }
    }

    /** The second tap of a double tap lands where the resting tile was: on ✓, whichever edge it is docked to. */
    @Test fun aDoubleTapStartsAndNeitherStopsNorDrops() {
        for (side in BubblePositioner.Side.entries) {
            app.settings.bubblePosition.save(BubblePositioner.Saved(side, 35))
            val s = start()
            until("engine") { app.engine.state.value is EngineHolder.State.Ready }
            healthy(s); s.state(DictationState.Ready)
            val tile = centre(s.overlay.view).first
            record(s)
            val v = s.overlay.view
            v.rootView.measure(0, 0)
            val w = v.measuredWidth
            val left = lp(v).x + (v.rootView.measuredWidth - w) / 2f
            assertTrue("$side: the tile is in the row", tile - left in 0f..w.toFloat())
            looper.idleFor(Duration.ofMillis(300))
            for (x in listOf(tile - left, 2f, w - 2f)) { tapBubble(s, x); assertTrue("$side at $x: ${s.now}", s.now is DictationState.Recording) }
            looper.idleFor(Duration.ofMillis(300)); tapBubble(s, tile - left)
            assertTrue("$side: ${s.now}", s.now !is DictationState.Recording)
            until("typed") { (s.now as? DictationState.Error)?.kind != null }
            service!!.destroy(); service = null
        }
    }

    @Test fun longWordsDoNotMoveTheRow() {
        val s = start()
        s.state(DictationState.Recording(false, 0))
        val before = lp(s.overlay.view).run { x to y }
        s.overlay.renderPreview(PreviewContent.Line("many words ".repeat(12), dim = false))
        assertNotNull(s.said())
        assertEquals(before, lp(s.overlay.view).run { x to y })
    }

    // ---- a hold ----

    private fun hold(s: MurmurService): List<String>? {
        val v = s.overlay.view; val t = SystemClock.uptimeMillis()
        fun touch(a: Int) { val e = MotionEvent.obtain(t, SystemClock.uptimeMillis(), a, 20f, 20f, 0); v.dispatchTouchEvent(e); e.recycle() }
        touch(MotionEvent.ACTION_DOWN)
        looper.idleFor(Duration.ofMillis(ViewConfiguration.getLongPressTimeout() + 50L))
        val items = s.overlay.wheelSession?.items?.map { it.label }
        touch(MotionEvent.ACTION_UP); looper.idle()
        return items
    }

    @Test fun withEveryItemOffAHoldOffersCopyLastOrNothing() {
        app.settings.save(app.settings.load().copy(carousel = Carousel(hidden = Carousel.BUILT_IN.toSet())))
        val s = start()
        healthy(s); s.state(DictationState.Ready)
        assertNull("no dictation yet", hold(s))
        assertNull(org.robolectric.shadows.ShadowToast.getLatestToast())
        MurmurService::class.java.getDeclaredField("lastText").apply { isAccessible = true }.set(s, "Oat milk")
        assertEquals(listOf("Copy last"), hold(s))
        app.settings.save(app.settings.load().copy(carousel = Carousel(hidden = setOf(Carousel.READ_ALOUD, Carousel.COPY_LAST))))
        s.state(DictationState.Idle)
        assertEquals("items on, but they need a text field", listOf("Copy last"), hold(s))
        keyguard.setKeyguardLocked(true)
        assertNull("locked", hold(s))
    }

    // ---- an engine error ----

    private fun host(s: MurmurService) = field<DictationController.Host>(s.controller, "host")

    /** A dictation the server didn't take; its recording is kept unless [kept] is false. */
    private fun fail(s: MurmurService, reason: String = FailReason.OTHER, kept: Boolean = true, error: ErrorKind = ErrorKind.EngineUnavailable(WHY)) {
        healthy(s)
        val rows = app.historyRevision.value
        host(s).recordHistory(
            CommitResult(CommitStatus.ERROR, error = WHY, timings = Timings(audioMs = 1_000), fallbackReason = reason),
            false, "com.example.notes", InsertOutcome.ERROR, Recording(ShortArray(16_000) { 3000 }, null).takeIf { kept }, null, null,
        )
        until("saved") { app.historyRevision.value > rows }
        s.state(DictationState.Error(error))
    }

    private fun list(s: MurmurService) = s.overlay.pickView?.let { walk(it).filterIsInstance<TextView>().map { t -> t.text.toString() } }
    private fun pick(s: MurmurService, label: String) {
        val row = walk(s.overlay.pickView!!).first { it is TextView && it.text.toString() == label }
        generateSequence<View>(row) { it.parent as? View }.first { it.isClickable }.performClick(); looper.idle()
    }

    @Test fun anErrorsListHasEachRowOnlyWhereItHelps() {
        val s = start()
        fail(s); tapBubble(s)
        assertEquals(listOf(WHY, "Try again", "Use this phone", "Open Murmur server settings"), list(s))
        walk(s.overlay.pickView!!).first { it.contentDescription == "Close" }.performClick(); looper.idle()
        assertNull(list(s)); assertEquals(DictationState.Idle, s.now)

        fail(s, kept = false); tapBubble(s)
        assertEquals("no recording", listOf(WHY, "Use this phone", "Open Murmur server settings"), list(s))
        s.state(DictationState.Ready); assertNull("gone with the error", list(s))

        app.settings.save(app.settings.load().copy(mockEngine = false))
        fail(s); tapBubble(s)
        assertEquals("nothing on this phone transcribes", listOf(WHY, "Try again", "Open Murmur server settings"), list(s))
        pick(s, "Open Murmur server settings")
        assertEquals(EnginesActivity::class.java.name, shadowOf(ctx).nextStartedActivity.component!!.className)
        assertNull(list(s))

        app.dev.save(app.dev.load().copy(functions = mapOf(Fn.SPEECH to Engine.DEVICE)))
        s.state(DictationState.Error(ErrorKind.EngineUnavailable("The speech model is missing.")))
        tapBubble(s)
        assertEquals(listOf("The speech model is missing.", "Try again", "Open Speech to text settings"), list(s))
        pick(s, "Open Speech to text settings")
        assertEquals(Fn.SPEECH, FunctionsPage.fnOf(shadowOf(ctx).nextStartedActivity))
    }

    /** No answer in time, or an engine error without a name. */
    @Test fun aDictationThatWasNotTranscribedListsTheSame() {
        val s = start()
        fail(s, FailReason.TIMEOUT, error = ErrorKind.FailedToTranscribe); tapBubble(s)
        assertEquals("one slow answer says nothing about the place", listOf("Not transcribed. It took too long.", "Try again", "Open Murmur server settings"), list(s))
        s.state(DictationState.Ready)
        fail(s, error = ErrorKind.FailedToTranscribe); tapBubble(s)
        assertEquals(listOf("Not transcribed. ${FailReason.OTHER}", "Try again", "Use this phone", "Open Murmur server settings"), list(s))
    }

    private val sentAs get() = ((app.engine.state.value as EngineHolder.State.Ready).core as FakeMurmurCore).lastConfig?.languages

    /** Dictated and failed in [spoken]; the setting (or the keyboard) says [now] by the time of the tap. */
    private fun failedIn(spoken: String, now: String = "en"): MurmurService {
        app.dev.save(app.dev.load().copy(functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER)))
        val s = start()
        until("engine") { app.engine.state.value is EngineHolder.State.Ready }
        speak(spoken); host(s).sessionConfig()
        fail(s); speak(now); tapBubble(s)
        return s
    }
    private fun speak(language: String) = app.settings.save(app.settings.load().copy(language = language))

    @Test fun tryAgainIsInTheLanguageThatWasSpoken() {
        val s = failedIn("he")
        pick(s, "Try again")
        until("the text") { offered(s) != null }
        assertEquals(listOf("he"), sentAs)
        assertEquals(mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER), app.dev.load().functions)
    }

    /** An English and a Hebrew model on this phone, and fake engines for them; [onBuilt] sees each. */
    private inner class TwoModels(val onBuilt: (LoadSet, FakeMurmurCore) -> Unit = { _, _ -> }) {
        val built = CopyOnWriteArrayList<Pair<LoadSet, FakeMurmurCore>>()
        fun holds(set: LoadSet) = (app.engine.state.value as? EngineHolder.State.Ready)?.core.let { c -> c != null && c === built.last().second && built.last().first == set }
        fun use(block: TwoModels.() -> Unit) {
            val dir = File(app.engine.hebrewDir(), "example-hebrew").apply { mkdirs() }
            for (n in listOf("encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt")) java.io.RandomAccessFile(File(dir, n), "rw").use { it.setLength(2_000_000) }
            File(dir, dev.murmur.data.HebrewModels.ENGINE_FILE).writeText("""{"engine":"parakeet","title":"Example Hebrew"}""")
            val english = File(app.engine.modelsDir(), "ggml-example.en.bin").apply { writeText("x") }
            app.settings.hebrewModelPath = dir.path; app.settings.modelPath = english.path
            app.settings.save(app.settings.load().copy(mockEngine = false))
            val engine = app.engine
            ReflectionHelpers.setField(app, "engine", EngineHolder(app, builder = { set ->
                FakeMurmurCore("The oat milk is in the fridge").let { built += set to it; onBuilt(set, it); EngineHolder.State.Ready(it, "fake") }
            }))
            try { block() } finally {
                service?.destroy(); service = null
                app.engine.unload(); ReflectionHelpers.setField(app, "engine", engine)
                app.settings.hebrewModelPath = null; app.settings.modelPath = null; dir.deleteRecursively(); english.delete()
            }
        }
    }

    /** The phone holds the English model by then: the retry loads the Hebrew one, and what is dictated next gets its own again. */
    @Test fun useThisPhoneLoadsTheModelOfTheLanguageThatWasSpoken() = TwoModels().use {
        val s = failedIn("he")
        until("the English model") { app.engine.ensureLanguage(); holds(LoadSet.Default) }
        val before = built.size
        pick(s, "Use this phone")
        assertEquals(mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.DEVICE), app.dev.load().functions)
        until("the text") { offered(s) != null }
        assertEquals("no other model first", LoadSet.Language("he"), built[before].first)
        assertEquals(listOf(LoadSet.Language("he") to listOf("he")), built.mapNotNull { (set, core) -> core.lastConfig?.let { set to it.languages } })
        until("the next one's model") { holds(LoadSet.Default) }
        record(s)
        until("the start, on its own thread") { built.last().second.lastConfig != null }
        assertEquals(listOf("en"), built.last().second.lastConfig?.languages)
        assertTrue(holds(LoadSet.Default))
    }

    /** However a retry on this phone ends, the next dictation gets its own model. */
    @Test fun aRetryThatGivesNoTextLeavesNoModelBehind() {
        for (end in listOf("✕", "an error", "a timeout")) {
            val stuck = CountDownLatch(1)
            TwoModels { set, core ->
                if (set != LoadSet.Default) core.shapeResult = { r -> if (end != "an error") stuck.await(); r.copy(status = CommitStatus.ERROR, error = "It broke.") }
            }.use {
                try {
                    val s = failedIn("he")
                    pick(s, "Use this phone")
                    if (end != "an error") {
                        until("$end: at work") { s.now is DictationState.Processing && built.last().second.samplesPushed > 0 }
                        assertEquals("he", app.retryLoad)
                        // A cancelled core ends its commit; one that hangs is given up.
                        if (end == "✕") { s.controller.cancel(); stuck.countDown() } else looper.idleFor(Duration.ofMillis(DictationController.RETRY_TIMEOUT_MS))
                    }
                    until("$end: over") { s.now !is DictationState.Processing && app.retrying.value.isEmpty() }
                    assertNull(end, app.retryLoad)
                    until("$end: the next one's model") { holds(LoadSet.Default) }
                } finally { stuck.countDown() }
            }
        }
    }

    /** A retry that starts just as a model loads, and is over before it is loaded: the engine has the model it says it has. */
    @Test fun aRetryDuringALoadDoesNotLeaveItsModelToTheNextDictation() = TwoModels().use {
        speak("en")
        app.dev.save(app.dev.load().copy(functions = mapOf(Fn.SPEECH to Engine.DEVICE)))
        val starts = AtomicBoolean(true); val loaded = CopyOnWriteArrayList<ModelConfig>()
        val engine = EngineHolder(
            app, loader = { cfg -> loaded += cfg; app.retryLoad = null; FakeMurmurCore("Oat milk") }, opener = { _, local -> local ?: FakeMurmurCore("Oat milk") },
            // Asked between the choice of the model and its load.
            decodingProbe = { if (starts.getAndSet(false)) app.retryLoad = "he"; null },
        )
        try {
            engine.ensureLoaded()
            until("loaded") { engine.state.value is EngineHolder.State.Ready }
            assertFalse(starts.get())
            assertEquals("the English model", listOf<String?>(null), loaded.map { it.loadLanguage })
        } finally { app.retryLoad = null; engine.unload() }
    }

    /** What the keyboard is set to by now says nothing of the dictation that failed. */
    @Test fun useThisPhoneIsForTheLanguageThatWasSpoken() = TwoModels().use {
        assertTrue("Use this phone" !in list(failedIn("fr", now = "en"))!!)
        service!!.destroy(); service = null
        val s = failedIn("en", now = "fr")
        pick(s, "Use this phone")
        assertEquals(Engine.DEVICE, app.dev.load().functions[Fn.SPEECH])
        until("the text") { offered(s) != null }
        assertEquals(listOf("en"), built.last { it.second.lastConfig != null }.second.lastConfig?.languages)
    }

    /** A plugin or the side button does nothing over a retry at work, which can still be tried again. */
    @Test fun aStartDuringARetryKeepsTryAgain() {
        val s = failedIn("he")
        val core = (app.engine.state.value as EngineHolder.State.Ready).core as FakeMurmurCore
        val stuck = CountDownLatch(1)
        core.shapeResult = { r -> stuck.await(); r.copy(status = CommitStatus.ERROR, error = "It broke.") }
        try {
            pick(s, "Try again")
            until("at work") { s.now is DictationState.Processing && core.samplesPushed > 0 }
            s.startPlugin("example"); send(MurmurService.ACTION_DICTATE)
            assertTrue("${s.now}", s.now is DictationState.Processing)
        } finally { stuck.countDown() }
        until("an end") { s.now is DictationState.Error }
        core.shapeResult = null
        tapBubble(s)
        assertTrue("${list(s)}", "Try again" in list(s)!!)
        pick(s, "Try again")
        until("the text") { offered(s) != null }
        assertEquals("still in its language", listOf("he"), sentAs)
    }

    private fun offered(s: MurmurService) = ((s.now as? DictationState.Error)?.kind as? ErrorKind.FailedToPaste)?.also { assertTrue(it.show) }?.text

    @Test fun useThisPhoneMovesThePlaceAndOffersTheText() {
        val s = start()
        fail(s); tapBubble(s); pick(s, "Use this phone")
        assertEquals(Engine.DEVICE, app.dev.load().functions[Fn.SPEECH])
        assertNull(app.failures.speech.value)
        until("at work") { s.now is DictationState.Processing || offered(s) != null }
        until("the text") { offered(s) != null }
        assertEquals("the card shows it", offered(s), s.said()!!.text.toString())
        until("saved") { app.history.recent().single().status != CommitStatus.ERROR.name }
        assertEquals(offered(s), app.history.recent().single().finalText)
    }

    @Test fun aTextThatComesWhileLockedIsNotShown() {
        val s = start()
        fail(s); tapBubble(s)
        keyguard.setKeyguardLocked(true)
        pick(s, "Use this phone")
        until("an end") { (s.now as? DictationState.Error)?.kind is ErrorKind.FailedToPaste }
        assertEquals(ctx.getString(R.string.toast_paste_failed_tap), s.said()!!.text.toString())
    }

    @Test fun tryAgainThatFailsShowsTheNewError() {
        val s = start()
        until("engine") { app.engine.state.value is EngineHolder.State.Ready }
        fail(s)
        // Nothing heard in it this time.
        val id = app.history.recent().single().id
        app.history.recordAudio(id, ShortArray(16_000), 5)
        tapBubble(s); pick(s, "Try again")
        until("an end") { s.now !is DictationState.Processing && (s.now as? DictationState.Error)?.kind != ErrorKind.EngineUnavailable(WHY) }
        assertEquals(ErrorKind.EngineUnavailable(dev.murmur.data.RetryLogic.EMPTY), (s.now as DictationState.Error).kind)
        assertEquals(CommitStatus.ERROR.name, app.history.recent().single().status)
    }

    // ---- a text that was not typed in ----

    /** The field in front takes a text only while [takes]. */
    private class Field(var takes: Boolean) : AccessibilityBridge {
        val typed = mutableListOf<String>()
        override suspend fun insertTextAndVerify(text: String): Boolean { if (takes) typed += text; return takes }
        override suspend fun sendKey(key: dev.murmur.core.PasteKey) = true
        override fun captureFieldContext() = null
        override fun onDictationActive(active: Boolean) = Unit
    }

    /** ✓, ⧉ or ✕ of the bubble that offers a text. */
    private fun tap(s: MurmurService, b: BubbleButton) {
        healthy(s)
        val d = ctx.resources.displayMetrics.density
        tapBubble(s, (28 + 60 * listOf(BubbleButton.PASTE, BubbleButton.COPY, BubbleButton.DISMISS).indexOf(b)) * d)
    }

    private fun outcomes() = app.history.recent().associate { it.finalText to it.insertOutcome }

    /** Dictated, but [text] did not go in; tapped before History has it when [wait] is false. */
    private fun notTyped(s: MurmurService, text: String, wait: Boolean = true) {
        val rows = app.historyRevision.value
        host(s).recordHistory(CommitResult(CommitStatus.RAW_TRANSCRIPT, asrText = text, finalText = text, route = RouteInfo("local")), false, "com.example.notes", InsertOutcome.PASTE_FAILED)
        if (wait) until("saved") { app.historyRevision.value > rows }
        s.state(DictationState.Error(ErrorKind.FailedToPaste(text)))
    }

    private fun withField(takes: Boolean = true, block: Field.(MurmurService) -> Unit) {
        val f = Field(takes); app.accessibility = f
        try { f.block(start()) } finally { app.accessibility = null }
    }

    @Test fun theTickMarksTheTextAsTypedAndCopyAndTheCrossDoNot() = withField { s ->
        notTyped(s, "Oat milk"); tap(s, BubbleButton.COPY)
        assertEquals("Oat milk", ctx.getSystemService(android.content.ClipboardManager::class.java).primaryClip!!.getItemAt(0).text.toString())
        s.state(DictationState.Ready)
        notTyped(s, "Rye bread"); tap(s, BubbleButton.DISMISS)
        assertTrue("${s.now}", s.atRest)
        takes = false
        notTyped(s, "Green tea"); tap(s, BubbleButton.PASTE)
        assertTrue("${s.now}", s.now is DictationState.Error)
        Thread.sleep(50); looper.idle()
        assertEquals(setOf(InsertOutcome.PASTE_FAILED), outcomes().values.toSet())
        takes = true
        val rows = app.historyRevision.value
        tap(s, BubbleButton.PASTE)
        until("screens are told") { app.historyRevision.value > rows }
        assertEquals(listOf("Green tea"), typed)
        assertEquals(mapOf("Oat milk" to InsertOutcome.PASTE_FAILED, "Rye bread" to InsertOutcome.PASTE_FAILED, "Green tea" to InsertOutcome.INSERTED), outcomes())
    }

    @Test fun aTickBeforeHistoryHasTheTextMarksItToo() = withField { s ->
        notTyped(s, "Oat milk", wait = false); tap(s, BubbleButton.PASTE)
        until("marked") { outcomes()["Oat milk"] == InsertOutcome.INSERTED }
    }

    /** History › "Insert with the bubble" for an older one. */
    @Test fun aLaterInsertFromHistoryMarksItsOwnRow() = withField { s ->
        notTyped(s, "Oat milk"); s.state(DictationState.Ready)
        notTyped(s, "Rye bread"); s.state(DictationState.Ready)
        val id = app.history.recent().single { it.finalText == "Oat milk" }.id
        s.onStartCommand(android.content.Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_OFFER_INSERT).putExtra(MurmurService.EXTRA_HISTORY_ID, id), 0, 3)
        until("offered") { s.now is DictationState.Error }
        tap(s, BubbleButton.PASTE)
        until("marked") { outcomes()["Oat milk"] == InsertOutcome.INSERTED }
        assertEquals(InsertOutcome.PASTE_FAILED, outcomes()["Rye bread"])
    }

    @Test fun theTextOfARetryIsMarkedToo() = withField { s ->
        fail(s); tapBubble(s); pick(s, "Use this phone")
        until("the text") { offered(s) != null }
        until("saved") { app.history.recent().single().status != CommitStatus.ERROR.name }
        tap(s, BubbleButton.PASTE)
        until("marked") { outcomes().values.single() == InsertOutcome.INSERTED }
        assertEquals(outcomes().keys.toList(), typed)
    }

    @Test fun aFailedPasteSaysWhatToTap() {
        val s = start()
        s.state(DictationState.Error(ErrorKind.FailedToPaste("Oat milk")))
        assertEquals(ctx.getString(R.string.toast_paste_failed_tap), s.said()!!.text.toString())
    }

    @Test fun theLongestDictationSaysWhereToAllowLonger() {
        val s = start()
        ReflectionHelpers.callInstanceMethod<Any>(s, "limitNotification")
        val n = notes.allNotifications.single { it.extras.getString(Notification.EXTRA_TITLE) == "Stopped at ${app.settings.load().capMinutes} minutes" }
        assertEquals("Stopped at 1 minute", ctx.resources.getQuantityString(R.plurals.notif_limit_open_title, 1, 1))
        assertEquals("Tap to allow longer.", n.extras.getString(Notification.EXTRA_TEXT))
        assertEquals(SettingsPages.Page.ADVANCED.name, shadowOf(n.contentIntent).savedIntent.getStringExtra(SettingsActivity.EXTRA_PAGE))
    }

    // ---- the hint ----

    /** [n] more dictations that were typed. */
    private fun type(s: MurmurService, n: Int) = repeat(n) {
        val rows = app.historyRevision.value
        host(s).recordHistory(CommitResult(CommitStatus.RAW_TRANSCRIPT, asrText = "Oat milk", finalText = "Oat milk", route = RouteInfo("local")), true, "com.example.notes", InsertOutcome.INSERTED)
        until("saved") { app.historyRevision.value > rows }
    }

    @Test fun theHoldHintShowsOnceAfterTheThirdDictation() {
        val s = start()
        healthy(s); s.state(DictationState.Ready)
        type(s, 2); assertNull(s.said())
        type(s, 1); assertEquals(PreviewContent.HOLD_FOR_MORE, s.said()!!.text.toString())
        looper.idleFor(Duration.ofSeconds(7)); healthy(s); assertNull(s.said())
        type(s, 1); assertNull("once", s.said())
    }

    @Test fun someoneWhoOpenedTheWheelNeverSeesIt() {
        val s = start()
        healthy(s); s.state(DictationState.Ready)
        assertNotNull(hold(s))
        type(s, 4); assertNull(s.said())
    }

    // ---- pictures ----

    private fun draw(look: String, dark: Boolean, font: Float = 1f) {
        RuntimeEnvironment.setFontScale(font)
        try {
            val s = start()
            fail(s); tapBubble(s)
            shot(s, "error-1-list-$look", dark)
            pick(s, "Use this phone"); until("the text") { offered(s) != null }
            shot(s, "error-2-result-$look", dark)
            s.state(DictationState.Recording(false, SystemClock.elapsedRealtime()))
            shot(s, "recording-docked-right-$look", dark)
        } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun drawLight() = draw("light", dark = false)
    @Test fun drawDark() = draw("dark", dark = true)
    @Config(qualifiers = "w360dp-h640dp-xhdpi") @Test fun drawLargest() = draw("dark-largest", dark = true, font = 2f)
}
