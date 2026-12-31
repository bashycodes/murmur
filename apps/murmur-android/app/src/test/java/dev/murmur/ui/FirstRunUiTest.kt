package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.pm.ResolveInfo
import android.net.Uri
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.view.View
import android.view.accessibility.AccessibilityManager
import android.view.inputmethod.InputMethodInfo
import android.view.inputmethod.InputMethodManager
import android.view.inputmethod.InputMethodSubtype
import android.widget.Button
import android.widget.EditText
import android.widget.ScrollView
import android.widget.TextView
import dev.murmur.AccessibilityBridge
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.core.AsrEngine
import dev.murmur.core.PasteKey
import dev.murmur.data.Backup
import dev.murmur.data.BackupIo
import dev.murmur.data.DevSettings
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.FirstRun.Step
import dev.murmur.data.Functions
import dev.murmur.data.LanguageDefault
import dev.murmur.data.SetupChecklist
import dev.murmur.data.SetupChecklist.Item
import dev.murmur.data.SpeechEngines
import dev.murmur.policy.OwnAppGate
import dev.murmur.server.Hub
import dev.murmur.server.LibraryFailure
import dev.murmur.server.LibraryFile
import dev.murmur.server.LibraryJson
import dev.murmur.server.ListResult
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.mobileData
import dev.murmur.service.MurmurAccessibilityService
import dev.murmur.ui.UiTestKit.Look
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.visible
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
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowAlertDialog
import org.robolectric.shadows.ShadowInputMethodManager
import org.robolectric.shadows.ShadowSettings
import org.robolectric.shadows.ShadowToast
import java.io.File
import java.time.Duration
import java.util.Locale

