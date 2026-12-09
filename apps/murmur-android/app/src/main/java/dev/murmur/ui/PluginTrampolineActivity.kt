package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Bundle
import android.os.SystemClock
import dev.murmur.MurmurApp
import dev.murmur.assistant.Assistant
import dev.murmur.data.CleanupEngines
import dev.murmur.data.DevSettings
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.data.SetupChecklist
import dev.murmur.health.AccessibilityHealth
import dev.murmur.service.MurmurService
import java.lang.ref.WeakReference

/**
 * A plugin's launcher shortcut lands here (docs/proposals/android-plugins.md, Triggers): a
 * transparent, non-exported activity that starts the plugin and finishes. It stays on screen until
 * the service reports its microphone promotion (at most [MIC_WAIT_MS]), so even a cold start adds
 * the microphone type while the app is visible (Android 14+ refuses that from the background). A
 * shortcut to a plugin that was deleted, switched off or runs only on the PC, or while a permission
 * is missing, says so in a small dialog instead of doing nothing. D166: its alias "Murmur: dictate"
 * (intent `dev.murmur.action.DICTATE`, the icon's Dictate shortcut since D175) starts or stops a tap dictation the same way.
 * D172: the digital assistant's session starts it with [Plugins.AUTO]: Auto, or a dictation when Auto can't pick.
 * D175: the alias with [EXTRA_ID] `auto` (the icon's "Auto" shortcut, automation apps) does the same.
 * D176/D179: on the lock screen the assistant's run (its `assistant` extra, read on our own component only) shows
 * over the keyguard and stays while the run or its card is on, so the bubble and card draw over the lock screen.
 * D186: our launcher shortcuts (plugin, Dictate, Auto) on the lock screen start at once and finish, with no unlock
 * and no cover; the exported alias starts nothing while locked.
 * D179: a second start while it is up (the side key again) runs again: a recording stops, a new run starts.
 */
