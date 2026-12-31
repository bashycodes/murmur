package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.app.ActivityManager
import android.provider.Settings
import android.widget.Button
import android.widget.TextView
import dev.murmur.AccessibilityBridge
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.admin.OrgNative
import dev.murmur.bubble.BubbleStatus
import dev.murmur.core.AsrEngine
import dev.murmur.core.NativeMurmurCore
import dev.murmur.core.PasteKey
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.HistoryRow
import dev.murmur.data.ModelPages
import dev.murmur.data.Retention
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.ShellPages.Tab
import dev.murmur.server.AppUpdates
import dev.murmur.server.FakeInstaller
import dev.murmur.server.FakeUpdateCalls
import dev.murmur.server.LibraryJson
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.mobileData
import dev.murmur.service.MurmurAccessibilityService
import dev.murmur.service.MurmurService
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowSettings
import java.io.File
import java.time.Duration

/** Home says one problem at a time, the worst first, with the button that solves it; an update always shows under it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w360dp-h640dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class HomeNoticesUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val restore = ArrayList<() -> Unit>()

    private fun library(s: Any?): Any? = NativeMurmurCore::class.java.getDeclaredField("state").run { isAccessible = true; get(null).also { set(null, s) } }
    private fun job(j: ServerDownloads.Job?) = ServerDownloads::class.java.getDeclaredField("job").run { isAccessible = true; set(ServerDownloads, j) }

    @Suppress("UNCHECKED_CAST")
    private fun engine(s: EngineHolder.State) = EngineHolder::class.java.getDeclaredField("_state").run { isAccessible = true; (get(app.engine) as MutableStateFlow<EngineHolder.State>).value = s }

    /** A phone that is all set up and dictates with its own model. */
    @Before fun setUp() {
        UiTestKit.pastFirstRun()
        library(NativeMurmurCore.LibraryState.Loaded("murmur-ffi")).let { was -> restore += { library(was) } }
        PhoneModels.source.let { was -> restore += { PhoneModels.source = was } }
        LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText()).let { list -> PhoneModels.source = { list } }
        shadowOf(ctx.getSystemService(ActivityManager::class.java)).setMemoryInfo(ActivityManager.MemoryInfo().apply { totalMem = 8L shl 30 })
        mobileData(app, false)
        permissions(true)
        app.bubbleStatus.value = BubbleStatus(running = true)
        place(Engine.DEVICE)
        parakeet()
    }

    @After fun tearDown() {
        job(null)
        permissions(false)
        app.history.clear()
        restore.asReversed().forEach { it() }
    }

    private fun permissions(on: Boolean) {
        shadowOf(ctx).run { if (on) grantPermissions(Manifest.permission.RECORD_AUDIO) else denyPermissions(Manifest.permission.RECORD_AUDIO) }
        ShadowSettings.setCanDrawOverlays(on)
        Settings.Secure.putString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, if (on) "${ctx.packageName}/${MurmurAccessibilityService::class.java.name}" else "")
        app.accessibility = if (on) Connected else null
    }

    private object Connected : AccessibilityBridge {
        override suspend fun insertTextAndVerify(text: String) = error("not used")
        override suspend fun sendKey(key: PasteKey) = error("not used")
        override fun captureFieldContext() = null
        override fun onDictationActive(active: Boolean) {}
    }

    private fun place(speech: Engine, cleanup: Engine = Engine.OFF) =
        app.dev.save(DevSettings.defaults().copy(host = "murmur.example.com", functions = mapOf(Fn.SPEECH to speech, Fn.HEBREW_SPEECH to speech, Fn.CLEANUP to cleanup)))

    private fun parakeet() {
        val dir = File(app.engine.parakeetDir(), "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8").apply { mkdirs() }
        for (n in HebrewModels.FILES) File(dir, n).writeText("x")
        app.settings.parakeetPath = dir.path
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.PARAKEET, language = "en"))
    }

    private fun noModel() { app.settings.parakeetPath = null; app.engine.parakeetDir().deleteRecursively() }

    private fun failed(fn: Fn, e: Engine, reason: String) = app.failures.run {
        val d = app.dev.load()
        assertEquals(e, Functions.engine(d, fn))
        val row = HistoryRow(0, 1, null, if (fn == Fn.CLEANUP) "RAW_TRANSCRIPT" else "ERROR", "a", if (fn == Fn.CLEANUP) "a" else "", false, 900, fallbackReason = reason, route = "remote")
        after(d, row, hebrew = false, nowMs = 1)
    }

    private val unreachable = "Speech to text is set to the Murmur server, which can't be reached."

    private fun home(): ActivityController<MainActivity> {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        val home = c.get().tab(Tab.HOME) as HomeTab
        repeat(1000) { idle(); if (home.loaded && !home.problems.checking) return c; Thread.sleep(10) }
        return c
    }
    private fun problems(a: MainActivity) = (a.tab(Tab.HOME) as HomeTab).problems

    /** The peach boxes: each one's text and its button. */
    private fun shown(a: Activity) = walk(a.window.decorView).filterIsInstance<TextView>()
        .filter { it !is Button && it !is android.widget.EditText && visible(it) && !it.isAccessibilityHeading && it.currentTextColor == DevUi(a).t.onPeach && it.minHeight > 0 }
    private fun lines(a: Activity) = shown(a).map { it.text.toString() }
    private fun button(a: Activity, text: String) = walk(a.window.decorView).filterIsInstance<Button>().firstOrNull { it.text.toString() == text && visible(it) }
    private fun buttons(a: Activity) = walk(a.window.decorView).filterIsInstance<Button>().filter(::visible).map { it.text.toString() }
    private fun started(a: Activity) = shadowOf(a).nextStartedActivity
    /** Home looks again every two seconds. */
    private fun later(a: MainActivity, s: Long = 3) { shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(s)); checked(a) }
    /** The check a tap or the clock started has answered. */
    private fun checked(a: MainActivity) = repeat(1000) { idle(); if (!problems(a).checking) return; Thread.sleep(10) }

    private fun one(a: Activity, text: String, button: String?) {
        assertEquals(listOf(text), lines(a))
        assertEquals(listOfNotNull(button), buttons(a))
        UiTestKit.assertTouchTargets(a, text)
    }

    /** A text that opens a page ends with a chevron. */
    private fun opens(a: Activity): android.content.Intent {
        val t = shown(a).single()
        assertTrue("no chevron: ${t.text}", t.compoundDrawablesRelative[2] != null)
        t.performClick(); idle()
        return started(a)
    }

    @Test fun aPhoneWithoutProblemsSaysNothing() {
        val a = home().get()
        later(a)
        assertEquals(emptyList<String>(), lines(a))
    }

    @Test fun aMissingLibraryComesFirstAndHasNoButton() {
        library(NativeMurmurCore.LibraryState.Unavailable("no library in /some/path"))
        permissions(false)
        val a = home().get()
        one(a, HomeNotices.DAMAGED, null)
        assertNull("nothing to open, no chevron", shown(a).single().compoundDrawablesRelative[2])
        assertFalse(shown(a).single().isClickable)
    }

    @Test fun aMissingStepOpensTheSteps() {
        permissions(false); noModel()
        val a = home().get()
        one(a, HomeNotices.NOT_READY, "Finish setup")
        assertEquals(FirstRunActivity::class.java.name, opens(a).component?.className)
        button(a, "Finish setup")!!.performClick()
        assertEquals(FirstRunActivity::class.java.name, started(a).component?.className)
        // Someone who has dictated had finished it once.
        app.insights.record(System.currentTimeMillis(), "a few words", 2_000, null)
        later(a)
        one(a, HomeNotices.NOT_READY, "Fix")
    }

    /** One missing thing is named, and the button leads to the same steps. */
    @Test fun theOneThingThatIsMissingIsNamed() {
        shadowOf(RuntimeEnvironment.getApplication()).denyPermissions(android.Manifest.permission.RECORD_AUDIO)
        val a = home().get()
        one(a, "Murmur can't use the microphone.", "Finish setup")
        assertEquals(FirstRunActivity::class.java.name, opens(a).component?.className)
        noModel(); later(a)
        one(a, HomeNotices.NOT_READY, "Finish setup")
    }

    /** The organization's setup stopped before its speech model was here: Home leads back to it. */
    @Test fun aMissingOrganizationModelLeadsBackToItsSetup() {
        val (linked, call) = OrgNative.linked to OrgNative.call
        restore += { OrgNative.linked = linked; OrgNative.call = call }
        OrgNative.linked = { true }
        OrgNative.call = { """{"ok":true,"value":{"address":"murmur.example.com:443","applied":true,"name":"Example Org","model_pending":true}}""" }
        noModel()
        val a = home().get()
        one(a, HomeNotices.NO_MODEL, "Finish setup")
        assertEquals(OrgSetupActivity::class.java.name, opens(a).component?.className)
    }

    /** A model that is not here is not one that didn't load. */
    @Test fun noModelIsNotAModelThatDidNotLoad() {
        noModel(); engine(EngineHolder.State.Failed("no model", "load"))
        restore += { engine(EngineHolder.State.NotLoaded) }
        val a = home().get()
        val get = "Get ${ModelPages.size(GetModel.size(app, "en"))}"
        one(a, HomeNotices.NO_MODEL, get)
        assertEquals(Engine.DEVICE, EnginesActivity.engineOf(opens(a)))
        // With a server the models come from its library.
        button(a, get)!!.performClick(); idle()
        assertEquals(ModelImportActivity::class.java.name, started(a).component?.className)

        job(ServerDownloads.Job("m", "A model", ModelPages.Screen.PARAKEET, own = true).apply { done = 42; total = 100 })
        later(a)
        one(a, "Getting the speech model: 42%", null)
        job(null); parakeet()
        later(a)
        one(a, HomeNotices.NOT_LOADED, null)
        assertEquals(Engine.DEVICE, EnginesActivity.engineOf(opens(a)))
    }

    @Test fun aServerThatCannotBeReachedOffersThisPhoneWithAnUndo() {
        place(Engine.SERVER)
        failed(Fn.SPEECH, Engine.SERVER, unreachable)
        val c = home(); val a = c.get()
        one(a, HomeNotices.NO_SERVER, "Use this phone")
        assertEquals(Engine.SERVER, EnginesActivity.engineOf(opens(a)))
        button(a, "Use this phone")!!.performClick(); checked(a)
        assertEquals(Engine.DEVICE, Functions.engine(app.dev.load(), Fn.SPEECH))
        one(a, HomeNotices.MOVED, "Undo")
        later(a)
        one(a, HomeNotices.MOVED, "Undo")
        button(a, "Undo")!!.performClick(); checked(a)
        assertEquals(Engine.SERVER, Functions.engine(app.dev.load(), Fn.SPEECH))
        assertEquals(emptyList<String>(), lines(a))

        failed(Fn.SPEECH, Engine.SERVER, unreachable)
        later(a)
        button(a, "Use this phone")!!.performClick(); checked(a)
        c.pause().resume(); checked(a)
        assertEquals("until Home is left", emptyList<String>(), lines(a))
        assertEquals(Engine.DEVICE, Functions.engine(app.dev.load(), Fn.SPEECH))
    }

    /** Undo is an offer: it hides no problem, and is back when that is gone. */
    @Test fun aProblemComesBeforeTheUndo() {
        place(Engine.SERVER)
        failed(Fn.SPEECH, Engine.SERVER, unreachable)
        val a = home().get()
        val use = button(a, "Use this phone")!!
        use.performClick(); use.performClick(); checked(a)
        one(a, HomeNotices.MOVED, "Undo")
        restore += { engine(EngineHolder.State.NotLoaded) }
        engine(EngineHolder.State.Failed("bad model", "load"))
        later(a)
        one(a, HomeNotices.NOT_LOADED, null)
        engine(EngineHolder.State.NotLoaded)
        later(a)
        one(a, HomeNotices.MOVED, "Undo")
        button(a, "Undo")!!.performClick(); checked(a)
        assertEquals(Engine.SERVER, Functions.engine(app.dev.load(), Fn.SPEECH))
    }

    /** The settings with their saved keys are read elsewhere, and an answer after Home was left is dropped. */
    @Test fun theMainThreadDoesNotLookForProblems() {
        noModel()
        val list = PhoneModels.source
        val threads = java.util.Collections.synchronizedSet(HashSet<Thread>())
        val go = java.util.concurrent.CountDownLatch(1)
        PhoneModels.source = { if (threads.add(Thread.currentThread())) go.await(); list() }
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible(); val a = c.get()
        repeat(1000) { if (threads.isEmpty()) Thread.sleep(10) }
        assertEquals(listOf("home-notices"), threads.map { it.name })
        c.pause()
        go.countDown()
        repeat(20) { idle(); Thread.sleep(10) }
        assertEquals(emptyList<String>(), lines(a))
        c.resume(); checked(a)
        assertEquals(listOf(HomeNotices.NO_MODEL), lines(a))
    }

    @Test fun withoutAModelHereThePhoneIsNotOffered() {
        place(Engine.SERVER); noModel()
        failed(Fn.SPEECH, Engine.SERVER, unreachable)
        val a = home().get()
        one(a, HomeNotices.NO_SERVER, null)
        // Moved by hand since: what the server did no longer matters.
        parakeet(); app.dev.save(app.dev.load().let { it.copy(functions = it.functions + (Fn.SPEECH to Engine.DEVICE)) })
        later(a)
        assertEquals(emptyList<String>(), lines(a))
    }

    @Test fun anotherReasonIsSaidAsItIsAndOpensSpeechToText() {
        place(Engine.SERVER)
        failed(Fn.SPEECH, Engine.SERVER, "Speech to text is set to the Murmur server, which refused the key.")
        val a = home().get()
        assertEquals(listOf("Speech to text is set to the Murmur server, which refused the key."), lines(a))
        assertEquals(Fn.SPEECH.wire, opens(a).getStringExtra(FunctionsPage.EXTRA_FN))
    }

    @Test fun aLanguageWithoutAModelNamesIt() {
        app.settings.save(app.settings.load().copy(language = "fr"))
        val a = home().get()
        one(a, "French needs a speech model.", "Get ${ModelPages.size(GetModel.size(app, "fr"))}")
        assertEquals(Page.LANGUAGE.name, opens(a).getStringExtra(SettingsActivity.EXTRA_PAGE))
        File(app.engine.modelsDir().apply { mkdirs() }, "ggml-small-q5_1.bin").writeText("x")
        later(a)
        one(a, "French needs a speech model.", "Use Whisper small")
        assertTrue(File(app.engine.modelsDir(), "ggml-small-q5_1.bin").delete())
    }

    /** Two problems are one notice, and the next one follows when the first is gone. */
    @Test fun theFirstProblemWinsAndTheNextFollows() {
        place(Engine.SERVER, cleanup = Engine.SERVER)
        failed(Fn.CLEANUP, Engine.SERVER, "llm_error: auth")
        app.dev.cloudNotice = "Your OpenRouter key moved."
        app.bubbleStatus.value = BubbleStatus(running = false)
        val a = home().get()
        later(a)
        val cleanup = lines(a).single()
        assertTrue(cleanup, cleanup.startsWith("AI cleanup didn't work. "))
        assertEquals(Fn.CLEANUP.wire, opens(a).getStringExtra(FunctionsPage.EXTRA_FN))
        app.failures.clear(Engine.SERVER)
        later(a)
        one(a, "Your OpenRouter key moved.", "Dismiss")
        assertEquals(Engine.OPENROUTER, EnginesActivity.engineOf(opens(a)))
        button(a, "Dismiss")!!.performClick(); checked(a)
        assertNull(app.dev.cloudNotice)
        one(a, HomeNotices.BUBBLE_OFF, "Turn on")
        assertEquals(Page.BUBBLE.name, opens(a).getStringExtra(SettingsActivity.EXTRA_PAGE))
        button(a, "Turn on")!!.performClick()
        assertEquals(MurmurService.ACTION_SHOW, shadowOf(ctx).nextStartedService.action)
        app.bubbleStatus.value = BubbleStatus(running = true)
        later(a, 1)
        assertEquals(emptyList<String>(), lines(a))
    }

    @Test fun aHiddenBubbleSaysUntilWhenAndComesBack() {
        val until = System.currentTimeMillis() + 900_000
        app.bubbleStatus.value = BubbleStatus(running = true, snoozedUntilMs = until)
        val a = home().get()
        one(a, "The bubble is hidden until ${android.text.format.DateFormat.getTimeFormat(ctx).format(java.util.Date(until))}.", "Show now")
        button(a, "Show now")!!.performClick()
        assertEquals(MurmurService.ACTION_UNSNOOZE, shadowOf(ctx).nextStartedService.action)
    }

    /** Right after a start the service is still on its way: no notice that goes away by itself. */
    @Test fun aBubbleThatIsStartingIsNotOff() {
        app.bubbleStatus.value = BubbleStatus(running = false)
        val a = home().get()
        assertEquals(emptyList<String>(), lines(a))
        // An update's progress is no second look.
        repeat(3) { problems(a).update(); checked(a) }
        assertEquals(emptyList<String>(), lines(a))
        app.bubbleStatus.value = BubbleStatus(running = true)
        later(a)
        assertEquals(emptyList<String>(), lines(a))
    }

    private fun offerUpdate(version: String? = "9.7.0") {
        shadowOf(app.packageManager).setCanRequestPackageInstalls(true)
        app.dev.updateCheckedAt = 0 // it asks once a day
        app.updates = AppUpdates(app, FakeUpdateCalls().also { it.version = version }, FakeInstaller(), { it() })
    }

    @Test fun anUpdateShowsUnderAProblem() {
        noModel(); offerUpdate()
        val a = home().get()
        assertEquals(2, lines(a).size)
        assertEquals(HomeNotices.NO_MODEL, lines(a)[0])
        assertTrue(lines(a)[1], lines(a)[1].startsWith("Update available."))
        assertTrue("Update" in buttons(a))
    }

    @Test fun draw() {
        val now = System.currentTimeMillis()
        fun said(ago: Long, text: String, route: String = "remote", inserted: Boolean = true, status: String = "FORMATTED", why: String? = null) =
            app.history.add(HistoryRow(0, now - ago, "com.example.chat", status, text.lowercase(), text, inserted, 900, route = route, fallbackReason = why, insertOutcome = if (inserted) "inserted" else "target_changed"), Retention.KEEP)!!
        said(90_000_000, "אפשר לדחות את הפגישה לשעה ארבע? אני עדיין בדרך.")
        said(5_000_000, "Water the plants tonight, call the bike shop about the blue one, and ask whether the workshop could start a little later. ".repeat(4))
        said(4_000_000, "Running ten minutes late.", route = "local")
        said(3_000_000, "Can we move the call to Thursday? I'm on the train until ten.", inserted = false)
        app.history.recordAudio(said(1_000_000, "", status = "ERROR", why = "It took too long.", inserted = false), ShortArray(1_600) { 100 }, 20)
        for (look in UiTestKit.Look.entries) look.use {
            fun picture(name: String, act: (MainActivity) -> Unit = {}) {
                val a = home().get()
                later(a); act(a); idle()
                UiTestKit.assertTouchTargets(a, "$name, ${look.file}")
                UiTestKit.bars(a); UiTestKit.drawPage(a, "ux-home", "$name-${look.file}")
            }
            place(Engine.SERVER)
            picture("home")
            failed(Fn.SPEECH, Engine.SERVER, unreachable)
            picture("home-server-down")
            picture("home-moved") { button(it, "Use this phone")!!.performClick(); checked(it) }
            noModel(); offerUpdate()
            picture("home-no-model-and-update") { assertEquals(2, lines(it).size) }
            offerUpdate(null); parakeet()
            app.bubbleStatus.value = BubbleStatus(running = true, snoozedUntilMs = now + 900_000)
            picture("home-hidden")
            app.bubbleStatus.value = BubbleStatus(running = true)
        }
    }
}