/**
 * D239: the setup a fresh install opens with, on a small phone. What Android's own pages do in between
 * is played by the test: it grants, or not, and comes back. The organization's way is in OrgSetupUiTest,
 * who gets the setup and its order in FirstRunTest. Draws every page to app/build/reports/screens/first-run/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w360dp-h640dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class FirstRunUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val hub = Hub()
    private val transport = ServerDownloads.transport
    private val source = PhoneModels.source
    private val locale = Locale.getDefault()
    private val open = ArrayList<ActivityController<*>>()

    @Before fun setUp() {
        FakeAndroidKeystore.install()
        forget()
        val list = LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText())
        PhoneModels.source = { list }
        ServerDownloads.transport = { hub }
        ServerDownloads.listeners.clear()
        ram(8)
        mobileData(app, false)
    }

    @After fun tearDown() {
        try { ended() } finally {
            PhoneModels.source = source
            ServerDownloads.transport = transport
            ServerDownloads.last = null
            ShadowSettings.setCanDrawOverlays(false)
            Locale.setDefault(locale)
            // Their one-second look at the permissions.
            for (c in open) runCatching { c.pause() }
            FakeAndroidKeystore.remove()
        }
    }

    private fun ram(gb: Int) = shadowOf(ctx.getSystemService(ActivityManager::class.java)).setMemoryInfo(ActivityManager.MemoryInfo().apply { totalMem = gb.toLong() shl 30 })

    private fun waitFor(what: String, cond: () -> Boolean) {
        val end = System.currentTimeMillis() + 5_000
        while (!cond()) {
            if (System.currentTimeMillis() > end) throw AssertionError("timed out: $what")
            Thread.sleep(5); idle()
        }
        idle()
    }

    private fun running(name: String) = Thread.getAllStackTraces().keys.any { it.name == name && it.isAlive }
    private fun ended() = waitFor("the download") { ServerDownloads.job == null && !running("server-model-download") }

    // ---- the phone ----

    /** The process ended: only the saved state and the settings are left. */
    private fun forget() { FirstRunActivity.blocked = false; FirstRunActivity.away = null }

    private fun grant(vararg items: Item) {
        for (i in items) when (i) {
            Item.MIC -> shadowOf(ctx).grantPermissions(Manifest.permission.RECORD_AUDIO)
            Item.OVERLAY -> ShadowSettings.setCanDrawOverlays(true)
            Item.ACCESSIBILITY -> Settings.Secure.putString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, "${ctx.packageName}/${MurmurAccessibilityService::class.java.name}")
            Item.BATTERY -> shadowOf(ctx.getSystemService(PowerManager::class.java)).setIgnoringBatteryOptimizations(ctx.packageName, true)
            Item.NOTIFICATIONS -> shadowOf(ctx).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    private fun page(state: Bundle? = null) = Robolectric.buildActivity(FirstRunActivity::class.java, FirstRunActivity.intent(ctx)).also { open += it }.run { if (state == null) setup() else setup(state) }.visible()
    private fun at(vararg way: Step): ActivityController<FirstRunActivity> { forget(); app.settings.firstRun = way.toList(); return page() }
    private val step get() = app.settings.firstRun.last()

    private fun button(a: Activity, text: String) = walk(a.window.decorView).filterIsInstance<Button>().firstOrNull { it.text.toString() == text && visible(it) }
    private fun tap(a: Activity, text: String) { requireNotNull(button(a, text)) { "$text not in ${texts(a)}" }.performClick(); idle() }
    private fun shows(a: Activity, text: String) = assertTrue("$text not in ${texts(a)}", texts(a).any { text in it })
    private fun showsNot(a: Activity, text: String) = assertFalse("$text in ${texts(a)}", texts(a).any { text in it })
    private fun mainButtons(a: Activity) = walk(a.window.decorView).filterIsInstance<Button>().filter { visible(it) && it.currentTextColor == DevUi(a).t.onButton }.map { it.text.toString() }
    private fun heading(a: Activity) = walk(a.window.decorView).filterIsInstance<TextView>().first { it.isAccessibilityHeading && it.text.isNotEmpty() }
    private fun aSecond() = shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))

    /** The person was in Android's settings, and did [there]. */
    private fun ActivityController<FirstRunActivity>.away(there: () -> Unit = {}): FirstRunActivity { pause().stop(); there(); restart().start().resume(); idle(); return get() }

    private fun opened(a: Activity): String? = shadowOf(a).nextStartedActivity?.action

    // ---- who sees it ----

    @Test fun aFreshInstallOpensItOverHome() {
        val home = Robolectric.buildActivity(MainActivity::class.java).also { open += it }.setup().visible().get()
        assertEquals(FirstRunActivity::class.java.name, shadowOf(home).nextStartedActivity.component?.className)
        val a = page().get()
        assertEquals(
            listOf(
                "Murmur", "Speak, and it's written.", "Use this phone", "Downloads 661 MB",
                "Set up with my organization", "Restore a backup", "Later",
            ),
            texts(a),
        )
        val (phone, org) = listOf("Use this phone", "Set up with my organization").map { button(a, it)!! }
        assertEquals("one is as good as the other", listOf(phone.width, phone.height, phone.currentTextColor), listOf(org.width, org.height, org.currentTextColor))
        assertEquals("nothing is fetched before a tap", 0, hub.asked.size)
    }

    @Test fun setUpLaterIsHomeAsEver() {
        val a = page().get()
        tap(a, "Later")
        assertTrue(a.isFinishing)
        val home = Robolectric.buildActivity(MainActivity::class.java).also { open += it }.setup().visible().get()
        assertNull("not again", shadowOf(home).nextStartedActivity)
    }

    /** What 1.16.9 leaves on a phone where nobody changed anything, then this version's start. */
    @Test fun anUpdateFrom1NeverSeesIt() {
        ctx.getSharedPreferences(Backup.SETTINGS_PREFS, Context.MODE_PRIVATE).edit().clear()
            .putString("language", "auto").putBoolean("language_default_device", true).putBoolean("language_default_keyboard", true).putBoolean("language_default_auto", true)
            .putString("app_buckets", "").putBoolean("app_buckets_code_group", true)
            .putString("carousel_order", "").putStringSet("carousel_hidden", emptySet()).commit()
        ctx.getSharedPreferences(Backup.DEV_PREFS, Context.MODE_PRIVATE).edit().clear()
            .putBoolean("connect_timeout_default_2500", true).putLong("server.connect_timeout_ms", 2500).putBoolean("tls_in_host_scheme", true)
            .putBoolean("give_up_after_single_limit", true).commit()
        app.onCreate()
        assertEquals(emptyList<Step>(), app.settings.firstRun)
        val c = Robolectric.buildActivity(MainActivity::class.java).also { open += it }.setup().visible()
        assertNull(shadowOf(c.get()).nextStartedActivity)
        c.pause().stop().restart().start().resume()
        assertNull("nor later", shadowOf(c.get()).nextStartedActivity)
    }

    // ---- this phone only ----

    @Test fun fromTheFirstTapToADictation() {
        val c = page()
        val a = c.get()
        tap(a, "Use this phone")
        assertEquals("Let Murmur hear you", heading(a).text)
        ended()
        tap(a, "Allow the microphone")
        assertTrue(Manifest.permission.RECORD_AUDIO in shadowOf(a).lastRequestedPermission.requestedPermissions)
        grant(Item.MIC); aSecond()
        assertEquals("Show the bubble over other apps", heading(a).text)
        assertEquals("Android's own question, over the next page", listOf(Manifest.permission.POST_NOTIFICATIONS), shadowOf(a).lastRequestedPermission.requestedPermissions.toList())
        a.onRequestPermissionsResult(1, arrayOf(Manifest.permission.POST_NOTIFICATIONS), intArrayOf(PackageManager.PERMISSION_DENIED)); idle()
        assertNull("a no is a no", button(a, "Open App info"))
        tap(a, "Open settings")
        assertEquals(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, opened(a))
        c.away { grant(Item.OVERLAY) }
        assertEquals("Let Murmur type for you", heading(a).text)
        shows(a, SetupChecklist.A11Y_USE)
        assertFalse("no bubble before there is something to dictate into", app.ownScreens.front.value.dictationScreen)
        tap(a, "Open settings")
        assertEquals(Settings.ACTION_ACCESSIBILITY_SETTINGS, opened(a))
        c.away { grant(Item.ACCESSIBILITY) }

        // Everything a dictation needs but the microphone and the model's own work.
        assertEquals(listOf("Try it", "Tap the bubble and speak", "Done"), texts(a).filter { it.isNotEmpty() })
        assertEquals("five pages", listOf(Step.WELCOME, Step.MIC, Step.OVERLAY, Step.ACCESSIBILITY, Step.TRY), app.settings.firstRun)
        assertEquals(listOf(DevSettings.Route.CLIENT), SpeechEngines.planned(app.dev.load(), app.engine.phoneSpeechReady()))
        val front = app.ownScreens.front.value
        assertFalse(front.hidesBubble)
        assertFalse(OwnAppGate.blocks(ctx.packageName, ctx.packageName, front.dictationScreen))
        val box = walk(a.window.decorView).filterIsInstance<EditText>().single()
        assertTrue(box.isEnabled && box.onCheckIsTextEditor())
        while (opened(a) != null) Unit // Android's own questions
        tap(a, "Done")
        assertEquals("the battery question comes last", Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, opened(a))
        assertTrue(a.isFinishing)
        assertEquals(emptyList<Step>(), app.settings.firstRun)
    }

    /** The question's page is missing on some phones: setup ends all the same, and nothing else opens. */
    @Test fun theBatteryIsAskedOnlyWhenAndroidLimitsIt() {
        shadowOf(ctx).checkActivities(true)
        val a = at(Step.WELCOME, Step.TRY).get()
        tap(a, "Later")
        assertTrue(a.isFinishing)
        assertNull(shadowOf(a).nextStartedActivity)
        shadowOf(ctx).checkActivities(false)
        grant(Item.BATTERY)
        val b = at(Step.WELCOME, Step.TRY).get()
        tap(b, "Later")
        assertNull(shadowOf(b).nextStartedActivity)
    }

    /** With Automatic, the language nobody has to choose: also Hebrew alone (its model is no default one), whatever the keyboard. */
    @Test fun theRecommendedModelDictatesInThePhonesLanguage() {
        for ((language, says) in listOf("he" to "Downloads 104 MB", "fr" to "Downloads 59 MB", "en" to "Downloads 661 MB")) {
            Locale.setDefault(Locale(language))
            val a = at(Step.WELCOME).get()
            shows(a, says)
            tap(a, "Use this phone"); ended()
            assertTrue(language, app.engine.phoneSpeechReady())
            assertEquals("it is here: nothing to download", listOf("Use this phone"), texts(at(Step.WELCOME).get()).filter { "phone" in it || "Downloads" in it })
            app.engine.run { for (d in listOf(modelsDir(), parakeetDir(), hebrewDir())) d.deleteRecursively() }
            app.settings.modelPath = null; app.settings.parakeetPath = null; app.settings.hebrewModelPath = null
            app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.WHISPER))
            assertFalse(app.engine.phoneSpeechReady())
        }
    }

    /** What the person writes in counts, not the phone's menus. */
    @Test fun theKeyboardsLanguagePicksTheModel() {
        fun keyboard(tag: String) = shadowOf(ctx.getSystemService(android.view.inputmethod.InputMethodManager::class.java))
            .setCurrentInputMethodSubtype(android.view.inputmethod.InputMethodSubtype.InputMethodSubtypeBuilder().setLanguageTag(tag).build())
        for ((tag, says) in listOf("he" to "Downloads 104 MB", "fr-FR" to "Downloads 59 MB", "en-US" to "Downloads 661 MB")) {
            keyboard(tag)
            shows(at(Step.WELCOME).get(), says)
        }
    }

    /** The keyboard app's languages; Robolectric's own manager knows only the one in use. */
    @Implements(InputMethodManager::class)
    class Keyboards : ShadowInputMethodManager() {
        @Implementation fun getEnabledInputMethodSubtypeList(info: InputMethodInfo?, implicit: Boolean) = on.map(::subtype)
        companion object {
            var on = emptyList<String>()
            fun subtype(tag: String): InputMethodSubtype = InputMethodSubtype.InputMethodSubtypeBuilder().setLanguageTag(tag).build()
        }
    }

    /** The one model for every language is a poor one for each: the phone's language decides, as without a known keyboard. */
    @Config(shadows = [Keyboards::class]) @Test fun severalKeyboardLanguagesLeaveItToThePhone() {
        val info = InputMethodInfo("com.example.keyboard", "com.example.keyboard.Service", "Keyboard", null)
        shadowOf(ctx.getSystemService(InputMethodManager::class.java)).setEnabledInputMethodInfoList(listOf(info))
        Settings.Secure.putString(ctx.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD, info.id)
        for ((languages, phone, says) in listOf(
            Triple(listOf("en-US", "he"), "en", "Downloads 661 MB"), Triple(listOf("en-US", "fr"), "en", "Downloads 661 MB"),
            Triple(listOf("en-US", "he"), "he", "Downloads 104 MB"), Triple(listOf("he"), "en", "Downloads 104 MB"),
        )) {
            Keyboards.on = languages
            Locale.setDefault(Locale(phone))
            assertEquals(languages.map { it.take(2) }.toSet(), app.keyboardLanguages().toSet())
            shows(at(Step.WELCOME).get(), says)
        }
    }

    /** A model's name on page 5's list. */
    private fun pick(a: Activity, name: String) {
        UiTestKit.rowTitled(a, "Other models").performClick(); idle()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertEquals("Speech model", shadowOf(d).title)
        walk(d.window!!.decorView).first { v -> v.isClickable && v is android.view.ViewGroup && walk(v).any { it is TextView && it.text.toString() == name } }.performClick(); idle()
    }

    @Test fun anotherModelCanBePicked() {
        val a = at(Step.WELCOME, Step.TRY).get()
        UiTestKit.rowTitled(a, "Other models").performClick(); idle()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertTrue(walk(d.window!!.decorView).any { it is TextView && it.text.toString() == "Recommended · English · fast and accurate · 661 MB" })
        d.dismiss()
        pick(a, "Whisper base English"); ended()
        assertEquals("ggml-base.en-q5_1.bin", File(app.settings.modelPath!!).name)
        assertTrue(app.engine.phoneSpeechReady())
        showsNot(a, "Other models")
    }

    @Test fun theNextStepsGoOnWhileItDownloads() {
        val hold = java.util.concurrent.CountDownLatch(1)
        hub.then = { hold.await(); null }
        val c = at(Step.WELCOME)
        val a = c.get()
        tap(a, "Use this phone")
        assertEquals(Step.MIC, step)
        waitFor("half of it") { (ServerDownloads.job?.done ?: 0) > 300_000_000 }
        app.settings.firstRun = listOf(Step.WELCOME, Step.TRY)
        aSecond()
        shows(a, "Try it")
        shows(a, "Downloading Parakeet TDT 0.6B… ")
        assertNotNull("it can be stopped", button(a, "Cancel"))
        assertNull(button(a, "Get 661 MB")); showsNot(a, "Other models")
        val box = walk(a.window.decorView).filterIsInstance<EditText>().single()
        box.setText("hello")
        hold.countDown(); ended()
        showsNot(a, "Downloading")
        assertNull(button(a, "Cancel"))
        assertTrue("the box was left alone", walk(a.window.decorView).filterIsInstance<EditText>().single() === box && box.text.toString() == "hello")
        assertTrue(app.engine.phoneSpeechReady())
    }

    @Test fun aCancelledDownloadCanBeAnotherModel() {
        val hold = java.util.concurrent.CountDownLatch(1)
        hub.then = { hold.await(); null }
        tap(at(Step.WELCOME).get(), "Use this phone")
        waitFor("half of it") { (ServerDownloads.job?.done ?: 0) > 300_000_000 }
        val a = at(Step.WELCOME, Step.TRY).get()
        assertEquals("Cancel downloading Parakeet TDT 0.6B", button(a, "Cancel")!!.contentDescription)
        tap(a, "Cancel"); hold.countDown(); ended()
        shows(a, "Download cancelled")
        assertNull(button(a, "Cancel"))
        assertEquals("Get 661 MB, Parakeet TDT 0.6B", button(a, "Get 661 MB")!!.contentDescription)
        pick(a, "Whisper tiny English"); ended()
        assertEquals("ggml-tiny.en-q5_1.bin", File(app.settings.modelPath!!).name)
        assertNull(button(a, "Get 661 MB")); showsNot(a, "Other models")
    }

    @Test fun offlineAtTheDownload() {
        fun cut() { hub.then = { LibraryFailure("network", "no connection") } }
        cut()
        val a = at(Step.WELCOME).get()
        tap(a, "Use this phone"); ended()
        assertEquals("on without it", Step.MIC, step)
        app.settings.firstRun = listOf(Step.WELCOME, Step.TRY); aSecond()
        shows(a, "Download stopped: no connection; tap Resume to continue.")
        shows(a, "Other models")
        cut()
        tap(a, texts(a).first { it.startsWith("Resume ") }); ended()
        shows(a, "Download stopped: no connection")
        tap(a, texts(a).first { it.startsWith("Resume ") }); ended()
        assertTrue(app.engine.phoneSpeechReady())
        assertTrue(texts(a).toString(), texts(a).none { it.startsWith("Resume") || it.startsWith("Download") || it.startsWith("Get ") })
    }

    @Test fun mobileDataIsAskedFor() {
        mobileData(app, true)
        val a = at(Step.WELCOME).get()
        tap(a, "Use this phone")
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertEquals("Download 661 MB?", shadowOf(d).title)
        d.getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        assertNull(ServerDownloads.job)
        assertEquals("no", 0, hub.asked.size)
        assertEquals("setup goes on", Step.MIC, step)
        tap(at(Step.WELCOME).get(), "Use this phone")
        ShadowAlertDialog.getLatestAlertDialog().getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle(); ended()
        assertTrue("yes", app.engine.phoneSpeechReady())
    }

    @Test fun withoutRoomItIsSaidAndNothingStarts() {
        val m = (PhoneModels.source() as ListResult.Ok).models.first { it.id == "whisper-base-q5_1" }
        val huge = m.copy(id = "huge", title = "Huge", catalogueId = null, files = listOf(LibraryFile("huge.bin", 1L shl 60, "0".repeat(64))))
        PhoneModels.source = { ListResult.Ok(listOf(huge)) }
        mobileData(app, true)
        val a = at(Step.WELCOME).get()
        tap(a, "Use this phone")
        assertNull("not even a question", ShadowAlertDialog.getLatestAlertDialog())
        assertEquals(0, hub.asked.size)
        assertEquals(Step.MIC, step)
        app.settings.firstRun = listOf(Step.WELCOME, Step.TRY); aSecond()
        shows(a, "Not enough free space: needs 1152921504.6 GB")
        // Back, and an organization's server after all: nothing is missing here.
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", token = "a-token-0123456789")); aSecond()
        showsNot(a, "Not enough free space")
    }

    /** The app's own reading of D239's Automatic, with an unknown keyboard: Hebrew only while no other speech model is here. */
    @Test fun automaticIsHebrewOnlyWithoutAnotherModel() {
        Locale.setDefault(Locale("he"))
        tap(at(Step.WELCOME).get(), "Use this phone"); ended()
        assertEquals(LanguageDefault.Resolved("he", LanguageDefault.Source.MODEL), app.resolveLanguage())

        app.settings.modelPath = File(ctx.filesDir, "ggml-base.en-q5_1.bin").apply { writeText("x") }.path
        assertEquals("a default model", "auto", app.effectiveLanguage())
        app.settings.modelPath = null
        assertEquals("he", app.effectiveLanguage())

        val parakeet = File(ctx.filesDir, "a-parakeet").apply { mkdirs() }
        for (f in listOf("encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt")) File(parakeet, f).writeText("x")
        app.settings.parakeetPath = parakeet.path
        assertEquals("Whisper is selected", AsrEngine.WHISPER, app.settings.load().asrEngine)
        assertEquals("a Parakeet model all the same", "auto", app.effectiveLanguage())
        app.settings.parakeetPath = null
        assertEquals("he", app.effectiveLanguage())

        app.dev.save(app.dev.load().run { copy(host = "murmur.example.com", token = "a-token-0123456789", functions = functions + (Functions.Fn.SPEECH to Functions.Engine.SERVER)) })
        assertTrue(app.dictationGoesOffPhone())
        assertEquals("the server detects it", "auto", app.resolveLanguage(offPhone = app.dictationGoesOffPhone()).language)
    }

    @Test fun skippedModelIsOfferedAtTheEnd() {
        grant(*Item.entries.toTypedArray())
        val a = at(Step.WELCOME, Step.TRY).get()
        val get = button(a, "Get 661 MB")!!
        assertEquals("Get 661 MB, Parakeet TDT 0.6B", get.contentDescription)
        assertEquals(listOf("Get 661 MB"), mainButtons(a))
        tap(a, "Get 661 MB"); ended()
        assertNull(button(a, "Get 661 MB"))
        assertEquals(listOf("Done"), mainButtons(a))
    }

    /** Back from the organization's setup, then this phone only: its server has the models now. */
    @Test fun withAServerThereIsNothingToDownload() {
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", token = "a-token-0123456789"))
        val a = at(Step.WELCOME).get()
        showsNot(a, "Downloads")
        tap(a, "Use this phone")
        assertEquals(Step.MIC, step)
        PhoneModels.source = { ListResult.Failed(LibraryFailure("other", "no library")) }
        app.dev.save(DevSettings.defaults())
        val b = at(Step.WELCOME).get()
        showsNot(b, "Downloads")
        tap(b, "Use this phone")
        assertEquals("no model for this phone", Step.MIC, step)
        val c = at(Step.WELCOME, Step.TRY).get()
        assertTrue(texts(c).none { it.startsWith("Get ") || it == "Other models" })
        shows(c, "No model for this phone.")
        assertEquals(0, hub.asked.size)
    }

    // ---- permissions ----

    private val required = listOf(Item.MIC, Item.OVERLAY, Item.ACCESSIBILITY)

    private fun nothingGranted() {
        shadowOf(ctx).denyPermissions(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS)
        ShadowSettings.setCanDrawOverlays(false)
        Settings.Secure.putString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, "")
        shadowOf(ctx.getSystemService(PowerManager::class.java)).setIgnoringBatteryOptimizations(ctx.packageName, false)
    }

    @Test fun whatIsGrantedIsSkipped() {
        for (i in required) {
            nothingGranted()
            grant(i)
            val a = at(Step.WELCOME).get()
            tap(a, "Use this phone"); ended()
            while (step != Step.TRY) tap(a, "Skip")
            assertEquals("$i", required - i, app.settings.firstRun.mapNotNull { it.item })
            a.finish()
        }
        grant(*Item.entries.toTypedArray())
        val a = at(Step.WELCOME).get()
        tap(a, "Use this phone")
        assertEquals(listOf(Step.WELCOME, Step.TRY), app.settings.firstRun)
        showsNot(a, "Dictation isn't ready")
    }

    @Test fun everyStepCanBeSkippedAndTheEndSaysWhatIsMissing() {
        val a = page().get()
        tap(a, "Use this phone"); ended()
        for (title in listOf("Let Murmur hear you", "Show the bubble over other apps", "Let Murmur type for you")) {
            assertEquals(title, heading(a).text)
            tap(a, "Skip")
        }
        grant(Item.MIC); aSecond()
        shows(a, "Dictation isn't ready.")
        assertEquals("what is missing is the main button, Later is not", listOf("Finish setup"), mainButtons(a))
        assertNotNull(button(a, "Later")); assertNull(button(a, "Done"))
        tap(a, "Finish setup")
        assertEquals("the first one missing", "Show the bubble over other apps", heading(a).text)
        grant(Item.OVERLAY, Item.ACCESSIBILITY); aSecond()
        assertEquals("Try it", heading(a).text)
        showsNot(a, "Dictation isn't ready"); assertNull(button(a, "Finish setup"))
        assertEquals(listOf("Done"), mainButtons(a))
        tap(a, "Done")
        assertEquals(emptyList<Step>(), app.settings.firstRun)
    }

    /** A setup an older version left in the middle: at every step it knew, with nothing and with everything granted. */
    @Test fun everyStoredStepOpensAPage() {
        val old = mapOf(
            Step.WELCOME to "Murmur", Step.MODEL to "Murmur", Step.ORGANIZATION to "Murmur", Step.MIC to "Let Murmur hear you", Step.OVERLAY to "Show the bubble over other apps",
            Step.ACCESSIBILITY to "Let Murmur type for you", Step.BATTERY to "Try it", Step.NOTIFICATIONS to "Try it", Step.TRY to "Try it",
        )
        assertEquals(Step.entries, old.keys.toList())
        for ((s, title) in old) {
            nothingGranted()
            val way = if (s == Step.ORGANIZATION) listOf(Step.WELCOME, s) else (Step.entries - Step.ORGANIZATION).filter { it <= s }
            assertEquals("$s", title, heading(at(*way.toTypedArray()).get()).text)
            grant(*Item.entries.toTypedArray())
            assertEquals("$s, all granted", if (s.item == null) title else "Try it", heading(at(*way.toTypedArray()).get()).text)
        }
        nothingGranted()
    }

    @Test fun accessibilityBlockedThenAllowed() = blockedThenAllowed(Item.ACCESSIBILITY, Step.ACCESSIBILITY, "Open settings", Settings.ACTION_ACCESSIBILITY_SETTINGS)

    /** Android 15 blocks this one too, and it comes first. */
    @Config(sdk = [35]) @Test fun displayOverOtherAppsBlockedThenAllowed() = blockedThenAllowed(Item.OVERLAY, Step.OVERLAY, "Open settings", Settings.ACTION_MANAGE_OVERLAY_PERMISSION)

    private fun blockedThenAllowed(item: Item, s: Step, on: String, page: String) {
        val c = at(Step.WELCOME, s)
        val a = c.get()
        shows(a, "Greyed out? Tap it, then come back.")
        assertNull("App info has nothing to allow yet", button(a, "Open App info"))
        tap(a, on)
        assertEquals(page, opened(a))
        c.away()
        assertEquals(s, step)
        shows(a, "Greyed out? App info › ⋮ › Allow restricted settings.")
        assertNotNull("it may have been something else", button(a, on))
        // Android ends the app while its page is open.
        tap(a, "Open App info")
        val info = shadowOf(a).nextStartedActivity
        assertEquals(Settings.ACTION_APPLICATION_DETAILS_SETTINGS to "package:${ctx.packageName}", info.action to info.dataString)
        val state = Bundle(); c.pause().stop().saveInstanceState(state).destroy(); forget()
        val c2 = page(state)
        val b = c2.get()
        assertEquals(s, step)
        assertNull("allowed: now the switch", button(b, "Open App info"))
        tap(b, on)
        assertEquals(page, opened(b))
        c2.away { grant(item) }
        assertTrue("$step", step > s)
        showsNot(b, "Allow restricted settings")
    }

    /** singleTask: the icon ends the setup's page and opens a new one without its state. */
    @Test fun theIconFindsTheWayOutOfABlockToo() {
        val c = at(Step.WELCOME, Step.ACCESSIBILITY)
        tap(c.get(), "Open settings")
        c.pause().stop().destroy()
        val c2 = page()
        shows(c2.get(), "Greyed out? App info › ⋮ › Allow restricted settings.")
        tap(c2.get(), "Open App info")
        c2.pause().stop().destroy()
        val a = page().get()
        assertNull("allowed: now the switch", button(a, "Open App info"))
        assertNotNull(button(a, "Open settings"))
    }

    /** A phone without Android's page for it. */
    @Test fun withoutTheSettingsPageAppInfoOpens() {
        shadowOf(ctx).checkActivities(true)
        val restore = page().get()
        tap(restore, "Restore a backup")
        assertEquals("No app to pick a file with", ShadowToast.getTextOfLatestToast())
        val info = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${ctx.packageName}"))
        @Suppress("DEPRECATION")
        shadowOf(ctx.packageManager).addResolveInfoForIntent(info, ResolveInfo().apply { activityInfo = ActivityInfo().apply { packageName = "com.example.settings"; name = "AppInfo" } })
        for (s in listOf(Step.OVERLAY, Step.ACCESSIBILITY)) {
            val a = at(Step.WELCOME, s).get()
            tap(a, "Open settings")
            assertEquals("$s", Settings.ACTION_APPLICATION_DETAILS_SETTINGS, opened(a))
        }
    }

    @Test fun displayOverOtherAppsIsNotBlockedBefore15() {
        val c = at(Step.WELCOME, Step.OVERLAY)
        tap(c.get(), "Open settings")
        c.away()
        assertTrue(texts(c.get()).none { "Greyed out" in it || "App info" in it })
    }

    /** On, but it stopped answering: another trouble, with its own words. */
    @Test fun anAccessibilityServiceThatDoesNotAnswerIsNotCalledBlocked() {
        grant(Item.ACCESSIBILITY)
        // Two looks some time apart, as the app's own does it.
        repeat(2) { org.robolectric.shadows.ShadowSystemClock.advanceBy(Duration.ofMinutes(1)); app.accessibilityHealth() }
        val c = at(Step.WELCOME, Step.ACCESSIBILITY)
        val a = c.get()
        assertEquals("Murmur stopped responding", heading(a).text)
        shows(a, "Turn it off and on again in Accessibility.")
        tap(a, "Open settings")
        assertEquals(Settings.ACTION_ACCESSIBILITY_SETTINGS, opened(a))
        c.away()
        assertTrue(texts(a).toString(), texts(a).none { "Greyed out" in it || "App info" in it })
    }

    /** After two refusals Android shows no question any more; one that was only closed comes again. */
    @Test fun aRefusedMicrophoneLeadsToAppInfo() {
        val ask = "Allow the microphone"
        val permission = Manifest.permission.RECORD_AUDIO
        fun answer(a: FirstRunActivity, seconds: Long, again: Boolean) {
            tap(a, ask)
            org.robolectric.shadows.ShadowSystemClock.advanceBy(Duration.ofSeconds(seconds))
            shadowOf(ctx.packageManager).setShouldShowRequestPermissionRationale(permission, again)
            a.onRequestPermissionsResult(1, arrayOf(permission), intArrayOf(PackageManager.PERMISSION_DENIED)); idle()
        }
        val a = at(Step.WELCOME, Step.MIC).get()
        answer(a, 3, again = false)
        assertNull("closed without an answer", button(a, "Open App info"))
        answer(a, 3, again = true)
        assertNull("the first refusal can be asked again", button(a, "Open App info"))
        answer(a, 3, again = false)
        shows(a, "Nothing happens? App info › Permissions.")
        assertNotNull(button(a, ask))
        tap(a, "Open App info")
        assertEquals(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, opened(a))

        forget()
        val b = at(Step.WELCOME, Step.MIC).get()
        answer(b, 0, again = false)
        shows(b, "Nothing happens? App info › Permissions.")
        tap(b, "Skip")
        assertEquals(Step.OVERLAY, step)
        assertNull("that was about the microphone", button(b, "Open App info"))
    }

    // ---- away and back ----

    private fun wayTo(s: Step) = listOf(Step.WELCOME, s).distinct()
    private val pages = listOf(Step.WELCOME, Step.MIC, Step.OVERLAY, Step.ACCESSIBILITY, Step.TRY)

    @Test fun theProcessEndsAtEachStep() {
        for (s in pages) {
            app.settings.firstRun = wayTo(s)
            val c = page()
            val was = texts(c.get())
            val state = Bundle(); c.pause().stop().saveInstanceState(state).destroy(); forget()
            assertEquals("$s, from the recent apps", was, texts(page(state).get()))
            assertEquals("$s, from the icon", was, texts(page().get()))
            assertEquals(wayTo(s), app.settings.firstRun)
            val home = Robolectric.buildActivity(MainActivity::class.java).also { open += it }.setup().get()
            assertEquals("$s, over Home", FirstRunActivity::class.java.name, shadowOf(home).nextStartedActivity.component?.className)
        }
    }

    /** The organization's page is over this one: it comes back too, and once. */
    @Test fun theProcessEndsAtTheOrganizationsPage() {
        val c = page()
        tap(c.get(), OrgSetupActivity.TITLE)
        assertEquals(OrgSetupActivity::class.java.name, shadowOf(c.get()).nextStartedActivity.component?.className)
        val state = Bundle(); c.pause().stop().saveInstanceState(state).destroy(); forget()
        assertNull("Android brings it back itself", shadowOf(page(state).get()).nextStartedActivity)
        assertEquals("from the icon", OrgSetupActivity::class.java.name, shadowOf(page().get()).nextStartedActivity.component?.className)
        assertEquals(Step.ORGANIZATION, step)
    }

    @Test fun turningThePhoneKeepsTheStepAndTheWords() {
        val c = at(Step.WELCOME, Step.TRY)
        walk(c.get().window.decorView).filterIsInstance<EditText>().single().setText("a few words")
        c.recreate()
        assertEquals("a few words", walk(c.get().window.decorView).filterIsInstance<EditText>().single().text.toString())
        assertEquals("Try it", heading(c.get()).text)
        assertTrue(app.ownScreens.front.value.dictationScreen)
    }

    @Test fun backIsOneStepBack() {
        val a = at(Step.WELCOME, Step.MIC, Step.OVERLAY).get()
        walk(a.window.decorView).first { it.contentDescription == "Back" }.performClick(); idle()
        assertEquals("Let Murmur hear you", heading(a).text)
        // Granted meanwhile: nothing to do there.
        app.settings.firstRun = listOf(Step.WELCOME, Step.MIC, Step.OVERLAY); aSecond()
        grant(Item.MIC)
        @Suppress("DEPRECATION") a.onBackPressed(); idle()
        assertEquals("Murmur", heading(a).text)
        assertFalse(a.isFinishing)
        @Suppress("DEPRECATION") a.onBackPressed()
        assertTrue("out of the app", a.isFinishing)
        assertEquals("the setup is still to do", listOf(Step.WELCOME), app.settings.firstRun)
    }

    // ---- a backup ----

    private fun restore(a: FirstRunActivity, json: String, answer: Int = AlertDialog.BUTTON_POSITIVE, meanwhile: () -> Unit = {}) {
        tap(a, "Restore a backup")
        val asked = shadowOf(a).nextStartedActivityForResult
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, asked.intent.action)
        val uri = Uri.parse("content://dev.murmur.test/backup.json")
        shadowOf(ctx.contentResolver).registerInputStream(uri, json.byteInputStream())
        shadowOf(a).receiveResult(asked.intent, Activity.RESULT_OK, Intent().setData(uri))
        waitFor("the file") { !running("backup-read") && ShadowAlertDialog.getLatestAlertDialog()?.isShowing == true }
        ShadowAlertDialog.getLatestAlertDialog().getButton(answer).performClick(); idle()
        meanwhile()
        waitFor("the restore") { !running("backup-restore") }
    }

    @Test fun aRestoredBackupLeadsToThePermissions() {
        val fresh = app.dev.load()
        app.dev.save(fresh.copy(host = "murmur.example.com", token = "a-token-0123456789"))
        app.settings.save(app.settings.load().copy(language = "he"))
        val json = BackupIo(app).export()
        app.dev.save(fresh); app.settings.save(app.settings.load().copy(language = "auto"))
        app.settings.firstRun = listOf(Step.WELCOME)
        val a = page().get()
        restore(a, json, AlertDialog.BUTTON_NEGATIVE)
        assertEquals(Step.WELCOME, step)
        restore(a, json)
        assertEquals("he", app.settings.load().language)
        assertEquals("as Settings says it", "Restored. Enter again: Murmur key.", ShadowToast.getTextOfLatestToast())
        assertEquals("a backup can't bring those", "Let Murmur hear you", heading(a).text)
        assertEquals(listOf(Step.WELCOME, Step.MIC), app.settings.firstRun)
        // The toast is gone by then.
        app.settings.firstRun = listOf(Step.WELCOME, Step.TRY); aSecond()
        shows(a, "Keys are missing. Enter in Settings: Murmur key.")
        walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.startsWith("Keys are missing") }.performClick()
        assertEquals(dev.murmur.data.Functions.Engine.SERVER, EnginesActivity.engineOf(shadowOf(a).nextStartedActivity))
        app.dev.save(app.dev.load().copy(token = "a-token-0123456789")); aSecond()
        showsNot(a, "Keys are missing")
    }

    /** The phone was turned meanwhile: the page that is there now goes on. */
    @Test fun aRestoreOutlivesItsPage() {
        val json = BackupIo(app).export()
        val c = page()
        val hold = java.util.concurrent.CountDownLatch(1)
        app.documentsIo.submit { hold.await() }
        val old = c.get()
        restore(old, json) { assertTrue("it waits", running("backup-restore")); c.recreate(); hold.countDown() }
        aSecond()
        assertTrue(c.get() !== old && old.isDestroyed)
        assertEquals("Let Murmur hear you", heading(c.get()).text)
        assertEquals(listOf(Step.WELCOME, Step.MIC), app.settings.firstRun)
    }

    @Test fun aFileThatIsNoBackupChangesNothing() {
        val a = page().get()
        restore(a, "not a backup")
        assertEquals(listOf(Step.WELCOME), app.settings.firstRun)
        assertEquals("Can't restore this file", shadowOf(ShadowAlertDialog.getLatestAlertDialog()).title)
    }

    /** A backup has no models: the last step offers one, unless the restored settings dictate elsewhere. */
    @Test fun aRestoredPhoneIsOfferedItsModelAtTheEnd() {
        val json = BackupIo(app).export()
        val a = page().get()
        restore(a, json)
        app.settings.firstRun = listOf(Step.WELCOME, Step.TRY); aSecond()
        shows(a, "Get 661 MB")
    }

    // ---- TalkBack, and the largest font ----

    @Test fun everyPageReadsWell() {
        shadowOf(ctx.getSystemService(AccessibilityManager::class.java)).run { setEnabled(true); setTouchExplorationEnabled(true) }
        for (s in pages) {
            val a = at(*wayTo(s).toTypedArray()).get(); idle()
            assertTrue("$s: focus starts at its heading", heading(a).isAccessibilityFocused)
            val back = walk(a.window.decorView).firstOrNull { it.contentDescription == "Back" }
            if (back != null) assertEquals("Back is read after it", heading(a).id, back.accessibilityTraversalAfter)
            for (b in walk(a.window.decorView).filterIsInstance<Button>().filter(::visible)) assertTrue("$s ${b.text}", !(b.contentDescription ?: b.text).isNullOrBlank())
            button(a, "Skip")?.let { assertTrue(it.contentDescription.toString(), it.contentDescription.length > "Skip ".length) }
            assertEquals("one main button, but two ways to start", if (s == Step.WELCOME) 2 else 1, mainButtons(a).size)
            UiTestKit.assertTouchTargets(a, "$s")
        }
        val org = Robolectric.buildActivity(OrgSetupActivity::class.java, OrgSetupActivity.intent(ctx, firstRun = true)).setup().visible().get(); idle()
        assertEquals(OrgSetupActivity.TITLE, heading(org).text)
        assertTrue(heading(org).isAccessibilityFocused)
        val a = at(Step.WELCOME).get()
        assertEquals("Use this phone. Downloads 661 MB", button(a, "Use this phone")!!.contentDescription)
        assertEquals("not read twice", View.IMPORTANT_FOR_ACCESSIBILITY_NO, walk(a.window.decorView).first { it is TextView && it.text.startsWith("Downloads") }.importantForAccessibility)
    }

    /** Every text is there in full, inside the page, and the page scrolls to its end. */
    private fun assertNothingCut(a: Activity, what: String) {
        val decor = a.window.decorView
        for (v in walk(decor).filterIsInstance<TextView>().filter { visible(it) && it.text.isNotEmpty() }) {
            val l = v.layout ?: throw AssertionError("$what: ${v.text} has no layout")
            assertEquals("$what: ${v.text}", 0, (0 until l.lineCount).sumOf { l.getEllipsisCount(it) })
            assertTrue("$what: ${v.text} is ${l.height} high in ${v.height}", l.height <= v.height - v.paddingTop - v.paddingBottom)
            val at = IntArray(2).also(v::getLocationInWindow)
            assertTrue("$what: ${v.text} at ${at[0]}, ${v.width} wide", at[0] >= 0 && at[0] + v.width <= decor.width)
            for (i in 0 until l.lineCount) {
                assertTrue("$what: ${v.text}", l.getLineMax(i) <= v.width - v.paddingLeft - v.paddingRight + 1)
                val end = l.getLineEnd(i)
                assertFalse("$what: a word of ${v.text} is broken", end < v.text.length && v.text[end - 1].isLetter() && v.text[end].isLetter())
            }
        }
        val s = walk(decor).filterIsInstance<ScrollView>().first()
        val page = s.getChildAt(0).height
        s.scrollTo(0, page); idle()
        assertTrue("$what: its end", s.scrollY + s.height - s.paddingTop - s.paddingBottom >= page)
        s.scrollTo(0, 0)
    }

    @Test fun theLargestFontFitsASmallPhone() = withFont(2f) { eachPage { name, a -> assertNothingCut(a, name) } }
    @Config(qualifiers = "w640dp-h360dp-land-xxhdpi") @Test fun theLargestFontFitsASmallPhoneTurned() = withFont(2f) { eachPage { name, a -> assertNothingCut(a, name) } }

    private fun withFont(scale: Float, f: () -> Unit) { RuntimeEnvironment.setFontScale(scale); try { f() } finally { RuntimeEnvironment.setFontScale(1f) } }

    /** Every page there is, in the order a person sees them. */
    private fun eachPage(look: (String, Activity) -> Unit) {
        fun f(name: String, a: Activity) { UiTestKit.bars(a); look(name, a) }
        nothingGranted()
        app.settings.firstRun = listOf(Step.WELCOME)
        f("01-welcome", page().get())
        f("02-organization", Robolectric.buildActivity(OrgSetupActivity::class.java, OrgSetupActivity.intent(ctx, firstRun = true)).setup().visible().get())
        f("03-microphone", at(Step.WELCOME, Step.MIC).get())
        f("04-display-over-other-apps", at(Step.WELCOME, Step.OVERLAY).get())
        val e = at(Step.WELCOME, Step.ACCESSIBILITY)
        f("05-accessibility", e.get())
        tap(e.get(), "Open settings"); e.away()
        f("06-accessibility-blocked", e.get())
        f("07-try-it-missing", at(Step.WELCOME, Step.TRY).get())
        grant(*Item.entries.toTypedArray())
        // On, and two looks without an answer.
        repeat(2) { org.robolectric.shadows.ShadowSystemClock.advanceBy(Duration.ofMinutes(1)); app.accessibilityHealth() }
        f("08-accessibility-stopped-responding", at(Step.WELCOME, Step.ACCESSIBILITY).get())
        app.accessibility = Answering
        try {
            val hold = java.util.concurrent.CountDownLatch(1)
            hub.then = { hold.await(); null }
            tap(at(Step.WELCOME).get(), "Use this phone")
            waitFor("half of it") { (ServerDownloads.job?.done ?: 0) > 300_000_000 }
            val d = at(Step.WELCOME, Step.TRY).get()
            f("09-try-it-downloading", d)
            tap(d, "Cancel"); hold.countDown(); ended()
            f("10-try-it-cancelled", d)
            tap(d, "Get 661 MB"); ended()
            f("11-try-it", at(Step.WELCOME, Step.TRY).get())
            app.dev.save(app.dev.load().copy(host = "murmur.example.com"))
            f("12-try-it-key-missing", at(Step.WELCOME, Step.TRY).get())
        } finally { app.accessibility = null }
    }

    private object Answering : AccessibilityBridge {
        override suspend fun insertTextAndVerify(text: String) = error("not used")
        override suspend fun sendKey(key: PasteKey) = error("not used")
        override fun captureFieldContext() = null
        override fun onDictationActive(active: Boolean) {}
    }

    // ---- pictures ----

    private fun draw(look: Look) = look.use { eachPage { name, a -> UiTestKit.drawPage(a, "first-run", "$name-${look.file}") } }

    @Test fun drawLight() = draw(Look.LIGHT)
    @Test fun drawDark() = draw(Look.DARK)
    @Test fun drawDarkLargest() = draw(Look.DARK_LARGEST)
}
