package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.provider.Settings
import android.view.View
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import android.widget.Button
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.HistoryRow
import dev.murmur.data.Retention
import dev.murmur.data.ShellPages
import dev.murmur.server.AppUpdates
import dev.murmur.server.FakeInstaller
import dev.murmur.server.FakeUpdateCalls
import dev.murmur.server.mobileData
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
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
import java.io.File
import java.time.Duration

/** D233: the update notice on Home, its two questions, and what TalkBack hears. The logic: AppUpdatesTest. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class UpdateUiTest {
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())
    private val server = FakeUpdateCalls()
    private val installer = FakeInstaller()

    @Before fun setUp() {
        UiTestKit.awaitStartUp() // its SamsungSend.recover() counts as a send, and an install waits for that
        UiTestKit.pastFirstRun()
        app.dev.save(app.dev.load().copy(host = "murmur.example.com"))
        app.dev.setupCleanupDismissed = true
        shadowOf(app.packageManager).setCanRequestPackageInstalls(true)
        mobileData(app, false)
        shadowOf(app.getSystemService(AccessibilityManager::class.java)).setEnabled(true)
        app.updates = AppUpdates(app, server, installer, { it() })
    }

    private fun home(): ActivityController<MainActivity> {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        val home = c.get().tab(ShellPages.Tab.HOME) as HomeTab
        repeat(200) { idle(); if (home.loaded) return c; Thread.sleep(10) }
        return c
    }

    private fun notice(a: Activity, lead: String) = walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.startsWith(lead) }
    private fun button(a: Activity, text: String) = walk(a.window.decorView).filterIsInstance<Button>().firstOrNull { it.text.toString() == text }
    private fun tap(a: Activity, text: String) { button(a, text)!!.performClick(); idle() }
    private fun dialog() = ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing }
    private fun answer(which: Int) { dialog()!!.getButton(which).performClick(); idle() }

    /** What TalkBack is told to say. */
    private fun said(): List<String> = shadowOf(app.getSystemService(AccessibilityManager::class.java)).sentAccessibilityEvents
        .filter { it.eventType == AccessibilityEvent.TYPE_ANNOUNCEMENT }.map { it.text.joinToString() }

    @Test fun theNoticeShowsTheNewsAndUpdates() {
        val a = home().get()
        assertTrue(texts(a).toString(), "Update available. Murmur 9.7.0: Android updates itself through your Murmur server." in texts(a))
        assertEquals("Update: Update available.", button(a, "Update")!!.contentDescription)
        assertTrue("quiet", said().isEmpty())
        UiTestKit.assertTouchTargets(a, "update")
        notice(a, "Update available.").performClick(); idle()
        assertEquals("Murmur 9.7.0", shadowOf(dialog()).title)
        assertEquals(server.notes.joinToString("\n\n"), shadowOf(dialog()).message)
        answer(AlertDialog.BUTTON_POSITIVE)
        assertEquals(1, installer.committed.size)
        installer.prompt()
        assertEquals(FakeInstaller.PROMPT, shadowOf(a).nextStartedActivity.action)
    }

    @Test fun withoutAnUpdateHomeIsAsBefore() {
        server.version = null
        val a = home().get()
        assertFalse(texts(a).any { "pdate" in it })
        assertNull(button(a, "Update"))
    }

    @Test fun mobileDataIsAQuestionWithTheSize() {
        mobileData(app, true); server.size = 60_100_000
        val a = home().get()
        tap(a, "Update")
        assertEquals("Download 60 MB?" to "This is mobile data or a limited connection.", shadowOf(dialog()).run { title.toString() to message.toString() })
        answer(AlertDialog.BUTTON_NEGATIVE)
        assertEquals(0, server.downloads)
        tap(a, "Update"); answer(AlertDialog.BUTTON_POSITIVE)
        assertEquals(1, server.downloads)
    }

    @Test fun theTapOpensAndroidsPermissionPageForMurmur() {
        shadowOf(app.packageManager).setCanRequestPackageInstalls(false)
        val c = home(); val a = c.get()
        tap(a, "Update")
        val i = shadowOf(a).nextStartedActivityForResult
        assertEquals(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES to "package:${app.packageName}", i.intent.action to i.intent.dataString)
        c.pause()
        shadowOf(a).receiveResult(i.intent, Activity.RESULT_CANCELED, null)
        c.resume(); idle()
        val line = "Update needs your OK. Tap Update and turn on \"Allow from this source\"."
        assertTrue(texts(a).toString(), line in texts(a))
        assertEquals(listOf(line), said())
        // The next tap works.
        tap(a, "Update")
        val again = shadowOf(a).nextStartedActivityForResult
        c.pause()
        shadowOf(app.packageManager).setCanRequestPackageInstalls(true)
        shadowOf(a).receiveResult(again.intent, Activity.RESULT_OK, null)
        c.resume(); idle()
        assertEquals(1, installer.committed.size)
    }

    @Test fun theProgressKeepsCancelInPlaceAndTalkBackHearsWhyItFailed() {
        val a = home().get()
        server.error = "auth" to "The Murmur server refused your key."
        server.during = { l ->
            idle()
            val cancel = button(a, "Cancel")
            for (n in listOf(4, 8)) { l.onProgress(n.toLong()); idle() }
            assertEquals("Downloading update. Murmur 9.7.0, 53%", notice(a, "Downloading").text.toString())
            assertSame(cancel, button(a, "Cancel"))
        }
        tap(a, "Update")
        assertEquals(listOf("Update failed. The Murmur server refused your key."), said())
        assertTrue("Update failed. The Murmur server refused your key." in texts(a))
        UiTestKit.assertTouchTargets(a, "update failed")
        server.error = null; server.during = {}
        tap(a, "Try again")
        assertEquals(1, installer.committed.size)
    }

    @Test fun aQuestionThatIsGoneComesBackFromTheNotice() {
        val c = home(); val a = c.get()
        tap(a, "Update"); installer.prompt()
        c.pause().resume()
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(6))
        val line = "Update is ready. Android still needs your yes."
        assertTrue(texts(a).toString(), line in texts(a))
        assertEquals(listOf(line), said())
        tap(a, "Update"); installer.prompt()
        assertEquals(2, List(2) { shadowOf(a).nextStartedActivity.action }.count { it == FakeInstaller.PROMPT })
    }

    // ---- the owner's screenshots ----

    /** The window, and [over] it (dimmed) a dialog. */
    private fun shot(a: Activity, name: String, over: View? = null) {
        val w = a.window.decorView
        // As on a phone that is set up: a JVM has no permissions and no native library, and Home says so.
        for (v in walk(w)) if (v is TextView && (v.text.startsWith("Dictation can't") || v.text.startsWith("Speech engine"))) v.visibility = View.GONE
        w.measure(View.MeasureSpec.makeMeasureSpec(w.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(w.height, View.MeasureSpec.EXACTLY))
        w.layout(0, 0, w.width, w.height)
        val bmp = Bitmap.createBitmap(w.width, w.height, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        w.draw(c)
        if (over != null) {
            c.drawColor(Color.argb(150, 0, 0, 0))
            c.translate((w.width - over.width) / 2f, (w.height - over.height) / 2f)
            over.draw(c)
        }
        val out = File("build/reports/screens/android-updates").apply { mkdirs() }
        File(out, name).outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun draw(theme: String) {
        fun row(text: String) = app.history.add(HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "FORMATTED", text.lowercase(), text, true, 2_000, route = "remote"), Retention.KEEP)
        row("Water the plants tonight."); row("Running ten minutes late.")
        server.size = 60_100_000
        shadowOf(app.packageManager).setCanRequestPackageInstalls(false)
        mobileData(app, true)
        val c = home(); val a = c.get()
        shot(a, "1-available-$theme.png")
        tap(a, "Update")
        val i = shadowOf(a).nextStartedActivityForResult
        c.pause(); shadowOf(a).receiveResult(i.intent, Activity.RESULT_CANCELED, null); c.resume(); idle()
        shot(a, "2-permission-refused-$theme.png")
        shadowOf(app.packageManager).setCanRequestPackageInstalls(true)
        tap(a, "Update")
        shot(a, "3-mobile-data-$theme.png", dialog()!!.window!!.decorView)
        app.dictationBusy.value = true
        server.during = { it.onProgress(25_843_000); idle(); shot(a, "4-downloading-$theme.png") }
        answer(AlertDialog.BUTTON_POSITIVE)
        shot(a, "5-waiting-$theme.png")
        app.dictationBusy.value = false
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(2))
        shot(a, "6-installing-$theme.png")
        installer.prompt()
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(6))
        shot(a, "7-unanswered-$theme.png")
        installer.answer(android.content.pm.PackageInstaller.STATUS_FAILURE_STORAGE); idle()
        shot(a, "8-failed-$theme.png")
        app.history.clear()
    }

    @Test fun drawLight() = draw("light")
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDark() = draw("dark")
    @Test fun drawLightLargest() { RuntimeEnvironment.setFontScale(2f); draw("light-largest") }
}
