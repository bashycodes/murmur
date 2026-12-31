package dev.murmur.ui

import android.content.Intent
import dev.murmur.TestMurmurApp
import dev.murmur.data.CustomCleanupSettings
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.LiteLLM
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog

/** A phone with every place set up and its jobs spread over them ([UxSafetyTest] has one with fewer). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
class PlacesUiTest {
    private val phone = UxPhone()
    private val app get() = phone.app

    @Before fun setUp() {
        phone.setUp()
        app.cloudKeys.set(LiteLLM.ID, "sk-own-0123456789", "http://10.0.0.5:4000")
        app.dev.saveCloud(cloud = app.dev.load().cloud.copy(customCleanup = CustomCleanupSettings("http://10.0.0.5:4000", "example-chat").withConsent(1)))
        for ((f, e) in mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OWN_AI, Fn.COMMANDS to Engine.DEVICE)) {
            val done = Functions.set(app.dev.load(), app.settings.load(), app.functionsSetup(), f, e, confirmed = true, nowMs = 1_796_000_000_000)
            (done as Functions.Outcome.Done).change.let { app.dev.save(it.dev); app.settings.save(it.settings) }
        }
        app.dev.save(app.dev.load())
    }

    @After fun tearDown() = phone.tearDown()

    @Test fun openingAPageOfAPlaceOrAJobChangesAndAsksNothing() {
        val mine = listOf(EnginesActivity::class.java, SettingsActivity::class.java, ModelImportActivity::class.java, ModelPickerActivity::class.java).map { it.name }
        val changes = ArrayList<String>()
        var was = phone.kept()
        for ((name, i) in phone.screens().filterValues { it.component!!.className in mine }) {
            phone.visit(i) { assertTrue("$name asks", ShadowAlertDialog.getLatestAlertDialog()?.isShowing != true) }
            val now = phone.kept()
            for (k in (was.keys + now.keys).filter { was[it] != now[it] }) changes += "$name: $k was ${was[k]}, is ${now[k]}"
            was = now
        }
        assertEquals("", changes.joinToString("\n"))
    }

    @Test fun everyPlaceHasItsGearOnEveryJobsPage() {
        for (f in Fn.entries - Fn.CALLS) phone.visit(FunctionsPage.intent(app, f)) { a ->
            val said = walk(a.window.decorView).mapNotNull { it.contentDescription?.toString() }
            for (e in Functions.offered(f)) assertTrue("${f.name}: ${e.label} in $said", "${e.label} settings" in said)
            assertTrue("nothing is offered to move", walk(a.window.decorView).filterIsInstance<android.widget.Button>().none { it.text.startsWith("Move ") })
        }
    }

    @Test fun everyJobsPageAndTheModelPagesFitTheLargestFont() = UiTestKit.Look.DARK_LARGEST.use {
        val pages = (Fn.entries - Fn.CALLS).map { FunctionsPage.intent(app, it) } + ModelImportActivity.getIntent(app) + Intent(app, ModelPickerActivity::class.java)
        for (i in pages) phone.visit(i) { UiTestKit.assertTouchTargets(it, "${it.title}, largest font") }
    }
}
