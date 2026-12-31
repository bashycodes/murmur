package dev.murmur.ui.settings

import android.content.Intent
import android.widget.LinearLayout
import dev.murmur.MurmurApp
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity

/** One settings page: its rows, under the top bar [SettingsActivity] draws. */
internal abstract class SettingsPage(val host: SettingsActivity, val ui: DevUi) {
    protected val app get() = MurmurApp.of(host)
    abstract val title: String
    open fun actions(): List<DevUi.TopAction> = emptyList()
    abstract fun build(col: LinearLayout)
    /** On every resume and after every [SettingsActivity.applyNow]: another screen may have changed what the page shows. */
    open fun refresh() {}
    open fun onPause() {}
    /** True: handled, the page stays. */
    open fun onBack(): Boolean = false
    open fun onResult(req: Int, result: Int, data: Intent?) {}
}
