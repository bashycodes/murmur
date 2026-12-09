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
import dev.murmur.data.CleanupProvider
import dev.murmur.data.CustomCleanupSettings
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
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
import org.junit.Assert.assertNull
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
 * D178 Settings → Functions: a tile per function with one labelled engine dropdown, engines not
 * set up disabled with a link to Engines, a pick saved at once (OpenRouter after its consent), and
 * the old ways in landing here. Draws the page to app/build/reports/screens/functions/.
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

    /** Found through its label (labelFor), as TalkBack does. */
    private fun spinner(a: Activity, f: Fn): Spinner {
        val label = walk(a.window.decorView).filterIsInstance<android.widget.TextView>().single { it.contentDescription == "${f.title} engine" }
        return a.findViewById(label.labelFor)
    }

    private fun pickLabel(s: Spinner, label: String) {
        val i = (0 until s.adapter.count).first { s.adapter.getItem(it) == label }
        s.setSelection(i); idle()
    }

    @Test fun aTilePerFunctionEachWithALabelledDropdown() {
        val a = launch()
        val t = texts(a)
        for (f in Fn.entries) {
            assertTrue(f.title, f.title.uppercase() in t)
            assertNull("the spinner reads its choice, not a fixed name", spinner(a, f).contentDescription)
        }
        assertFalse("calls run on this phone only", spinner(a, Fn.CALLS).isEnabled)
        assertTrue(FunctionsPage.CALLS_NOTE in t)
        UiTestKit.assertTouchTargets(a, "functions")
    }

    @Test fun anEngineNotSetUpIsDisabledWithALinkToEngines() {
        val a = launch()
        val s = spinner(a, Fn.CLEANUP)
        val i = (0 until s.adapter.count).first { s.adapter.getItem(it) == "OpenRouter · Not set up" }
        assertFalse((s.adapter as android.widget.ListAdapter).isEnabled(i))
        rowsTitledFirst(a, EnginesActivity.SET_UP_IN_ENGINES).performClick()
        assertEquals(EnginesActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
    }

    private fun rowsTitledFirst(a: Activity, title: String) = UiTestKit.rowsTitled(a, title).first()

    @Test fun aPickIsSavedAtOnceAndTheOldListFollows() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5"))
        val a = launch()
        pickLabel(spinner(a, Fn.SPEECH), "Your server")
        val d = app.dev.load()
        assertEquals(Engine.SERVER, d.functions[Fn.SPEECH])
        assertEquals(DevSettings.Route.SERVER, d.routeOrder.first())
        assertTrue(d.allowServer)
    }

    @Test fun openRouterAsksItsConsentFirst() {
        // Robolectric has no Keystore: a stored (sealed) key is all "set up" looks at.
        prefs().edit().putString(KEY, "sealed").commit()
        val a = launch()
        val before = app.dev.load().functions[Fn.TRANSLATE]
        pickLabel(spinner(a, Fn.TRANSLATE), "OpenRouter")
        val dlg = ShadowAlertDialog.getLatestAlertDialog()
        assertEquals("Send dictated text to OpenRouter?", shadowOf(dlg).title.toString())
        dlg.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); idle()
        assertEquals("cancel changes nothing", before, app.dev.load().functions[Fn.TRANSLATE])
        pickLabel(spinner(launch(), Fn.TRANSLATE), "OpenRouter")
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(Engine.OPENROUTER, app.dev.load().functions[Fn.TRANSLATE])
        assertTrue(app.dev.load().cloud.cleanup.consentOk)
    }

    /** D178: OpenRouter without this function's own OK (after a restore): the tile asks it again. */
    @Test fun aFunctionOnOpenRouterWithoutItsOkAsksAgainFromTheTile() {
        prefs().edit().putString(KEY, "sealed").commit()
        app.dev.save(app.dev.load().let { it.copy(functions = it.functions + (Fn.TRANSLATE to Engine.OPENROUTER), openRouterConsent = emptySet()) })
        val a = launch()
        rowTitled(a, FunctionsPage.GIVE_OK).performClick(); idle()
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(setOf(Fn.TRANSLATE), app.dev.load().openRouterConsent)
    }

    @Test fun aiCleanupCanBeTurnedOff() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(Fn.CLEANUP to Engine.SERVER)))
        val a = launch()
        pickLabel(spinner(a, Fn.CLEANUP), "Off")
        assertEquals("stored, so nothing falls back", Engine.OFF, app.dev.load().functions[Fn.CLEANUP])
        assertEquals("Off", spinner(a, Fn.CLEANUP).selectedItem)
    }

    @Test fun pickingThisPhoneLoadsTheAiModelAndLeavingItUnloads() {
        val keep = app.settings.llmModelPath
        app.settings.llmModelPath = File(ctx.filesDir, "qwen2.5-0.5b-instruct-q4_k_m.gguf").path
        app.settings.save(app.settings.load().copy(llmEnabled = false))
        try {
            val a = launch()
            pickLabel(spinner(a, Fn.CLEANUP), "This phone")
            assertTrue(app.settings.load().llmEnabled)
            pickLabel(spinner(a, Fn.CLEANUP), "Off")
            assertFalse(app.settings.load().llmEnabled)
        } finally { app.settings.llmModelPath = keep }
    }

    @Test fun aProviderSwitchThatMovesAFunctionAsksFirstAndCancelChangesNothing() {
        val prev = dev.murmur.data.LiteLLM.check
        dev.murmur.data.FakeCustomAddress.install()
        try {
            val d = app.dev.load()
            app.dev.save(d.copy(
                cloud = d.cloud.copy(cleanupProvider = CleanupProvider.CUSTOM, customCleanup = CustomCleanupSettings("http://10.0.0.5:4000", "m")),
                functions = mapOf(Fn.CLEANUP to Engine.OWN_AI),
            ))
            val a = Robolectric.buildActivity(CloudActivity::class.java, Intent(ctx, CloudActivity::class.java)).setup().visible().get()
            val before = app.dev.load()
            val segment = { walk(a.window.decorView).first { it is android.widget.TextView && it.isClickable && it.text.toString() == "OpenRouter" } }
            segment().performClick(); idle()
            val dlg = ShadowAlertDialog.getLatestAlertDialog()
            assertEquals("Move other functions too?", shadowOf(dlg).title.toString())
            assertTrue(shadowOf(dlg).message.toString().contains("AI cleanup → OpenRouter"))
            dlg.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); idle()
            assertEquals(before, app.dev.load())
            segment().performClick(); idle()
            ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
            val after = app.dev.load()
            assertEquals(Engine.OPENROUTER, after.functions[Fn.CLEANUP])
            assertFalse(after.cloud.customProvider); assertTrue(after.cloud.cleanup.consentOk)
        } finally { dev.murmur.data.LiteLLM.check = prev }
    }

    @Test fun everyOldWayInLandsHere() {
        val hub = Robolectric.buildActivity(SettingsActivity::class.java, Intent(ctx, SettingsActivity::class.java)).setup().visible().get()
        rowTitled(hub, "Functions").performClick()
        assertEquals(Page.FUNCTIONS.name, shadowOf(hub).nextStartedActivity.getStringExtra(SettingsActivity.EXTRA_PAGE))
        // The drawer's Speech to text and AI cleanup lines.
        assertEquals(Page.FUNCTIONS, ShellPages.speechLine(app.dev.load(), true).page)
        assertEquals(Page.FUNCTIONS, ShellPages.cleanupLine(app.settings.load(), app.dev.load()).page)
    }

    @Test fun drawsThePage() {
        app.dev.save(app.dev.load().copy(host = "https://desktop.example.lan"))
        val a = launch()
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        val col = scroll.getChildAt(0)
        col.measure(View.MeasureSpec.makeMeasureSpec(scroll.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        col.layout(0, 0, col.measuredWidth, col.measuredHeight)
        val bmp = Bitmap.createBitmap(col.measuredWidth, col.measuredHeight, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        (scroll.background ?: a.window.decorView.background)?.let { it.setBounds(0, 0, bmp.width, bmp.height); it.draw(c) }
        col.draw(c)
        val out = File("build/reports/screens/functions").apply { mkdirs() }
        File(out, "settings-functions.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
