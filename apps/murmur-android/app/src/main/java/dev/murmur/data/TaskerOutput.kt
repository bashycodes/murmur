package dev.murmur.data

import android.content.Context
import android.content.Intent
import org.json.JSONObject

/**
 * The Tasker output (D165): a plugin's result as a broadcast to Tasker, which its "Intent Received"
 * event reads as local variables (%text, %raw, %plugin, %app, %time, %fields, and one per AI field).
 * Nothing is logged here (D21).
 */
object TaskerOutput {
    const val ACTION = "dev.murmur.action.PLUGIN_RESULT"

    /** Tasker's current build (Play and direct download), then the old Market one. */
    val PACKAGES = listOf("net.dinglisch.android.taskerm", "net.dinglisch.android.tasker")

    const val NOT_INSTALLED = "Tasker isn't installed"
    const val SENT = "Sent to Tasker"

    private val FIXED = listOf("text", "raw", "plugin", "app", "time", "fields")
    private val VALID = Regex("[a-z][a-z0-9_]+")

    /** The installed Tasker's package, or null. */
    fun installed(c: Context): String? = PACKAGES.firstOrNull { p -> runCatching { c.packageManager.getPackageInfo(p, 0) }.isSuccess }

    /**
     * Field [name], the [position]th (from 1), as a Tasker local variable: lower case, `_` for anything
     * else, `f_` in front when it would not start with a letter or be one character (Tasker's rules).
     * A name with no Latin letter or digit (another alphabet) is `f<position>`: underscores alone collide.
     */
    fun varName(name: String, position: Int): String {
        val n = name.trim().lowercase().replace(Regex("[^a-z0-9_]"), "_")
        return when {
            n.none { it.isLetterOrDigit() } -> "f$position"
            VALID.matches(n) -> n
            else -> "f_$n"
        }
    }

    /**
     * The broadcast for envelope [body] (Rust's `{text, raw, app, time, fields?}`) of plugin [plugin].
     * A field whose variable name is taken (a fixed extra, an earlier field) is only in `fields`.
     */
    fun intent(pkg: String, plugin: String, body: String, action: String = ACTION): Intent {
        val env = JSONObject(body)
        val i = Intent(action).setPackage(pkg).addFlags(Intent.FLAG_INCLUDE_STOPPED_PACKAGES)
        for (k in listOf("text", "raw", "app", "time")) i.putExtra(k, env.optString(k))
        i.putExtra("plugin", plugin)
        val fields = env.optJSONObject("fields") ?: return i
        i.putExtra("fields", fields.toString())
        val taken = FIXED.toMutableSet()
        for ((at, k) in fields.keys().asSequence().withIndex()) {
            val v = varName(k, at + 1)
            if (taken.add(v)) i.putExtra(v, if (fields.isNull(k)) "" else fields.optString(k))
        }
        return i
    }

    /** [action] = D165's shared one, or a template's own (D185). */
    fun send(c: Context, plugin: String, body: String, action: String = ACTION): PluginOutcome {
        val pkg = installed(c) ?: return PluginOutcome.Failed(NOT_INSTALLED)
        c.sendBroadcast(intent(pkg, plugin, body, action))
        return PluginOutcome.Sent(SENT)
    }

    /** The editor's setup text for this output. */
    const val SETUP = """In Tasker: Profiles › + › Event › System › Intent Received
Action: $ACTION
Then a task that uses these variables:
%text (cleaned text), %raw, %plugin, %app, %time
%fields (the AI's fields as JSON), and one per field, like %title
(a field named in another alphabet is %f1, %f2… by its place)"""

    /** The "Daylio note" template's extra steps. */
    const val DAYLIO_SETUP = """Daylio note task:
1. Set Clipboard: %note
2. Launch App: Daylio
Then paste the note into a new entry. (To press the buttons too, add the AutoInput plugin.)"""
}