class PluginTrampolineActivity : Activity() {
    /** D176: shown over the keyguard for the assistant (no unlock asked); never for a shortcut (D186). */
    private var overKeyguard = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        start()
    }

    /** D179: the assistant and a launcher shortcut land on the one still up (delivered to top); never swallow the press. */
    override fun onNewIntent(i: Intent) {
        super.onNewIntent(i)
        if (unlocking || dialog?.isShowing == true) return // the open question or bouncer answers first
        setIntent(i)
        start()
    }

    private fun start() {
        // D186: only the assistant's run shows over the keyguard; our launcher shortcuts (plugin, Dictate, Auto) start at
        // once behind it and finish, as plugin shortcuts did up to 1.15.7 (a dismiss request was cancelled by the keyguard).
        val own = intent.component?.className == PluginTrampolineActivity::class.java.name
        val locked = getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == true
        // D186: the exported alias (any app) starts no speaking run while locked, as Automation.mayRun refuses one.
        if (!own && locked) return finish()
        val assistant = own && intent.getBooleanExtra(MurmurService.EXTRA_ASSISTANT, false)
        if (assistant && !overKeyguard && locked) {
            overKeyguard = true
            setShowWhenLocked(true); setTurnScreenOn(true)
            Assistant.overKeyguard = WeakReference(this)
            registerReceiver(screenOff, IntentFilter(Intent.ACTION_SCREEN_OFF))
        }
        go()
    }

    private fun go() {
        // D166: only our own (non-exported) component runs a plugin; anything else, the exported alias included, dictates.
        // D175: the alias may ask for Auto (and nothing else), so RegiStar and automation apps can start it.
        val own = intent.component?.className == PluginTrampolineActivity::class.java.name
        // D186: our component with no id is the icon's Dictate shortcut.
        val asked = if (own) intent.getStringExtra(EXTRA_ID) else Plugins.AUTO.takeIf { intent.getStringExtra(EXTRA_ID) == it }
        // D172: the assistant asks for Auto; when Auto can't pick, it dictates as the alias does.
        val id = if (asked != Plugins.AUTO) asked else autoOrDictate(
            Plugins.rows(MurmurApp.of(this).settings.voiceActions).getOrNull(), ai(MurmurApp.of(this)),
        )
        if (id != null && id != Plugins.AUTO) {
            val r = Plugins.rows(MurmurApp.of(this).settings.voiceActions).getOrNull()?.firstOrNull { it.id == id }
            problem(r)?.let { return show(it, OPEN, Intent(this, PluginsActivity::class.java)) }
        }
        setupProblem(setup(this), if (id == null) "dictate" else "run plugins")?.let { return show(it, OPEN_PERMISSIONS, PermissionsActivity.intent(this)) }
        val ready = MurmurService.running && MurmurService.micPromotion == true
        if (!ready) MurmurService.micPromotion = null
        // D179: a second start replaces the first one's polling, and its run has yet to show.
        val g = ++polls
        ran = false
        for (i in starts(this, id, MurmurService.running, overKeyguard)) {
            runCatching { if (i.action == MurmurService.ACTION_SHOW) startForegroundService(i) else startService(i) }
        }
        if (ready) done(g) else waitForMic(g, SystemClock.uptimeMillis() + MIC_WAIT_MS)
    }

    /** D179: the newest start's polling; an older loop stops at its next tick. */
    private var polls = 0

    /** Stays visible until the service promoted (or was refused: it says so itself), or the time is up. */
    private fun waitForMic(g: Int, deadline: Long) {
        if (g != polls) return
        if (MurmurService.micPromotion != null || SystemClock.uptimeMillis() >= deadline) done(g)
        else window.decorView.postDelayed({ waitForMic(g, deadline) }, 50)
    }

    private fun done(g: Int) = if (overKeyguard) hold(g, SystemClock.uptimeMillis() + HOLD_GRACE_MS) else finish()

    /**
     * D176: over the keyguard, stays while the run or its card is on (overlays draw only while the lock screen is covered).
     * D179: a card stays until it is dismissed or the screen goes off (no time cap). [until]: the grace for the run to show.
     */
    private fun hold(g: Int, until: Long) {
        if (g != polls) return
        val locked = getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == true
        if (MurmurService.onScreen != MurmurService.OnScreen.NONE) ran = true
        val over = MurmurService.onScreen == MurmurService.OnScreen.NONE && (ran || SystemClock.uptimeMillis() >= until)
        if (!locked || (!unlocking && over)) finish()
        else window.decorView.postDelayed({ hold(g, until) }, HOLD_POLL_MS)
    }

    /** D176: the run showed (after it, nothing on means done). */
    private var ran = false

    /** D176: the screen went off: leave the lock screen to the keyguard (the next wake shows no card). */
    private val screenOff = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) { if (!unlocking) finish() }
    }

    override fun onStop() {
        super.onStop()
        if (overKeyguard && !unlocking) finish()
    }

    /** D176: over the keyguard, [run] (which opens an app screen) waits for the unlock; nothing runs if it is cancelled. */
    fun unlockThen(run: () -> Unit) = runOnUiThread {
        val km = getSystemService(KeyguardManager::class.java)
        if (!overKeyguard || km?.isKeyguardLocked != true) return@runOnUiThread run()
        unlocking = true
        km.requestDismissKeyguard(this, object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() { runCatching(run); finish() }
            override fun onDismissCancelled() = finish()
            override fun onDismissError() = finish()
        })
    }

    /** D176: an unlock asked by [unlockThen] is pending (the dialog's dismissal must not end it). */
    private var unlocking = false

    override fun onDestroy() {
        if (overKeyguard) {
            runCatching { unregisterReceiver(screenOff) }
            // Gone (screen off, Back, time up, unlock): the bubble stops showing over the lock screen; still locked, a
            // recording ends as ✓ ends it (D179) and the card it held up must not wait for the next wake.
            if (Assistant.overKeyguard?.get() === this && MurmurService.running) {
                runCatching { startService(Intent(this, MurmurService::class.java).setAction(MurmurService.ACTION_LOCK_LEFT)) }
            }
        }
        if (Assistant.overKeyguard?.get() === this) Assistant.overKeyguard = null
        super.onDestroy()
    }

    /** The open problem dialog, if any (a second start waits for it). */
    private var dialog: AlertDialog? = null

    private fun show(why: Pair<String, String>, open: String, target: Intent) {
        dialog = AlertDialog.Builder(this)
            .setTitle(why.first).setMessage(why.second)
            .setNegativeButton("Close", null)
            .setPositiveButton(open) { _, _ -> unlockThen { startActivity(target) } }
            .setOnDismissListener { if (!unlocking) finish() }
            .show()
    }

    companion object {
        const val EXTRA_ID = "plugin_id"
        const val OPEN = "Open Plugins"
        const val OPEN_PERMISSIONS = "Open Permissions"
        const val SETUP_TITLE = "Finish setup first"
        const val MIC_WAIT_MS = 1_000L
        /** D176: how long the trampoline over the keyguard waits for the run to show before it gives up. */
        const val HOLD_GRACE_MS = 3_000L
        private const val HOLD_POLL_MS = 250L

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

        /** D172: Auto when it can pick (an AI and [Plugins.AUTO_MIN] plugins offered), else a dictation (null). */
        fun autoOrDictate(rows: List<PluginRow>?, ai: Boolean): String? =
            Plugins.AUTO.takeIf { ai && rows.orEmpty().count { it.offered && !it.onSelection } >= Plugins.AUTO_MIN }

        /** An AI engine is set for plugins' AI step (Command Mode's engine, D126): its own, or AI cleanup's. */
        private fun ai(app: MurmurApp): Boolean {
            val d = app.dev.load()
            // D178: Commands' chosen engine is the truth (set up or not: its failure names it).
            d.functions[dev.murmur.data.Functions.Fn.COMMANDS]?.let { return it != dev.murmur.data.Functions.Engine.OFF }
            return d.commandRoute != DevSettings.CommandRoute.CLEANUP || CleanupEngines.plannedFor(app.settings.load(), d.effective()).isNotEmpty()
        }

        /** The permissions a plugin run needs that are missing (title, message), or null. */
        fun setupProblem(s: SetupChecklist.State, what: String = "run plugins"): Pair<String, String>? {
            val missing = listOfNotNull(
                "the microphone".takeIf { !s.mic },
                "display over other apps".takeIf { !s.overlay },
                "the accessibility service".takeIf { s.a11y == AccessibilityHealth.Status.DISABLED },
            )
            return if (missing.isEmpty()) null else SETUP_TITLE to "To $what, Murmur needs ${(missing.dropLast(1).joinToString(", ").ifEmpty { null }?.let { "$it and " } ?: "") + missing.last()}."
        }

        /**
         * What to send the service: the run (plugin [id], or a dictation when null; [assistant] marks D176's lock-screen run) alone when it is up;
         * otherwise first the normal start (bubble shown, "stopped by you" cleared), then the run, in that order.
         */
        fun starts(c: Context, id: String?, running: Boolean, assistant: Boolean = false): List<Intent> {
            val run = (if (id == null) Intent(c, MurmurService::class.java).setAction(MurmurService.ACTION_DICTATE)
            else Intent(c, MurmurService::class.java).setAction(MurmurService.ACTION_RUN_PLUGIN).putExtra(MurmurService.EXTRA_PLUGIN_ID, id))
                .also { if (assistant) it.putExtra(MurmurService.EXTRA_ASSISTANT, true) }
            return if (running) listOf(run) else listOf(Intent(c, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW), run)
        }
    }
}
