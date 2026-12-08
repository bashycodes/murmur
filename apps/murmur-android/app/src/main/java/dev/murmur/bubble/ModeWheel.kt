package dev.murmur.bubble

import kotlin.math.asin
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.sin

/** One slice of the bubble's mode wheel (docs/proposals/android-plugins.md, "Bubble mode wheel"). */
sealed interface WheelItem {
    /** Shown on the hovered slice. */
    val label: String
    /** TalkBack's name for the bubble's custom action. */
    val action: String get() = label

    /** Reads the selection the wheel opened with (slice 11). */
    data object ReadAloud : WheelItem { override val label = "Read aloud" }
    data object Command : WheelItem { override val label = "Command Mode" }
    data object Translate : WheelItem { override val label = "Translate" }
    /** [detail]: what it does ("Sends to hooks.example.com"), for the list chooser. */
    data class Plugin(val id: String, val name: String, val sink: String, val detail: String = "") : WheelItem {
        override val label get() = name
        override val action get() = "Run $name"
    }
    data object More : WheelItem {
        override val label = "More plugins"
        override val action = "More modes"
    }
    data object Back : WheelItem { override val label = "Back" }
}

/**
 * What the wheel can offer now: Command Mode and Translate under today's extras rules, and the runnable
 * plugins, most-used first ([ModeWheel.byUsage]). With a [selection] (read once when the wheel opened),
 * Read aloud comes first and a plugin pick sends the selection instead of listening ([ModeWheel.forSelection]).
 */
data class WheelContent(
    val command: Boolean, val translate: Boolean, val plugins: List<WheelItem.Plugin>,
    val selection: dev.murmur.command.SelectionRead.Selection? = null,
) {
    val isEmpty: Boolean get() = selection == null && !command && !translate && plugins.isEmpty()
}

/** The wheel's pages, geometry and hit-testing: pure, so all of it is JVM-tested. */
object ModeWheel {
    /** Plugins on the first page when there are more than this many: the rest are behind More. */
    const val FIRST_PAGE_PLUGINS = 3
    /** Plugins on each later page (with Back, and More while some are left). */
    const val PAGE_PLUGINS = 5
    /** Hovering More or Back this long turns the page. */
    const val DWELL_MS = 400L
    const val NOTICE = "Holding now opens modes. Tap to dictate."
    const val NOTHING = "Nothing to pick"

    // Sizes in dp, from the W1 demo.
    const val SLICE_DP = 24f
    const val HOVER_SCALE = 1.25f
    const val RADIUS_SMALL_DP = 112f
    const val RADIUS_DP = 132f
    private const val RADIUS_MAX_DP = 240f
    /** A slice's grown edge keeps this much from the screen's edge. */
    private const val EDGE_DP = 4f
    private const val GAP_DP = 12f
    /** Release within this of the bubble's centre cancels. */
    const val CENTRE_DP = 40f
    /** Beyond the ring by this much is outside: release cancels. */
    const val OUTSIDE_DP = 64f
    /** A finger farther than this from every slice hovers none. */
    const val REACH_DP = 60f

    /**
     * [c] with a [selection]: Read aloud; Command Mode only in a text field (it rewrites the field's
     * selection); no Translate (a speech mode); only the plugins that can take text without speaking
     * (webhook, card, Tasker: a paste plugin would paste the selection back). None = [c] unchanged.
     */
    fun forSelection(c: WheelContent, selection: dev.murmur.command.SelectionRead.Selection?): WheelContent =
        if (selection == null) c
        else WheelContent(c.command && selection.editable, false, c.plugins.filter { it.sink in dev.murmur.data.Plugins.TAKES_TEXT }, selection)

    /** Most-used first; ties keep list order (stable sort). */
    fun byUsage(plugins: List<WheelItem.Plugin>, usage: Map<String, Int>): List<WheelItem.Plugin> =
        plugins.sortedByDescending { usage[it.id] ?: 0 }

