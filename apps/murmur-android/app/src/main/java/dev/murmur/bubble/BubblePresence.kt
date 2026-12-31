package dev.murmur.bubble

import android.os.SystemClock
import dev.murmur.session.DictationState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlin.math.sqrt

/**
 * Shake: an impulse fires when |a|/g − 1 > 1.0 (100 ms cooldown); two impulses,
 * each within 1200 ms of the previous, are a shake. Pure: feed it accelerometer samples.
 */
class ShakeDetector {
    companion object {
        const val THRESHOLD = 1.0f
        const val COOLDOWN_MS = 100L
        const val WINDOW_MS = 1200L
        const val GRAVITY = 9.80665f
    }

    private var lastImpulseAt = Long.MIN_VALUE / 2
    private var count = 0

    /** Returns true when this sample completes a shake. */
    fun onSample(x: Float, y: Float, z: Float, nowMs: Long): Boolean {
        val g = sqrt(x * x + y * y + z * z) / GRAVITY - 1f
        if (g <= THRESHOLD) return false
        val since = nowMs - lastImpulseAt
        if (since < COOLDOWN_MS) return false
        count = if (since <= WINDOW_MS) count + 1 else 1
        lastImpulseAt = nowMs
        if (count >= 2) { count = 0; lastImpulseAt = Long.MIN_VALUE / 2; return true }
        return false
    }
}

/**
 * Bubble presence on top of the dictation state (minimise, snooze, shake):
 * - Ready for 5 s → minimised (36dp) when enabled; a touch restores it first.
 * - Snooze (drop on the hide target, resting only, refused in Repair) hides it for 15 min.
 * - Shake: snoozed → show it again; Idle → reveal for 10 s. Ignored on the lock screen.
 * - A drag shows it full size, so the dot can be seen under the finger.
 */
