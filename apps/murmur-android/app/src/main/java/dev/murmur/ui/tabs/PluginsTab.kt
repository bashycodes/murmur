package dev.murmur.ui.tabs

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import dev.murmur.R
import dev.murmur.ui.DevUi
import dev.murmur.ui.PluginsActivity
import dev.murmur.ui.PluginsList
import dev.murmur.ui.ShellTab

/** Plugins tab: [PluginsList] with "New plugin" as the FAB; import and export run in [PluginsActivity], which gets the file picker's answer. */
internal class PluginsTab(private val activity: Activity, private val ui: DevUi) : ShellTab {
    override val title = PluginsActivity.TITLE
    private val list by lazy { PluginsList(activity, ui) }
    private var view: View? = null

    override fun actions() = listOf(
        DevUi.TopAction(R.drawable.ic_scr_import, PluginsActivity.IMPORT) { activity.startActivity(PluginsActivity.transfer(activity, PluginsActivity.IMPORT)) },
        DevUi.TopAction(R.drawable.ic_scr_share, PluginsActivity.EXPORT) { activity.startActivity(PluginsActivity.transfer(activity, PluginsActivity.EXPORT)) },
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

    override fun onShow() = list.fill()
}
