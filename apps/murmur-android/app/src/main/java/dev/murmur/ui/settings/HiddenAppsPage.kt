package dev.murmur.ui.settings

import android.content.res.ColorStateList
import android.graphics.drawable.Drawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.CheckBox
import android.widget.ImageView
import android.widget.LinearLayout
import dev.murmur.R
import dev.murmur.data.AppStyles
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.policy.PolicyLists
import dev.murmur.ui.AppStylesPage
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.TypeScale

/**
 * The apps the bubble stays away from: the built-in banking list (read-only), then the launcher apps with a
 * checkbox each, the saved ones first ([SettingsPages.excludedRows]); a saved package not on this phone is a row too.
 */
internal class HiddenAppsPage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.APPS)

    override fun build(col: LinearLayout): Unit = with(ui) {
        // The order is fixed while the page is open: a tick never moves a row from under the finger.
        val savedAtOpen = app.settings.load().userDenylist
        val apps = AppStylesPage(host, ui) { f -> host.applyNow(f) }
        var query = ""
        lateinit var list: LinearLayout
        fun fill() {
            list.removeAllViews()
            val installed = apps.apps ?: run { list.note("Loading apps…"); return }
            val rows = SettingsPages.excludedRows(installed, savedAtOpen, PolicyLists::isRestricted, query)
            if (rows.isEmpty()) { list.note(if (query.isBlank()) "No other apps." else "No app matches “$query”."); return }
            for (a in rows) list.addView(excludedRow(a, apps.icon(a.pkg)))
        }
        apps.onLoaded = { fill() }
        col.note("The bubble stays hidden in these apps.")
        col.sectionLabel("ALWAYS HIDDEN")
        col.card { navRow(null, "Banking and payment apps", "Built in", chevron = false) {}.view.apply { isClickable = false; isFocusable = false; background = null } }
        col.sectionLabel("YOUR APPS")
        col.searchField("Search apps") { q -> query = q; fill() }
        list = col.card { }
        fill()
        apps.load()
    }

    /** Icon, name and a checkbox; the row toggles and reads to TalkBack as one checkbox. */
    private fun excludedRow(a: AppStyles.App, icon: Drawable?): View = with(ui) {
        val box = CheckBox(host).apply {
            isChecked = a.pkg in app.settings.load().userDenylist
            isClickable = false; isFocusable = false
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            buttonTintList = ColorStateList(arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()), intArrayOf(p.text, p.muted))
        }
        LinearLayout(host).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(56)
            setPadding(dp(20), dp(6), dp(12), dp(6))
            background = ripple(null); isClickable = true; isFocusable = true
            addView(ImageView(host).apply {
                if (icon != null) setImageDrawable(icon) else { setImageResource(R.drawable.ic_set_style); imageTintList = ColorStateList.valueOf(p.muted) }
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }, LinearLayout.LayoutParams(dp(36), dp(36)).apply { marginEnd = dp(16) })
            addView(tv(a.label, TypeScale.ROW, p.text).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END },
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(box)
            contentDescription = a.label
            setOnClickListener {
                box.toggle()
                host.applyNow { copy(userDenylist = if (box.isChecked) userDenylist + a.pkg else userDenylist - a.pkg) }
            }
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.className = CheckBox::class.java.name
                    info.isCheckable = true; info.isChecked = box.isChecked
                }
            }
        }
    }
}
