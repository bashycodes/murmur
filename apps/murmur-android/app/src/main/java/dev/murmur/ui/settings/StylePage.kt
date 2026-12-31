package dev.murmur.ui.settings

import android.widget.LinearLayout
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.AppStylesPage
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.tabs.StyleTab

/** The writing style of each group of apps ([StyleTab]). */
internal class StylePage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.STYLE)
    private val styles = StyleTab(host, ui)

    override fun build(col: LinearLayout) = styles.build(col)
    override fun refresh() = styles.refresh()
}

/** Which group an app is in, where that is not the built-in one (D27); opened from the app icons on [StylePage]. */
internal class AppGroupsPage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.APP_STYLES)
    private val list = AppStylesPage(host, ui) { f -> host.applyNow(f) }

    override fun build(col: LinearLayout) = list.render(col)
    override fun refresh() = list.refresh()
}
