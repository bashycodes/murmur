package dev.murmur.data

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.AlarmClock
import android.provider.CalendarContract
import android.provider.ContactsContract
import dev.murmur.assistant.Assistant
import org.json.JSONObject
import java.time.Duration
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.ZonedDateTime

/**
 * The phone-app outputs (D169): a plugin's AI fields open the phone's own calendar, clock, contacts,
 * email or messages app pre-filled; the user confirms there, so Murmur needs no calendar or contacts
 * permission. Dates and times are ISO-8601 (local time when there is no offset); a value that can't
 * be read is left out for the user to fill in. Nothing is logged here (D21).
 */
object SystemOutput {
    /**
     * One app: what the editor calls it, the fields it reads (the first is where the cleaned text goes
     * when the plugin has no AI step), and the AI step its template starts with.
     */
    data class App(val id: String, val title: String, val noun: String, val fields: List<PluginField>, val prompt: String) {
        /** What happens: the clock sets a timer or alarm at once (it opens to show it); the rest wait for the user. */
        val does: String get() = if (id == "timer" || id == "alarm") "Sets $noun right away; the clock app opens to show it."
            else "Opens $noun in your phone's app for you to confirm."
    }

    private const val WHEN = "ISO-8601, like 2026-12-10T15:00, or null"
    private const val HOW_LONG = "ISO-8601 duration, like PT10M, or minutes"

    val APPS = listOf(
        App("calendar", "Calendar event", "a calendar event", listOf(PluginField("title"), PluginField("start", WHEN), PluginField("end", WHEN),
            PluginField("duration", "$HOW_LONG, or null"), PluginField("location"), PluginField("description")), "An event for my calendar."),
        App("timer", "Timer", "a timer", listOf(PluginField("label"), PluginField("length", HOW_LONG)), "A timer to set."),
        App("alarm", "Alarm", "an alarm", listOf(PluginField("label"), PluginField("time", "HH:MM, 24-hour")), "An alarm to set."),
        App("contact", "Contact", "a contact", listOf(PluginField("name"), PluginField("phone"), PluginField("email"), PluginField("note")), "A new contact."),
        App("email", "Email draft", "an email draft", listOf(PluginField("body"), PluginField("to", "an email address or null"), PluginField("subject")),
            "An email to write: the body in my words, tidied."),
        App("sms", "Text message draft", "a text message draft", listOf(PluginField("body"), PluginField("to", "a phone number or null")),
            "A text message to send: the body in my words, tidied."),
    )

    fun app(id: String): App? = APPS.firstOrNull { it.id == id }

    /** Opens [action]'s app from envelope [body] (Rust's `{text, raw, app, time, fields?}`). */
    fun open(c: Context, action: String, body: String): PluginOutcome {
        val a = app(action) ?: return PluginOutcome.Failed("This plugin needs a newer version of Murmur")
        // The overlay permission lets the service start it from the background; while locked it waits
        // behind the lock screen until the user unlocks (D176: the assistant's run asks for the unlock).
        return try {
            Assistant.open(c, intent(a, body, ZoneId.systemDefault()))
            PluginOutcome.Sent("Opened ${a.noun}")
        } catch (_: ActivityNotFoundException) {
            PluginOutcome.Failed("No app on this phone can make ${a.noun}")
        } catch (_: SecurityException) {
            PluginOutcome.Failed("The phone's app refused to open ${a.noun}")
        } catch (_: Exception) {
            PluginOutcome.Failed("Couldn't make ${a.noun} from the AI's fields")
        }
    }

