package dev.murmur.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.os.Build
import android.util.Log
import dev.murmur.R
import dev.murmur.data.PluginTrace
import dev.murmur.data.Plugins
import dev.murmur.session.DictationHint
import dev.murmur.session.DictationState

/**
 * D208: Android 16 Live Updates (status-bar chip, lock screen, Samsung's Now Bar) for two runs the user
 * started: a plugin send and a call transcription. Dictation keeps its own notifications. Android 15 and
 * older get the same content as a plain notification. Never any dictated or transcribed text: the
 * contents are names and percentages, so they are public on the lock screen; a failure's reason only
 * shows unlocked.
 */
object LiveUpdates {
    /** `Notification.EXTRA_REQUEST_PROMOTED_ONGOING` (API 36.1); the extra is what `setRequestPromotedOngoing` sets. */
    const val EXTRA_PROMOTE = "android.requestPromotedOngoing"
    const val SENT_SHOWN_MS = 4_000L
    /** Plugin runs: low importance, so no sound (Android promotes any importance but MIN). */
    const val CHANNEL = "murmur_live"
    private const val TAG = "MurmurLive"
    /**
     * Brand violet (docs/brand). An accent only: `setColorized(true)` would block promotion (Live Update
     * requirements), so the chip's own colour stays the system's choice.
     */
    const val BRAND_COLOR = 0xFF7C3AED.toInt()

