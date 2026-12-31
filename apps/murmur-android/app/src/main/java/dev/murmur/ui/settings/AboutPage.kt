package dev.murmur.ui.settings

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.view.View
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.R
import dev.murmur.data.AppVersion
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.data.ShellPages
import dev.murmur.ui.DevUi
import dev.murmur.ui.DeveloperActivity
import dev.murmur.ui.InsightsActivity
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.openInBrowser

/** The version, Insights, help, and what a bug report needs. */
internal class AboutPage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.ABOUT)
    private lateinit var debug: DevUi.ToggleRow

    override fun build(col: LinearLayout): Unit = with(ui) {
        col.card {
            // UX A26: a tap shows / hides the build hash; a long press copies the line for bug reports.
            val build = AppVersion.current
            infoRow(ShellPages.APP_NAME, build.versionLabel()).apply {
                setTextIsSelectable(false)
                val v = this
                (parent as View).apply {
                    background = ripple(null); isClickable = true; isFocusable = true; isLongClickable = true
                    setOnClickListener { v.text = if (v.text == build.label()) build.versionLabel() else build.label() }
                    setOnLongClickListener {
                        host.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(ShellPages.APP_NAME, build.label()))
                        Toast.makeText(host, "Copied", Toast.LENGTH_SHORT).show()
                        true
                    }
                }
            }
        }
        col.card {
            navRow(null, "Insights", "Words, speed, streaks and top apps") { host.startActivity(Intent(host, InsightsActivity::class.java)) }
            navRow(null, "Help", endIcon = R.drawable.ic_lw_external) { host.openInBrowser(ShellPages.PROJECT_URL) }
            navRow(null, ShellPages.SOURCE_TITLE, endIcon = R.drawable.ic_lw_external) { host.openInBrowser(ShellPages.PROJECT_URL) }
                .view.contentDescription = ShellPages.SOURCE_DESCRIPTION
        }
        col.card {
            debug = toggleRow("Debug log", SettingsSummary.DEBUG_LOG_DESC, app.dev.debugLog)
            debug.onChange { on -> if (on != app.dev.debugLog) app.dev.debugLog = on }
            navRow(null, "Server & diagnostics", "Engine test, debug log, Mock engine") { host.startActivity(Intent(host, DeveloperActivity::class.java)) }
        }
    }

    override fun refresh() { debug.isChecked = app.dev.debugLog }
}
