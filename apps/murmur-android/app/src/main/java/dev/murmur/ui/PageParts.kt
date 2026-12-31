package dev.murmur.ui

import android.app.AlertDialog
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.ScrollView
import dev.murmur.data.ShellPages

/**
 * Parts the secondary screens (History, Notes, Insights, note editor) share on top of [DevUi]:
 * the page with a floating action button, the question before typed text is lost, and TalkBack
 * custom actions on a card.
 */

/** Route tag for a dictation's [ShellPages.RouteKind]; null = unknown (no tag). */
internal fun routeOf(k: ShellPages.RouteKind?): DevUi.Route? = when (k) {
    ShellPages.RouteKind.PHONE -> DevUi.Route.PHONE
    ShellPages.RouteKind.SERVER -> DevUi.Route.SERVER
    ShellPages.RouteKind.CLOUD -> DevUi.Route.CLOUD
    null -> null
}

/** A page with a floating action button: what [DevUi.screen] attaches, plus the FAB. */
internal class FabPage(val column: LinearLayout, val scroll: ScrollView, val fab: ImageButton)

/**
 * Attaches a scrolling column on [background] with `.a-fab` ([DevUi.fab]) floating bottom-right;
 * the whole frame pads itself by the system bars, cutout and keyboard, and the column leaves room
 * under its last card so the FAB never covers it.
 */
internal fun DevUi.fabPage(fabIcon: Int, fabDescription: String, onFab: () -> Unit, background: Int = p.bg, build: LinearLayout.() -> Unit): FabPage {
    val (scroll, col) = scrollColumn(background, topDp = 8, build = build)
    col.setPadding(col.paddingLeft, col.paddingTop, col.paddingRight, dp(96))
    val fab = fab(fabIcon, fabDescription, onFab)
    val frame = FrameLayout(ctx).apply {
        setBackgroundColor(background)
        addView(scroll, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        addView(fab)
        setOnApplyWindowInsetsListener { v, insets ->
            val i = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime())
            v.setPadding(i.left, i.top, i.right, i.bottom)
            insets
        }
    }
    activity.window.decorView.setBackgroundColor(background)
    activity.setContentView(frame)
    frame.requestApplyInsets()
    return FabPage(col, scroll, fab)
}

/** Before what was typed is lost: Discard closes the page. */
internal fun DevUi.confirmDiscard() {
    AlertDialog.Builder(activity)
        .setTitle(HistoryActivity.DISCARD)
        .setNegativeButton("Keep editing", null)
        .setPositiveButton("Discard") { _, _ -> activity.finish() }
        .show()
}

/** Not View.generateViewId(): its small numbers can be one of Android's own actions (16 is the click). */
internal fun actionIds(n: Int) = List(n) { 0x7e000001 + it }

/** Offers [actions] to TalkBack as custom actions on [v]; long-press runs the first one. */
internal fun customActions(v: View, actions: List<Pair<String, () -> Unit>>) {
    if (actions.isEmpty()) return
    v.setOnLongClickListener { actions.first().second(); true }
    val ids = actionIds(actions.size)
    v.accessibilityDelegate = object : View.AccessibilityDelegate() {
        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(host, info)
            actions.forEachIndexed { i, a -> info.addAction(AccessibilityNodeInfo.AccessibilityAction(ids[i], a.first)) }
        }
        override fun performAccessibilityAction(host: View, action: Int, args: android.os.Bundle?): Boolean {
            val i = ids.indexOf(action)
            if (i >= 0) { actions[i].second(); return true }
            return super.performAccessibilityAction(host, action, args)
        }
    }
}

/** A standalone `.a-card` (24 dp, card colour) holding one item; the design's dictation / note card. */
internal fun DevUi.itemCard(): LinearLayout = LinearLayout(ctx).apply {
    orientation = LinearLayout.VERTICAL
    background = rounded(p.surface, 24)
    setPadding(dp(20), dp(18), dp(20), dp(8))
    layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(6); bottomMargin = dp(6) }
}
