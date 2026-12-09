package dev.murmur.data

import android.content.pm.PackageInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import dev.murmur.MurmurApp
import dev.murmur.ui.PluginEditorActivity
import dev.murmur.ui.UiTestKit.texts
import org.json.JSONObject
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
import java.time.LocalDateTime
import java.time.ZoneId

/** D185: the "Do not disturb" template's end time (fixed clock), its Tasker extras and its editor. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h1400dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class DoNotDisturbTest {
    private val app get() = RuntimeEnvironment.getApplication()
    private val zone = ZoneId.of("UTC")
    private val now = LocalDateTime.of(2026, 12, 9, 11, 20).atZone(zone).toInstant().toEpochMilli()
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }

    @After fun restore() { Plugins.native = before }

    private fun body(fields: String) = """{"text":"t","raw":"t","app":"","time":"","fields":$fields}"""
    private fun prep(fields: String) = DoNotDisturb.prepare(body(fields), now, zone)
    private fun fieldsOf(r: Result<Pair<String, String>>) = JSONObject(r.getOrThrow().first).getJSONObject("fields")

    @Test fun forMinutesEndsThatLongFromNow() {
        val r = prep("""{"until":null,"minutes":45,"mode":null}""")
        val f = fieldsOf(r)
        assertEquals("12:05", f.getString("until"))
        assertEquals("2700", f.getString("seconds"))
        assertEquals("priority", f.getString("mode"))
        assertEquals("Do not disturb until 12:05", r.getOrThrow().second)
    }

    @Test fun untilThreePmIsFifteenHundredToday() {
        val r = prep("""{"until":"15:00","minutes":null,"mode":"Alarms"}""")
        assertEquals("15:00", fieldsOf(r).getString("until"))
        assertEquals("alarms", fieldsOf(r).getString("mode"))
        assertEquals((3 * 3600 + 40 * 60).toString(), fieldsOf(r).getString("seconds"))
        assertEquals("Do not disturb until 15:00", r.getOrThrow().second)
    }

    @Test fun aTimeAlreadyPastIsTomorrowAndADateTimeIsKept() {
        val r = prep("""{"until":"7:00"}""")
        assertEquals("2026-12-10T07:00", fieldsOf(r).getString("until"))
        assertEquals("Do not disturb until Thu 07:00", r.getOrThrow().second)
        assertEquals("2026-12-11T08:30", fieldsOf(prep("""{"until":"2026-12-11T08:30"}""")).getString("until"))
    }

    @Test fun noTimeOrANonsenseOneFailsClearly() {
        for (f in listOf("""{"until":null,"minutes":null}""", """{"until":"soon"}""", """{"minutes":-5}""", """{"until":"2099-01-01T00:00"}""", "{}")) {
            assertEquals(f, DoNotDisturb.NO_TIME, prep(f).exceptionOrNull()?.message)
        }
        var sent = false
        assertEquals(PluginOutcome.Failed(DoNotDisturb.NO_TIME), DoNotDisturb.run(body("{}"), now) { sent = true; PluginOutcome.Sent("") })
        assertTrue("nothing reaches Tasker", !sent)
    }

    @Test fun tasksExtrasCarryUntilSecondsAndMode() {
        val (b, _) = prep("""{"until":"15:00","minutes":null,"mode":"silence"}""").getOrThrow()
        val e = TaskerOutput.intent("net.dinglisch.android.taskerm", "Do not disturb", b).extras!!
        assertEquals(listOf("15:00", "13200", "silence"), listOf("until", "seconds", "mode").map { e.getString(it) })
    }

    @Test fun aRunOfTheTemplateSaysUntilWhenInTheBubble() {
        shadowOf(app.packageManager).installPackage(PackageInfo().apply { packageName = "net.dinglisch.android.taskerm" })
        val hook = Plugins.tasker
        try {
            Plugins.tasker = { name, b -> TaskerOutput.send(app, name, b) }
            fake.reply = JSONObject().put("outcome", "tasker").put("body", body("""{"minutes":"30"}""")).toString()
            val out = Plugins.run(PluginSend("""{"template":"tasker_dnd"}""", "Do not disturb", "t", "t", "", 0))
            assertTrue(out.toString(), out is PluginOutcome.Sent && out.message.startsWith("Do not disturb until "))
            assertEquals("1800", shadowOf(app).broadcastIntents.last().getStringExtra("seconds"))
        } finally { Plugins.tasker = hook }
    }

    @Test fun theEditorShowsTheTemplateWithItsTaskAndUseWhen() {
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(app, DoNotDisturb.TEMPLATE)).setup().get()
        val t = texts(a)
        assertTrue("Do not disturb" in t)
        assertTrue(t.any { "Wait: Seconds %seconds" in it })
        assertTrue(t.any { it.startsWith("I ask to silence or mute my phone") })
        assertTrue(Plugins.TEMPLATES.any { it.id == DoNotDisturb.TEMPLATE && it.sink == "tasker" })
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val dir = File("build/reports/screens/dnd").apply { mkdirs() }
        File(dir, "01-editor-dnd.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
