package dev.murmur.bubble

import dev.murmur.session.DictationState
import dev.murmur.session.DictationState.ErrorKind

/** What the bubble shows. */
data class BubbleUi(
    val state: DictationState = DictationState.Idle,
    val showCopy: Boolean = false,
    val level: Float = 0f,
    /** Shrunk after 5 s in Ready: a 36dp window, drawn as a 16dp dot or the 36dp circle ([dot]). */
    val minimized: Boolean = false,
    /** Accessibility service off or dead: alert icon, tap opens the repair screen. */
    val repair: Boolean = false,
    /** Window shown at all (presence policy: snooze, shake reveal, repair). */
    val visible: Boolean = state != DictationState.Idle,
    /** "Bubble size" setting: multiplies every bubble dimension ([dev.murmur.data.Settings.bubbleScale]). */
    val scale: Float = 1f,
    /** "Shrink to a dot" setting ([dev.murmur.data.Settings.shrinkToDot]): the minimised look is a plain 16dp dot. */
    val dot: Boolean = true,
    /** Docked to the screen's left edge: a running dictation's ✕ is on the right then, away from the edge. */
    val dockedLeft: Boolean = false,
) {
    /** Resting (no dictation in flight), so the repair / minimised looks apply. */
    val resting: Boolean get() = state == DictationState.Idle || state == DictationState.Ready
}

enum class BubbleButton { MAIN, CANCEL, DONE, COPY, PASTE, DISMISS, PAUSE, RESEND, SEND }

/**
 * Bubble sizes and button layout, pure so sizes and hit-testing are JVM-testable.
 * Every length is the spec's dp value × [BubbleUi.scale]; at scale 1 it is the spec exactly.
 */
object BubbleGeometry {
    /** One round button: the h×h square starting at [left] px (the bubble's full height). */
    data class Slot(val left: Float, val right: Float, val button: BubbleButton)

    /** The 36dp minimised look applies: resting, shrunk, and neither repair nor the copy button showing. */
    fun isMinimisedLook(u: BubbleUi): Boolean =
        u.resting && u.minimized && !u.repair && !u.showCopy

    /**
     * The main button shows the Murmur mark ([isTileLook]: the violet tile from docs/brand) while the bubble
     * rests: Idle / Ready, full or minimised, but not the repair alert (the plain dot, [isDot], is drawn before
     * any glyph and shows none). Every other state keeps its glyphs.
     */
    fun showsMark(u: BubbleUi): Boolean =
        (u.state == DictationState.Idle || u.state == DictationState.Ready) && !u.repair

    /** Resting buttons right of the mic, 64dp apart: ⧉ (copy last). Command Mode and Translate are on the mode wheel (D154). */
    private fun extras(u: BubbleUi): List<BubbleButton> = listOfNotNull(BubbleButton.COPY.takeIf { u.showCopy })

    /** Widths (56 circle, +64 for the resting copy button, 230 tap row, 160 hold row; 176 paste/copy/dismiss, 116 copy/dismiss), unscaled. */
    fun baseWidthDp(u: BubbleUi): Float = if (u.resting && u.repair) 56f else if (isMinimisedLook(u)) 36f else when (val s = u.state) {
        DictationState.Idle -> 56f
        DictationState.Ready -> 56f + 64f * extras(u).size
        is DictationState.Recording -> if (s.hold) 160f else 230f
        is DictationState.Processing -> if (s.hold) 160f else 230f
        is DictationState.Error -> when (s.kind) {
            is ErrorKind.FailedToPaste, is ErrorKind.PluginFailed -> 176f
            is ErrorKind.CommandAnswer, is ErrorKind.Speaking -> 116f
            // D211: no Send until the contact is found.
            is ErrorKind.PluginConfirm -> if (s.kind.pick == null) 116f else 56f
            else -> 56f
        }
    }

    fun baseHeightDp(u: BubbleUi): Float = if (isMinimisedLook(u)) 36f else 56f

    fun widthDp(u: BubbleUi): Float = baseWidthDp(u) * u.scale
    fun heightDp(u: BubbleUi): Float = baseHeightDp(u) * u.scale

    /**
     * Corner radius of the resting tile over its edge: 72 of 256 units, tools/brand/gen-icons.py
     * BUBBLE_TILE_RX. The tile's shadow is drawn to this shape.
     */
    const val TILE_CORNER_FRACTION = 72f / 256f

    /**
     * The resting bubble is the violet tile itself (R.drawable.ic_bubble_tile over its whole h×h
     * square, no round pill there): [showsMark] and not the plain dot. Same window, touch target
     * and slots as the round look it replaces; resting extras keep their pill to the right of it.
     */
    fun isTileLook(u: BubbleUi): Boolean = showsMark(u) && !isDot(u)

