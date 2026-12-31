package dev.murmur.ui

import android.app.Activity
import android.content.DialogInterface
import android.content.Intent
import android.widget.Spinner
import dev.murmur.MurmurApp
import dev.murmur.data.CloudPage
import dev.murmur.data.CustomCleanupSettings
import dev.murmur.data.DevSettings
import dev.murmur.data.FakeCustomAddress
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import java.io.File
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowAlertDialog

/**
 * A compact list (one row per job, its place on the right); a row opens that job's page: a pick is saved at
 * once (OpenRouter after its consent), a place that isn't set up opens its own page first; the old ways in landing here. Draws the list and two function pages to app/build/reports/screens/functions/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h900dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class FunctionsUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.FUNCTIONS)).setup().visible().get()

    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        prefs().edit().remove(KEY).commit()
    }

    private fun prefs() = ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE)
    private val KEY = dev.murmur.data.CloudKeyStore.PREFIX + OpenRouter.ID

    /** Taps [f]'s row; returns the function's page it opens. */
    private fun detail(a: Activity, f: Fn): Activity {
        rowTitled(a, f.title).performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(f.wire, i.getStringExtra(FunctionsPage.EXTRA_FN))
        return Robolectric.buildActivity(SettingsActivity::class.java, i).setup().visible().get()
    }

    private fun Activity.choose(label: String) { rowTitled(this, label).performClick(); idle() }

    private fun listValue(a: Activity, f: Fn) = rowTitled(a, f.title).contentDescription.toString()

    @Test fun aCompactRowPerFunctionWithItsEngine() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OFF)))
        val a = launch()
        val t = texts(a)
        for (f in Fn.entries - Fn.CALLS) assertTrue(f.title, f.title in t)
        assertTrue("no dropdowns or options on the list", walk(a.window.decorView).none { it is Spinner })
        assertFalse("options live on each function's page", "STRENGTH" in t)
        assertEquals("Speech to text, Murmur server", listValue(a, Fn.SPEECH))
        assertEquals("AI cleanup, Off", listValue(a, Fn.CLEANUP))
        assertFalse("calls run on this phone only: nothing to choose", Fn.CALLS.title in t)
        UiTestKit.assertTouchTargets(a, "functions")
    }

    @Test fun aFunctionsPageHoldsTheEngineAndOnlyItsOwnOptions() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(Fn.CLEANUP to Engine.SERVER)))
        val a = launch()
        val cleanup = detail(a, Fn.CLEANUP)
        assertEquals("AI cleanup", cleanup.title.toString())
        val t = texts(cleanup)
        assertTrue(FunctionsPage.RUNS_ON in t)
        assertTrue("STRENGTH" in t)
        assertTrue("the AI that cleans up translates too", "Translate into" in t)
        assertFalse("Speed" in t)
        assertFalse("not the list", FunctionsPage.INTRO in t)
        for (f in Fn.entries - Fn.CALLS) UiTestKit.assertTouchTargets(detail(a, f), f.title)
        assertFalse("only where it runs", "Translate into" in texts(detail(a, Fn.TRANSLATE)))
    }

    private fun places(d: DevSettings) = d.functions to d.openRouterConsent
    private fun gears(a: Activity) = walk(a.window.decorView).mapNotNull { it.contentDescription?.toString() }.filter { it.endsWith(" settings") }.toList()

    /** Taps [label], a place that isn't set up; returns the request its page was opened with. */
    private fun opensPlace(d: Activity, label: String, e: Engine): Intent {
        assertTrue("$label can be tapped", rowTitled(d, label).isEnabled)
        d.choose(label)
        val i = shadowOf(d).nextStartedActivityForResult.intent
        assertEquals(EnginesActivity::class.java.name, i.component?.className)
        assertEquals(e, EnginesActivity.engineOf(i))
        return i
    }

    /** No page of the AI server's in between: the model is picked where its row is. */
    @Test fun theAiServersModelIsPickedOnTheJobsPage() {
        dev.murmur.data.FakeCustomAddress.install()
        app.dev.save(app.dev.load().copy(functions = app.dev.load().functions + (Fn.CLEANUP to Engine.OWN_AI)))
        app.dev.saveCloud(cloud = dev.murmur.data.CloudPage.withCustom(app.dev.load()) { copy(baseUrl = "https://ai.example.com/v1", model = "example-chat") }.cloud)
        val d = detail(launch(), Fn.CLEANUP)
        rowTitled(d, "Model").performClick()
        fun dialog() = ShadowAlertDialog.getLatestAlertDialog()
        // The server can't be asked here: the model is typed.
        val end = System.currentTimeMillis() + 5_000
        fun field() = walk(dialog().window!!.decorView).filterIsInstance<android.widget.EditText>().firstOrNull()
        while (field() == null) { check(System.currentTimeMillis() < end); Thread.sleep(5); idle() }
        assertEquals("example-chat", field()!!.text.toString())
        field()!!.setText("example-chat-2")
        dialog().getButton(android.content.DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertEquals("example-chat-2", app.dev.load().cloud.customCleanup.model)
        assertTrue("example-chat-2" in texts(d))
        assertEquals(null, shadowOf(d).nextStartedActivity)
    }

    @Test fun aPlaceThatIsNotSetUpOpensItsPageAndIsPickedOnlyWhenThatWorked() {
        val a = launch()
        assertEquals("nothing set up for it", "Translate, ${FunctionsPage.SET_UP}", listValue(a, Fn.TRANSLATE))
        val d = detail(a, Fn.CLEANUP)
        assertEquals("only This phone has something to set", listOf("This phone settings"), gears(d))
        assertTrue("Needs a model" in texts(d) && "Set up" in texts(d))
        opensPlace(d, "This phone", Engine.DEVICE); opensPlace(d, EnginesActivity.OWN_AI_FULL, Engine.OWN_AI); opensPlace(d, "OpenRouter", Engine.OPENROUTER)
        val before = places(app.dev.load())
        val back = opensPlace(d, "Murmur server", Engine.SERVER)
        // Back, with an address saved but nothing that answered.
        app.dev.save(app.dev.load().copy(host = "203.0.113.5"))
        shadowOf(d).receiveResult(back, Activity.RESULT_CANCELED, null); idle()
        assertEquals("Back picks nothing", before, places(app.dev.load()))
        assertEquals(null, ShadowAlertDialog.getLatestAlertDialog())
        app.dev.save(app.dev.load().copy(host = ""))
        val again = opensPlace(detail(launch(), Fn.CLEANUP).also { kept = it }, "Murmur server", Engine.SERVER)
        app.dev.save(app.dev.load().copy(host = "203.0.113.5"))
        shadowOf(kept).receiveResult(again, Activity.RESULT_OK, null); idle()
        assertEquals(Engine.SERVER, app.dev.load().functions[Fn.CLEANUP])
    }
    private lateinit var kept: Activity

    @Test fun everyPlaceThatIsSetUpHasAGearPickedOrNot() {
        val check = LiteLLM.check
        FakeCustomAddress.install()
        try {
            prefs().edit().putString(KEY, "sealed").commit()
            app.dev.save(app.dev.load().let { it.copy(host = "203.0.113.5", cloud = it.cloud.copy(customCleanup = CustomCleanupSettings("http://10.0.0.5:4000", "")), functions = mapOf(Fn.CLEANUP to Engine.OFF)) })
            val d = detail(launch(), Fn.CLEANUP)
            assertEquals(listOf("This phone", "Murmur server", EnginesActivity.OWN_AI_FULL, "OpenRouter").map { "$it settings" }, gears(d))
            assertTrue("an address without a model", "Needs a model" in texts(d))
            assertFalse("Set up" in texts(d))
            walk(d.window.decorView).first { it.contentDescription == "OpenRouter settings" }.performClick()
            assertEquals(Engine.OPENROUTER, EnginesActivity.engineOf(shadowOf(d).nextStartedActivity))
            assertEquals(Engine.OFF, app.dev.load().functions[Fn.CLEANUP])
        } finally { LiteLLM.check = check }
    }

    private fun button(a: Activity, text: String) = walk(a.window.decorView).filterIsInstance<android.widget.Button>().firstOrNull { it.text.toString() == text }
    private fun ai(e: Engine) = mapOf(Fn.CLEANUP to e, Fn.TRANSLATE to e, Fn.COMMANDS to e)

    @Test fun theOtherJobsCanFollowToThePlacesThatCanRunThem() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = ai(Engine.DEVICE)))
        val d = detail(launch(), Fn.CLEANUP)
        assertEquals("nothing moved yet", null, button(d, "Move it too"))
        d.choose("Murmur server")
        assertEquals("only AI cleanup", ai(Engine.DEVICE) + (Fn.CLEANUP to Engine.SERVER), app.dev.load().functions)
        assertEquals("no question", null, ShadowAlertDialog.getLatestAlertDialog())
        assertTrue("the server runs no commands", "Translate still runs on This phone." in texts(d))
        UiTestKit.assertTouchTargets(d, "move too")
        button(d, "Move it too")!!.performClick(); idle()
        assertEquals(mapOf(Fn.CLEANUP to Engine.SERVER, Fn.TRANSLATE to Engine.SERVER, Fn.COMMANDS to Engine.DEVICE), app.dev.load().functions)
        assertFalse(texts(d).any { "still run" in it })
    }

    @Test fun movingTheOthersToOpenRouterAsksOnceForAllOfThem() {
        prefs().edit().putString(KEY, "sealed").commit()
        app.dev.save(app.dev.load().copy(functions = ai(Engine.DEVICE)))
        val d = detail(launch(), Fn.CLEANUP)
        fun answer(which: Int) { ShadowAlertDialog.getLatestAlertDialog().getButton(which).performClick(); idle() }
        d.choose("OpenRouter"); answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals(setOf(Fn.CLEANUP), app.dev.load().openRouterConsent)
        assertTrue("Translate and Commands & plugins still run on This phone." in texts(d))
        val before = places(app.dev.load())
        button(d, "Move them too")!!.performClick(); idle()
        val said = shadowOf(ShadowAlertDialog.getLatestAlertDialog()).message.toString()
        for (want in listOf("Translate", "Commands & plugins", "goes to OpenRouter (openrouter.ai)", "the two languages", "your plugins' text")) assertTrue(want, want in said)
        assertFalse("AI cleanup's, which isn't moving", "words on your screen" in said)
        answer(DialogInterface.BUTTON_NEGATIVE)
        assertEquals("Cancel stores nothing", before, places(app.dev.load()))
        button(d, "Move them too")!!.performClick(); idle(); answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals(ai(Engine.OPENROUTER) to ai(Engine.OPENROUTER).keys, places(app.dev.load()))
    }

    @Test fun offShowsForReadAloudOnlyWhileItIsStoredAndComesBackWithUndo() {
        app.dev.save(app.dev.load().copy(functions = mapOf(Fn.READ_ALOUD to Engine.OFF)))
        val d = detail(launch(), Fn.READ_ALOUD)
        d.choose("This phone")
        assertFalse("Off" in texts(d))
        button(d, "Undo")!!.performClick(); idle()
        assertEquals(Engine.OFF, app.dev.load().functions[Fn.READ_ALOUD])
        assertTrue("Off" in texts(d))
        assertEquals(null, button(d, "Undo"))
    }

    // ---- Speech to text ----

    private fun speech(speech: Engine, hebrew: Engine, language: String = "en"): Activity {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(Fn.SPEECH to speech, Fn.HEBREW_SPEECH to hebrew)))
        app.settings.save(app.settings.load().copy(language = language))
        return detail(launch(), Fn.SPEECH)
    }

    /** Hebrew speech keeps its place; it is named only when it differs and matters. */
    @Test fun hebrewHasARowOnlyWhereItDiffersAndMatters() {
        val keyboard = shadowOf(ctx.getSystemService(android.view.inputmethod.InputMethodManager::class.java))
        fun type(tag: String) = keyboard.setCurrentInputMethodSubtype(android.view.inputmethod.InputMethodSubtype.InputMethodSubtypeBuilder().setLanguageTag(tag).build())
        try {
            type("en-US")
            val english = speech(Engine.DEVICE, Engine.DEVICE)
            english.choose("Murmur server")
            assertEquals(Engine.DEVICE, app.dev.load().functions[Fn.HEBREW_SPEECH])
            assertFalse("Hebrew" in texts(english)); assertFalse(texts(english).any { "still run" in it })
            val away = speech(Engine.DEVICE, Engine.SERVER)
            assertEquals("Hebrew, Murmur server", rowTitled(away, "Hebrew").contentDescription)
            rowTitled(away, "Hebrew").performClick()
            assertEquals(Fn.HEBREW_SPEECH, FunctionsPage.fnOf(shadowOf(away).nextStartedActivity))
            assertFalse("the same place", "Hebrew" in texts(speech(Engine.SERVER, Engine.SERVER)))
            // Hebrew is chosen.
            assertTrue("Hebrew" in texts(speech(Engine.SERVER, Engine.DEVICE, "he")))
            assertFalse("Hebrew" in texts(speech(Engine.SERVER, Engine.SERVER, "he")))
        } finally { app.settings.save(app.settings.load().copy(language = dev.murmur.data.Settings().language)) }
    }

    @Test fun hebrewSpeechCanFollowSpeechToText() {
        try {
            val a = speech(Engine.OPENROUTER, Engine.OPENROUTER, "he")
            a.choose("Murmur server")
            assertTrue("Hebrew speech still runs on OpenRouter." in texts(a))
            button(a, "Move it too")!!.performClick(); idle()
            assertEquals(mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER), app.dev.load().functions)
        } finally { app.settings.save(app.settings.load().copy(language = dev.murmur.data.Settings().language)) }
    }

    @Test fun onlyAChosenLanguageNeedsAModel() {
        fun needs(a: Activity) = texts(a).firstOrNull { it.endsWith("needs a speech model.") }
        try {
            assertEquals("a guess needs nothing", null, needs(speech(Engine.DEVICE, Engine.DEVICE, "auto")))
            assertEquals("Hebrew needs a speech model.", needs(speech(Engine.DEVICE, Engine.DEVICE, "he")))
            assertEquals("it runs elsewhere", null, needs(speech(Engine.SERVER, Engine.SERVER, "he")))
        } finally { app.settings.save(app.settings.load().copy(language = dev.murmur.data.Settings().language)) }
    }

    @Test fun aFailingPlaceIsSaidFirstWithTheWayOut() {
        val was = app.settings.modelPath
        try {
            app.settings.modelPath = File(app.engine.modelsDir(), "ggml-base-q5_1.bin").apply { parentFile!!.mkdirs(); writeText("x") }.path
            app.settings.save(app.settings.load().copy(asrEngine = dev.murmur.core.AsrEngine.WHISPER))
            app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.DEVICE)))
            app.failures.after(app.dev.load(), dev.murmur.data.HistoryRow(0, 1, null, dev.murmur.core.CommitStatus.ERROR.name, "", "", false, 1, fallbackReason = "The server didn't answer."), hebrew = false, nowMs = 1)
            val a = detail(launch(), Fn.SPEECH)
            assertTrue("The server didn't answer." in texts(a))
            button(a, "Use this phone")!!.performClick(); idle()
            assertEquals(Engine.DEVICE, app.dev.load().functions[Fn.SPEECH])
            assertTrue("Speech now runs on this phone." in texts(a))
            assertFalse("The server didn't answer." in texts(a))
            button(a, "Undo")!!.performClick(); idle()
            assertEquals(Engine.SERVER, app.dev.load().functions[Fn.SPEECH])
            app.serverHealth.record(app.dev.load().effective(), dev.murmur.core.HealthReport(ok = false, error = "connect_failed"), System.currentTimeMillis())
            assertTrue("Can't reach the Murmur server." in texts(detail(launch(), Fn.SPEECH)))
        } finally { app.settings.modelPath = was; app.failures.clear(Engine.SERVER) }
    }

    @Test fun aPickIsSavedAtOnceAndTheOldListFollows() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5"))
        val a = launch()
        detail(a, Fn.SPEECH).choose("Murmur server")
        val d = app.dev.load()
        assertEquals(Engine.SERVER, d.functions[Fn.SPEECH])
        assertEquals(DevSettings.Route.SERVER, d.routeOrder.first())
        assertTrue(d.allowServer)
        assertEquals("Speech to text, Murmur server", listValue(launch(), Fn.SPEECH))
    }

    @Test fun openRouterAsksItsConsentFirst() {
        // Robolectric has no Keystore: a stored (sealed) key is all "set up" looks at.
        prefs().edit().putString(KEY, "sealed").commit()
        val a = launch()
        val before = app.dev.load().functions[Fn.TRANSLATE]
        val s = detail(a, Fn.TRANSLATE)
        s.choose("OpenRouter")
        val dlg = ShadowAlertDialog.getLatestAlertDialog()
        assertEquals("Send dictated text to OpenRouter?", shadowOf(dlg).title.toString())
        dlg.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); idle()
        assertEquals("cancel changes nothing", before, app.dev.load().functions[Fn.TRANSLATE])
        s.choose("OpenRouter")
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(Engine.OPENROUTER, app.dev.load().functions[Fn.TRANSLATE])
        assertTrue(app.dev.load().cloud.cleanup.consentOk)
    }

    /** D178: OpenRouter without this function's own OK (after a restore): its page asks it again. */
    @Test fun aFunctionOnOpenRouterWithoutItsOkAsksAgainFromItsPage() {
        prefs().edit().putString(KEY, "sealed").commit()
        app.dev.save(app.dev.load().let { it.copy(functions = it.functions + (Fn.TRANSLATE to Engine.OPENROUTER), openRouterConsent = emptySet()) })
        val a = launch()
        rowTitled(detail(a, Fn.TRANSLATE), FunctionsPage.GIVE_OK).performClick(); idle()
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(setOf(Fn.TRANSLATE), app.dev.load().openRouterConsent)
    }

    /** The saved AI server key is another server's, so the router gives it nothing: the page says what the pick still needs. */
    @Test fun theAiServerWithAnotherServersKeySaysSo() {
        val check = LiteLLM.check
        FakeCustomAddress.install()
        try {
            prefs().edit().putString(dev.murmur.data.CloudKeyStore.PREFIX + LiteLLM.ID, "sealed").commit()
            app.dev.save(CloudPage.withCustom(app.dev.load()) { copy(baseUrl = "https://new.example.com/v1", model = "example-chat", consentHost = "old.example.com", consentAtMs = 1) })
            val d = detail(launch(), Fn.TRANSLATE)
            assertFalse(CloudPage.KEY_FOR_ANOTHER_ADDRESS in texts(d))
            d.choose(EnginesActivity.OWN_AI_FULL)
            assertEquals(Engine.OWN_AI, app.dev.load().functions[Fn.TRANSLATE])
            assertTrue(texts(d).toString(), CloudPage.KEY_FOR_ANOTHER_ADDRESS in texts(d))
        } finally { LiteLLM.check = check }
    }

    @Test fun aiCleanupCanBeTurnedOff() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(Fn.CLEANUP to Engine.SERVER)))
        val a = launch()
        detail(a, Fn.CLEANUP).choose("Off")
        assertEquals("stored, so nothing falls back", Engine.OFF, app.dev.load().functions[Fn.CLEANUP])
        assertEquals("AI cleanup, Off", listValue(launch(), Fn.CLEANUP))
    }

    @Test fun pickingThisPhoneLoadsTheAiModelAndLeavingItUnloads() {
        val keep = app.settings.llmModelPath
        app.settings.llmModelPath = File(ctx.filesDir, "qwen2.5-0.5b-instruct-q4_k_m.gguf").path
        app.settings.save(app.settings.load().copy(llmEnabled = false))
        try {
            val a = launch()
            val s = detail(a, Fn.CLEANUP)
            s.choose("This phone")
            assertTrue(app.settings.load().llmEnabled)
            s.choose("Off")
            assertFalse(app.settings.load().llmEnabled)
        } finally { app.settings.llmModelPath = keep }
    }

    /** D200: AI cleanup on OpenRouter, Commands picked on the AI server: no dialog, nothing else moves. Draws Engines and Functions. */
    @Test fun eachFunctionPicksItsOwnCloudEngine() {
        val prev = dev.murmur.data.LiteLLM.check
        dev.murmur.data.FakeCustomAddress.install()
        try {
            prefs().edit().putString(KEY, "sealed").commit()
            val d = app.dev.load()
            app.dev.save(d.copy(
                cloud = d.cloud.copy(cleanup = d.cloud.cleanup.withConsent(1), customCleanup = CustomCleanupSettings("http://10.0.0.5:4000", "m")),
                functions = mapOf(Fn.SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.OPENROUTER, Fn.TRANSLATE to Engine.OPENROUTER, Fn.COMMANDS to Engine.DEVICE),
                openRouterConsent = setOf(Fn.CLEANUP, Fn.TRANSLATE),
            ))
            val a = launch()
            detail(a, Fn.COMMANDS).choose(EnginesActivity.OWN_AI_FULL)
            assertEquals("no dialog", null, ShadowAlertDialog.getLatestAlertDialog())
            val after = app.dev.load()
            assertEquals(Engine.OWN_AI, after.functions[Fn.COMMANDS])
            assertEquals(Engine.OPENROUTER, after.functions[Fn.CLEANUP]); assertEquals(Engine.OPENROUTER, after.functions[Fn.TRANSLATE])
            assertFalse(after.cloud.customProvider)
            draw(launch(), "separate-functions")
            draw(Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx)).setup().visible().get(), "separate-engines")
        } finally { dev.murmur.data.LiteLLM.check = prev }
    }

    @Test fun everyOldWayInLandsHere() {
        val hub = UiTestKit.settingsTab()
        rowTitled(hub, "Functions").performClick()
        assertEquals(Page.FUNCTIONS.name, shadowOf(hub).nextStartedActivity.getStringExtra(SettingsActivity.EXTRA_PAGE))
    }

    @Test fun drawsThePage() {
        app.dev.save(app.dev.load().copy(host = "https://desktop.example.lan", functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.SERVER, Fn.READ_ALOUD to Engine.DEVICE)))
        val a = launch()
        draw(a, "settings-functions")
        draw(detail(a, Fn.SPEECH), "settings-functions-speech")
        draw(detail(a, Fn.CLEANUP), "settings-functions-cleanup")
        draw(detail(a, Fn.READ_ALOUD), "settings-functions-read-aloud")
        fun build(cls: Class<out Activity>, i: Intent) = Robolectric.buildActivity(cls, i).setup().visible().get()
        draw(build(EnginesActivity::class.java, EnginesActivity.intent(ctx)), "engines")
        draw(build(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.SERVER)), "engines-your-server")
        draw(build(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.OPENROUTER)), "engines-openrouter")
        draw(build(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.DEVICE)), "engines-this-phone")
    }

    private fun draw(a: Activity, name: String) = UiTestKit.drawPage(a, "functions", name)
}
