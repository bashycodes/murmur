package dev.murmur.service

import android.app.Application
import android.app.Notification
import android.app.PendingIntent
import android.content.Intent
import android.view.View
import android.widget.FrameLayout
import dev.murmur.data.PluginSend
import dev.murmur.session.DictationHint
import dev.murmur.session.DictationState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** D208: plugin and call-transcription Live Updates: promoted on Android 16, plain before, never any text. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LiveUpdatesTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val pi get() = PendingIntent.getService(ctx, 0, Intent(), PendingIntent.FLAG_IMMUTABLE)
    private val dictated = "pick up the blue folder before noon"
    private val send = PluginSend("{}", "Notes", dictated, dictated, "app", 0L)

    private fun promoted(n: Notification) = n.extras.getBoolean(LiveUpdates.EXTRA_PROMOTE)
    private fun Notification.strings() = extras.keySet().map { extras.get(it).toString() } + actions.orEmpty().map { it.title.toString() }
    private fun phase(s: DictationState, h: DictationHint? = null, last: LiveUpdates.Plugin? = null) = LiveUpdates.pluginPhase(s, h, last)
    private fun plugin(p: LiveUpdates.Plugin) = LiveUpdates.plugin(ctx, p, pi)
    private fun call(loading: Boolean, fraction: Float?, userStarted: Boolean = true) =
        LiveUpdates.call(ctx, "c", loading, fraction, 125_000L, userStarted, pi, pi)

    @Test fun pluginPhases() {
        assertEquals(LiveUpdates.Plugin.Sending("Notes"), phase(DictationState.Processing(false, 0, plugin = "Notes")))
        assertEquals(LiveUpdates.Plugin.Sent("Notes"), phase(DictationState.Ready, DictationHint.PluginSent("Sent to Tasker"), LiveUpdates.Plugin.Sending("Notes")))
        val failed = phase(DictationState.Error(DictationState.ErrorKind.PluginFailed("Webhook failed (HTTP 500)", send)))
        assertEquals(LiveUpdates.Plugin.Failed("Notes", "Webhook failed (HTTP 500)"), failed)
    }

    @Test fun dictationGetsNoLiveUpdate() {
        assertNull(phase(DictationState.Recording(false, 0)))
        assertNull(phase(DictationState.Processing(false, 0)))
        assertNull(phase(DictationState.Processing(false, 0, command = true)))
        assertNull(phase(DictationState.Ready))
        assertNull(phase(DictationState.Error(DictationState.ErrorKind.FailedToPaste(dictated))))
        assertNull(phase(DictationState.Ready, DictationHint.PluginSent("Sent to Notes"), last = null))
    }

    @Test fun pluginPromotedOnAndroid16() {
        val sending = plugin(LiveUpdates.Plugin.Sending("Notes"))
        assertTrue(promoted(sending))
        assertTrue(sending.flags and Notification.FLAG_ONGOING_EVENT != 0)
        assertEquals("Sending to Notes…", sending.extras.getString(Notification.EXTRA_TITLE))
        val sent = plugin(LiveUpdates.Plugin.Sent("Notes"))
        assertTrue(promoted(sent))
        assertEquals(LiveUpdates.SENT_SHOWN_MS, sent.timeoutAfter)
        assertEquals("Sent", sent.shortCriticalText)
        val failed = plugin(LiveUpdates.Plugin.Failed("Notes", "Webhook failed (HTTP 500)"))
        assertFalse(promoted(failed)) // swipeable end state
        assertEquals(listOf("Retry"), failed.actions.map { it.title.toString() })
        assertEquals("Webhook failed (HTTP 500)", failed.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        // Locked: the fixed public version, no server text.
        assertEquals(Notification.VISIBILITY_PRIVATE, failed.visibility)
        assertEquals("Couldn't send to Notes", failed.publicVersion.extras.getString(Notification.EXTRA_TITLE))
        assertFalse(failed.publicVersion.extras.containsKey(Notification.EXTRA_TEXT))
        assertEquals(LiveUpdates.CHANNEL, sending.channelId)
    }

    /**
     * The post (and its MurmurLive log line) works on Android 16. Not asserted: `hasPromotableCharacteristics`,
     * false for everything under Robolectric's SDK 36 (its feature flags are off), so the log is checked on the phone.
     */
    @Test fun postsOnAndroid16() {
        LiveUpdates.createChannel(ctx)
        LiveUpdates.post(ctx, 7, plugin(LiveUpdates.Plugin.Sending("Notes")))
        assertEquals(listOf(7), ctx.getSystemService(android.app.NotificationManager::class.java).activeNotifications.map { it.id })
    }

    @Test @Config(sdk = [35]) fun pluginPlainOnAndroid15() {
        val sending = plugin(LiveUpdates.Plugin.Sending("Notes"))
        assertFalse(sending.extras.containsKey(LiveUpdates.EXTRA_PROMOTE))
        assertEquals("Sending to Notes…", sending.extras.getString(Notification.EXTRA_TITLE))
        assertTrue(sending.flags and Notification.FLAG_ONGOING_EVENT != 0)
    }

    @Test fun callPromotedWithSegmentsOnAndroid16() {
        val n = call(loading = false, fraction = 0.42f)
        assertTrue(promoted(n))
        val style = Notification.Builder.recoverBuilder(ctx, n).style as Notification.ProgressStyle
        assertEquals(listOf(10, 90), style.progressSegments.map { it.length })
        assertEquals(10 + 37, style.progress)
        assertFalse(style.isProgressIndeterminate)
        assertEquals("42%", n.shortCriticalText)
        assertEquals("42% · 3 min left", n.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(listOf("Cancel"), n.actions.map { it.title.toString() })
        assertTrue((Notification.Builder.recoverBuilder(ctx, call(loading = true, fraction = null)).style as Notification.ProgressStyle).isProgressIndeterminate)
    }

    @Test fun autoQueueCallNotPromoted() {
        val n = call(loading = false, fraction = 0.42f, userStarted = false)
        assertFalse(n.extras.containsKey(LiveUpdates.EXTRA_PROMOTE))
        assertEquals(42, n.extras.getInt(Notification.EXTRA_PROGRESS))
    }

    @Test @Config(sdk = [35]) fun callPlainOnAndroid15() {
        val n = call(loading = false, fraction = 0.42f)
        assertFalse(n.extras.containsKey(LiveUpdates.EXTRA_PROMOTE))
        assertEquals(42, n.extras.getInt(Notification.EXTRA_PROGRESS))
        assertEquals("42% · 3 min left", n.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(listOf("Cancel"), n.actions.map { it.title.toString() })
    }

    @Test fun noDictatedTextAnywhere() {
        val failed = phase(DictationState.Error(DictationState.ErrorKind.PluginFailed("AI step failed", send)))!!
        val all = listOf(plugin(LiveUpdates.Plugin.Sending("Notes")), plugin(failed), plugin(LiveUpdates.Plugin.Sent("Notes")), call(false, 0.5f), call(true, null))
        for (n in all) assertTrue(n.strings().none { it.contains("blue folder") })
        // What the lock screen shows: the notification itself when public, else its public version.
        for (n in all) assertTrue(n.visibility == Notification.VISIBILITY_PUBLIC || n.publicVersion != null)
    }

    @Test fun timeLeft() {
        assertNull(LiveUpdates.timeLeftMs(10_000, 0.01f))
        assertNull(LiveUpdates.timeLeftMs(10_000, null))
        assertEquals(30_000L, LiveUpdates.timeLeftMs(10_000, 0.25f))
        assertEquals("1 min left", LiveUpdates.timeLeftLabel(5_000))
        assertEquals("2 min left", LiveUpdates.timeLeftLabel(61_000))
        assertEquals("1 h 5 min left", LiveUpdates.timeLeftLabel(65 * 60_000L))
    }

    /** The expanded shade views as PNGs under build/reports/screens/live-updates (the owner's screenshot). */
    @Test fun shots() {
        val dir = "build/reports/screens/live-updates"
        fun save(name: String, n: Notification) {
            val v = Notification.Builder.recoverBuilder(ctx, n).createBigContentView().apply(ctx, FrameLayout(ctx))
            v.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
            v.layout(0, 0, v.measuredWidth, v.measuredHeight)
            val bmp = android.graphics.Bitmap.createBitmap(v.measuredWidth, v.measuredHeight.coerceAtLeast(1), android.graphics.Bitmap.Config.ARGB_8888)
            val c = android.graphics.Canvas(bmp).apply { drawColor(android.graphics.Color.WHITE) }
            v.draw(c)
            java.io.File(dir).mkdirs()
            java.io.File(dir, "$name.png").outputStream().use { bmp.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
        }
        save("plugin-sending", plugin(LiveUpdates.Plugin.Sending("Notes")))
        save("plugin-sent", plugin(LiveUpdates.Plugin.Sent("Notes")))
        save("plugin-failed", plugin(LiveUpdates.Plugin.Failed("Notes", "Webhook failed (HTTP 500)")))
        save("call-loading", call(true, null))
        save("call-transcribing", call(false, 0.42f))
    }
}
