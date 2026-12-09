package dev.murmur.data

import org.json.JSONObject
import java.time.Duration
import java.time.Instant
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * D185: the "Do not disturb" template's Tasker run. The AI step knows today's date but not the time
 * (D156), so "for 45 minutes" comes back as `minutes` and the end is worked out here from the clock;
 * "until 3pm" comes back as `until`. The envelope then carries `until` (HH:mm today, else
 * yyyy-MM-ddTHH:mm), `seconds` (how long Tasker waits) and `mode` (priority, alarms or silence).
 */
object DoNotDisturb {
    const val TEMPLATE = "tasker_dnd"
    val MODES = listOf("priority", "alarms", "silence")
    const val NO_TIME = "Couldn't read when Do not disturb should end"
    private val MAX = Duration.ofDays(7)
    private val HM = DateTimeFormatter.ofPattern("HH:mm")
    private val DAY_HM = DateTimeFormatter.ofPattern("EEE HH:mm", Locale.ROOT)

    val AI = "Turn on Do not disturb: until when, or for how long, and how strict." to listOf(
        PluginField("until", "HH:mm (24-hour) when it should end, or YYYY-MM-DDTHH:mm if not today; null if a length was said"),
        PluginField("minutes", "how long in minutes if a length was said (an hour is 60), else null"),
        PluginField("mode", "priority, alarms or silence; null if not said"),
    )

    /** The envelope [body] ready for Tasker and the bubble's line, or why not; [nowMs] in [zone] is the clock. */
    fun prepare(body: String, nowMs: Long, zone: ZoneId = ZoneId.systemDefault()): Result<Pair<String, String>> {
        val env = JSONObject(body)
        val f = env.optJSONObject("fields") ?: JSONObject()
        val now = LocalDateTime.ofInstant(Instant.ofEpochMilli(nowMs), zone)
        val end = end(f, now) ?: return Result.failure(IllegalArgumentException(NO_TIME))
        val left = Duration.between(now, end)
        if (left.isNegative || left.isZero || left > MAX) return Result.failure(IllegalArgumentException(NO_TIME))
        val today = end.toLocalDate() == now.toLocalDate()
        val mode = text(f, "mode")?.lowercase()?.takeIf { it in MODES } ?: MODES.first()
        f.put("until", if (today) end.format(HM) else end.withSecond(0).withNano(0).toString())
            .put("seconds", left.seconds.toString()).put("mode", mode)
        return Result.success(env.put("fields", f).toString() to "Do not disturb until ${end.format(if (today) HM else DAY_HM)}")
    }

    private fun text(f: JSONObject, k: String) = if (f.isNull(k)) null else f.optString(k).trim().takeIf { it.isNotEmpty() }

    private fun end(f: JSONObject, now: LocalDateTime): LocalDateTime? {
        text(f, "minutes")?.toDoubleOrNull()?.let { return now.plusSeconds((it * 60).toLong()) }
        val u = text(f, "until") ?: return null
        runCatching { return LocalDateTime.parse(u) }
        val t = runCatching { LocalTime.parse(u.padStart(5, '0')) }.getOrNull() ?: return null
        // "Until 7" said at 22:00 means tomorrow morning.
        return now.toLocalDate().atTime(t).let { if (it.isAfter(now)) it else it.plusDays(1) }
    }

    /** Runs [send] with the prepared envelope; its "Sent" line becomes the end time. */
    fun run(body: String, nowMs: Long, send: (String) -> PluginOutcome): PluginOutcome =
        prepare(body, nowMs).fold({ (b, line) -> send(b).let { if (it is PluginOutcome.Sent) PluginOutcome.Sent(line) else it } },
            { PluginOutcome.Failed(it.message ?: NO_TIME) })

    /** The editor's Tasker task for this template (INSTALL.md has the long form). */
    const val SETUP = """Do not disturb task:
Task settings: Collision Handling › Abort Existing Task
1. Stop, If %seconds isn't set
2. Do Not Disturb: Priority, If %mode ~ priority
3. Do Not Disturb: Alarms, If %mode ~ alarms
4. Do Not Disturb: None, If %mode ~ silence
5. Wait: Seconds %seconds
6. Do Not Disturb: Allow All
Tasker needs Do Not Disturb access (Android asks the first time)."""
}
