package dev.murmur.ui

import android.app.Activity
import android.content.DialogInterface
import android.view.ViewGroup
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.BackupIo
import dev.murmur.data.DevSettings
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HistoryRow
import dev.murmur.data.OpenRouter
import dev.murmur.data.Retention
import dev.murmur.data.RetryLogic
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import dev.murmur.ui.settings.PrivacyPage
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
 * A1/A2/A20: with speech and Read aloud on the Murmur server and cleanup and plugins on OpenRouter, every
 * screen says so. Draws the Settings tab to
 * app/build/reports/screens/privacy/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PrivacyShotUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val dev get() = MurmurApp.of(ctx).dev
    @After fun reset() { dev.save(DevSettings.defaults()); MurmurApp.of(ctx).history.clear(); FakeAndroidKeystore.remove() }

    private fun mixed() = FakeAndroidKeystore.install().also { dev.save(dev.load().copy(host = "203.0.113.5", token = "tok_0123456789abcdef", openRouterConsent = setOf(Fn.CLEANUP, Fn.COMMANDS), functions = mapOf(
        Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OPENROUTER, Fn.COMMANDS to Engine.OPENROUTER,
        Fn.TRANSLATE to Engine.OFF, Fn.READ_ALOUD to Engine.SERVER,
    ))) }

    private fun shot(a: Activity, name: String) = UiTestKit.drawPage(a, "privacy", name)

    @Test fun thePrivacyPageSaysWhatLeavesAndAsksBeforeItDeletesEveryDictation() {
        mixed()
        val history = MurmurApp.of(ctx).history
        history.add(HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "FORMATTED", "water the plants", "Water the plants.", true, 2_000), Retention.KEEP)
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.PRIVACY)).setup().visible().get()
        val t = texts(a)
        for (line in listOf("Sent to the Murmur server: Speech to text and Read aloud", "Sent to OpenRouter: AI cleanup and Commands & plugins", "Murmur keeps the newest 20 recordings on this phone."))
            assertTrue("$line in $t", line in t)
        rowTitled(a, "Sent to OpenRouter: AI cleanup and Commands & plugins").performClick()
        assertEquals(Fn.CLEANUP, FunctionsPage.fnOf(shadowOf(a).nextStartedActivity))
        assertTrue("nothing to change there", walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.startsWith("Murmur keeps") }.parent.let { it is ViewGroup && !it.isClickable })
        fun answer(button: Int) {
            rowTitled(a, PrivacyPage.DELETE_ALL).performClick()
            ShadowAlertDialog.getLatestAlertDialog().getButton(button).performClick(); idle()
        }
        answer(DialogInterface.BUTTON_NEGATIVE)
        Thread.getAllStackTraces().keys.filter { it.name == "history-clear" }.forEach { it.join() }
        assertEquals("cancelled", 1, history.recent().size)
        answer(DialogInterface.BUTTON_POSITIVE)
        repeat(500) { if (history.recent().isNotEmpty()) Thread.sleep(10) }
        assertEquals(0, history.recent().size)
    }

    private fun page(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.PRIVACY)).setup().visible().get().also { read() }

    /** The recordings' size is read and shown. */
    private fun read() {
        Thread.getAllStackTraces().keys.filter { it.name in setOf("recordings-size", "history-recordings", "history-purge") }.forEach { it.join(5_000) }
        idle()
    }

    private fun pick(row: String, title: String) {
        rowTitled(a, row).performClick()
        walk(ShadowAlertDialog.getLatestAlertDialog().window!!.decorView)
            .first { v -> v.isClickable && v is ViewGroup && walk(v).any { it is TextView && it.text.toString() == title } }.performClick()
        idle()
    }

    private fun answer(button: Int) { ShadowAlertDialog.getLatestAlertDialog().getButton(button).performClick(); idle(); read() }
    private fun offered(row: String): List<String> {
        rowTitled(a, row).performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        return walk(d.window!!.decorView).filter { it.isClickable && it is ViewGroup }.mapNotNull { it.createAccessibilityNodeInfo().text?.toString() }.also { d.dismiss() }
    }

    private lateinit var a: Activity

    /** Each sentence of the page against what is true: every place, every number of recordings, every retention, with and without debug audio. */
    @Test fun everySentenceIsTrueInEverySetup() {
        val app = MurmurApp.of(ctx)
        val away = listOf(Engine.SERVER, Engine.OWN_AI, Engine.OPENROUTER)
        val names = mapOf(Engine.SERVER to "the Murmur server", Engine.OWN_AI to "the AI server", Engine.OPENROUTER to "OpenRouter")
        val setups = Functions.offered(Fn.SPEECH).map { mapOf(Fn.SPEECH to it, Fn.HEBREW_SPEECH to it) } + mapOf(Fn.SPEECH to Engine.OFF, Fn.HEBREW_SPEECH to Engine.OFF) +
            mapOf(Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.SERVER) + mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.DEVICE) +
            (Functions.offered(Fn.CLEANUP) + Engine.OFF).map { mapOf(Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.DEVICE, Fn.CLEANUP to it, Fn.TRANSLATE to it) } +
            Functions.offered(Fn.READ_ALOUD).map { mapOf(Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.DEVICE, Fn.READ_ALOUD to it) }
        for (functions in setups) for (keep in RetryLogic.KEEP_CHOICES + 1) for (retention in Retention.entries) for (debug in listOf(false, true)) {
            if (functions !== setups[0] && functions !== setups[1] && (keep !in listOf(0, 20) || retention == Retention.DAY)) continue
            val all = Fn.entries.associateWith { Engine.OFF } + functions
            dev.save(dev.load().copy(host = "203.0.113.5", functions = all))
            dev.keepDebugAudio = debug
            app.settings.save(app.settings.load().copy(retryAudioKeep = keep, retention = retention))
            a = page()
            val what = "$functions keep=$keep $retention debug=$debug"
            val t = texts(a)
            for (e in away) {
                val line = t.filter { it.startsWith("Sent to ${names[e]}: ") || it.endsWith("peech is sent to ${names[e]}.") }
                val sent = all.filterValues { it == e }.keys
                assertEquals(what, if (sent.isEmpty()) 0 else 1, line.size)
                // Speech on its own has a sentence, which covers Hebrew that goes the same way.
                for (f in sent) assertTrue("$what: ${f.title} in $line", f.title in line.single() || when (f) {
                    Fn.SPEECH -> line.single().startsWith("Speech is sent")
                    Fn.HEBREW_SPEECH -> "peech is sent" in line.single()
                    else -> false
                })
            }
            assertEquals(what, all.values.none { it in away }, "Nothing leaves this phone" in t)
            assertTrue(what, t.none { "stays on this phone" in it || "stay on this phone" in it })
            val kept = if (retention.stores) keep else 0
            val said = t.single { it.startsWith("Murmur keeps") }
            assertEquals("$what: $said", kept == 0 && !debug, "no recordings" in said)
            assertEquals("$what: $said", kept > 0, "newest" in said)
            if (kept > 1) assertTrue("$what: $said", "newest $kept recordings" in said)
            assertEquals("$what: $said", debug, "debug audio" in said)
            assertTrue("$what $t", t.none { Regex("never (stored|kept|saved)|n[o']t (stored|kept|saved)", RegexOption.IGNORE_CASE).containsMatchIn(it) })
            assertTrue("$what $t", (if (kept == 0) "Off" else "Newest $kept") in t)
        }
        dev.keepDebugAudio = false
    }

    /** Each question that deletes, against the copies it doesn't delete: the debug log and debug audio, empty, on, or off with something left. */
    @Test fun everyDeleteQuestionNamesTheDebugCopiesThatStay() {
        val app = MurmurApp.of(ctx)
        app.settings.save(app.settings.load().copy(retryAudioKeep = 100))
        a = page()
        fun said(ask: () -> Unit): String { ask(); return ShadowAlertDialog.getLatestAlertDialog().let { d -> shadowOf(d).message.toString().also { d.dismiss() } } }
        val states = listOf(false to false, true to false, false to true) // on, something left
        for ((logOn, logLeft) in states) for ((audioOn, audioLeft) in states) {
            app.debugFile.clear(); app.debugAudio.clear()
            dev.debugLog = logOn; dev.keepDebugAudio = audioOn
            if (logLeft) app.debugFile.write("""{"event":"example"}""")
            if (audioLeft) app.debugAudio.save(System.currentTimeMillis(), ShortArray(160))
            val questions = mapOf(
                "all" to said { rowTitled(a, PrivacyPage.DELETE_ALL).performClick() },
                "24 hours" to said { pick(PrivacyPage.KEEP_DICTATIONS, "24 hours") },
                "Nothing" to said { pick(PrivacyPage.KEEP_DICTATIONS, "Nothing") },
                "Off" to said { pick(PrivacyPage.KEEP_RECORDINGS, "Off") },
                "fewer" to said { pick(PrivacyPage.KEEP_RECORDINGS, "Newest 20") },
            )
            for ((q, text) in questions) {
                val what = "$q, log on=$logOn left=$logLeft, audio on=$audioOn left=$audioLeft: $text"
                val recordingsOnly = q == "Off" || q == "fewer"
                assertEquals(what, (logOn || logLeft) && !recordingsOnly, "debug log" in text)
                assertEquals(what, audioOn || audioLeft, "debug audio" in text)
                assertEquals(what, "debug" in text, "in About Murmur." in text)
                if (q == "Nothing") assertEquals(what, !logOn && !audioOn, "new ones are not saved" in text)
                if (q == "Off") assertEquals(what, !audioOn, "New recordings aren't kept" in text)
            }
        }
        dev.debugLog = false; dev.keepDebugAudio = false
        app.debugFile.clear(); app.debugAudio.clear()
    }

    private fun recordings(n: Int): Set<Long> {
        val h = MurmurApp.of(ctx).history
        return (1..n).map { h.add(HistoryRow(0, System.currentTimeMillis() - it * 1000, null, "FORMATTED", "one", "One.", true, 800), Retention.KEEP)!!.also { id -> h.audio.save(id, ShortArray(800_000)) } }.toSet()
    }

    @Test fun recordingsOffAsksAndCancelKeepsTheNumberAndTheFiles() {
        val app = MurmurApp.of(ctx)
        val ids = recordings(3)
        a = page()
        assertEquals("Keep recordings, Newest 20, 4 MB", rowTitled(a, PrivacyPage.KEEP_RECORDINGS).contentDescription)
        assertEquals("the other numbers are no longer offered", listOf("Off", "Newest 20", "Newest 100"), offered(PrivacyPage.KEEP_RECORDINGS))
        pick(PrivacyPage.KEEP_RECORDINGS, "Off")
        assertEquals("Delete the kept recordings?", shadowOf(ShadowAlertDialog.getLatestAlertDialog()).title)
        answer(DialogInterface.BUTTON_NEGATIVE)
        assertEquals(20 to ids, app.settings.load().retryAudioKeep to app.history.audio.ids())
        pick(PrivacyPage.KEEP_RECORDINGS, "Off"); answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals(0 to emptySet<Long>(), app.settings.load().retryAudioKeep to app.history.audio.ids())
        shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(2)); read()
        assertEquals("Keep recordings, Off", rowTitled(a, PrivacyPage.KEEP_RECORDINGS).contentDescription)
        assertEquals("the dictations stay", 3, app.history.recent().size)
    }

    @Test fun aStoredNumberIsOfferedAndFewerAsksToo() {
        val app = MurmurApp.of(ctx)
        app.settings.save(app.settings.load().copy(retryAudioKeep = 50))
        a = page()
        assertEquals(listOf("Off", "Newest 20", "Newest 50", "Newest 100"), offered(PrivacyPage.KEEP_RECORDINGS))
        pick(PrivacyPage.KEEP_RECORDINGS, "Newest 50")
        assertEquals("opening and picking it again keep it", 50, app.settings.load().retryAudioKeep)
        pick(PrivacyPage.KEEP_RECORDINGS, "Newest 20"); answer(DialogInterface.BUTTON_NEGATIVE)
        assertEquals(50, app.settings.load().retryAudioKeep)
        pick(PrivacyPage.KEEP_RECORDINGS, "Newest 100")
        assertEquals("more deletes nothing", 100, app.settings.load().retryAudioKeep)
    }

    @Test fun aStricterRetentionAsksAndCancelKeepsEverything() {
        val app = MurmurApp.of(ctx)
        val ids = recordings(1)
        a = page()
        for (stricter in listOf("24 hours", "Nothing")) {
            pick(PrivacyPage.KEEP_DICTATIONS, stricter)
            val said = shadowOf(ShadowAlertDialog.getLatestAlertDialog()).message.toString()
            assertTrue(said, "recording" in said)
            answer(DialogInterface.BUTTON_NEGATIVE)
            assertEquals(Retention.KEEP to ids, app.settings.load().retention to app.history.audio.ids())
            assertEquals("Keep dictations, Everything", rowTitled(a, PrivacyPage.KEEP_DICTATIONS).contentDescription)
        }
        pick(PrivacyPage.KEEP_DICTATIONS, "Nothing"); answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals(Retention.NEVER to emptySet<Long>(), app.settings.load().retention to app.history.audio.ids())
        assertTrue("nothing to choose without dictations", UiTestKit.rowsTitled(a, PrivacyPage.KEEP_RECORDINGS).isEmpty())
    }

    @Test fun restoringSaysThatKeptRecordingsGo() {
        val app = MurmurApp.of(ctx)
        val file = android.net.Uri.parse("content://files.example/backup.json")
        fun asked(): String {
            val json = BackupIo(app).export()
            shadowOf(ctx.contentResolver).registerInputStream(file, json.byteInputStream())
            BackupRestore(a, 1) {}.picked(file)
            Thread.getAllStackTraces().keys.filter { it.name == "backup-read" }.forEach { it.join(5_000) }; idle()
            return shadowOf(ShadowAlertDialog.getLatestAlertDialog()).message.toString()
        }
        a = page()
        assertFalse("none here", "ecording" in asked())
        recordings(1)
        asked().let { assertTrue(it, "Kept recordings are deleted." in it) }
    }

    @Test fun settingsRowsSayWhatRunsWhere() {
        mixed()
        MurmurApp.of(ctx).cloudKeys.set(OpenRouter.ID, "sk-or-v1-example")
        val a = UiTestKit.settingsTab()
        assertTrue(texts(a).toString(), texts(a).any { it.startsWith("Speech to text: Murmur server") })
        for ((row, place) in listOf("Speech to text" to "Murmur server", "AI cleanup" to "OpenRouter", "Read aloud" to "Murmur server"))
            assertEquals("$row, $place", UiTestKit.rowTitled(a, row).contentDescription)
        shot(a, "settings")
    }
}
