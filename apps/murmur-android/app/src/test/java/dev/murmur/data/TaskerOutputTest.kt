package dev.murmur.data

import android.content.pm.PackageInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import dev.murmur.MurmurApp
import dev.murmur.ui.PluginEditorActivity
import dev.murmur.ui.UiTestKit.texts
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** D165: the Tasker output's broadcast, its failure without Tasker, and the editor's setup text. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h1400dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class TaskerOutputTest {
    private val app get() = RuntimeEnvironment.getApplication()
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val body = """{"text":"Calm day.","raw":"calm day","app":"notes","time":"2026-12-08T09:00:00.000Z",
        "fields":{"note":"A calm day.","Mood Score":"4","text":"clash","x":null,"מצב":"טוב","יום":"שני"}}"""

    @After fun restore() { Plugins.native = before }

    private fun install(pkg: String) = shadowOf(app.packageManager).installPackage(PackageInfo().apply { packageName = pkg })

    @Test fun withoutTaskerNothingIsSent() {
        assertEquals(PluginOutcome.Failed("Tasker isn't installed"), TaskerOutput.send(app, "Diary", body))
        assertTrue(shadowOf(app).broadcastIntents.none { it.action == TaskerOutput.ACTION })
    }

    @Test fun theBroadcastGoesToTaskerWithEveryValue() {
        install("net.dinglisch.android.taskerm")
        assertEquals(PluginOutcome.Sent("Sent to Tasker"), TaskerOutput.send(app, "Diary", body))
        val i = shadowOf(app).broadcastIntents.last()
        assertEquals("dev.murmur.action.PLUGIN_RESULT", i.action)
        assertEquals("net.dinglisch.android.taskerm", i.`package`)
        val e = i.extras!!
        assertEquals(listOf("Calm day.", "calm day", "Diary", "notes", "2026-12-08T09:00:00.000Z"),
            listOf("text", "raw", "plugin", "app", "time").map { e.getString(it) })
        assertEquals("A calm day.", e.getString("note"))
        assertEquals("4", e.getString("mood_score"))
        assertEquals("a null field is blank", "", e.getString("f_x"))
        assertEquals("a field never overwrites a fixed extra", "Calm day.", e.getString("text"))
        assertEquals("Hebrew names by place, no collision", listOf("טוב", "שני"), listOf("f5", "f6").map { e.getString(it) })
        assertEquals("clash", org.json.JSONObject(e.getString("fields")!!).getString("text"))
    }

    @Test fun theOldTaskerBuildIsFoundToo() {
        install("net.dinglisch.android.tasker")
        assertEquals("net.dinglisch.android.tasker", TaskerOutput.installed(app))
    }

    @Test fun fieldNamesBecomeTaskerVariables() {
        assertEquals(listOf("title", "due_date", "f_1st", "f_a", "gr__e", "f6", "f7"),
            listOf("Title", "due date", "1st", "a", "Größe", "כותרת", "תאריך").mapIndexed { i, n -> TaskerOutput.varName(n, i + 1) })
    }

    @Test fun aRunHandsTheEnvelopeToTasker() {
        val hook = Plugins.tasker
        try {
            var got: Triple<String, String, String>? = null
            Plugins.tasker = { name, b, action -> got = Triple(name, b, action); PluginOutcome.Sent(TaskerOutput.SENT) }
            fake.reply = org.json.JSONObject().put("outcome", "tasker").put("body", body).toString()
            assertEquals(PluginOutcome.Sent("Sent to Tasker"), Plugins.run(PluginSend("{}", "Diary", "Calm day.", "calm day", "", 0)))
            assertEquals(Triple("Diary", body, TaskerOutput.ACTION), got)
        } finally { Plugins.tasker = hook }
    }

    @Test fun aSavedDaylioPluginStillShowsItsTask() {
        fake.rows = listOf(PluginRow("va_d1", "Daylio note", true, "tasker", template = "tasker_note", json = "{}"))
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(app, "va_d1")).setup().get()
        assertTrue(texts(a).any { "Set Clipboard: %note" in it })
    }

    @Test fun theEditorShowsTheSetupForTheDaylioTemplate() {
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(app, "tasker_note")).setup().get()
        val t = texts(a)
        assertTrue(t.any { "Action: dev.murmur.action.PLUGIN_RESULT" in it && "Set Clipboard: %note" in it })
        assertTrue("Daylio note" in t)
        assertTrue("Send to Tasker" in t)
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val dir = File("build/reports/screens/tasker").apply { mkdirs() }
        File(dir, "01-editor-daylio.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