    /** Page [page] of [c]: 0 = the modes and up to 3 plugins (+ More); later pages = the next plugins + Back. */
    fun page(c: WheelContent, page: Int): List<WheelItem> {
        val ps = c.plugins
        if (page == 0) {
            val modes = listOfNotNull(
                WheelItem.ReadAloud.takeIf { c.selection != null }, WheelItem.Command.takeIf { c.command }, WheelItem.Translate.takeIf { c.translate },
            )
            return if (ps.size <= FIRST_PAGE_PLUGINS) modes + ps else modes + ps.take(FIRST_PAGE_PLUGINS) + WheelItem.More
        }
        val from = FIRST_PAGE_PLUGINS + (page - 1) * PAGE_PLUGINS
        val more = ps.size > from + PAGE_PLUGINS
        return ps.drop(from).take(PAGE_PLUGINS) + listOfNotNull(WheelItem.More.takeIf { more }) + WheelItem.Back
    }

    /** TalkBack: one custom action per first-page slice, no drag needed. */
    fun accessibilityActions(c: WheelContent): List<WheelItem> = page(c, 0)

    data class Area(val left: Float, val top: Float, val right: Float, val bottom: Float)
    data class Pt(val x: Float, val y: Float)
    data class Layout(val cx: Float, val cy: Float, val radius: Float, val slices: List<Pt>)

    /**
     * [n] slices on a half circle round the bubble's centre ([cx], [cy]), opening away from the docked [side].
     * Near the top or bottom of [area] the arc turns toward the middle, and a squeezed arc grows its radius
     * so slices never overlap. Every grown slice stays inside [area]. [dp] = px per dp.
     */
    fun layout(n: Int, cx: Float, cy: Float, side: BubblePositioner.Side, area: Area, dp: Float): Layout {
        val keep = (SLICE_DP * HOVER_SCALE + EDGE_DP) * dp
        var r = (if (n <= 4) RADIUS_SMALL_DP else RADIUS_DP) * dp
        var from: Double; var to: Double
        while (true) {
            // Angles in degrees, screen axes (y down); 180 = straight out from the docked edge.
            from = 268.0; to = 92.0
            val above = (cy - area.top - keep) / r
            val below = (area.bottom - cy - keep) / r
            if (above < 1) from = 180 + Math.toDegrees(asin(above.coerceIn(-1f, 1f).toDouble()))
            if (below < 1) to = 180 - Math.toDegrees(asin(below.coerceIn(-1f, 1f).toDouble()))
            val need = 2 * Math.toDegrees(asin(min(1.0, ((SLICE_DP + GAP_DP / 2) * dp / r).toDouble())))
            if (n <= 1 || from - to >= need * (n - 1) || r >= RADIUS_MAX_DP * dp) break
            r += 8 * dp
        }
        val span = maxOf(0.0, from - to)
        val step = if (n > 1) min(40.0, span / (n - 1)) else 0.0
        val pad = (span - step * (n - 1)) / 2
        val mirror = if (side == BubblePositioner.Side.LEFT) -1 else 1
        val slices = List(n) { i ->
            val a = Math.toRadians(from - pad - step * i)
            Pt(
                (cx + mirror * r * cos(a).toFloat()).coerceIn(area.left + keep, maxOf(area.left + keep, area.right - keep)),
                (cy + r * sin(a).toFloat()).coerceIn(area.top + keep, maxOf(area.top + keep, area.bottom - keep)),
            )
        }
        return Layout(cx, cy, r, slices)
    }

    /** Where a finger at ([x], [y]) is. */
    sealed interface Hit {
        data object Centre : Hit
        data object Outside : Hit
        /** On the ring but near no slice. */
        data object Gap : Hit
        data class Slice(val index: Int) : Hit
    }