    fun createChannel(ctx: Context) {
        runCatching {
            ctx.getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, "Plugin runs", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) },
            )
        }
    }

    /** Posts [n]; on Android 16 logs whether it can be promoted (on-phone check, never any content). */
    fun post(ctx: Context, id: Int, n: Notification) {
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        runCatching { nm.notify(id, n) }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA && n.extras.getBoolean(EXTRA_PROMOTE)) runCatching {
            // The flag on the active one may lag this post by one update.
            val promoted = nm.activeNotifications.firstOrNull { it.id == id }?.notification?.let { it.flags and Notification.FLAG_PROMOTED_ONGOING != 0 }
            Log.i(TAG, "id=$id promotable=${n.hasPromotableCharacteristics()} allowed=${nm.canPostPromotedNotifications()} promoted=$promoted")
        }
    }

    /** Asks Android 16+ to promote this ongoing notification; older versions ignore it, so nothing is set there. */
    fun Notification.Builder.live(chip: String? = null): Notification.Builder = apply {
        setVisibility(Notification.VISIBILITY_PUBLIC)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            addExtras(android.os.Bundle().apply { putBoolean(EXTRA_PROMOTE, true) })
            chip?.let(::setShortCriticalText)
        }
    }

    // ---- plugin run ----

    /** [viaAuto]: Auto picked the plugin, so the card names the plugin it picked, never "Auto". */
    sealed interface Plugin {
        /** Auto hasn't picked a plugin yet. */
        data object Choosing : Plugin
        data class Sending(val name: String, val viaAuto: Boolean = false) : Plugin
        data class Sent(val name: String, val viaAuto: Boolean = false) : Plugin
        data class Failed(val name: String, val reason: String) : Plugin
    }

    /** The plugin run's phase from the bubble's state and hint; [last] names a Sent (its message may say "Tasker"). */
    fun pluginPhase(s: DictationState, h: DictationHint?, last: Plugin?): Plugin? {
        val kind = (s as? DictationState.Error)?.kind
        val label = (s as? DictationState.Processing)?.plugin
        return when {
            kind is DictationState.ErrorKind.PluginFailed -> Plugin.Failed(kind.send.name, PluginTrace.redact(kind.message))
            label == Plugins.AUTO_ROW.name -> Plugin.Choosing
            label != null -> Plugins.autoPick(label)?.let { Plugin.Sending(it, viaAuto = true) } ?: Plugin.Sending(label)
            h is DictationHint.PluginSent && last is Plugin.Sending -> Plugin.Sent(last.name, last.viaAuto)
            else -> null
        }
    }

    fun plugin(ctx: Context, p: Plugin, retry: PendingIntent): Notification {
        fun base() = Notification.Builder(ctx, CHANNEL).setSmallIcon(R.drawable.ic_stat_murmur).setColor(BRAND_COLOR).setOnlyAlertOnce(true)
        val b = base()
        fun Notification.Builder.busy(title: String) = setContentTitle(title).setOngoing(true).apply {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) setStyle(Notification.ProgressStyle().setProgressIndeterminate(true))
            else setProgress(0, 0, true)
        }.live("Sending")
        // "via Auto" says why it went there; a direct run needs no second line.
        fun Notification.Builder.via(auto: Boolean) = apply { if (auto) setContentText("via Auto") }
        return when (p) {
            Plugin.Choosing -> b.busy("Choosing a plugin…")
            is Plugin.Sending -> b.busy("Sending to ${p.name}…").via(p.viaAuto)
            is Plugin.Sent -> b.setContentTitle("✓ Sent to ${p.name}").via(p.viaAuto).setOngoing(true).setTimeoutAfter(SENT_SHOWN_MS).live("Sent")
            // An end state: swipeable, so not promoted (Android promotes ongoing notifications only). The
            // server's reason only unlocked: the lock screen gets the public version without it.
            is Plugin.Failed -> b.setContentTitle("Couldn't send to ${p.name}").setContentText(p.reason)
                .setVisibility(Notification.VISIBILITY_PRIVATE).setAutoCancel(true)
                .setPublicVersion(base().setContentTitle("Couldn't send to ${p.name}").build())
                .addAction(Notification.Action.Builder(null, "Retry", retry).build())
        }.build()
    }

    // ---- call transcription ----

    /** The bar's two segments, load then transcribe, out of 100. */
    private const val LOAD = 10

    /** 0-100 across the load and transcribe segments. */
    fun callProgress(loading: Boolean, fraction: Float?): Int =
        if (loading) 0 else LOAD + ((100 - LOAD) * (fraction ?: 0f).coerceIn(0f, 1f)).toInt()

    /** Time left from the pace so far; null until 3 % is done (too noisy before). */
    fun timeLeftMs(elapsedMs: Long, fraction: Float?): Long? =
        fraction?.takeIf { it >= 0.03f && it < 1f }?.let { (elapsedMs * (1 - it) / it).toLong() }

    fun timeLeftLabel(ms: Long): String {
        val min = ((ms + 59_999) / 60_000).coerceAtLeast(1)
        return if (min < 60) "$min min left" else "${min / 60} h ${min % 60} min left"
    }

    /** The line under the title: no recording name (it can be a contact's) and no text. */
    fun callText(loading: Boolean, fraction: Float?, leftMs: Long?): String = when {
        loading -> "Loading the speech model"
        fraction == null -> "Transcribing…"
        else -> "${(fraction * 100).toInt()}%" + (leftMs?.let { " · " + timeLeftLabel(it) } ?: "")
    }

    /** Promoted only when [userStarted] (not the auto-transcribe queue, D49). */
    fun call(
        ctx: Context, channel: String, loading: Boolean, fraction: Float?, leftMs: Long?, userStarted: Boolean,
        open: PendingIntent, cancel: PendingIntent,
    ): Notification {
        val indeterminate = loading || fraction == null
        val b = Notification.Builder(ctx, channel)
            .setSmallIcon(R.drawable.ic_stat_murmur)
            .setColor(BRAND_COLOR)
            .setContentTitle("Transcribing a call recording")
            .setContentText(callText(loading, fraction, leftMs))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(open)
            .addAction(Notification.Action.Builder(null, "Cancel", cancel).build())
        if (userStarted && Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            b.setStyle(
                Notification.ProgressStyle()
                    .setProgressSegments(listOf(Notification.ProgressStyle.Segment(LOAD), Notification.ProgressStyle.Segment(100 - LOAD)))
                    .setProgress(callProgress(loading, fraction))
                    .setProgressIndeterminate(indeterminate),
            ).live(if (indeterminate) null else "${(fraction!! * 100).toInt()}%")
        } else {
            b.setProgress(100, ((fraction ?: 0f) * 100).toInt(), indeterminate)
            if (userStarted) b.live()
        }
        return b.build()
    }
}
