package dev.murmur.data

import org.json.JSONObject
import java.time.Duration
import java.time.Instant
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * D185: the "Do not disturb" template's Tasker run. The AI step knows today's date but not the time
 * (D156), so "for 45 minutes" comes back as `minutes` and the end is worked out here from the clock;
 * "until 3pm" comes back as `until`. The broadcast has its own [ACTION], so the Tasker task waiting to
 * turn Do Not Disturb off is never cut short by another plugin's result, and carries `until` (HH:mm
 * today, else yyyy-MM-ddTHH:mm), `minutes` (whole minutes to wait, rounded up) and `mode`.
 */
object DoNotDisturb {
    const val TEMPLATE = "tasker_dnd"
    const val ACTION = "dev.murmur.action.DND"
    val MODES = listOf("priority", "alarms", "silence")
    const val NO_TIME = "Couldn't read when Do not disturb should end"
    private val MAX = Duration.ofDays(7)
    private val HM = DateTimeFormatter.ofPattern("HH:mm")
    private val DAY_HM = DateTimeFormatter.ofPattern("EEE HH:mm", Locale.ROOT)

    val AI = "Turn on Do not disturb: until when or how long, and how strict. 'until 3' is 03:00." to listOf(
        // A hint over 100 characters is refused on save, so the rule for a bare hour is in the prompt.
        PluginField("until", "HH:mm when it should end, or YYYY-MM-DDTHH:mm if not today; null if a length was said"),
        PluginField("minutes", "how long in minutes if a length was said (an hour is 60), else null"),
        PluginField("mode", "priority, alarms or silence; null if not said"),
    )

    /** The envelope [body] ready for Tasker and the bubble's line, or why not; [nowMs] in [zone] is the clock. */
    fun prepare(body: String, nowMs: Long, zone: ZoneId = ZoneId.systemDefault()): Result<Pair<String, String>> {
        val env = JSONObject(body)
        val f = env.optJSONObject("fields") ?: JSONObject()
        val now = Instant.ofEpochMilli(nowMs).atZone(zone)
        val end = end(f, now) ?: return Result.failure(IllegalArgumentException(NO_TIME))
        val left = Duration.between(now, end)
        if (left.isNegative || left.isZero || left > MAX) return Result.failure(IllegalArgumentException(NO_TIME))
        val today = end.toLocalDate() == now.toLocalDate()
        val mode = text(f, "mode")?.lowercase()?.takeIf { it in MODES } ?: MODES.first()
        f.put("until", if (today) end.format(HM) else end.toLocalDateTime().withSecond(0).withNano(0).toString())
            .put("minutes", ((left.seconds + 59) / 60).toString()).put("mode", mode)
        return Result.success(env.put("fields", f).toString() to "Do not disturb until ${end.format(if (today) HM else DAY_HM)}")
    }

    private fun text(f: JSONObject, k: String) = if (f.isNull(k)) null else f.optString(k).trim().takeIf { it.isNotEmpty() }

    private fun end(f: JSONObject, now: ZonedDateTime): ZonedDateTime? {
        text(f, "minutes")?.toDoubleOrNull()?.let { m ->
            // Out of range before the date maths, so a huge number can't overflow it.
            return if (m > 0 && m <= MAX.toMinutes()) now.plusSeconds((m * 60).toLong()) else null
        }
        val u = text(f, "until") ?: return null
        runCatching { return OffsetDateTime.parse(u).atZoneSameInstant(now.zone) }
        runCatching { return LocalDateTime.parse(u).atZone(now.zone) }
        val t = runCatching { LocalTime.parse(u.padStart(5, '0')) }.getOrNull() ?: return null
        val next = next(now, t)
        // "Until 3" said at 11:20 means 15:00, not 03:00 tomorrow: a bare morning hour over 12 h away is the afternoon's.
        if (t.hour in 1..11 && Duration.between(now, next) > Duration.ofHours(12)) {
            val pm = now.toLocalDate().atTime(t.plusHours(12)).atZone(now.zone)
            if (pm.isAfter(now)) return pm
        }
        return next
    }

    /** The next [t] after [now]: today, else tomorrow ("until 7" said at 22:00). */
    private fun next(now: ZonedDateTime, t: LocalTime): ZonedDateTime =
        now.toLocalDate().atTime(t).atZone(now.zone).let { if (it.isAfter(now)) it else now.toLocalDate().plusDays(1).atTime(t).atZone(now.zone) }

    /** Runs [send] with the prepared envelope; its "Sent" line becomes the end time. */
    fun run(body: String, nowMs: Long, send: (String) -> PluginOutcome): PluginOutcome =
        prepare(body, nowMs).fold({ (b, line) -> send(b).let { if (it is PluginOutcome.Sent) PluginOutcome.Sent(line) else it } },
            { PluginOutcome.Failed(it.message ?: NO_TIME) })

    /** The editor's Tasker setup for this template (INSTALL.md has the long form). */
    const val SETUP = """In Tasker: Profiles › + › Event › System › Intent Received
Action: $ACTION
Task settings: Collision Handling › Abort Existing Task
1. Do Not Disturb: Priority, If %mode ~ priority
2. Do Not Disturb: Alarms, If %mode ~ alarms
3. Do Not Disturb: None, If %mode ~ silence
4. Wait: Minutes %minutes
5. Do Not Disturb: Allow All
%until is the end time (15:00). Tasker needs Do Not Disturb access (Android asks the first time)."""
}
