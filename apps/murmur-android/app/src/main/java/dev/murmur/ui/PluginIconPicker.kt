package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.res.ColorStateList
import android.view.ViewGroup
import android.widget.GridLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.ScrollView

/** D191: the plugin editor's icon picker, a search field over a grid of [PluginIcons] (the dialog's "None" clears it). */
object PluginIconPicker {
    const val NONE = "None"

    /** The Icon row's value: the icon's name ("edit note"); "None" for none or an id this build doesn't have. */
    fun label(id: String): String = if (PluginIcons.res(id) != null) id.replace('_', ' ') else NONE

    /** The ids for [query], in list order: each word must start a word of the id ("do not" finds do_not_disturb_on). */
    fun matches(query: String): List<String> {
        val q = query.lowercase().split(' ', '_').filter { it.isNotBlank() }
        return PluginIcons.ALL.keys.filter { id -> id.split('_').let { w -> q.all { x -> w.any { it.startsWith(x) } } } }
    }

    /** Opens the picker; [onPick] gets the chosen id, "" for None. Returns the dialog (tests draw it). */
    internal fun show(activity: Activity, ui: DevUi, current: String, onPick: (String) -> Unit): AlertDialog = with(ui) {
        lateinit var dialog: AlertDialog
        val grid = GridLayout(activity).apply { columnCount = 5 }
        fun fill(query: String) {
            grid.removeAllViews()
            for (id in matches(query)) grid.addView(ImageButton(activity).apply {
                setImageResource(PluginIcons.ALL.getValue(id))
                imageTintList = ColorStateList.valueOf(p.text)
                background = if (id == current) outlined(p.surface, 12, p.text) else ripple(null, 12)
                contentDescription = label(id)
                tooltipText = label(id)
                isSelected = id == current
                setPadding(dp(10), dp(10), dp(10), dp(10))
                setOnClickListener { dialog.dismiss(); onPick(id) }
            }, GridLayout.LayoutParams().apply { width = dp(48); height = dp(48) })
        }
        val body = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(8), dp(16), 0)
            searchField("Search icons") { fill(it) }
            addView(ScrollView(activity).apply { addView(grid) }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(360)))
        }
        fill("")
        dialog = AlertDialog.Builder(activity)
            .setTitle("Icon")
            .setView(body)
            .setNeutralButton(NONE) { _, _ -> onPick("") }
            .setNegativeButton("Cancel", null)
            .show()
        dialog
    }
}
