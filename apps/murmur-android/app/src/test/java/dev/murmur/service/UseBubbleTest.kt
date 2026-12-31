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
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.audio.AudioSwitch
import dev.murmur.bubble.BubblePositioner
import dev.murmur.bubble.PreviewContent
import dev.murmur.core.CommitResult
import dev.murmur.core.CommitStatus
import dev.murmur.core.FakeMurmurCore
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
import java.time.Duration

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
            until("engine") { app.engine.state.value is dev.murmur.EngineHolder.State.Ready }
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
            until("engine") { app.engine.state.value is dev.murmur.EngineHolder.State.Ready }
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

    private val sentAs get() = ((app.engine.state.value as dev.murmur.EngineHolder.State.Ready).core as FakeMurmurCore).lastConfig?.languages

    /** Dictated and failed in Hebrew; the setting (or the keyboard) says English by the time of the tap. */
    private fun failedInHebrew(): MurmurService {
        app.dev.save(app.dev.load().copy(functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER)))
        val s = start()
        until("engine") { app.engine.state.value is dev.murmur.EngineHolder.State.Ready }
        speak("he"); host(s).sessionConfig()
        fail(s); speak("en"); tapBubble(s)
        return s
    }
    private fun speak(language: String) = app.settings.save(app.settings.load().copy(language = language))

    @Test fun tryAgainIsInTheLanguageThatWasSpoken() {
        val s = failedInHebrew()
        pick(s, "Try again")
        until("the text") { offered(s) != null }
        assertEquals(listOf("he"), sentAs)
        assertEquals(mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER), app.dev.load().functions)
    }

    /** The phone holds the English model by then: the retry loads the Hebrew one, and what is dictated next gets its own again. */
    @Test fun useThisPhoneLoadsTheModelOfTheLanguageThatWasSpoken() {
        val dir = java.io.File(app.engine.hebrewDir(), "example-hebrew").apply { mkdirs() }
        for (n in listOf("encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt")) java.io.RandomAccessFile(java.io.File(dir, n), "rw").use { it.setLength(2_000_000) }
        java.io.File(dir, dev.murmur.data.HebrewModels.ENGINE_FILE).writeText("""{"engine":"parakeet","title":"Example Hebrew"}""")
        app.settings.hebrewModelPath = dir.path
        app.settings.save(app.settings.load().copy(mockEngine = false))
        val built = java.util.concurrent.CopyOnWriteArrayList<Pair<LoadSet, FakeMurmurCore>>()
        val engine = app.engine
        ReflectionHelpers.setField(app, "engine", dev.murmur.EngineHolder(app, builder = { set ->
            FakeMurmurCore("The oat milk is in the fridge").let { built += set to it; dev.murmur.EngineHolder.State.Ready(it, "fake") }
        }))
        fun holds(set: LoadSet) = (app.engine.state.value as? dev.murmur.EngineHolder.State.Ready)?.core.let { c -> c != null && c === built.last().second && built.last().first == set }
        try {
            val s = failedInHebrew()
            until("the English model") { app.engine.ensureLanguage(); holds(LoadSet.Default) }
            pick(s, "Use this phone")
            assertEquals(mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.DEVICE), app.dev.load().functions)
            until("the text") { offered(s) != null }
            assertEquals(listOf(LoadSet.Language("he") to listOf("he")), built.mapNotNull { (set, core) -> core.lastConfig?.let { set to it.languages } })
            until("the next one's model") { holds(LoadSet.Default) }
            record(s)
            assertEquals(listOf("en"), built.last().second.lastConfig?.languages)
            assertTrue(holds(LoadSet.Default))
        } finally {
            service?.destroy(); service = null
            app.engine.unload(); ReflectionHelpers.setField(app, "engine", engine)
            app.settings.hebrewModelPath = null; dir.deleteRecursively()
        }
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
        until("engine") { app.engine.state.value is dev.murmur.EngineHolder.State.Ready }
        fail(s)
        // Nothing heard in it this time.
        val id = app.history.recent().single().id
        app.history.recordAudio(id, ShortArray(16_000), 5)
        tapBubble(s); pick(s, "Try again")
        until("an end") { s.now !is DictationState.Processing && (s.now as? DictationState.Error)?.kind != ErrorKind.EngineUnavailable(WHY) }
        assertEquals(ErrorKind.EngineUnavailable(dev.murmur.data.RetryLogic.EMPTY), (s.now as DictationState.Error).kind)
        assertEquals(CommitStatus.ERROR.name, app.history.recent().single().status)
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