    /** By distance from the centre (centre / ring / outside), then the nearest slice within reach. */
    fun hit(l: Layout, x: Float, y: Float, dp: Float): Hit {
        val d = hypot(x - l.cx, y - l.cy)
        if (d < CENTRE_DP * dp) return Hit.Centre
        if (d > l.radius + OUTSIDE_DP * dp) return Hit.Outside
        val best = l.slices.indices.minByOrNull { hypot(x - l.slices[it].x, y - l.slices[it].y) } ?: return Hit.Gap
        return if (hypot(x - l.slices[best].x, y - l.slices[best].y) <= REACH_DP * dp) Hit.Slice(best) else Hit.Gap
    }
}

/**
 * One hold on the bubble: the page shown, the hovered slice, and More / Back dwell paging. The view feeds it
 * the finger ([move]), a timer ([tick]) and the release ([release]). [place] lays out n slices.
 */
class WheelSession(private val content: WheelContent, private val dp: Float, private val place: (Int) -> ModeWheel.Layout) {
    sealed interface Outcome {
        data class Pick(val item: WheelItem) : Outcome
        /** Released on More: the list chooser with every plugin. */
        data object List : Outcome
        data object Cancel : Outcome
    }

    var page = 0; private set
    var items: List<WheelItem> = ModeWheel.page(content, 0); private set
    var layout: ModeWheel.Layout = place(items.size); private set
    /** Hovered slice index, or null. */
    var hovered: Int? = null; private set
    var outside = false; private set
    private var hoverSince = 0L
    private var lastX = Float.NaN
    private var lastY = Float.NaN
    /**
     * Since the last page turn the finger has not left the slice it rested on: no dwell (the new page's
     * Back may sit right under it, which would flip back and forth), and a release there answers the
     * slice that turned the page ([turnedBy]).
     */
    private var armed = true
    private var turnedBy: WheelItem? = null

    val hoveredItem: WheelItem? get() = hovered?.let(items::getOrNull)

    /** The finger moved; true = the hovered slice changed (tick the haptic, redraw). */
    fun move(x: Float, y: Float, now: Long): Boolean {
        val h = ModeWheel.hit(layout, x, y, dp)
        val sel = (h as? ModeWheel.Hit.Slice)?.index
        val out = h == ModeWheel.Hit.Outside
        val changed = sel != hovered
        if (changed) { hoverSince = now; armed = true }
        hovered = sel; outside = out
        lastX = x; lastY = y
        return changed
    }

    /** A dwell on More / Back turns the page; true = it did. */
    fun tick(now: Long): Boolean {
        val it = hoveredItem ?: return false
        if (!armed || it != WheelItem.More && it != WheelItem.Back || now - hoverSince < ModeWheel.DWELL_MS) return false
        page = if (it == WheelItem.More) page + 1 else 0
        items = ModeWheel.page(content, page)
        layout = place(items.size)
        // What is under the resting finger now, without arming it (see [armed]).
        hovered = if (lastX.isNaN()) null else (ModeWheel.hit(layout, lastX, lastY, dp) as? ModeWheel.Hit.Slice)?.index
        armed = false
        turnedBy = it
        return true
    }

    fun release(x: Float, y: Float, now: Long): Outcome {
        move(x, y, now)
        // Released without leaving the slice that turned the page: More's release opens the list, Back's cancels.
        if (!armed) return if (turnedBy == WheelItem.More) Outcome.List else Outcome.Cancel
        return when (val it = hoveredItem) {
            null, WheelItem.Back -> Outcome.Cancel
            WheelItem.More -> Outcome.List
            else -> Outcome.Pick(it)
        }
    }

    /** The line above the wheel. */
    fun tip(): String = if (!armed && turnedBy == WheelItem.More) "Release for the list, or slide to a plugin" else when (val it = hoveredItem) {
        null -> if (outside) "Release to cancel" else "Slide to a mode, release to start"
        WheelItem.More -> "Hold for more, release for the list"
        WheelItem.Back -> "Hold to go back"
        WheelItem.ReadAloud -> "Release to read the selection aloud"
        is WheelItem.Plugin -> if (content.selection != null) "Release to send the selection to ${it.label}" else "Release to start ${it.label}"
        else -> "Release to start ${it.label}"
    }
}