    /** The pre-filled intent for [a]; dates read in [zone] when they have no offset. */
    fun intent(a: App, body: String, zone: ZoneId): Intent {
        val env = JSONObject(body)
        val fields = env.optJSONObject("fields") ?: JSONObject().put(a.fields.first().name, env.optString("text"))
        fun f(name: String): String? = fields.keys().asSequence().firstOrNull { it.trim().equals(name, ignoreCase = true) }
            ?.let { k -> if (fields.isNull(k)) null else fields.optString(k).trim().takeIf { it.isNotEmpty() && it != "null" } }
        fun Intent.put(key: String, v: String?) = apply { if (v != null) putExtra(key, v) }
        return when (a.id) {
            "calendar" -> Intent(Intent.ACTION_INSERT, CalendarContract.Events.CONTENT_URI).apply {
                put(CalendarContract.Events.TITLE, f("title"))
                put(CalendarContract.Events.EVENT_LOCATION, f("location"))
                put(CalendarContract.Events.DESCRIPTION, f("description"))
                val start = f("start")?.let { moment(it, zone) }
                if (start != null) {
                    putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, start.first)
                    if (start.second) putExtra(CalendarContract.EXTRA_EVENT_ALL_DAY, true)
                    // A date-only end is the last day, inclusive.
                    val end = f("end")?.let { moment(it, zone) }?.let { (ms, day) -> if (day) ms + 86_400_000 else ms } ?: f("duration")?.let(::duration)?.let { start.first + it.toMillis() }
                    if (end != null && end > start.first) putExtra(CalendarContract.EXTRA_EVENT_END_TIME, end)
                }
            }
            "timer" -> Intent(AlarmClock.ACTION_SET_TIMER).apply {
                put(AlarmClock.EXTRA_MESSAGE, f("label"))
                f("length")?.let(::duration)?.seconds?.takeIf { it >= 1 }?.let { putExtra(AlarmClock.EXTRA_LENGTH, it.toInt()) }
                putExtra(AlarmClock.EXTRA_SKIP_UI, false)
            }
            "alarm" -> Intent(AlarmClock.ACTION_SET_ALARM).apply {
                put(AlarmClock.EXTRA_MESSAGE, f("label"))
                f("time")?.let { clock(it, zone) }?.let { putExtra(AlarmClock.EXTRA_HOUR, it.hour); putExtra(AlarmClock.EXTRA_MINUTES, it.minute) }
                putExtra(AlarmClock.EXTRA_SKIP_UI, false)
            }
            "contact" -> Intent(ContactsContract.Intents.Insert.ACTION).setType(ContactsContract.RawContacts.CONTENT_TYPE).apply {
                put(ContactsContract.Intents.Insert.NAME, f("name"))
                put(ContactsContract.Intents.Insert.PHONE, f("phone"))
                put(ContactsContract.Intents.Insert.EMAIL, f("email"))
                put(ContactsContract.Intents.Insert.NOTES, f("note"))
            }
            "email" -> Intent(Intent.ACTION_SENDTO, Uri.parse("mailto:")).apply {
                f("to")?.split(',', ';')?.map { it.trim() }?.filter { it.isNotEmpty() }?.takeIf { it.isNotEmpty() }
                    ?.let { putExtra(Intent.EXTRA_EMAIL, it.toTypedArray()) }
                put(Intent.EXTRA_SUBJECT, f("subject"))
                put(Intent.EXTRA_TEXT, f("body"))
            }
            else -> Intent(Intent.ACTION_SENDTO, Uri.parse("smsto:" + Uri.encode(f("to").orEmpty()))).put("sms_body", f("body"))
        }
    }

    /** An ISO-8601 moment as epoch ms and whether it is a whole day (a date with no time); null = unreadable. */
    internal fun moment(s: String, zone: ZoneId): Pair<Long, Boolean>? {
        val t = s.trim().replaceFirst(' ', 'T')
        runCatching { return OffsetDateTime.parse(t).toInstant().toEpochMilli() to false }
        runCatching { return ZonedDateTime.parse(t).toInstant().toEpochMilli() to false }
        runCatching { return LocalDateTime.parse(t).atZone(zone).toInstant().toEpochMilli() to false }
        // The calendar app reads an all-day event's start as UTC midnight.
        return runCatching { LocalDate.parse(t).atStartOfDay(java.time.ZoneOffset.UTC).toInstant().toEpochMilli() to true }.getOrNull()
    }

    private val MAX_LENGTH: Duration = Duration.ofHours(24)

    /** An ISO-8601 duration ("PT10M") or a number of minutes, up to 24 h; null = unreadable or out of range. */
    internal fun duration(s: String): Duration? = s.trim().let { t ->
        val d = runCatching { Duration.parse(t) }.getOrNull()
            ?: t.toDoubleOrNull()?.takeIf { it > 0 && it <= MAX_LENGTH.toMinutes() }?.let { Duration.ofSeconds((it * 60).toLong()) }
        d?.takeIf { !it.isNegative && !it.isZero && it <= MAX_LENGTH }
    }

    private val H_MM = java.time.format.DateTimeFormatter.ofPattern("H:mm")

    /** A time of day ("07:30", "7:30", or the local time of a whole moment); null = unreadable. */
    internal fun clock(s: String, zone: ZoneId): LocalTime? = runCatching { LocalTime.parse(s.trim()) }.getOrNull()
        ?: runCatching { LocalTime.parse(s.trim(), H_MM) }.getOrNull()
        ?: moment(s, zone)?.takeIf { !it.second }?.let { java.time.Instant.ofEpochMilli(it.first).atZone(zone).toLocalTime() }
}
