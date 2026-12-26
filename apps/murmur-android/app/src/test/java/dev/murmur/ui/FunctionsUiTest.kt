package dev.murmur.ui

import android.app.Activity
import android.content.DialogInterface
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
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
import dev.murmur.data.ShellPages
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
 * D178 Settings → Functions: a compact list (one row per function, its engine on the right); a
 * row opens that function's own page with the engine choice and its own options; engines not set
 * up disabled with a link to Engines; a pick saved at once (OpenRouter after its consent); the old
 * ways in landing here. Draws the list and two function pages to app/build/reports/screens/functions/.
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
        for (f in Fn.entries) assertTrue(f.title, f.title in t)
        assertTrue("no dropdowns or options on the list", walk(a.window.decorView).none { it is Spinner })
        assertFalse("options live on each function's page", "STRENGTH" in t)
        assertEquals("Speech to text, Murmur server", listValue(a, Fn.SPEECH))
        assertEquals("AI cleanup, Off", listValue(a, Fn.CLEANUP))
        val calls = walk(a.window.decorView).first { it.contentDescription?.startsWith("Calls,") == true }
        assertFalse("calls run on this phone only", calls.isClickable)
        assertTrue(FunctionsPage.CALLS_NOTE in t)
        UiTestKit.assertTouchTargets(a, "functions")
    }

    @Test fun aFunctionsPageHoldsTheEngineAndOnlyItsOwnOptions() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(Fn.CLEANUP to Engine.SERVER)))
        val a = launch()
        val cleanup = detail(a, Fn.CLEANUP)
        assertEquals("AI cleanup", cleanup.title.toString())
        val t = texts(cleanup)
        assertTrue(FunctionsPage.ENGINE in t)
        assertTrue("STRENGTH" in t)
        assertFalse("Translate into" in t)
        assertFalse("not the list", FunctionsPage.INTRO in t)
        UiTestKit.assertTouchTargets(cleanup, "AI cleanup")
        assertTrue("Translate into" in texts(detail(a, Fn.TRANSLATE)))
    }

    @Test fun anEngineNotSetUpIsDisabledWithALinkToEngines() {
        val a = launch()
        assertEquals("nothing set up for it", "Translate, ${FunctionsPage.SET_UP}", listValue(a, Fn.TRANSLATE))
        val d = detail(a, Fn.CLEANUP)
        assertFalse(rowTitled(d, "OpenRouter").isEnabled)
        assertTrue("Not set up" in texts(d))
        rowTitled(d, EnginesActivity.SET_UP_IN_ENGINES).performClick()
        assertEquals(EnginesActivity::class.java.name, shadowOf(d).nextStartedActivity.component?.className)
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
        val hub = Robolectric.buildActivity(SettingsActivity::class.java, Intent(ctx, SettingsActivity::class.java)).setup().visible().get()
        rowTitled(hub, "Functions").performClick()
        assertEquals(Page.FUNCTIONS.name, shadowOf(hub).nextStartedActivity.getStringExtra(SettingsActivity.EXTRA_PAGE))
        // The drawer's Speech to text and AI cleanup lines.
        assertEquals(Page.FUNCTIONS, ShellPages.speechLine(app.dev.load(), true).page)
        assertEquals(Page.FUNCTIONS, ShellPages.cleanupLine(app.dev.load()).page)
    }

    @Test fun drawsThePage() {
        app.dev.save(app.dev.load().copy(host = "https://desktop.example.lan", functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.SERVER, Fn.READ_ALOUD to Engine.DEVICE)))
        val a = launch()
        draw(a, "settings-functions")
        draw(detail(a, Fn.SPEECH), "settings-functions-speech")
        draw(detail(a, Fn.CLEANUP), "settings-functions-cleanup")
        draw(detail(a, Fn.READ_ALOUD), "settings-functions-read-aloud")
        fun build(cls: Class<out Activity>, i: Intent) = Robolectric.buildActivity(cls, i).setup().visible().get()
        draw(build(SettingsActivity::class.java, SettingsActivity.intent(ctx)), "settings-home")
        draw(build(EnginesActivity::class.java, EnginesActivity.intent(ctx)), "engines")
        draw(build(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.SERVER)), "engines-your-server")
        draw(build(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.OPENROUTER)), "engines-openrouter")
        draw(build(EnginesActivity::class.java, EnginesActivity.modelsAndLimits(ctx)), "engines-openrouter-models-and-limits")
        draw(build(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.DEVICE)), "engines-this-phone")
    }

    /** The whole screen: the top bar over the full (unscrolled) column. */
    private fun draw(a: Activity, name: String) {
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        val col = scroll.getChildAt(0)
        col.measure(View.MeasureSpec.makeMeasureSpec(scroll.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        col.layout(0, 0, col.measuredWidth, col.measuredHeight)
        val top = IntArray(2).also(scroll::getLocationInWindow)[1]
        val bmp = Bitmap.createBitmap(col.measuredWidth, top + col.measuredHeight, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        a.window.decorView.draw(c)
        (scroll.background ?: a.window.decorView.background)?.let { it.setBounds(0, top, bmp.width, bmp.height); it.draw(c) }
        c.translate(0f, top.toFloat()); col.draw(c)
        val out = File("build/reports/screens/functions").apply { mkdirs() }
        File(out, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
