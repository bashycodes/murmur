package dev.murmur.ui.settings

import android.content.Intent
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.R
import dev.murmur.assistant.Assistant
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.data.SetupChecklist
import dev.murmur.data.ShellPages
import dev.murmur.service.MurmurService
import dev.murmur.ui.DevUi
import dev.murmur.ui.PermissionsActivity
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.SetupEntry

/** The bubble: on or off, where and how big it shows, when it stops by itself, and the pages about it. */
internal class BubblePage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.BUBBLE)
    private lateinit var bubble: DevUi.ToggleRow
    private lateinit var assistant: DevUi.NavRow
    private lateinit var apps: DevUi.NavRow
    private lateinit var permissions: DevUi.NavRow

    override fun build(col: LinearLayout): Unit = with(ui) {
        val s = app.settings.load()
        col.card {
            bubble = toggleRow("Bubble", "Shown over other apps", MurmurService.running)
            bubble.onChange(::show)
        }
        col.card {
            choiceRows(
                listOf(
                    DevUi.Choice(true, "Everywhere", "Over any app; with no text field, a small dot"),
                    DevUi.Choice(false, "In text fields", "Only while the keyboard is open"),
                ),
                s.bubbleEverywhere,
            ) { v -> host.applyNow { copy(bubbleEverywhere = v) } }
            sliderRow(
                "Bubble size", "",
                min = Settings.BUBBLE_SIZE_PERCENT.first, max = Settings.BUBBLE_SIZE_PERCENT.last,
                step = Settings.BUBBLE_SIZE_STEP_PERCENT,
                value = SettingsSummary.bubbleSizePercent(s.bubbleScale),
            ) { "$it%" }.onChange { pct -> host.applyNow { copy(bubbleScale = Settings.bubbleScaleOf(pct / 100f)) } }
            toggleRow("Live preview", "Shows words as you speak", s.livePreview)
                .onChange { on -> host.applyNow { copy(livePreview = on) } }
        }
        col.silence(s)
        col.card {
            navRow(null, SettingsPages.TITLES.getValue(Page.HOLD)) { SettingsActivity.open(host, Page.HOLD) }
            // D172: the system's assistant choice is the opt-in; this row only opens it.
            assistant = navRow(null, Assistant.ROW, endIcon = R.drawable.ic_lw_external) { openAssistantSettings() }
            apps = navRow(null, SettingsPages.TITLES.getValue(Page.APPS)) { SettingsActivity.open(host, Page.APPS) }
            permissions = navRow(null, "Permissions") { host.startActivity(PermissionsActivity.intent(host)) }
        }
    }

    /** A stored silence off the slider's 0.1 s steps (1.234 s) is kept until the slider moves: it rounds the display only. */
    private fun LinearLayout.silence(s: Settings) = with(ui) {
        // What the switch turns back on: the stored silence, else the recommended one.
        var lastOn = if (s.endpointSilenceMs > 0) s.endpointSilenceMs else Settings.RECOMMENDED_ENDPOINT_SILENCE_MS
        card {
            val auto = toggleRow("Stop by itself after silence", "", s.endpointSilenceMs > 0)
            val after = sliderRow("After", "", Settings.ENDPOINT_RANGE_MS.first, Settings.ENDPOINT_RANGE_MS.last, SILENCE_STEP_MS, lastOn) { "${SettingsSummary.seconds(it)} s" }
            after.row.visibility = if (auto.isChecked) android.view.View.VISIBLE else android.view.View.GONE
            auto.onChange { on ->
                after.row.visibility = if (on) android.view.View.VISIBLE else android.view.View.GONE
                host.applyNow { copy(endpointSilenceMs = if (on) lastOn else 0) }
            }
            after.onChange { ms -> lastOn = ms; host.applyNow { copy(endpointSilenceMs = ms) } }
        }
    }

    override fun refresh() {
        bubble.isChecked = MurmurService.running
        assistant.setSubtitle(if (Assistant.held(host)) Assistant.ON else Assistant.OFF)
        apps.setSubtitle(SettingsSummary.apps(app.settings.load()))
        permissions.setSubtitle(ShellPages.missing(SetupChecklist.rows(SetupEntry.state(host))))
    }

    private fun show(on: Boolean) {
        // The switch also follows the service ([refresh]): nothing to do then.
        if (on == MurmurService.running) return
        if (!on) runCatching { host.startService(Intent(host, MurmurService::class.java).setAction(MurmurService.ACTION_STOP)) }
        else if (!start()) { bubble.isChecked = false; return }
        // The service may still refuse to start (or be slow): show what really runs.
        bubble.row.postDelayed({ bubble.isChecked = MurmurService.running }, CHECK_MS)
    }

    private fun start(): Boolean {
        if (!android.provider.Settings.canDrawOverlays(host)) {
            Toast.makeText(host, "Allow Display over other apps first (Permissions).", Toast.LENGTH_LONG).show()
            return false
        }
        return runCatching { host.startForegroundService(Intent(host, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW)) }.isSuccess
    }

    private fun openAssistantSettings() {
        runCatching { host.startActivity(Assistant.settingsIntent()) }.recoverCatching { host.startActivity(Assistant.defaultAppsIntent()) }
    }

    private companion object {
        const val CHECK_MS = 1_500L
        /** The slider's range is 0.3 to 10 s ([Settings.ENDPOINT_RANGE_MS]). */
        const val SILENCE_STEP_MS = 100
    }
}