class BubblePresence(
    private val scope: CoroutineScope,
    /** Goes on while the phone sleeps, unlike a delay. */
    private val now: () -> Long = SystemClock::elapsedRealtime,
    private val minimiseEnabled: () -> Boolean,
) {
    companion object {
        const val MINIMISE_AFTER_MS = 5_000L
        const val SNOOZE_MS = 900_000L
        const val REVEAL_MS = 10_000L
    }

    data class Presence(
        val minimized: Boolean = false, val snoozed: Boolean = false, val revealed: Boolean = false, val dragged: Boolean = false,
    )

    enum class ShakeOutcome { UNSNOOZED, REVEALED, IGNORED }

    private val _presence = MutableStateFlow(Presence())
    val presence: StateFlow<Presence> = _presence

    /** The a11y service is enabled but dead (ghost) or off: the bubble shows a repair icon. */
    @Volatile var repair = false

    private var state: DictationState = DictationState.Idle
    private var minimiseJob: Job? = null
    private var snoozeJob: Job? = null
    private var snoozedUntil = 0L
    /** The 15 minutes ended by themselves. */
    var onTimeUp: () -> Unit = {}
    private var revealJob: Job? = null

    fun onState(s: DictationState) {
        val was = state
        state = s
        if (s == DictationState.Ready) {
            if (was != DictationState.Ready) armMinimise()
        } else {
            minimiseJob?.cancel(); minimiseJob = null
            if (_presence.value.minimized) update { it.copy(minimized = false) }
        }
    }

    /** A tap or long-press on the bubble. Returns true if it was minimised (now restored). */
    fun touch(): Boolean {
        val wasMin = _presence.value.minimized
        if (wasMin) update { it.copy(minimized = false) }
        if (state == DictationState.Ready) armMinimise()
        return wasMin
    }

    /** The drag hides only a resting bubble. [asked] for elsewhere: any time, and [hidden] keeps a run or an error on screen until it ends. */
    fun snooze(asked: Boolean = false): Boolean {
        if (!asked && ((state != DictationState.Ready && state != DictationState.Idle) || repair)) return false
        revealJob?.cancel()
        update { it.copy(snoozed = true, minimized = false, revealed = false) }
        snoozedUntil = now() + SNOOZE_MS
        waitOutSnooze()
        return true
    }

    private fun waitOutSnooze() {
        snoozeJob?.cancel()
        snoozeJob = scope.launch { delay(snoozedUntil - now()); update { it.copy(snoozed = false) }; onTimeUp() }
    }

    /** The timer stood still while the phone slept: go on with what is really left. */
    fun onWake() { if (_presence.value.snoozed) waitOutSnooze() }

    fun unsnooze() {
        snoozeJob?.cancel(); snoozeJob = null
        update { it.copy(snoozed = false) }
    }

    /** The person asked for it back: also shown for a moment where it only rests in text fields. */
    fun bringBack() { unsnooze(); reveal() }

    fun onDrag(on: Boolean) {
        if (on) touch()
        update { it.copy(dragged = on) }
    }

    /** [mayReveal]: false over an app or a field where the bubble must stay away. */
    fun onShake(locked: Boolean, mayReveal: Boolean = true): ShakeOutcome {
        if (locked) return ShakeOutcome.IGNORED
        if (_presence.value.snoozed) { bringBack(); return ShakeOutcome.UNSNOOZED }
        if (state == DictationState.Idle && mayReveal) { reveal(); return ShakeOutcome.REVEALED }
        return ShakeOutcome.IGNORED
    }

    private fun reveal() {
        update { it.copy(revealed = true) }
        revealJob?.cancel()
        revealJob = scope.launch { delay(REVEAL_MS); update { it.copy(revealed = false) } }
    }

    /** Why the bubble window is hidden ([hidden]). */
    enum class Hidden { OWN_SCREEN, SNOOZED, IDLE }

    /**
     * Why the bubble window is hidden for dictation state [s], or null when it shows. While
     * [ownScreenInFront] ([OwnScreens.front]) only a running dictation shows, so it can still be
     * stopped: no Ready, Error, Repair or shake-revealed bubble over our own controls. [anywhere]: "Show the
     * bubble: Everywhere" allows the resting bubble over the app in front with no field ([dev.murmur.policy.BubbleVisibilityPolicy.showsWithoutField]).
     * [allowed]: the same without the setting; a shake shows nothing where it is false.
     */
    fun hidden(s: DictationState, ownScreenInFront: Boolean, anywhere: Boolean = false, allowed: Boolean = true): Hidden? {
        val p = _presence.value
        if (s is DictationState.Recording || s is DictationState.Processing) return null
        if (ownScreenInFront) return Hidden.OWN_SCREEN
        return when (s) {
            DictationState.Ready -> if (p.snoozed) Hidden.SNOOZED else null
            DictationState.Idle -> if (p.snoozed) Hidden.SNOOZED else if ((p.revealed && allowed) || repair || anywhere) null else Hidden.IDLE
            else -> null // Error
        }
    }

    fun visible(s: DictationState, ownScreenInFront: Boolean, anywhere: Boolean = false): Boolean = hidden(s, ownScreenInFront, anywhere) == null

    private fun armMinimise() {
        minimiseJob?.cancel()
        minimiseJob = if (!minimiseEnabled()) null else scope.launch {
            delay(MINIMISE_AFTER_MS)
            if (state == DictationState.Ready) update { it.copy(minimized = true) }
        }
    }

    private inline fun update(f: (Presence) -> Presence) { _presence.value = f(_presence.value) }
}

/**
 * The "Hide 15 min" pill, [WIDTH_DP] x [HEIGHT_DP], its centre [ABOVE_DP] over [bottom] (screen px: the navigation bar's
 * or the keyboard's top). Dropping the bubble's centre within [NEAR_DP] of the pill's centre hides it: a circle, as the
 * pill's ends come close to a bubble that is only moved along the screen's edge.
 */
class SnoozeTarget(val screenW: Int, val bottom: Int, val density: Float) {
    companion object {
        const val SHOW_AFTER_DRAG_MS = 250L
        const val NEAR_DP = 100f
        const val WIDTH_DP = 220f
        const val HEIGHT_DP = 72f
        const val ABOVE_DP = 100f
        const val NEAR_SCALE = 1.1f
    }

    /** Target centre in screen coordinates. */
    fun center(): Pair<Float, Float> = screenW / 2f to bottom - ABOVE_DP * density

    fun isNear(x: Float, y: Float): Boolean {
        val (cx, cy) = center()
        val dx = x - cx; val dy = y - cy
        val r = NEAR_DP * density
        return dx * dx + dy * dy <= r * r
    }
}
