package dev.murmur.bubble

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import java.util.WeakHashMap

/** A screen of ours made for dictation (a note editor): the bubble works over it like over any app. */
interface DictationScreen {
    /** False while it shows a page without a field to dictate into. After a change: [dev.murmur.MurmurApp.screenChanged]. */
    val dictates: Boolean get() = true
}

/**
 * Which of our own screens are in front, fed by the app's activity lifecycle. The one source for
 * "is Murmur in front": [Front.hidesBubble] keeps the bubble off our screens
 * ([BubblePresence.visible]); [Front.dictationScreen] lets the accessibility service treat our
 * dictation screen's field like any other app's ([dev.murmur.policy.OwnAppGate]).
 *
 * - Started to stopped, not resumed to paused: the next page of ours starts before the last one
 *   stops, so moving between pages never blinks the bubble.
 * - A screen in split screen or a free-form window does not hide the bubble (the other window
 *   may be the app being dictated into). Its mode is re-read on every [refresh] (resume, pause,
 *   configuration change), so entering or leaving split screen in place takes effect.
 * - A screen stopped to be recreated (rotation) hands its place to the next screen that shows,
 *   so the gap between the old and the new instance doesn't flash the bubble. The hand-over lasts
 *   at most [HANDOVER_MS]: a new instance that never starts (it finishes in onCreate) must not
 *   keep the bubble hidden until a screen of ours is opened and closed again.
 * - Screens are held weakly: a stop that never comes cannot keep an Activity alive.
 */
class OwnScreens(private val scope: CoroutineScope) {
    companion object {
        /** Longest stop-to-start gap of a recreated screen that still counts as the same screen. */
        const val HANDOVER_MS = 2_000L
    }

    /** One screen of ours: made for dictation, in split screen / a free-form window. */
    data class Screen(val dictation: Boolean, val split: Boolean)

    data class Front(val hidesBubble: Boolean = false, val dictationScreen: Boolean = false)

    private val screens = WeakHashMap<Any, Screen>()
    private var handover: Screen? = null
    private var handoverJob: Job? = null
    private val _front = MutableStateFlow(Front())
    val front: StateFlow<Front> = _front

    /** [key] started (or is being re-read): it counts as [screen] from now on. */
    fun started(key: Any, screen: Screen) {
        screens[key] = screen
        handOver(null)
        publish()
    }

    /** Re-read a started screen (split screen may have changed); ignored once it stopped. */
    fun refresh(key: Any, screen: Screen) {
        if (key in screens) started(key, screen)
    }

    /** [key] stopped; [recreating] = it stops only to come back as a new instance (rotation). */
    fun stopped(key: Any, recreating: Boolean) {
        val s = screens.remove(key) ?: return
        if (recreating) handOver(s)
        publish()
    }

    private fun handOver(s: Screen?) {
        handover = s
        handoverJob?.cancel()
        handoverJob = if (s == null) null else scope.launch { delay(HANDOVER_MS); handover = null; publish() }
    }

    private fun publish() {
        val all = screens.values + listOfNotNull(handover)
        val full = all.filter { !it.split }
        _front.value = Front(
            hidesBubble = full.isNotEmpty() && full.none { it.dictation },
            dictationScreen = all.any { it.dictation },
        )
    }
}
