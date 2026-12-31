package dev.murmur.service

import android.Manifest
import android.app.Activity
import android.content.Intent
import dev.murmur.EngineHolder
import dev.murmur.TestMurmurApp
import dev.murmur.audio.AudioSwitch
import dev.murmur.core.CommitStatus
import dev.murmur.core.FakeMurmurCore
import dev.murmur.core.ParakeetDecoding
import dev.murmur.data.HistoryRow
import dev.murmur.data.LoadSet
import dev.murmur.data.Retention
import dev.murmur.session.AudioSource
import dev.murmur.session.DictationController
import dev.murmur.session.DictationState
import dev.murmur.ui.PluginEditorActivity
import dev.murmur.ui.SettingsActivity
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
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSettings
import org.robolectric.shadows.ShadowToast
import org.robolectric.util.ReflectionHelpers
import java.time.Duration
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** D265: when the real service loads, keeps and lets go of the engine. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class EngineInServiceTest : LiveBubble() {
    private val built = CopyOnWriteArrayList<FakeMurmurCore>()
    /** What the next dictation needs: BEAM once the dictionary has its first word (D68). */
    @Volatile private var search = ParakeetDecoding.GREEDY
    @Volatile private var gate: CountDownLatch? = null
    private lateinit var real: EngineHolder

    @Before fun fakeEngine() {
        shadowOf(ctx).grantPermissions(Manifest.permission.RECORD_AUDIO)
        real = app.engine
        ReflectionHelpers.setField(app, "engine", EngineHolder(app, setProbe = { LoadSet.Default }, decodingProbe = { search }, builder = {
            val c = FakeMurmurCore("Oat milk").also { built += it }
            gate?.await(5, TimeUnit.SECONDS)
            EngineHolder.State.Ready(c, "fake")
        }))
    }

    @After fun realEngine() {
        service?.destroy(); service = null
        app.engine.unload(); ReflectionHelpers.setField(app, "engine", real)
        app.settings.serviceStoppedByUser = false
        app.history.clear()
    }

    private val MurmurService.now get() = field<DictationController>(this, "controller").state.value

    private fun until(what: String, done: () -> Boolean) {
        val end = System.currentTimeMillis() + 5_000
        while (!done()) { check(System.currentTimeMillis() < end) { "never: $what" }; Thread.sleep(5); looper.idle() }
    }

    private fun ready() = start().also { until("engine") { app.engine.state.value is EngineHolder.State.Ready } }

    private fun recording(s: MurmurService = ready()): MurmurService {
        looper.idleFor(Duration.ofMillis(600))
        healthy(s); s.state(DictationState.Ready)
        field<AudioSwitch>(s, "audio").arm(object : AudioSource {
            override fun start(onFrame: (ShortArray, Int) -> Unit): Boolean { onFrame(ShortArray(1600) { 3000 }, 1600); return true }
            override fun stop() = Unit
        })
        send(MurmurService.ACTION_DICTATE)
        assertTrue("${s.now}", s.now is DictationState.Recording)
        return s
    }

    @Test fun aPluginStartWhileRecordingLeavesTheEngineAlone() {
        val s = recording()
        search = ParakeetDecoding.BEAM
        s.startPlugin("example"); looper.idle() // too soon after the start to stop it
        assertTrue("${s.now}", s.now is DictationState.Recording)
        assertFalse("the recording's engine is still loaded", built[0].unloaded)
        assertEquals(1, built.size)
        looper.idleFor(Duration.ofMillis(600))
        s.startPlugin("example"); looper.idle()
        assertFalse("it stops the recording: ${s.now}", s.now is DictationState.Recording)
    }

    @Test fun aPluginStartWhileProcessingDoesNothing() {
        val s = ready()
        healthy(s); s.state(DictationState.Processing(hold = false, since = 0))
        search = ParakeetDecoding.BEAM
        ShadowToast.reset()
        s.startPlugin("example"); looper.idle()
        assertFalse(built[0].unloaded)
        assertEquals(1, built.size)
        assertNull(ShadowToast.getTextOfLatestToast())
        assertTrue("${s.now}", s.now is DictationState.Processing)
    }

    @Test fun aPluginStartAtRestLoadsTheEngineItNeeds() {
        val s = ready()
        healthy(s); s.state(DictationState.Ready)
        search = ParakeetDecoding.BEAM
        s.startPlugin("example")
        until("the other engine") { built.size == 2 && app.engine.state.value is EngineHolder.State.Ready }
        assertTrue(built[0].unloaded)
    }

    @Test fun stopUnloadsTheEngineAndTheEndOfTheServiceDoesNot() {
        ready()
        service!!.destroy(); service = null
        assertFalse("Android ended it", built.single().unloaded)
        start()
        send(MurmurService.ACTION_STOP)
        assertTrue(built.single().unloaded)
        assertEquals(EngineHolder.State.NotLoaded, app.engine.state.value)
    }

    @Test fun stopDuringALoadLeavesNoEngine() {
        val g = CountDownLatch(1); gate = g
        start()
        until("loading") { built.size == 1 }
        send(MurmurService.ACTION_STOP)
        service!!.destroy(); service = null
        g.countDown()
        until("unloaded") { built.single().unloaded && app.engine.state.value == EngineHolder.State.NotLoaded }
    }

    private fun stopped() {
        service!!.destroy(); service = null
        until("unloaded") { app.engine.state.value == EngineHolder.State.NotLoaded && built.all { it.unloaded } }
    }

    @Test fun stopEndsTheDictationAndUnloads() {
        val s = recording()
        send(MurmurService.ACTION_STOP)
        assertTrue("${s.now}", s.now == DictationState.Idle || s.now == DictationState.Ready)
        stopped()
        assertEquals(1, built.size)
        assertEquals("nothing of it is kept", 0, app.history.recent().size)
    }

    /** The language in Settings; [search] stands for the other model it needs. */
    private fun changeLanguage() {
        search = ParakeetDecoding.BEAM
        SettingsActivity.applySettings(Robolectric.buildActivity(Activity::class.java).get()) { copy(language = if (language == "he") "en" else "he") }
    }

    @Test fun aLanguageChangeWaitsForTheDictation() {
        val before = app.settings.load()
        val s = recording()
        try {
            changeLanguage()
            Thread.sleep(100); looper.idle()
            assertFalse("the recording's engine is still loaded", built[0].unloaded)
            assertTrue("${s.now}", s.now is DictationState.Recording)
            field<DictationController>(s, "controller").cancel(); looper.idle()
            until("the other engine") { built.size == 2 && app.engine.state.value is EngineHolder.State.Ready }
            assertTrue(built[0].unloaded)
        } finally { app.settings.save(before) }
    }

    /**
     * One that comes as Stop ends the service, which still counts as running: nothing sends ACTION_SHOW first, as the side
     * button does once it has ended (PluginTrampolineActivity).
     */
    @Test fun aDictationAfterStopKeepsItsEngineToItsEnd() {
        val before = app.settings.load()
        app.settings.serviceStoppedByUser = true
        inFront(VIDEO)
        val c = Robolectric.buildService(MurmurService::class.java).create().also { service = it }
        until("engine") { app.engine.state.value is EngineHolder.State.Ready }
        val s = recording(c.get())
        try {
            app.engine.reload()
            app.engine.applyDevSettings(app.dev.load())
            changeLanguage()
            Thread.sleep(100); looper.idle()
            assertFalse("still loaded", built.single().unloaded)
            assertTrue("${s.now}", s.now is DictationState.Recording)
            assertTrue("the person's choice stays", app.settings.serviceStoppedByUser)
            looper.idleFor(Duration.ofMillis(600))
            send(MurmurService.ACTION_DICTATE)
            until("heard") { s.now !is DictationState.Recording && s.now !is DictationState.Processing }
            assertTrue("with a text: ${s.now}", (s.now as? DictationState.Error)?.kind.let { it is DictationState.ErrorKind.CommandAnswer || it is DictationState.ErrorKind.FailedToPaste })
            stopped()
        } finally { app.settings.save(before) }
    }

    /** The editor's Test run and an automation's "Tap to run": a tap started the service, whose bubble shows. */
    @Test fun aPluginRunThatStartsTheServiceTurnsTheBubbleOn() {
        for (automation in listOf(false, true)) {
            app.settings.serviceStoppedByUser = true
            inFront(VIDEO)
            val c = Robolectric.buildService(MurmurService::class.java).create().also { service = it }
            until("engine") { app.engine.state.value is EngineHolder.State.Ready }
            c.get().onStartCommand(
                Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_RUN_PLUGIN)
                    .putExtra(MurmurService.EXTRA_PLUGIN_ID, "example").putExtra(MurmurService.EXTRA_AUTOMATION, automation), 0, 1,
            )
            looper.idle()
            assertFalse("automation=$automation", app.settings.serviceStoppedByUser)
            app.engine.letGo()
            assertFalse("its engine stays", built.last().unloaded)
            c.destroy(); service = null
        }
    }

    @Test fun thePluginEditorLetsGoOfTheEngineItsTrialLoaded() {
        app.settings.serviceStoppedByUser = true
        val c = Robolectric.buildActivity(PluginEditorActivity::class.java, Intent()).setup()
        app.engine.ensureLoaded() // as the trial does
        until("engine") { app.engine.state.value is EngineHolder.State.Ready }
        c.recreate()
        assertFalse("a rotation keeps it", built.single().unloaded)
        c.pause().stop()
        assertTrue(built.single().unloaded)
        assertEquals(EngineHolder.State.NotLoaded, app.engine.state.value)
    }

    /** The bubble rests during one, so a tap on it asks for the next dictation's engine. */
    @Test fun aTapDuringAHistoryRetryLeavesItsEngineAlone() {
        val s = ready()
        healthy(s); s.state(DictationState.Ready)
        val stuck = CountDownLatch(1)
        built[0].shapeResult = { r -> stuck.await(5, TimeUnit.SECONDS); r }
        try {
            retry()
            until("at work") { built[0].samplesPushed > 0 }
            search = ParakeetDecoding.BEAM
            send(MurmurService.ACTION_DICTATE)
            Thread.sleep(100); looper.idle()
            assertFalse("still loaded", built.single().unloaded)
        } finally { stuck.countDown() }
        until("then the other engine") { built.size == 2 && app.engine.state.value is EngineHolder.State.Ready }
        assertTrue(app.retrying.value.isEmpty())
        assertTrue(built[0].unloaded)
    }

    /** A row of History whose recording is kept, asked for again. */
    private fun retry() {
        val row = HistoryRow(0, System.currentTimeMillis(), "com.example.notes", CommitStatus.ERROR.name, "", "", false, 1_000)
        val id = app.history.add(row, Retention.KEEP)!!
        app.history.recordAudio(id, ShortArray(16_000) { 3000 }, 5)
        service!!.get().onStartCommand(Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_RETRY).putExtra(MurmurService.EXTRA_HISTORY_ID, id), 0, 2)
    }

    @Test fun stopDuringARetryLeavesNoEngine() {
        ready()
        val stuck = CountDownLatch(1)
        built[0].shapeResult = { r -> stuck.await(5, TimeUnit.SECONDS); r }
        try {
            retry()
            until("at work") { built[0].samplesPushed > 0 }
            send(MurmurService.ACTION_STOP)
            stopped()
        } finally { stuck.countDown() }
        until("over") { app.retrying.value.isEmpty() }
        assertEquals(EngineHolder.State.NotLoaded, app.engine.state.value)
        assertEquals(1, built.size)
    }

    /** It asks for the engine after Stop, while Android hasn't ended the service yet. */
    @Test fun aRetryThatOnlyBeginsAfterStopLeavesNoEngine() {
        ready()
        retry()
        send(MurmurService.ACTION_STOP)
        until("the retry's load") { built.size == 2 }
        stopped()
    }

    @Test fun stopWithoutTheOverlayPermissionStillStops() {
        ready()
        ShadowSettings.setCanDrawOverlays(false)
        send(MurmurService.ACTION_STOP)
        assertTrue("it doesn't come back with the permission", app.settings.serviceStoppedByUser)
        assertTrue(built.single().unloaded)
        assertEquals(EngineHolder.State.NotLoaded, app.engine.state.value)
    }
}
