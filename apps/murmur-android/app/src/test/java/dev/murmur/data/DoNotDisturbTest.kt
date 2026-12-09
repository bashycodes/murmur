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
        assertEquals("45", f.getString("minutes"))
        assertEquals("priority", f.getString("mode"))
        assertEquals("Do not disturb until 12:05", r.getOrThrow().second)
    }

    @Test fun untilThreePmIsFifteenHundredToday() {
        val r = prep("""{"until":"15:00","minutes":null,"mode":"Alarms"}""")
        assertEquals("15:00", fieldsOf(r).getString("until"))
        assertEquals("alarms", fieldsOf(r).getString("mode"))
        assertEquals("220", fieldsOf(r).getString("minutes"))
        assertEquals("Do not disturb until 15:00", r.getOrThrow().second)
    }

    @Test fun aTimeAlreadyPastIsTomorrowAndADateTimeIsKept() {
        val late = LocalDateTime.of(2026, 12, 9, 22, 0).atZone(zone).toInstant().toEpochMilli()
        val r = DoNotDisturb.prepare(body("""{"until":"7:00"}"""), late, zone)
        assertEquals("2026-12-10T07:00", fieldsOf(r).getString("until"))
        assertEquals("540", fieldsOf(r).getString("minutes"))
        assertEquals("Do not disturb until Thu 07:00", r.getOrThrow().second)
        assertEquals("2026-12-11T08:30", fieldsOf(prep("""{"until":"2026-12-11T08:30"}""")).getString("until"))
        assertEquals("an offset is read, not refused", "14:00", fieldsOf(prep("""{"until":"2026-12-09T16:00+02:00"}""")).getString("until"))
    }

    @Test fun aBareMorningHourMeansTheAfternoonWhenThatIsNext() {
        assertEquals("15:00", fieldsOf(prep("""{"until":"03:00"}""")).getString("until"))
        assertEquals("a past hour with its pm also past stays tomorrow", "2026-12-10T00:30", fieldsOf(prep("""{"until":"00:30"}""")).getString("until"))
    }

    @Test fun theWaitCountsRealMinutesAcrossADaylightSavingChange() {
        val berlin = ZoneId.of("Europe/Berlin") // clocks go 02:00 -> 03:00 on 2026-03-29
        val at = LocalDateTime.of(2026, 3, 29, 1, 0).atZone(berlin).toInstant().toEpochMilli()
        val f = fieldsOf(DoNotDisturb.prepare(body("""{"until":"04:00"}"""), at, berlin))
        assertEquals("04:00", f.getString("until"))
        assertEquals("two real hours, not three", "120", f.getString("minutes"))
    }

    @Test fun noTimeOrANonsenseOneFailsClearly() {
        for (f in listOf("""{"until":null,"minutes":null}""", """{"until":"soon"}""", """{"minutes":-5}""", """{"until":"2099-01-01T00:00"}""", """{"minutes":1e300}""", "{}")) {
            assertEquals(f, DoNotDisturb.NO_TIME, prep(f).exceptionOrNull()?.message)
        }
        var sent = false
        assertEquals(PluginOutcome.Failed(DoNotDisturb.NO_TIME), DoNotDisturb.run(body("{}"), now) { sent = true; PluginOutcome.Sent("") })
        assertTrue("nothing reaches Tasker", !sent)
    }

    @Test fun tasksExtrasCarryUntilMinutesAndMode() {
        val (b, _) = prep("""{"until":"15:00","minutes":null,"mode":"silence"}""").getOrThrow()
        val e = TaskerOutput.intent("net.dinglisch.android.taskerm", "Do not disturb", b, DoNotDisturb.ACTION).extras!!
        assertEquals(listOf("15:00", "220", "silence"), listOf("until", "minutes", "mode").map { e.getString(it) })
    }

    @Test fun aRunOfTheTemplateSaysUntilWhenInTheBubble() {
        shadowOf(app.packageManager).installPackage(PackageInfo().apply { packageName = "net.dinglisch.android.taskerm" })
        val hook = Plugins.tasker
        try {
            Plugins.tasker = { name, b, action -> TaskerOutput.send(app, name, b, action) }
            fake.reply = JSONObject().put("outcome", "tasker").put("body", body("""{"minutes":"30"}""")).toString()
            val out = Plugins.run(PluginSend("""{"template":"tasker_dnd"}""", "Do not disturb", "t", "t", "", 0))
            assertTrue(out.toString(), out is PluginOutcome.Sent && out.message.startsWith("Do not disturb until "))
            val i = shadowOf(app).broadcastIntents.last()
            assertEquals("dev.murmur.action.DND", i.action)
            assertEquals("net.dinglisch.android.taskerm", i.`package`)
            assertEquals("30", i.getStringExtra("minutes"))
            fake.reply = JSONObject().put("outcome", "tasker").put("body", body("{}")).toString()
            Plugins.run(PluginSend("""{"template":"tasker_note"}""", "Daylio note", "t", "t", "", 0))
            assertEquals("other Tasker plugins keep the shared action", TaskerOutput.ACTION, shadowOf(app).broadcastIntents.last().action)
        } finally { Plugins.tasker = hook }
    }

    @Test fun theEditorShowsTheTemplateWithItsTaskAndUseWhen() {
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(app, DoNotDisturb.TEMPLATE)).setup().get()
        val t = texts(a)
        assertTrue("Do not disturb" in t)
        assertTrue(t.any { "Wait: Minutes %minutes" in it && "Action: dev.murmur.action.DND" in it })
        assertTrue("the shared action isn't offered here", t.none { "PLUGIN_RESULT" in it })
        assertTrue(t.any { it.startsWith("I ask to silence or mute my phone") })
        assertTrue(Plugins.TEMPLATES.any { it.id == DoNotDisturb.TEMPLATE && it.sink == "tasker" })
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val dir = File("build/reports/screens/dnd").apply { mkdirs() }
        File(dir, "01-editor-dnd.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
