package dev.murmur.automation

import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.util.Log
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.Plugins
import dev.murmur.service.MurmurService
import dev.murmur.ui.PluginsActivity

/**
 * The automation intent (D157): an explicit broadcast `dev.murmur.action.RUN_PLUGIN` from Tasker or any
 * app. Exported with no permission on purpose: a `signature` permission locks Tasker out and a `normal`
 * one is granted to every app, so the guard is ours — the "Allow automation apps" switch and the key
 * ([Automation.decide]). Logs the verdict only: never the key, the text or the plugin.
 */
class PluginIntentReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (intent.action != Automation.ACTION) return
        val store = AutomationStore(ctx)
        val call = Automation.call { intent.getStringExtra(it) }
        val now = SystemClock.elapsedRealtime()
        val v = Automation.decide(
            enabled = store.enabled, storedKey = store::key, call = call,
            rows = { Plugins.rows(MurmurApp.of(ctx).settings.voiceActions).getOrNull().orEmpty() },
            now = now, lastRunAt = lastRunAt,
            serviceRunning = MurmurService.running, micReady = MurmurService.micPromotion == true,
            locked = ctx.getSystemService(KeyguardManager::class.java)?.isKeyguardLocked ?: true,
        )
        Log.i(TAG, "verdict=${v::class.simpleName}")
        when (v) {
            Verdict.Off, Verdict.Debounced -> Unit
            Verdict.WrongKey -> if (lastWrongKeyNotice == 0L || now - lastWrongKeyNotice >= Automation.WRONG_KEY_NOTICE_MS) {
                lastWrongKeyNotice = now
                notify(ctx, NOTIF_WRONG_KEY, ctx.getString(R.string.automation_wrong_key),
                    PendingIntent.getActivity(ctx, 0, Intent(ctx, PluginsActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
            }
            is Verdict.Failed -> Toast.makeText(ctx, v.message, Toast.LENGTH_LONG).show()
            is Verdict.Run -> {
                lastRunAt = now
                val ok = runCatching { ctx.startService(runIntent(ctx, v.plugin.id, v.text, v.app)) }.isSuccess
                if (!ok) tapToRun(ctx, v.plugin.name, runIntent(ctx, v.plugin.id, v.text, v.app))
            }
            is Verdict.TapToRun -> { lastRunAt = now; tapToRun(ctx, v.plugin.name, runIntent(ctx, v.plugin.id, v.text, v.app)) }
        }
    }

    private fun runIntent(ctx: Context, id: String, text: String?, app: String) =
        Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_RUN_PLUGIN)
            .putExtra(MurmurService.EXTRA_PLUGIN_ID, id).putExtra(MurmurService.EXTRA_TEXT, text).putExtra(MurmurService.EXTRA_APP, app)
            .putExtra(MurmurService.EXTRA_AUTOMATION, true)

    /**
     * The tap opens [AutomationRunActivity], which asks for the unlock first; an activity in front may then
     * start the foreground service and the mic, which a broadcast can't.
     */
    private fun tapToRun(ctx: Context, name: String, run: Intent) = notify(
        ctx, NOTIF_TAP_TO_RUN, ctx.getString(R.string.automation_tap_to_run, name),
        PendingIntent.getActivity(
            ctx, NOTIF_TAP_TO_RUN, Intent(run).setClass(ctx, AutomationRunActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        ),
    )

    private fun notify(ctx: Context, id: Int, title: String, tap: PendingIntent) {
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        nm.createNotificationChannel(
            NotificationChannel(MurmurService.CHANNEL_STATUS, ctx.getString(R.string.notif_channel_status), NotificationManager.IMPORTANCE_DEFAULT),
        )
        val n = Notification.Builder(ctx, MurmurService.CHANNEL_STATUS)
            .setContentTitle(title)
            // The lock screen sees only "Murmur", not the plugin's name.
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setSmallIcon(R.drawable.ic_stat_murmur)
            .setAutoCancel(true)
            .setContentIntent(tap)
            .build()
        runCatching { nm.notify(id, n) }
    }

    companion object {
        private const val TAG = "MurmurAutomation"
        const val NOTIF_TAP_TO_RUN = 3101
        const val NOTIF_WRONG_KEY = 3102
        // shortcut: in-memory, so a process restart resets the debounce and the hourly notice; fine for a guard.
        @Volatile var lastRunAt = 0L
        @Volatile var lastWrongKeyNotice = 0L
    }
}