    /**
     * The tile look still has its round pill: Ready with the resting ⧉ to the right, so the
     * pill holds those buttons and runs out from under the tile. Without extras the bubble is just the tile.
     */
    fun tileHasPill(u: BubbleUi): Boolean = isTileLook(u) && u.state == DictationState.Ready && extras(u).isNotEmpty()

    /** Diameter of the plain minimised dot, unscaled ("Shrink to a dot"). */
    const val DOT_DP = 16f

    /** [u] is drawn as the plain dot: the minimised look with "Shrink to a dot" on. */
    fun isDot(u: BubbleUi): Boolean = u.dot && isMinimisedLook(u)

    /**
     * Height of what is drawn, in scaled dp. Only the dot differs from [heightDp]: it is drawn
     * [DOT_DP] centred in the unchanged 36dp window, so the touch target, edge snapping and
     * window maths stay exactly those of the 36dp minimised bubble (docs/DECISIONS.md D29).
     */
    fun drawnSizeDp(u: BubbleUi): Float = if (isDot(u)) DOT_DP * u.scale else heightDp(u)

    /**
     * The round buttons drawn for [u] in a [widthPx]-wide bubble, left to right; [px] turns
     * unscaled dp into px (density × scale). [processingCancel]: a held Processing bubble shows
     * its ✕ only after 3 s. Outside a slot: [hit].
     */
    fun slots(u: BubbleUi, widthPx: Float, heightPx: Float, px: (Float) -> Float, processingCancel: Boolean = true): List<Slot> {
        fun at(left: Float, b: BubbleButton) = Slot(left, left + heightPx, b)
        val far = widthPx - px(56f)
        return when (val s = u.state) {
            DictationState.Idle, DictationState.Ready -> when {
                u.repair || isMinimisedLook(u) -> listOf(at(0f, BubbleButton.MAIN))
                else -> listOf(at(0f, BubbleButton.MAIN)) + extras(u).mapIndexed { i, b -> at(px(64f * (i + 1)), b) }
            }
            is DictationState.Recording ->
                if (s.hold) listOf(at(0f, BubbleButton.MAIN))
                else if (u.dockedLeft) listOf(at(0f, BubbleButton.DONE), at(far, BubbleButton.CANCEL))
                else listOf(at(0f, BubbleButton.CANCEL), at(far, BubbleButton.DONE))
            is DictationState.Processing ->
                if (!s.hold || processingCancel) listOf(at(if (u.dockedLeft) far else 0f, BubbleButton.CANCEL)) else emptyList()
            is DictationState.Error -> when (s.kind) {
                is ErrorKind.FailedToPaste -> listOf(at(0f, BubbleButton.PASTE), at(px(60f), BubbleButton.COPY), at(px(120f), BubbleButton.DISMISS))
                // A plugin's failed send: Send again (same body), Copy, Dismiss, like a failed paste.
                is ErrorKind.PluginFailed -> listOf(at(0f, BubbleButton.RESEND), at(px(60f), BubbleButton.COPY), at(px(120f), BubbleButton.DISMISS))
                // A command's answer: nothing to paste, the card shows it.
                is ErrorKind.CommandAnswer -> listOf(at(0f, BubbleButton.COPY), at(px(60f), BubbleButton.DISMISS))
                // D210: ask before sending: Send, Cancel.
                is ErrorKind.PluginConfirm ->
                    if (s.kind.pick == null) listOf(at(0f, BubbleButton.SEND), at(px(60f), BubbleButton.DISMISS)) else listOf(at(0f, BubbleButton.DISMISS))
                // Read aloud: Pause/Resume, then Stop.
                is ErrorKind.Speaking -> listOf(at(0f, BubbleButton.PAUSE), at(px(60f), BubbleButton.DISMISS))
                else -> listOf(at(0f, BubbleButton.DISMISS))
            }
        }
    }

    /**
     * The button under ([x], [y]) px in a bubble [heightPx] tall. The pill around the buttons is [BubbleButton.MAIN],
     * while recording ✓: everything but ✕ stops and types.
     */
    fun hit(slots: List<Slot>, heightPx: Float, x: Float, y: Float): BubbleButton =
        slots.firstOrNull { x >= it.left && x < it.right && y >= 0f && y < heightPx }?.button
            ?: if (slots.any { it.button == BubbleButton.DONE }) BubbleButton.DONE else BubbleButton.MAIN
}
