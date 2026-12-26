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
import android.graphics.Bitmap
import android.graphics.Canvas
import android.net.Uri
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.view.View
import android.view.accessibility.AccessibilityManager
import android.widget.Button
import android.widget.EditText
import android.widget.ScrollView
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.core.AsrEngine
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
import org.robolectric.shadows.ShadowAlertDialog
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
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w360dp-h640dp-xxhdpi")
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
                "Murmur", "Speak, and it's written.", "Use this phone only", "Works offline. Downloads a speech model.",
                "Set up with my organization", "Sets the server, engines and speech model for you.", "Restore a backup", "Set up later",
            ),
            texts(a),
        )
    }

    @Test fun setUpLaterIsHomeAsEverWithItsNotices() {
        val a = page().get()
        tap(a, "Set up later")
        assertTrue(a.isFinishing)
        val home = Robolectric.buildActivity(MainActivity::class.java).also { open += it }.setup().visible().get()
        assertNull("not again", shadowOf(home).nextStartedActivity)
        shows(home, "Dictation can't start yet. Allow Microphone")
        shows(home, MainActivity.SETUP_CLEANUP)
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
        assertEquals("What's new, as before", SettingsActivity::class.java.name, shadowOf(c.get()).nextStartedActivity.component?.className)
        assertNull(shadowOf(c.get()).nextStartedActivity)
        app.settings.whatsNewPending = false
        c.pause().stop().restart().start().resume()
        assertNull("nor later", shadowOf(c.get()).nextStartedActivity)
    }

    // ---- this phone only ----

    @Test fun fromTheFirstTapToADictation() {
        val c = page()
        val a = c.get()
        tap(a, "Use this phone only")
        assertEquals(listOf("Speech model", "Parakeet TDT 0.6B", "Recommended · English · fastest", "Download 661 MB", "Other models", "Skip"), texts(a).filter { it.isNotEmpty() })
        assertTrue(walk(a.window.decorView).any { it.contentDescription == "Parakeet TDT 0.6B. Recommended · English · fastest" })
        assertEquals("nothing is fetched before a tap", 0, hub.asked.size)
        tap(a, "Download 661 MB"); ended()
        shows(a, "Continue")
        assertNull(button(a, "Skip"))
        tap(a, "Continue")

        assertEquals("Microphone", heading(a).text)
        tap(a, "Grant")
        assertTrue(Manifest.permission.RECORD_AUDIO in shadowOf(a).lastRequestedPermission.requestedPermissions)
        grant(Item.MIC); aSecond()
        assertEquals("Display over other apps", heading(a).text)
        tap(a, "Allow")
        assertEquals(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, opened(a))
        c.away { grant(Item.OVERLAY) }
        assertEquals("Accessibility service", heading(a).text)
        shows(a, SetupChecklist.A11Y_USE)
        tap(a, "Turn on")
        assertEquals(Settings.ACTION_ACCESSIBILITY_SETTINGS, opened(a))
        c.away { grant(Item.ACCESSIBILITY) }
        assertEquals("Battery optimisation", heading(a).text)
        tap(a, "Allow")
        assertEquals(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, opened(a))
        c.away { grant(Item.BATTERY) }
        assertEquals("Notifications", heading(a).text)
        assertFalse("no bubble before there is something to dictate into", app.ownScreens.front.value.dictationScreen)
        tap(a, "Allow")
        grant(Item.NOTIFICATIONS); aSecond()

        // Everything a dictation needs but the microphone and the model's own work.
        assertEquals(listOf("Try it", "Tap the box, then the bubble, and talk.", "Done"), texts(a).filter { it.isNotEmpty() })
        assertEquals(listOf(DevSettings.Route.CLIENT), SpeechEngines.planned(app.dev.load(), app.engine.phoneSpeechReady()))
        val front = app.ownScreens.front.value
        assertFalse(front.hidesBubble)
        assertFalse(OwnAppGate.blocks(ctx.packageName, ctx.packageName, front.dictationScreen))
        val box = walk(a.window.decorView).filterIsInstance<EditText>().single()
        assertTrue(box.isEnabled && box.onCheckIsTextEditor())
        tap(a, "Done")
        assertTrue(a.isFinishing)
        assertEquals(emptyList<Step>(), app.settings.firstRun)
    }

    /** With Automatic, the language nobody has to choose: also Hebrew alone (its model is no default one), whatever the keyboard. */
    @Test fun theRecommendedModelDictatesInThePhonesLanguage() {
        for ((language, says) in listOf("he" to "Download 104 MB", "fr" to "Download 59 MB", "en" to "Download 661 MB")) {
            Locale.setDefault(Locale(language))
            val a = at(Step.WELCOME, Step.MODEL).get()
            tap(a, says); ended()
            shows(a, "Continue")
            assertTrue(language, app.engine.phoneSpeechReady())
            app.engine.run { for (d in listOf(modelsDir(), parakeetDir(), hebrewDir())) d.deleteRecursively() }
            app.settings.modelPath = null; app.settings.parakeetPath = null; app.settings.hebrewModelPath = null
            app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.WHISPER))
            assertFalse(app.engine.phoneSpeechReady())
        }
    }

    @Test fun anotherModelCanBePicked() {
        val a = at(Step.WELCOME, Step.MODEL).get()
        tap(a, "Other models")
        shows(a, "Recommended · English · fastest · 661 MB")
        assertNull("they are all here", button(a, "Other models"))
        UiTestKit.rowTitled(a, "Whisper base English").performClick(); idle()
        tap(a, "Download 59 MB"); ended()
        assertEquals("ggml-base.en-q5_1.bin", File(app.settings.modelPath!!).name)
        shows(a, "Continue")
        // Another one instead: the button is that one's.
        UiTestKit.rowTitled(a, "Whisper tiny English").performClick(); idle()
        shows(a, "Download 32 MB")
    }

    @Test fun theNextStepsGoOnWhileItDownloads() {
        val hold = java.util.concurrent.CountDownLatch(1)
        hub.then = { hold.await(); null }
        val c = at(Step.WELCOME, Step.MODEL)
        val a = c.get()
        tap(a, "Download 661 MB")
        waitFor("half of it") { (ServerDownloads.job?.done ?: 0) > 300_000_000 }
        aSecond()
        shows(a, "Downloading Parakeet TDT 0.6B… ")
        assertNotNull("it can be stopped", button(a, "Cancel"))
        tap(a, "Continue")
        assertEquals(Step.MIC, step)
        app.settings.firstRun = listOf(Step.WELCOME, Step.MODEL, Step.TRY)
        aSecond()
        shows(a, "Try it")
        shows(a, "Downloading Parakeet TDT 0.6B… ")
        val box = walk(a.window.decorView).filterIsInstance<EditText>().single()
        box.setText("hello")
        hold.countDown(); ended()
        showsNot(a, "Downloading")
        assertTrue("the box was left alone", walk(a.window.decorView).filterIsInstance<EditText>().single() === box && box.text.toString() == "hello")
        assertTrue(app.engine.phoneSpeechReady())
    }

    @Test fun offlineAtTheDownload() {
        fun cut() { hub.then = { LibraryFailure("network", "no connection") } }
        cut()
        val a = at(Step.WELCOME, Step.MODEL).get()
        tap(a, "Download 661 MB"); ended()
        shows(a, "Download stopped: no connection; tap Resume to continue.")
        val rest = texts(a).first { it.startsWith("Resume ") }
        cut()
        tap(a, rest); ended()
        // On without it: the last step still has it.
        tap(a, "Skip")
        assertEquals(Step.MIC, step)
        app.settings.firstRun = listOf(Step.WELCOME, Step.MODEL, Step.TRY); aSecond()
        shows(a, "Download stopped: no connection")
        tap(a, texts(a).first { it.startsWith("Resume ") }); ended()
        assertTrue(app.engine.phoneSpeechReady())
        assertTrue(texts(a).toString(), texts(a).none { it.startsWith("Resume") || it.startsWith("Download") })
    }

    @Test fun mobileDataIsAskedFor() {
        mobileData(app, true)
        val a = at(Step.WELCOME, Step.MODEL).get()
        tap(a, "Download 661 MB")
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertEquals("Download 661 MB?", shadowOf(d).title)
        d.getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        assertNull(ServerDownloads.job)
        assertEquals("no", 0, hub.asked.size)
        assertEquals(Step.MODEL, step)
        tap(a, "Download 661 MB")
        ShadowAlertDialog.getLatestAlertDialog().getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle(); ended()
        assertTrue("yes", app.engine.phoneSpeechReady())
        shows(a, "Continue")
    }

    @Test fun withoutRoomItIsSaidAndNothingStarts() {
        val m = (PhoneModels.source() as ListResult.Ok).models.first { it.id == "whisper-base-q5_1" }
        val huge = m.copy(id = "huge", title = "Huge", catalogueId = null, files = listOf(LibraryFile("huge.bin", 1L shl 60, "0".repeat(64))))
        PhoneModels.source = { ListResult.Ok(listOf(huge)) }
        mobileData(app, true)
        val a = at(Step.WELCOME, Step.MODEL).get()
        tap(a, texts(a).first { it.startsWith("Download ") })
        shows(a, "Not enough free space: needs 1152921504.6 GB")
        assertNull("not even a question", ShadowAlertDialog.getLatestAlertDialog())
        assertEquals(0, hub.asked.size)
        tap(a, "Skip")
        assertEquals(Step.MIC, step)
    }

    /** Set by the organization's sign-in, which goes on after Back: a download would stop at once. */
    @Test fun aServerSetMeanwhileTakesTheDownloadAway() {
        val a = at(Step.WELCOME, Step.MODEL).get()
        assertNotNull(button(a, "Download 661 MB"))
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", token = "a-token-0123456789"))
        aSecond()
        assertEquals(listOf("Speech model", "This phone uses your Murmur server.", "Continue"), texts(a).filter { it.isNotEmpty() })
    }

    /** The app's own reading of D239's Automatic, with an unknown keyboard: Hebrew only while no other speech model is here. */
    @Test fun automaticIsHebrewOnlyWithoutAnotherModel() {
        fun setting() = texts(Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx)).also { open += it }.setup().visible().get()).first { it.startsWith("Automatic") }
        Locale.setDefault(Locale("he"))
        tap(at(Step.WELCOME, Step.MODEL).get(), "Download 104 MB"); ended()
        assertEquals(LanguageDefault.Resolved("he", LanguageDefault.Source.MODEL), app.resolveLanguage())
        assertEquals("Automatic (Hebrew)", setting())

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
        assertEquals("Automatic", setting())
    }

    @Test fun skippedModelIsOfferedAtTheEnd() {
        val a = at(Step.WELCOME, Step.MODEL, Step.TRY).get()
        val get = button(a, "Download 661 MB")!!
        assertEquals("Download 661 MB, Parakeet TDT 0.6B", get.contentDescription)
        tap(a, "Download 661 MB"); ended()
        assertNull(button(a, "Download 661 MB"))
    }

    /** Back from the organization's setup, then this phone only: its server has the models now. */
    @Test fun withAServerThereIsNothingToDownload() {
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", token = "a-token-0123456789"))
        val a = at(Step.WELCOME, Step.MODEL).get()
        assertEquals(listOf("Speech model", "This phone uses your Murmur server.", "Continue"), texts(a).filter { it.isNotEmpty() })
        PhoneModels.source = { ListResult.Failed(LibraryFailure("other", "no library")) }
        app.dev.save(DevSettings.defaults())
        val b = at(Step.WELCOME, Step.MODEL).get()
        shows(b, "No model for this phone.")
        tap(b, "Continue")
        assertEquals(Step.MIC, step)
        assertTrue(texts(at(Step.WELCOME, Step.TRY).get()).none { it.startsWith("Download") })
    }

    // ---- permissions ----

    @Test fun whatIsGrantedIsSkipped() {
        for (i in Item.entries) {
            shadowOf(ctx).denyPermissions(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS)
            ShadowSettings.setCanDrawOverlays(false)
            Settings.Secure.putString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, "")
            shadowOf(ctx.getSystemService(PowerManager::class.java)).setIgnoringBatteryOptimizations(ctx.packageName, false)
            grant(i)
            val a = at(Step.WELCOME, Step.MODEL).get()
            tap(a, "Skip")
            while (step != Step.TRY) tap(a, "Skip")
            assertEquals("$i", Item.entries - i, app.settings.firstRun.mapNotNull { it.item })
            a.finish()
        }
        grant(*Item.entries.toTypedArray())
        val a = at(Step.WELCOME, Step.MODEL).get()
        tap(a, "Skip")
        assertEquals(listOf(Step.WELCOME, Step.MODEL, Step.TRY), app.settings.firstRun)
        showsNot(a, "Dictation can't start yet")
    }

    @Test fun everyStepCanBeSkippedAndTheEndSaysWhatIsMissing() {
        val a = page().get()
        tap(a, "Use this phone only")
        for (title in listOf("Speech model", "Microphone", "Display over other apps", "Accessibility service", "Battery optimisation", "Notifications")) {
            assertEquals(title, heading(a).text)
            tap(a, "Skip")
        }
        shows(a, "Dictation can't start yet. Allow Microphone, Display over other apps and Accessibility service in Permissions.")
        walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.startsWith("Dictation can't start yet") }.performClick()
        assertEquals(PermissionsActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
        // Granted there.
        grant(Item.MIC, Item.OVERLAY, Item.ACCESSIBILITY); aSecond()
        showsNot(a, "Dictation can't start yet")
        tap(a, "Done")
        assertEquals(emptyList<Step>(), app.settings.firstRun)
    }

    @Test fun accessibilityBlockedThenAllowed() = blockedThenAllowed(Item.ACCESSIBILITY, Step.ACCESSIBILITY, "Turn on", Settings.ACTION_ACCESSIBILITY_SETTINGS)

    /** Android 15 blocks this one too, and it comes first. */
    @Config(sdk = [35]) @Test fun displayOverOtherAppsBlockedThenAllowed() = blockedThenAllowed(Item.OVERLAY, Step.OVERLAY, "Allow", Settings.ACTION_MANAGE_OVERLAY_PERMISSION)

    private fun blockedThenAllowed(item: Item, s: Step, on: String, page: String) {
        val c = at(Step.WELCOME, Step.MODEL, s)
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
        val c = at(Step.WELCOME, Step.MODEL, Step.ACCESSIBILITY)
        tap(c.get(), "Turn on")
        c.pause().stop().destroy()
        val c2 = page()
        shows(c2.get(), "Greyed out? App info › ⋮ › Allow restricted settings.")
        tap(c2.get(), "Open App info")
        c2.pause().stop().destroy()
        val a = page().get()
        assertNull("allowed: now the switch", button(a, "Open App info"))
        assertNotNull(button(a, "Turn on"))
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
        for ((s, on) in listOf(Step.OVERLAY to "Allow", Step.ACCESSIBILITY to "Turn on", Step.BATTERY to "Allow")) {
            val a = at(Step.WELCOME, s).get()
            tap(a, on)
            assertEquals("$s", Settings.ACTION_APPLICATION_DETAILS_SETTINGS, opened(a))
        }
    }

    @Test fun displayOverOtherAppsIsNotBlockedBefore15() {
        val c = at(Step.WELCOME, Step.MODEL, Step.OVERLAY)
        tap(c.get(), "Allow")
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
        shows(a, SetupChecklist.A11Y_GHOST)
        tap(a, "Fix")
        assertEquals(Settings.ACTION_ACCESSIBILITY_SETTINGS, opened(a))
        c.away()
        assertTrue(texts(a).toString(), texts(a).none { "Greyed out" in it || "App info" in it })
    }

    @Test fun aRefusedMicrophoneLeadsToAppInfo() = refused(Step.MIC, "Grant", Manifest.permission.RECORD_AUDIO)
    @Test fun refusedNotificationsLeadToAppInfo() = refused(Step.NOTIFICATIONS, "Allow", Manifest.permission.POST_NOTIFICATIONS)

    /** After two refusals Android shows no question any more; one that was only closed comes again. */
    private fun refused(s: Step, ask: String, permission: String) {
        fun answer(a: FirstRunActivity, seconds: Long, again: Boolean) {
            tap(a, ask)
            org.robolectric.shadows.ShadowSystemClock.advanceBy(Duration.ofSeconds(seconds))
            shadowOf(ctx.packageManager).setShouldShowRequestPermissionRationale(permission, again)
            a.onRequestPermissionsResult(1, arrayOf(permission), intArrayOf(PackageManager.PERMISSION_DENIED)); idle()
        }
        val a = at(Step.WELCOME, s).get()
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
        val b = at(Step.WELCOME, s).get()
        answer(b, 0, again = false)
        shows(b, "Nothing happens? App info › Permissions.")
        tap(b, "Skip")
        assertTrue("$step", step > s)
    }

    // ---- away and back ----

    private fun wayTo(s: Step) = if (s == Step.WELCOME) listOf(s) else listOf(Step.WELCOME, Step.MODEL, s).distinct()
    private val pages = Step.entries - Step.ORGANIZATION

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
        val c = at(Step.WELCOME, Step.MODEL, Step.TRY)
        walk(c.get().window.decorView).filterIsInstance<EditText>().single().setText("a few words")
        c.recreate()
        assertEquals("a few words", walk(c.get().window.decorView).filterIsInstance<EditText>().single().text.toString())
        assertEquals("Try it", heading(c.get()).text)
        assertTrue(app.ownScreens.front.value.dictationScreen)
    }

    @Test fun backIsOneStepBack() {
        val a = at(Step.WELCOME, Step.MODEL, Step.MIC, Step.OVERLAY).get()
        walk(a.window.decorView).first { it.contentDescription == "Back" }.performClick(); idle()
        assertEquals("Microphone", heading(a).text)
        // Granted meanwhile: nothing to do there.
        app.settings.firstRun = listOf(Step.WELCOME, Step.MODEL, Step.MIC, Step.OVERLAY); aSecond()
        grant(Item.MIC)
        @Suppress("DEPRECATION") a.onBackPressed(); idle()
        assertEquals("Speech model", heading(a).text)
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
        assertEquals("as Settings says it", "Restored. Enter again: Murmur server token.", ShadowToast.getTextOfLatestToast())
        assertEquals("a backup can't bring those", "Microphone", heading(a).text)
        assertEquals(listOf(Step.WELCOME, Step.MIC), app.settings.firstRun)
        // The toast is gone by then.
        app.settings.firstRun = listOf(Step.WELCOME, Step.TRY); aSecond()
        shows(a, "Keys are missing. Enter in Settings › Engines: Murmur server token.")
        walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.startsWith("Keys are missing") }.performClick()
        assertEquals(EnginesActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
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
        assertEquals("Microphone", heading(c.get()).text)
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
        shows(a, "Download 661 MB")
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
            assertEquals("one main button", 1, walk(a.window.decorView).filterIsInstance<Button>().count { visible(it) && it.currentTextColor == DevUi(a).t.onButton })
            UiTestKit.assertTouchTargets(a, "$s")
        }
        val org = Robolectric.buildActivity(OrgSetupActivity::class.java, OrgSetupActivity.intent(ctx, firstRun = true)).setup().visible().get(); idle()
        assertEquals(OrgSetupActivity.TITLE, heading(org).text)
        assertTrue(heading(org).isAccessibilityFocused)
        val a = at(Step.WELCOME).get()
        assertEquals("Use this phone only. Works offline. Downloads a speech model.", button(a, "Use this phone only")!!.contentDescription)
        assertEquals("not read twice", View.IMPORTANT_FOR_ACCESSIBILITY_NO, walk(a.window.decorView).first { it is TextView && it.text.startsWith("Works offline") }.importantForAccessibility)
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
        app.settings.firstRun = listOf(Step.WELCOME)
        f("01-welcome", page().get())
        val c = at(Step.WELCOME, Step.MODEL)
        f("02-model", c.get())
        tap(c.get(), "Other models")
        f("03-other-models", c.get())
        c.get().finish()
        val hold = java.util.concurrent.CountDownLatch(1)
        hub.then = { hold.await(); null }
        val d = at(Step.WELCOME, Step.MODEL).get()
        tap(d, "Download 661 MB")
        waitFor("half of it") { (ServerDownloads.job?.done ?: 0) > 300_000_000 }
        aSecond()
        f("04-model-downloading", d)
        f("05-organization", Robolectric.buildActivity(OrgSetupActivity::class.java, OrgSetupActivity.intent(ctx, firstRun = true)).setup().visible().get())
        f("06-microphone", at(Step.WELCOME, Step.MIC).get())
        f("07-display-over-other-apps", at(Step.WELCOME, Step.OVERLAY).get())
        val e = at(Step.WELCOME, Step.ACCESSIBILITY)
        f("08-accessibility", e.get())
        tap(e.get(), "Turn on"); e.away()
        f("09-accessibility-blocked", e.get())
        f("10-battery", at(Step.WELCOME, Step.BATTERY).get())
        f("11-notifications", at(Step.WELCOME, Step.NOTIFICATIONS).get())
        f("12-try-it-missing", at(Step.WELCOME, Step.TRY).get())
        grant(*Item.entries.toTypedArray())
        f("13-try-it-downloading", at(Step.WELCOME, Step.TRY).get())
        hold.countDown(); ended()
        f("14-try-it", at(Step.WELCOME, Step.TRY).get())
        app.dev.save(app.dev.load().copy(host = "murmur.example.com"))
        f("15-try-it-key-missing", at(Step.WELCOME, Step.TRY).get())
    }

    // ---- pictures ----

    private fun draw(look: String) = eachPage { name, a ->
        val v = a.window.decorView
        // A page taller than the phone is drawn to its end, as scrolling shows it.
        val s = walk(v).filterIsInstance<ScrollView>().first()
        val more = (s.getChildAt(0).height + s.paddingTop + s.paddingBottom - s.height).coerceAtLeast(0)
        if (more > 0) {
            v.measure(View.MeasureSpec.makeMeasureSpec(v.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(v.height + more, View.MeasureSpec.EXACTLY))
            v.layout(0, 0, v.measuredWidth, v.measuredHeight)
        }
        val bmp = Bitmap.createBitmap(v.width, v.height, Bitmap.Config.ARGB_8888)
        v.draw(Canvas(bmp))
        File("build/reports/screens/first-run").apply { mkdirs() }.resolve("$name-$look.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test fun drawLight() = draw("light")
    @Config(qualifiers = "w360dp-h640dp-night-xxhdpi") @Test fun drawDark() = draw("dark")
    @Config(qualifiers = "w360dp-h640dp-night-xxhdpi") @Test fun drawDarkLargest() = withFont(2f) { draw("dark-largest") }
}
