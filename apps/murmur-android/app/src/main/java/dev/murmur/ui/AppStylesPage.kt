package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.AppStyles
import dev.murmur.policy.AppCategorizer.Category

/**
 * The apps of Settings › Style: a row per app that was moved to another style group, and "Another app", a searchable
 * list of launchable apps with the ones dictated into recently first. Both open [AppStyleDialog], which saves.
 */
internal class AppStylesPage(private val activity: Activity, private val ui: DevUi) {
    private val app get() = MurmurApp.of(activity)
    private lateinit var list: LinearLayout

    /** Draws the open picker again. */
    private var picker: (() -> Unit)? = null
    private val source: InstalledApps = InstalledApps(activity).also { it.onLoaded = { picker?.invoke() } }

    /** The apps the rows show now. */
    private var shown: Map<String, Category>? = null

    private fun dp(v: Int) = (v * activity.resources.displayMetrics.density).toInt()

    fun build(col: LinearLayout): Unit = with(ui) {
        shown = null
        list = col.card { }
        refresh()
        source.load()
    }

    private fun moved() = AppStyles.moved(app.settings.load().appBuckets)

    /** On every resume and after a pick: the stored groups may have changed. */
    fun refresh(): Unit = with(ui) {
        val moved = moved()
        if (moved == shown) return
        shown = moved
        list.removeAllViews()
        for (r in AppStyles.rows(moved, moved.keys.mapNotNull { pkg -> source.label(pkg)?.let { AppStyles.App(pkg, it) } }))
            list.styleRow(ui, r.title, AppStyles.groupName(r.category)) { choose(r.pkg, r.title) }
        list.navRow(null, ANOTHER) { pick() }
    }

    private fun choose(pkg: String, label: String) = AppStyleDialog.show(activity, ui, pkg, label) {
        ui.announce("$label: ${AppStyles.groupName(AppStyles.groupOf(pkg, app.settings.load().appBuckets))}")
        refresh()
    }

    // ---- Another app ----

    private fun appIcon(pkg: String): ImageView = ImageView(activity).apply {
        val d = source.icon(pkg)
        if (d != null) setImageDrawable(d) else {
            setImageResource(R.drawable.ic_set_style); imageTintList = android.content.res.ColorStateList.valueOf(ui.p.muted)
        }
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        layoutParams = LinearLayout.LayoutParams(dp(36), dp(36)).apply { marginEnd = dp(14) }
    }

    private fun texts(title: String, meta: String) = LinearLayout(activity).apply {
        orientation = LinearLayout.VERTICAL
        addView(TextView(activity).apply { text = title; textSize = 16f; setTextColor(ui.p.text); maxLines = 2; ellipsize = android.text.TextUtils.TruncateAt.END })
        addView(TextView(activity).apply { text = meta; textSize = 13f; setTextColor(ui.p.muted); maxLines = 2; ellipsize = android.text.TextUtils.TruncateAt.END })
    }

    private fun pick(): Unit = with(ui) {
        var query = ""
        lateinit var results: LinearLayout
        lateinit var dialog: AlertDialog
        fun show() {
            results.removeAllViews()
            val all = source.apps
            if (all == null) { results.note("Loading apps…"); return }
            val c = AppStyles.candidates(all, moved(), source.recent, query)
            if (c.isEmpty()) { results.note(if (query.isBlank()) "No other apps to add." else "No app matches “$query”."); return }
            val recentSet = source.recent.toSet()
            var header: Boolean? = null
            for (a in c) {
                val isRecent = query.isBlank() && a.pkg in recentSet
                if (query.isBlank() && header != isRecent) {
                    results.sectionLabel(if (isRecent) "RECENTLY DICTATED INTO" else "ALL APPS")
                    header = isRecent
                }
                results.addView(pickRow(a) { dialog.dismiss(); choose(a.pkg, a.label) })
            }
        }
        val body = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(8), dp(16), 0)
            searchField("Search apps") { q -> query = q; show() }
            results = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
            addView(ScrollView(activity).apply { addView(results) }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(420)))
        }
        dialog = AlertDialog.Builder(activity)
            .setTitle(ANOTHER)
            .setView(body)
            .setNegativeButton("Cancel", null)
            .setOnDismissListener { picker = null }
            .show()
        picker = { show() }
        show()
    }

    private fun pickRow(a: AppStyles.App, onClick: () -> Unit): View = LinearLayout(activity).apply {
        orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
        minimumHeight = dp(56)
        setPadding(dp(4), dp(6), dp(4), dp(6))
        isClickable = true; isFocusable = true
        background = activity.getDrawable(android.R.drawable.list_selector_background)
        setOnClickListener { onClick() }
        addView(appIcon(a.pkg))
        addView(texts(a.label, AppStyles.builtIn(a.pkg)), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        contentDescription = "${a.label}, ${AppStyles.builtIn(a.pkg)}"
    }

    companion object {
        const val ANOTHER = "Another app"
    }
}

/** A row with its [value] at the end, or under the title at a large font, where the title would break inside a word. */
internal fun LinearLayout.styleRow(ui: DevUi, title: String, value: String, onClick: () -> Unit): Unit = with(ui) {
    if (resources.configuration.fontScale > 1.3f) navRow(null, title, value, onClick = onClick) else valueRow(null, title, value, onClick = onClick)
}
