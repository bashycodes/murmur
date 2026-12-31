package dev.murmur.ui

import android.app.Activity
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.R
import dev.murmur.data.ShellPages.Tab

/**
 * One bottom-navigation destination of the app shell ([MainActivity.createTab]): its content goes between the
 * top bar and the bottom nav, and [onShow] / [onHide] run when it is selected / deselected and when the
 * activity resumes / pauses.
 */
internal interface ShellTab {
    /** Top-bar title while this tab shows (Home: "Murmur"). */
    val title: String

    /** Top-bar actions while this tab shows (e.g. Add). */
    fun actions(): List<DevUi.TopAction> = emptyList()

    /** The tab's content, created once per activity instance. */
    fun createView(): View

    /** Selected, or the activity resumed while it is selected: reload what may have changed. */
    fun onShow() {}

    /** Deselected, or the activity paused. */
    fun onHide() {}
}

/**
 * The shell's views (AndroidHome / AndroidNav.dc.html): a 64 dp top bar, the tab host and the bottom
 * navigation (76 dp, taller at a large font). Pads itself by the system bars.
 */
internal class ShellFrame(private val activity: Activity, private val ui: DevUi, private val onPick: (Tab) -> Unit) {
    private val t get() = ui.t
    private fun dp(v: Int) = ui.dp(v)

    val root = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
    private val topBarBox = FrameLayout(activity)
    /** Where the selected tab's view goes. */
    val host = FrameLayout(activity)
    val nav = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL }
    private val navItems = LinkedHashMap<Tab, NavItem>()
    var topBar: DevUi.TopBar? = null; private set

    private class NavItem(val view: LinearLayout, val pill: FrameLayout, val icon: android.widget.ImageView, val label: TextView)

    /**
     * One size for every tab name: 14 sp, or at a large font what lets the longest name (semibold, as when
     * selected) fit its quarter of the screen. Never below 14 dp, the size at the normal font. TextView's own
     * auto-size would give each name a size of its own and change it on selection.
     */
    private val navTextPx: Float = run {
        val name = ui.tv("", 14f, weight = 600)
        val room = activity.resources.displayMetrics.widthPixels / Tab.entries.size - dp(8)
        val fits = name.textSize * room / Tab.entries.maxOf { name.paint.measureText(it.label) }
        minOf(name.textSize, maxOf(fits, dp(14).toFloat()))
    }

    init {
        root.setBackgroundColor(t.bg)
        root.addView(topBarBox, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(64)))
        root.addView(host, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        nav.setPadding(0, dp(8), 0, dp(10))
        nav.setBackgroundColor(t.bg)
        nav.accessibilityPaneTitle = "Main"
        for (tab in Tab.entries) nav.addView(navItem(tab), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        root.addView(nav, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        root.setOnApplyWindowInsetsListener { _, insets ->
            val i = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            root.setPadding(i.left, i.top, i.right, i.bottom)
            insets
        }
    }

    private fun navItem(tab: Tab): View {
        val icon = ui.icon(NAV_ICONS.getValue(tab), t.ink2, 24)
        val pill = FrameLayout(activity).apply {
            addView(icon, FrameLayout.LayoutParams(dp(24), dp(24), Gravity.CENTER))
        }
        val label = ui.tv(tab.label, 14f, t.ink2, 500).apply { gravity = Gravity.CENTER; maxLines = 1; setTextSize(TypedValue.COMPLEX_UNIT_PX, navTextPx) }
        val item = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            addView(pill, LinearLayout.LayoutParams(dp(64), dp(32)).apply { bottomMargin = dp(4) })
            addView(label, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            minimumHeight = dp(58)
            isClickable = true; isFocusable = true
            background = ui.ripple(null, 24)
            contentDescription = tab.label
            setOnClickListener { onPick(tab) }
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.isSelected = host.isSelected
                }
            }
        }
        navItems[tab] = NavItem(item, pill, icon, label)
        return item
    }

    /** Highlights [tab] in the bottom nav (pill, ink colour, semibold). */
    fun select(tab: Tab) {
        for ((k, n) in navItems) {
            val on = k == tab
            n.view.isSelected = on
            n.pill.background = if (on) ui.rounded(t.selected, 16) else null
            n.icon.imageTintList = android.content.res.ColorStateList.valueOf(if (on) t.ink else t.ink2)
            n.label.setTextColor(if (on) t.ink else t.ink2)
            n.label.typeface = Fonts.sans(activity, if (on) 600 else 500)
        }
    }

    /** The bottom-nav item of [tab] (tests, focus). */
    fun navView(tab: Tab): View = navItems.getValue(tab).view

    fun setTopBar(title: String, actions: List<DevUi.TopAction>) {
        topBarBox.removeAllViews()
        val bar = ui.buildTopBar(title, DevUi.TopNav.NONE, null, actions, mainTab = true)
        topBarBox.addView(bar.view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(64)))
        topBar = bar
    }

    fun setContent(v: View) {
        host.removeAllViews()
        (v.parent as? ViewGroup)?.removeView(v)
        host.addView(v, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    companion object {
        val NAV_ICONS = mapOf(
            Tab.HOME to R.drawable.ic_lw_nav_home, Tab.DICTIONARY to R.drawable.ic_lw_nav_dictionary,
            Tab.PLUGINS to R.drawable.ic_lw_plugin_auto, Tab.SETTINGS to R.drawable.ic_lw_settings,
        )
    }
}
