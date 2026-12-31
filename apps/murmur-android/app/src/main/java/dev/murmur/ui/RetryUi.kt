package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.view.View
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.service.MurmurService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** D35 Retry on Home and on a dictation's page: start it, watch it. */
internal object RetryUi {
    const val NEEDS_SERVICE = "Retry needs Murmur running: turn it on, then try again."
    const val STARTED = "Retrying with your current settings…"

    /** Ask the service to transcribe row [id]'s recording again (never inserts). */
    fun start(activity: Activity, id: Long) {
        if (!MurmurService.running) {
            Toast.makeText(activity, NEEDS_SERVICE, Toast.LENGTH_LONG).show()
            return
        }
        activity.startService(Intent(activity, MurmurService::class.java).setAction(MurmurService.ACTION_RETRY).putExtra(MurmurService.EXTRA_HISTORY_ID, id))
        Toast.makeText(activity, STARTED, Toast.LENGTH_SHORT).show()
    }

    /**
     * Calls [onChange] on the main thread whenever a retry starts or finishes while [view] is on
     * screen (the caller reloads its rows).
     */
    fun watch(activity: Activity, view: View, onChange: () -> Unit) {
        val app = MurmurApp.of(activity)
        var scope: CoroutineScope? = null
        fun begin() {
            scope?.cancel()
            scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate).also { s ->
                s.launch { combine(app.retrying, app.historyRevision) { a, b -> a to b }.drop(1).collect { onChange() } }
            }
        }
        view.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = begin()
            override fun onViewDetachedFromWindow(v: View) { scope?.cancel(); scope = null }
        })
        if (view.isAttachedToWindow) begin()
    }

    /** A watch bound to an activity's resume / pause (a dictation's page). */
    class Watch(private val activity: Activity, private val onChange: () -> Unit) {
        private var job: Job? = null
        fun resume() {
            val app = MurmurApp.of(activity)
            job?.cancel()
            job = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate).launch {
                combine(app.retrying, app.historyRevision) { a, b -> a to b }.drop(1).collect { onChange() }
            }
        }
        fun pause() { job?.cancel(); job = null }
    }
}
