package dev.murmur.assistant

import android.app.Activity
import android.app.KeyguardManager
import android.os.Looper
import java.time.Duration
import android.app.role.RoleManager
import android.content.AttributionSource
import android.content.IntentFilter
import android.os.Bundle
import android.speech.RecognitionService
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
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
import org.junit.Assert.assertFalse
import org.junit.Assert.assertEquals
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
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowSpeechRecognizer
import org.xmlpull.v1.XmlPullParser
import java.io.File
import java.lang.reflect.Proxy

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
    private val llmBefore = MurmurApp.of(RuntimeEnvironment.getApplication()).settings.load().llmEnabled

    @Before fun setUp() { PluginTrampolineActivity.setup = { ready }; MurmurService.micPromotion = null }
    @After fun restore() {
        keyguard.setKeyguardLocked(false); Assistant.overKeyguard = null; MurmurService.onScreen = MurmurService.OnScreen.NONE
        PluginTrampolineActivity.setup = setupBefore; Plugins.native = nativeBefore; MurmurService.micPromotion = null
        app.settings.save(app.settings.load().copy(llmEnabled = llmBefore))
        app.dev.save(app.dev.load().let { it.copy(functions = it.functions - dev.murmur.data.Functions.Fn.COMMANDS) })
    }

    /** D178: Commands on this phone's AI. */
    private fun aiOn() {
        app.settings.save(app.settings.load().copy(llmEnabled = true))
        app.dev.save(app.dev.load().let { it.copy(functions = it.functions + (dev.murmur.data.Functions.Fn.COMMANDS to dev.murmur.data.Functions.Engine.DEVICE)) })
    }

    /** What the side key's long press does: the session's hand-off, then the trampoline it starts. */
    private fun pressAndHold(): List<Intent> = pressAndHoldActivity().let { a -> generateSequence { shadowOf(a).nextStartedService }.toList() }

    private fun pressAndHoldActivity(): PluginTrampolineActivity {
        var started: Intent? = null
        var finished = false
        val session = object : AssistantSession(ctx) {
            override fun launch(i: Intent) { started = i }
            override fun finish() { finished = true }
        }
        session.onShow(null, 0)
        assertTrue("the session shows no screen of its own", finished)
        return Robolectric.buildActivity(PluginTrampolineActivity::class.java, started!!).setup().get()
    }

    private val keyguard get() = shadowOf(ctx.getSystemService(KeyguardManager::class.java))

    @Test fun onTheLockScreenTheAssistantDictatesWithoutTheUnlock() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val a = pressAndHoldActivity()
        val s = generateSequence { shadowOf(a).nextStartedService }.toList()
        assertEquals("started at once, no unlock asked", listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_DICTATE), s.map { it.action })
        assertTrue(shadowOf(a).showWhenLocked)
        assertTrue(shadowOf(a).turnScreenOn)
        assertTrue(Assistant.overLockScreen())
        // Nothing shows (no service here): it gives up after the grace and the lock screen is back.
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(PluginTrampolineActivity.MIC_WAIT_MS + PluginTrampolineActivity.HOLD_GRACE_MS + 500))
        assertTrue(a.isFinishing)
    }

    @Test fun onTheLockScreenTheAssistantStartsAutoToo() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        aiOn()
        keyguard.setKeyguardLocked(true)
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_RUN_PLUGIN), pressAndHold().map { it.action })
    }

    @Test fun theLockScreenAffordanceStartsTheAssistantRun() {
        Robolectric.buildService(AssistantService::class.java).create().get().onLaunchVoiceAssistFromKeyguard()
        val i = shadowOf(ctx).nextStartedActivity
        assertEquals(PluginTrampolineActivity::class.java.name, i.component!!.className)
        assertEquals(Plugins.AUTO, i.getStringExtra(PluginTrampolineActivity.EXTRA_ID))
        assertTrue("D186: marked as the assistant's run", i.getBooleanExtra(MurmurService.EXTRA_ASSISTANT, false))
    }

    /** D186: no dismiss request was made (the shadow keeps the pending one's callback). */
    private fun noDismissAsked() =
        assertNull(org.robolectric.shadows.ShadowKeyguardManager::class.java.getDeclaredField("callback").apply { isAccessible = true }.get(keyguard))

    /** D186: on the lock screen a shortcut starts at once and finishes, as up to 1.15.7: no unlock, no cover. */
    private fun startsAtOnceBehindTheLock(i: Intent): List<Intent> {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val c = Robolectric.buildActivity(PluginTrampolineActivity::class.java, i).setup()
        val s = generateSequence { shadowOf(c.get()).nextStartedService }.toList()
        noDismissAsked()
        assertFalse(shadowOf(c.get()).showWhenLocked)
        assertFalse(Assistant.overLockScreen())
        assertTrue("not marked as the assistant's run", s.none { it.hasExtra(MurmurService.EXTRA_ASSISTANT) })
        MurmurService.micPromotion = true
        idle(100)
        assertTrue("finishes once the service has the microphone", c.get().isFinishing)
        c.destroy()
        assertNull("no lock-left cut-off", shadowOf(ctx).nextStartedService)
        return s
    }

    @Test fun onTheLockScreenAPluginShortcutStartsAtOnceAndFinishes() {
        val s = startsAtOnceBehindTheLock(PluginTrampolineActivity.intent(ctx, "va_k3m9"))
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_RUN_PLUGIN), s.map { it.action })
        assertEquals("va_k3m9", s.last().getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun onTheLockScreenTheDictateAndAutoShortcutsStartAtOnce() {
        assertEquals(MurmurService.ACTION_DICTATE, startsAtOnceBehindTheLock(dev.murmur.ui.shortcutIntent(ctx, dev.murmur.ui.PluginShortcuts.DICTATE)).last().action)
        assertEquals(MurmurService.ACTION_DICTATE, startsAtOnceBehindTheLock(dev.murmur.ui.shortcutIntent(ctx, dev.murmur.ui.PluginShortcuts.AUTO)).last().action)
    }

    /** D186: the exported alias (any app's DICTATE intent, Auto included) starts nothing on a locked phone. */
    @Test fun onTheLockScreenTheExportedAliasStartsNothing() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val i = Intent("dev.murmur.action.DICTATE").setClassName(ctx, "dev.murmur.ui.DictateAlias").putExtra(PluginTrampolineActivity.EXTRA_ID, Plugins.AUTO)
        val a = Robolectric.buildActivity(PluginTrampolineActivity::class.java, i).setup().get()
        assertNull(shadowOf(a).nextStartedService)
        noDismissAsked()
        assertFalse(shadowOf(a).showWhenLocked)
        assertTrue(a.isFinishing)
    }

    /** D186: the second press sends the same run to the running service, which stops the recording (the run toggles). */
    @Test fun onTheLockScreenAShortcutsSecondPressSendsTheRunAgain() {
        val running = MurmurService::class.java.getDeclaredField("running").apply { isAccessible = true }
        startsAtOnceBehindTheLock(PluginTrampolineActivity.intent(ctx, "va_k3m9"))
        running.setBoolean(null, true)
        try {
            val s = startsAtOnceBehindTheLock(PluginTrampolineActivity.intent(ctx, "va_k3m9"))
            assertEquals(listOf(MurmurService.ACTION_RUN_PLUGIN), s.map { it.action })
            assertEquals("va_k3m9", s.single().getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
        } finally { running.setBoolean(null, false) }
    }

    /** D186: a shortcut's run that opens a screen on the lock screen says to unlock, not "Opened". */
    @Test fun lockedWithoutTheAssistantCoverAScreenOpensBehindTheLockAndSaysUnlock() {
        keyguard.setKeyguardLocked(true)
        val history = Intent(ctx, dev.murmur.ui.HistoryActivity::class.java)
        assertFalse(Assistant.open(ctx, history))
        assertEquals(history.component, shadowOf(ctx).nextStartedActivity.component)
        keyguard.setKeyguardLocked(false)
        assertTrue(Assistant.open(ctx, history))
    }

    /** D179: the system hands a second start to the trampoline still up (delivered to top): it runs, never swallowed. */
    @Test fun aSecondStartWhileOneIsUpRunsTheNewPlugin() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val c = Robolectric.buildActivity(PluginTrampolineActivity::class.java, Assistant.intent(ctx)).setup()
        generateSequence { shadowOf(c.get()).nextStartedService }.toList()
        MurmurService.onScreen = MurmurService.OnScreen.RUN
        c.newIntent(PluginTrampolineActivity.intent(ctx, "va_k3m9"))
        val s = generateSequence { shadowOf(c.get()).nextStartedService }.toList()
        assertEquals("va_k3m9", s.last().getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
        assertTrue(!c.get().isFinishing)
    }

    @Test fun overTheLockScreenOpeningAScreenAsksForTheUnlockFirst() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        pressAndHoldActivity()
        val history = Intent(ctx, dev.murmur.ui.HistoryActivity::class.java)
        assertFalse("it waits: not started yet", Assistant.open(ctx, history))
        assertNull("not over the keyguard", shadowOf(ctx).nextStartedActivity)
        keyguard.setKeyguardLocked(false)
        assertEquals(history.component, shadowOf(ctx).nextStartedActivity.component)
    }

    @Test fun overTheLockScreenACancelledUnlockOpensNothing() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val a = pressAndHoldActivity()
        Assistant.open(ctx, Intent(ctx, dev.murmur.ui.HistoryActivity::class.java))
        keyguard.setKeyguardLocked(true) // the user backs out of the bouncer
        assertNull(shadowOf(ctx).nextStartedActivity)
        assertTrue(a.isFinishing)
    }

    /** D182: a quiet alarm opens no screen, so it is set at once; a phone-app screen says to unlock, not "Opened". */
    @Test fun overTheLockScreenAQuietAlarmIsSetAndAScreenWaitsForTheUnlock() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        pressAndHoldActivity()
        val body = """{"text":"x","raw":"x","app":"","time":"2026-12-09T08:00:00.000Z","fields":{"hour":"6","minute":"30"}}"""
        assertTrue(dev.murmur.data.SystemOutput.open(ctx, "alarm", body, skipUi = true).toString().contains("Alarm set for"))
        assertEquals(android.provider.AlarmClock.ACTION_SET_ALARM, shadowOf(ctx).nextStartedActivity.action)
        assertEquals(dev.murmur.data.PluginOutcome.Sent(dev.murmur.data.SystemOutput.UNLOCK), dev.murmur.data.SystemOutput.open(ctx, "alarm", body))
        assertNull("the clock screen waits for the unlock", shadowOf(ctx).nextStartedActivity)
    }

    private fun idle(ms: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))

    @Test fun overTheLockScreenItHoldsWhileTheRunIsOnThenTheCardUntilItCloses() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val a = pressAndHoldActivity()
        MurmurService.onScreen = MurmurService.OnScreen.RUN
        idle(60_000)
        assertTrue("held while recording", !a.isFinishing)
        MurmurService.onScreen = MurmurService.OnScreen.CARD
        idle(60_000)
        assertTrue("D179: the card stays, no time cap", !a.isFinishing)
        MurmurService.onScreen = MurmurService.OnScreen.NONE // closed
        idle(500)
        assertTrue("then the lock screen is back", a.isFinishing)
    }

    /** D179: the second start's run has yet to show; the first one's end (nothing on) must not end the cover. */
    @Test fun aSecondStartIsNotEndedByTheFirstRunsEnd() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val c = Robolectric.buildActivity(PluginTrampolineActivity::class.java, Assistant.intent(ctx)).setup()
        MurmurService.onScreen = MurmurService.OnScreen.RUN
        idle(5_000)
        c.newIntent(PluginTrampolineActivity.intent(ctx, "va_k3m9")) // the side key again
        MurmurService.onScreen = MurmurService.OnScreen.NONE // the first run ended; the second is starting
        idle(PluginTrampolineActivity.MIC_WAIT_MS + 1_000)
        assertTrue("still up for the new run", !c.get().isFinishing)
        MurmurService.onScreen = MurmurService.OnScreen.RUN
        idle(10_000)
        assertTrue(!c.get().isFinishing)
        MurmurService.onScreen = MurmurService.OnScreen.NONE
        idle(500)
        assertTrue("then it ends", c.get().isFinishing)
    }

    /** D179: the power key (screen off) ends the lock-screen run; the service is told, and ends the recording as ✓ does. */
    @Test fun overTheLockScreenScreenOffTellsTheServiceToStopAndKeep() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val running = MurmurService::class.java.getDeclaredField("running").apply { isAccessible = true }
        val c = Robolectric.buildActivity(PluginTrampolineActivity::class.java, Assistant.intent(ctx)).setup()
        generateSequence { shadowOf(c.get()).nextStartedService }.toList()
        MurmurService.onScreen = MurmurService.OnScreen.RUN
        running.setBoolean(null, true)
        try {
            ctx.sendBroadcast(Intent(Intent.ACTION_SCREEN_OFF))
            idle(0)
            assertTrue(c.get().isFinishing)
            c.destroy()
            assertEquals(MurmurService.ACTION_LOCK_LEFT, shadowOf(ctx).nextStartedService?.action)
        } finally { running.setBoolean(null, false) }
    }

    @Test fun overTheLockScreenItEndsAtTheUnlock() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val a = pressAndHoldActivity()
        MurmurService.onScreen = MurmurService.OnScreen.RUN
        idle(1_000)
        keyguard.setKeyguardLocked(false)
        idle(500)
        assertTrue(a.isFinishing)
    }

    @Test fun overTheLockScreenItEndsAtScreenOff() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        keyguard.setKeyguardLocked(true)
        val a = pressAndHoldActivity()
        MurmurService.onScreen = MurmurService.OnScreen.CARD
        ctx.sendBroadcast(Intent(Intent.ACTION_SCREEN_OFF))
        idle(0)
        assertTrue(a.isFinishing)
    }

    @Test fun theAssistantMarksItsRunForTheService() {
        val run = PluginTrampolineActivity.starts(ctx, null, running = true, assistant = true).single()
        assertTrue(run.getBooleanExtra(MurmurService.EXTRA_ASSISTANT, false))
        assertTrue(!PluginTrampolineActivity.starts(ctx, null, running = true).single().hasExtra(MurmurService.EXTRA_ASSISTANT))
    }

    /** No private screen (History, Settings, …) is declared or made to show over the lock screen. */
    @Test fun onlyTheUiLessEntriesShowOverTheLockScreen() {
        val acts = ctx.packageManager.getPackageInfo(ctx.packageName, PackageManager.GET_ACTIVITIES).activities.orEmpty()
        assertTrue(acts.size > 5)
        val showWhenLocked = 0x800000 // ActivityInfo.FLAG_SHOW_WHEN_LOCKED (hidden API), set by android:showWhenLocked
        for (a in acts) assertEquals(a.name, 0, a.flags and showWhenLocked)
        val callers = File("src/main/java").walk().filter { it.isFile && it.readText().contains("setShowWhenLocked(true") }.map { it.name }.toSet()
        assertEquals(setOf("PluginTrampolineActivity.kt", "AutomationRunActivity.kt"), callers)
    }

    @Test fun withPluginsAndAnAiTheLongPressStartsAuto() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        aiOn()
        val s = pressAndHold()
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_RUN_PLUGIN), s.map { it.action })
        assertEquals(Plugins.AUTO, s.last().getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun withoutAnAiItDictates() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_DICTATE), pressAndHold().map { it.action })
    }

    /** D175: the Murmur icon's "Auto" shortcut (D186: our trampoline with plugin_id auto) does what the long press does. */
    private fun autoShortcut(): List<Intent> {
        val i = dev.murmur.ui.shortcutIntent(ctx, dev.murmur.ui.PluginShortcuts.AUTO)
        assertEquals(PluginTrampolineActivity::class.java.name, i.component!!.className)
        val a = Robolectric.buildActivity(PluginTrampolineActivity::class.java, i).setup().get()
        return generateSequence { shadowOf(a).nextStartedService }.toList()
    }

    @Test fun theAutoShortcutStartsAuto() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        aiOn()
        val s = autoShortcut()
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_RUN_PLUGIN), s.map { it.action })
        assertEquals(Plugins.AUTO, s.last().getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun theAliasDictatesForAnyOtherPluginIdEvenWhenAutoCouldRun() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        app.settings.save(app.settings.load().copy(llmEnabled = true))
        val i = Intent("dev.murmur.action.DICTATE").setClassName(ctx, "dev.murmur.ui.DictateAlias").putExtra(PluginTrampolineActivity.EXTRA_ID, "va_k3m9") // an enabled sample plugin
        val a = Robolectric.buildActivity(PluginTrampolineActivity::class.java, i).setup().get()
        val s = generateSequence { shadowOf(a).nextStartedService }.toList()
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_DICTATE), s.map { it.action })
        assertNull(s.last().getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun theAutoShortcutDictatesWithoutAnAi() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_DICTATE), autoShortcut().map { it.action })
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
        // The XML (read as the system reads it) names the session and recognizer services above and qualifies for the role.
        val xml = ctx.resources.getXml(dev.murmur.R.xml.voice_interaction)
        while (xml.eventType != XmlPullParser.START_TAG) xml.next()
        assertEquals("voice-interaction-service", xml.name)
        val ns = "http://schemas.android.com/apk/res/android"
        assertEquals(AssistantSessionService::class.java.name, xml.getAttributeValue(ns, "sessionService"))
        assertEquals(AssistantRecognizer::class.java.name, xml.getAttributeValue(ns, "recognitionService"))
        assertEquals("true", xml.getAttributeValue(ns, "supportsAssist"))
        assertEquals("true", xml.getAttributeValue(ns, "supportsLaunchVoiceAssistFromKeyguard"))
    }

    @Test fun theRowSaysOnWhileMurmurIsTheAssistant() {
        shadowOf(ctx.getSystemService(RoleManager::class.java)).addHeldRole(RoleManager.ROLE_ASSISTANT)
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.HUB)).setup().visible().get()
        assertTrue(Assistant.ON in texts(a))
    }

    private val google = ComponentName("com.google.android.x", "g.Rec")
    private val samsung = ComponentName("com.samsung.android.x", "s.Rec")
    private val other = ComponentName("org.example.voice", "o.Rec")
    private val ours get() = ComponentName(ctx, AssistantRecognizer::class.java)

    @Test fun recognizerPicksTheDefaultThenGoogleThenSamsungNeverItself() {
        val all = listOf(ours, other, samsung, google)
        assertEquals(samsung, AssistantRecognizer.pick(all, samsung, ctx.packageName))
        assertEquals(google, AssistantRecognizer.pick(all, ours, ctx.packageName))
        assertEquals(samsung, AssistantRecognizer.pick(listOf(ours, other, samsung), null, ctx.packageName))
        assertEquals(other, AssistantRecognizer.pick(listOf(ours, other), null, ctx.packageName))
        assertNull(AssistantRecognizer.pick(listOf(ours), ours, ctx.packageName))
    }

    /** A caller's callback, recording what reaches it (built as the system builds it). */
    private fun callback(svc: AssistantRecognizer, got: MutableList<String>): RecognitionService.Callback {
        val iface = Class.forName("android.speech.IRecognitionListener")
        val listener = Proxy.newProxyInstance(iface.classLoader, arrayOf(iface)) { _, m, args ->
            if (m.name.startsWith("on")) got += m.name + (args?.firstOrNull()?.let { a -> (a as? Bundle)?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.toString() ?: "($a)" } ?: "")
            null
        }
        val k = RecognitionService.Callback::class.java.declaredConstructors.single { it.parameterCount == 3 }.apply { isAccessible = true }
        return k.newInstance(svc, listener, AttributionSource.Builder(android.os.Process.myUid()).setPackageName("org.example.caller").build()) as RecognitionService.Callback
    }

    private fun addRecognizer(c: ComponentName) {
        val pm = shadowOf(ctx.packageManager)
        pm.addServiceIfNotPresent(c)
        pm.addIntentFilterForService(c, IntentFilter(RecognitionService.SERVICE_INTERFACE))
    }

    @Test fun recognizerPassesTheRequestOnAndRelaysTheAnswer() {
        addRecognizer(other)
        val svc = Robolectric.buildService(AssistantRecognizer::class.java).create().get()
        val got = mutableListOf<String>()
        svc.start(Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH), callback(svc, got))
        shadowOf(android.os.Looper.getMainLooper()).idle() // the recognizer takes its listener on the main thread
        val inner = shadowOf(ShadowSpeechRecognizer.getLatestSpeechRecognizer())
        assertEquals(RecognizerIntent.ACTION_RECOGNIZE_SPEECH, inner.lastRecognizerIntent.action)
        inner.triggerOnReadyForSpeech(Bundle())
        inner.triggerOnResults(Bundle().apply { putStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION, arrayListOf("hello there")) })
        assertEquals(2, got.size)
        assertTrue(got.first(), got.first().startsWith("onReadyForSpeech"))
        assertEquals("onResults[hello there]", got.last())
    }

    @Test fun withNoOtherRecognizerTheCallerHearsLanguageUnavailable() {
        val svc = Robolectric.buildService(AssistantRecognizer::class.java).create().get()
        val got = mutableListOf<String>()
        svc.start(null, callback(svc, got))
        assertEquals(listOf("onError(${SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE})"), got)
    }

    @Test fun settingsRowOpensTheSystemChoiceAndExplainsIt() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.HUB)).setup().visible().get()
        val t = texts(a)
        for (want in listOf(Assistant.TITLE, Assistant.ROW, Assistant.OFF, Assistant.HOW)) assertTrue(want, want in t)
        // UX A12: the steps hide under "How to set up"; no side key page outside Samsung, so no button.
        assertFalse(Assistant.STEPS[0] in t)
        rowTitled(a, Assistant.HOW).performClick()
        assertTrue(Assistant.STEPS.all { it in texts(a) })
        assertFalse(Assistant.SIDE_KEY_BUTTON in texts(a))
        rowTitled(a, Assistant.ROW).performClick()
        assertEquals(android.provider.Settings.ACTION_VOICE_INPUT_SETTINGS, shadowOf(a).nextStartedActivity.action)
        shot(a)
    }

    /** UX A12: on a Samsung phone the steps end with a button to its side key page. */
    @Test fun samsungSideKeyPageGetsAButton() {
        val side = ComponentName("com.android.settings", "com.android.settings.Settings\$FunctionKeySettingsActivity")
        shadowOf(ctx.packageManager).addActivityIfNotPresent(side)
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.HUB)).setup().visible().get()
        rowTitled(a, Assistant.HOW).performClick()
        walk(a.window.decorView).first { it is android.widget.Button && it.text.toString() == Assistant.SIDE_KEY_BUTTON }.performClick()
        assertEquals(side, shadowOf(a).nextStartedActivity.component)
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
