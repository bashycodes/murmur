package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Bundle
import dev.murmur.MurmurApp
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.service.MurmurService

/**
 * A plugin's launcher shortcut lands here (docs/proposals/android-plugins.md, Triggers): a
 * transparent, non-exported activity that starts the plugin and finishes. It is visible while it
 * starts the service, so even a cold start may promote the service with the microphone type
 * (Android 14+ refuses that from the background). A shortcut to a plugin that was deleted, switched
 * off or runs only on the PC says so in a small dialog instead of doing nothing.
 */
class PluginTrampolineActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val id = intent.getStringExtra(EXTRA_ID).orEmpty()
        val r = Plugins.rows(MurmurApp.of(this).settings.voiceActions).getOrNull()?.firstOrNull { it.id == id }
        val why = problem(r)
        if (why == null) {
            for (i in starts(this, id, MurmurService.running)) {
                runCatching { if (i.action == MurmurService.ACTION_SHOW) startForegroundService(i) else startService(i) }
            }
            finish()
            return
        }
        AlertDialog.Builder(this)
            .setTitle(why.first).setMessage(why.second)
            .setNegativeButton("Close", null)
            .setPositiveButton(OPEN) { _, _ -> startActivity(Intent(this, PluginsActivity::class.java)) }
            .setOnDismissListener { finish() }
            .show()
    }

    companion object {
        const val EXTRA_ID = "plugin_id"
        const val OPEN = "Open Plugins"
        const val GONE_TITLE = "Plugin not found"
        const val GONE_BODY = "It was deleted. To remove this shortcut, hold it and drag it away."

        /** The shortcut's intent (shortcuts need an action). */
        fun intent(c: Context, id: String): Intent =
            Intent(c, PluginTrampolineActivity::class.java).setAction(Intent.ACTION_VIEW).putExtra(EXTRA_ID, id)

        /** Why plugin [r] can't run from a shortcut (title, message), or null when it can. */
        fun problem(r: PluginRow?): Pair<String, String>? = when {
            r == null -> GONE_TITLE to GONE_BODY
            !r.runnable -> "${r.name} can't run here" to "${r.problem.ifEmpty { "Only on your PC" }}: it runs on your PC."
            !r.enabled -> "${r.name} is off" to "Turn it on in Plugins to use this shortcut."
            else -> null
        }

        /**
         * What to send the service: the run alone when it is up; otherwise first the normal start
         * (bubble shown, "stopped by you" cleared), then the run, delivered in that order.
         */
        fun starts(c: Context, id: String, running: Boolean): List<Intent> {
            val run = Intent(c, MurmurService::class.java).setAction(MurmurService.ACTION_RUN_PLUGIN).putExtra(MurmurService.EXTRA_PLUGIN_ID, id)
            return if (running) listOf(run) else listOf(Intent(c, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW), run)
        }
    }
}
