package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import dev.murmur.MurmurApp
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.data.SetupChecklist
import dev.murmur.health.AccessibilityHealth
import dev.murmur.service.MurmurService

/**
 * A plugin's launcher shortcut lands here (docs/proposals/android-plugins.md, Triggers): a
 * transparent, non-exported activity that starts the plugin and finishes. It stays on screen until
 * the service reports its microphone promotion (at most [MIC_WAIT_MS]), so even a cold start adds
 * the microphone type while the app is visible (Android 14+ refuses that from the background). A
 * shortcut to a plugin that was deleted, switched off or runs only on the PC, or while a permission
 * is missing, says so in a small dialog instead of doing nothing.
 */
class PluginTrampolineActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val id = intent.getStringExtra(EXTRA_ID).orEmpty()
        val r = Plugins.rows(MurmurApp.of(this).settings.voiceActions).getOrNull()?.firstOrNull { it.id == id }
        problem(r)?.let { return show(it, OPEN, Intent(this, PluginsActivity::class.java)) }
        setupProblem(setup(this))?.let { return show(it, OPEN_PERMISSIONS, PermissionsActivity.intent(this)) }
        val ready = MurmurService.running && MurmurService.micPromotion == true
        if (!ready) MurmurService.micPromotion = null
        for (i in starts(this, id, MurmurService.running)) {
            runCatching { if (i.action == MurmurService.ACTION_SHOW) startForegroundService(i) else startService(i) }
        }
        if (ready) finish() else waitForMic(SystemClock.uptimeMillis() + MIC_WAIT_MS)
    }

    /** Stays visible until the service promoted (or was refused: it says so itself), or the time is up. */
    private fun waitForMic(deadline: Long) {
        if (MurmurService.micPromotion != null || SystemClock.uptimeMillis() >= deadline) finish()
        else window.decorView.postDelayed({ waitForMic(deadline) }, 50)
    }

    private fun show(why: Pair<String, String>, open: String, target: Intent) {
        AlertDialog.Builder(this)
            .setTitle(why.first).setMessage(why.second)
            .setNegativeButton("Close", null)
            .setPositiveButton(open) { _, _ -> startActivity(target) }
            .setOnDismissListener { finish() }
            .show()
    }

    companion object {
        const val EXTRA_ID = "plugin_id"
        const val OPEN = "Open Plugins"
        const val OPEN_PERMISSIONS = "Open Permissions"
        const val SETUP_TITLE = "Finish setup first"
        const val MIC_WAIT_MS = 1_000L

        /** What the phone allows now; tests swap it. */
        internal var setup: (Context) -> SetupChecklist.State = PermissionsActivity::setupState
        const val GONE_TITLE = "Plugin not found"
        const val GONE_BODY = "It was deleted. To remove this shortcut, hold it and drag it away."

        /** The shortcut's intent (shortcuts need an action). */
        fun intent(c: Context, id: String): Intent =
            Intent(c, PluginTrampolineActivity::class.java).setAction(Intent.ACTION_VIEW).putExtra(EXTRA_ID, id)

        /** Why plugin [r] can't run from a shortcut (title, message), or null when it can. */
        fun problem(r: PluginRow?): Pair<String, String>? = when {
            r == null -> GONE_TITLE to GONE_BODY
            !r.runnable -> "${r.name} can't run here" to "It runs only on your PC."
            !r.enabled -> "${r.name} is off" to "Turn it on in Plugins to use this shortcut."
            else -> null
        }

        /** The permissions a plugin run needs that are missing (title, message), or null. */
        fun setupProblem(s: SetupChecklist.State): Pair<String, String>? {
            val missing = listOfNotNull(
                "the microphone".takeIf { !s.mic },
                "display over other apps".takeIf { !s.overlay },
                "the accessibility service".takeIf { s.a11y == AccessibilityHealth.Status.DISABLED },
            )
            return if (missing.isEmpty()) null else SETUP_TITLE to "To run plugins, Murmur needs ${(missing.dropLast(1).joinToString(", ").ifEmpty { null }?.let { "$it and " } ?: "") + missing.last()}."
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
