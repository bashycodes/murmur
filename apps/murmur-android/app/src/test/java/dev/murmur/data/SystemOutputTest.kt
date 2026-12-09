package dev.murmur.data

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.provider.AlarmClock
import android.provider.CalendarContract
import android.provider.ContactsContract
import dev.murmur.MurmurApp
import dev.murmur.ui.PluginEditorActivity
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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

/** D169: each phone-app output's intent and its fields, the missing-app failure, and the editor. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h1400dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class SystemOutputTest {
    private val app get() = RuntimeEnvironment.getApplication()
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val zone = ZoneId.of("Asia/Jerusalem")

    @After fun restore() { Plugins.native = before }

    private fun body(fields: String?) = """{"text":"Cleaned words.","raw":"cleaned words","app":"","time":"2026-12-09T08:00:00.000Z"${fields?.let { ""","fields":$it""" } ?: ""}}"""
    private fun intent(id: String, fields: String?) = SystemOutput.intent(SystemOutput.app(id)!!, body(fields), zone)
    private fun local(s: String) = LocalDateTime.parse(s).atZone(zone).toInstant().toEpochMilli()

    @Test fun aCalendarEventGetsItsFieldsAndLocalTimes() {
        val i = intent("calendar", """{"title":"Dentist","start":"2026-12-10T15:00","duration":"PT45M","location":"Main St","description":null}""")
        assertEquals(Intent.ACTION_INSERT, i.action)
        assertEquals(CalendarContract.Events.CONTENT_URI, i.data)
        assertEquals("Dentist", i.getStringExtra(CalendarContract.Events.TITLE))
        assertEquals("Main St", i.getStringExtra(CalendarContract.Events.EVENT_LOCATION))
        assertFalse("a null field is left out", i.hasExtra(CalendarContract.Events.DESCRIPTION))
        assertEquals(local("2026-12-10T15:00"), i.getLongExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, 0))
        assertEquals(local("2026-12-10T15:45"), i.getLongExtra(CalendarContract.EXTRA_EVENT_END_TIME, 0))
        // An offset wins over the phone's zone; an end wins over a duration; a date alone is all day.
        val o = intent("calendar", """{"title":"Call","start":"2026-12-10T15:00Z","end":"2026-12-10T16:30Z","duration":"PT5M"}""")
        assertEquals(java.time.Instant.parse("2026-12-10T15:00:00Z").toEpochMilli(), o.getLongExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, 0))
        assertEquals(java.time.Instant.parse("2026-12-10T16:30:00Z").toEpochMilli(), o.getLongExtra(CalendarContract.EXTRA_EVENT_END_TIME, 0))
        val trip = intent("calendar", """{"title":"Trip","start":"2026-12-24","end":"2026-12-26"}""")
        assertTrue(trip.getBooleanExtra(CalendarContract.EXTRA_EVENT_ALL_DAY, false))
        assertEquals("a date-only end is inclusive", java.time.Instant.parse("2026-12-27T00:00:00Z").toEpochMilli(),
            trip.getLongExtra(CalendarContract.EXTRA_EVENT_END_TIME, 0))
        assertFalse("unreadable: left for the user", intent("calendar", """{"start":"next week"}""").hasExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME))
    }

    @Test fun aTimerAndAnAlarm() {
        val t = intent("timer", """{"label":"Tea","length":"PT5M"}""")
        assertEquals(AlarmClock.ACTION_SET_TIMER, t.action)
        assertEquals(300, t.getIntExtra(AlarmClock.EXTRA_LENGTH, 0))
        assertEquals("Tea", t.getStringExtra(AlarmClock.EXTRA_MESSAGE))
        assertFalse(t.getBooleanExtra(AlarmClock.EXTRA_SKIP_UI, true))
        assertEquals("a number is minutes", 90, intent("timer", """{"length":"1.5"}""").getIntExtra(AlarmClock.EXTRA_LENGTH, 0))
        assertFalse("over 24 h is left out", intent("timer", """{"length":"1e18"}""").hasExtra(AlarmClock.EXTRA_LENGTH))
        assertFalse(intent("calendar", """{"start":"2026-12-10T15:00","duration":"Infinity"}""").hasExtra(CalendarContract.EXTRA_EVENT_END_TIME))
        assertFalse(intent("timer", """{"length":"PT100000000H"}""").hasExtra(AlarmClock.EXTRA_LENGTH))
        val a = intent("alarm", """{"label":"Run","time":"6:45"}""")
        assertEquals(AlarmClock.ACTION_SET_ALARM, a.action)
        assertEquals(6 to 45, a.getIntExtra(AlarmClock.EXTRA_HOUR, -1) to a.getIntExtra(AlarmClock.EXTRA_MINUTES, -1))
        val at = intent("alarm", """{"time":"2026-12-10T07:15"}""")
        assertEquals(7 to 15, at.getIntExtra(AlarmClock.EXTRA_HOUR, -1) to at.getIntExtra(AlarmClock.EXTRA_MINUTES, -1))
    }

    @Test fun aContactAnEmailAndATextMessage() {
        val c = intent("contact", """{"name":"Sam Lee","phone":"+1 555 0100","email":"sam@example.com","note":"Met at the fair"}""")
        assertEquals(ContactsContract.Intents.Insert.ACTION, c.action)
        assertEquals(ContactsContract.RawContacts.CONTENT_TYPE, c.type)
        assertEquals(listOf("Sam Lee", "+1 555 0100", "sam@example.com", "Met at the fair"),
            listOf(ContactsContract.Intents.Insert.NAME, ContactsContract.Intents.Insert.PHONE, ContactsContract.Intents.Insert.EMAIL,
                ContactsContract.Intents.Insert.NOTES).map { c.getStringExtra(it) })
        val e = intent("email", """{"To":"sam@example.com; kim@example.com,","subject":"Hi","body":"See you."}""")
        assertEquals(Intent.ACTION_SENDTO to "mailto:", e.action to e.dataString)
        assertArrayEquals("field names in any case", arrayOf("sam@example.com", "kim@example.com"), e.getStringArrayExtra(Intent.EXTRA_EMAIL))
        assertEquals("Hi" to "See you.", e.getStringExtra(Intent.EXTRA_SUBJECT) to e.getStringExtra(Intent.EXTRA_TEXT))
        val s = intent("sms", """{"to":"+1 555 0100","body":"On my way"}""")
        assertEquals(Intent.ACTION_SENDTO to "smsto:%2B1%20555%200100", s.action to s.dataString)
        assertEquals("On my way", s.getStringExtra("sms_body"))
    }

    @Test fun withoutAnAiStepTheCleanedTextGoesInTheFirstField() {
        assertEquals("Cleaned words.", intent("sms", null).getStringExtra("sms_body"))
        assertEquals("Cleaned words.", intent("calendar", null).getStringExtra(CalendarContract.Events.TITLE))
        assertNull(intent("email", null).getStringArrayExtra(Intent.EXTRA_EMAIL))
    }

    @Test fun openStartsTheActivityInANewTask() {
        assertEquals(PluginOutcome.Sent("Opened a timer"), SystemOutput.open(app, "timer", body("""{"length":"PT1M"}""")))
        val i = shadowOf(app).nextStartedActivity
        assertEquals(AlarmClock.ACTION_SET_TIMER, i.action)
        assertTrue(i.flags and Intent.FLAG_ACTIVITY_NEW_TASK != 0)
        assertEquals("a huge length opens with none, never crashes", PluginOutcome.Sent("Opened a timer"), SystemOutput.open(app, "timer", body("""{"length":"1e18"}""")))
    }

    @Test fun noAppIsAClearFailure() {
        shadowOf(app).checkActivities(true)
        assertEquals(PluginOutcome.Failed("No app on this phone can make a contact"), SystemOutput.open(app, "contact", body(null)))
        assertEquals(PluginOutcome.Failed("This plugin needs a newer version of Murmur"), SystemOutput.open(app, "notes_app", body(null)))
        assertEquals("a broken envelope fails, never crashes", PluginOutcome.Failed("Couldn't make a timer from the AI's fields"), SystemOutput.open(app, "timer", "not json"))
    }

    @Test fun aRunHandsTheAppAndEnvelopeOn() {
        val hook = Plugins.system
        try {
            var got: Pair<String, String>? = null
            Plugins.system = { a, b -> got = a to b; PluginOutcome.Sent("Opened a timer") }
            fake.reply = org.json.JSONObject().put("outcome", "system").put("action", "timer").put("body", body(null)).toString()
            assertEquals(PluginOutcome.Sent("Opened a timer"), Plugins.run(PluginSend("{}", "Tea", "Cleaned words.", "cleaned words", "", 0)))
            assertEquals("timer" to body(null), got)
        } finally { Plugins.system = hook }
    }

    @Test fun everyAppHasATemplateAndTheEditorSavesItsApp() {
        assertEquals(SystemOutput.APPS.map { "system_${it.id}" }, Plugins.TEMPLATES.filter { it.sink == "system" }.map { it.id })
        assertTrue("system" in Plugins.TAKES_TEXT)
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(app, "system_calendar")).setup().get()
        val t = texts(a)
        assertTrue("Open a phone app" in t && "Calendar event" in t && "Text message draft" in t)
        assertTrue(t.any { "AI fields it reads: title, start, end, duration, location, description" in it })
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val dir = File("build/reports/screens/system-outputs").apply { mkdirs() }
        File(dir, "01-editor-calendar.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Save" }.performClick(); idle()
        val e = fake.edits.last()
        assertEquals("system" to "calendar", e.getString("sink") to e.getString("system"))
        assertEquals("system_calendar", e.getString("template"))
    }
}
