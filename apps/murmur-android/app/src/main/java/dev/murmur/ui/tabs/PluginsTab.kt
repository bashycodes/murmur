package dev.murmur.ui.tabs

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import dev.murmur.R
import dev.murmur.ui.DevUi
import dev.murmur.ui.MainActivity
import dev.murmur.ui.PluginEditorActivity
import dev.murmur.ui.PluginsActivity
import dev.murmur.ui.PluginsList
import dev.murmur.ui.ShellTab

/** Plugins tab: [PluginsList] with "Add a plugin" as the FAB and its ⋮ in the top bar. */
internal class PluginsTab(private val activity: Activity, private val ui: DevUi) : ShellTab {
    override val title = PluginsActivity.TITLE
    private val list by lazy { PluginsList(activity, ui) }
    private var view: View? = null

    override fun actions() = listOf(
        DevUi.TopAction(R.drawable.ic_lw_more, PluginEditorActivity.MORE) { list.menu((activity as MainActivity).frame.topBar!!.actions.single()) },
    )

    override fun createView(): View = view ?: with(ui) {
        val (scroll, col) = scrollColumn(t.bg) { addView(list.view) }
        // Room under the last row so the FAB never covers it.
        col.setPadding(col.paddingLeft, col.paddingTop, col.paddingRight, dp(96))
        FrameLayout(activity).apply {
            addView(scroll, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            addView(fab(R.drawable.ic_lw_plus, PluginsActivity.NEW) { list.pickTemplate() })
        }
    }.also { view = it }

    override fun onShow() = list.load()
}
