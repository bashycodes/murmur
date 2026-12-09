package dev.murmur.assistant

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Plugins
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SetupChecklist
import dev.murmur.health.AccessibilityHealth
import dev.murmur.service.MurmurService
import dev.murmur.ui.PluginTrampolineActivity
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** D172: Murmur as the digital assistant: declared for the role, a session with no screen that starts Auto. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class AssistantTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val ready = SetupChecklist.State(mic = true, overlay = true, a11y = AccessibilityHealth.Status.OK, batteryExempt = true, notifications = true)
    private val setupBefore = PluginTrampolineActivity.setup
    private val nativeBefore = Plugins.native

    @Before fun setUp() { PluginTrampolineActivity.setup = { ready }; MurmurService.micPromotion = null }
    @After fun restore() {
        PluginTrampolineActivity.setup = setupBefore; Plugins.native = nativeBefore; MurmurService.micPromotion = null
        app.settings.save(app.settings.load().copy(llmEnabled = false))
    }

    /** What the side key's long press does: the session's hand-off, then the trampoline it starts. */
    private fun pressAndHold(): List<Intent> {
        var started: Intent? = null
        var finished = false
        val session = object : AssistantSession(ctx) {
            override fun launch(i: Intent) { started = i }
            override fun finish() { finished = true }
        }
        session.onShow(null, 0)
        assertTrue("the session shows no screen of its own", finished)
        val a = Robolectric.buildActivity(PluginTrampolineActivity::class.java, started!!).setup().get()
        return generateSequence { shadowOf(a).nextStartedService }.toList()
    }

    @Test fun withPluginsAndAnAiTheLongPressStartsAuto() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        app.settings.save(app.settings.load().copy(llmEnabled = true))
        val s = pressAndHold()
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_RUN_PLUGIN), s.map { it.action })
        assertEquals(Plugins.AUTO, s.last().getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun withoutAnAiItDictates() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_DICTATE), pressAndHold().map { it.action })
    }

    @Test fun autoNeedsTwoOfferedPlugins() {
        val on = dev.murmur.data.PluginRow("va_1", "One", enabled = true, sink = "paste")
        assertEquals(null, PluginTrampolineActivity.autoOrDictate(listOf(on), ai = true))
        assertEquals(null, PluginTrampolineActivity.autoOrDictate(listOf(on, on.copy(id = "va_2", enabled = false)), ai = true))
        assertEquals(Plugins.AUTO, PluginTrampolineActivity.autoOrDictate(listOf(on, on.copy(id = "va_2")), ai = true))
        assertEquals(null, PluginTrampolineActivity.autoOrDictate(null, ai = true))
    }

    @Test fun declaredForTheAssistantRole() {
        val pm = ctx.packageManager
        val svc = pm.queryIntentServices(Intent("android.service.voice.VoiceInteractionService").setPackage(ctx.packageName), PackageManager.GET_META_DATA)
            .single().serviceInfo
        assertEquals(AssistantService::class.java.name, svc.name)
        assertEquals("android.permission.BIND_VOICE_INTERACTION", svc.permission)
        assertTrue(svc.exported)
        assertNotNull(svc.metaData?.get("android.voice_interaction"))
        val session = pm.getServiceInfo(ComponentName(ctx, AssistantSessionService::class.java), 0)
        assertEquals("android.permission.BIND_VOICE_INTERACTION", session.permission)
        pm.getServiceInfo(ComponentName(ctx, AssistantRecognizer::class.java), 0)
        // The XML names the session and recognizer services above and qualifies for the role (supportsAssist).
        val xml = File("src/main/res/xml/voice_interaction.xml").readText()
        for (want in listOf(
            """android:sessionService="${AssistantSessionService::class.java.name}"""",
            """android:recognitionService="${AssistantRecognizer::class.java.name}"""",
            """android:supportsAssist="true"""",
        )) assertTrue(want, want in xml)
    }

    @Test fun settingsRowOpensTheSystemChoiceAndExplainsIt() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.HUB)).setup().visible().get()
        val t = texts(a)
        for (want in listOf(Assistant.TITLE, Assistant.ROW, Assistant.OFF, Assistant.NOTE)) assertTrue(want, want in t)
        rowTitled(a, Assistant.ROW).performClick()
        assertEquals(android.provider.Settings.ACTION_VOICE_INPUT_SETTINGS, shadowOf(a).nextStartedActivity.action)
        shot(a)
    }

    /** The hub around the new entry, for the owner. */
    private fun shot(a: Activity) {
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        val col = scroll.getChildAt(0)
        col.measure(View.MeasureSpec.makeMeasureSpec(scroll.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        col.layout(0, 0, col.measuredWidth, col.measuredHeight)
        val bmp = Bitmap.createBitmap(col.measuredWidth, col.measuredHeight, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        (scroll.background ?: a.window.decorView.background)?.let { it.setBounds(0, 0, bmp.width, bmp.height); it.draw(c) }
        col.draw(c)
        val out = File("build/reports/screens/assistant").apply { mkdirs() }
        File(out, "01-settings-hub.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
