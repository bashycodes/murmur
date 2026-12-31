package dev.murmur.service

import android.Manifest
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.audio.AudioSwitch
import dev.murmur.core.FakeMurmurCore
import dev.murmur.core.ParakeetDecoding
import dev.murmur.data.LoadSet
import dev.murmur.session.AudioSource
import dev.murmur.session.DictationController
import dev.murmur.session.DictationState
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowToast
import org.robolectric.util.ReflectionHelpers
import java.time.Duration
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** D265: when the real service loads, keeps and lets go of the engine. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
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
    }

    private val MurmurService.now get() = field<DictationController>(this, "controller").state.value

    private fun until(what: String, done: () -> Boolean) {
        val end = System.currentTimeMillis() + 5_000
        while (!done()) { check(System.currentTimeMillis() < end) { "never: $what" }; Thread.sleep(5); looper.idle() }
    }

    private fun ready() = start().also { until("engine") { app.engine.state.value is EngineHolder.State.Ready } }

    @Test fun aPluginStartWhileRecordingLeavesTheEngineAlone() {
        val s = ready()
        looper.idleFor(Duration.ofMillis(600))
        healthy(s); s.state(DictationState.Ready)
        field<AudioSwitch>(s, "audio").arm(object : AudioSource {
            override fun start(onFrame: (ShortArray, Int) -> Unit): Boolean { onFrame(ShortArray(1600) { 3000 }, 1600); return true }
            override fun stop() = Unit
        })
        send(MurmurService.ACTION_DICTATE)
        assertTrue("${s.now}", s.now is DictationState.Recording)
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
}
