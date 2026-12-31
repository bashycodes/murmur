package dev.murmur.ui.settings

import android.content.Intent
import android.os.SystemClock
import android.text.format.DateFormat
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import dev.murmur.R
import dev.murmur.assistant.Assistant
import dev.murmur.bubble.BubbleStatus
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.data.SetupChecklist.Item
import dev.murmur.service.MurmurService
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.SetupEntry
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import java.util.Date

/** The bubble: on, off or away for a while, how it shows, when it stops by itself, and the pages about it. */
internal class BubblePage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.BUBBLE)
    private lateinit var notices: LinearLayout
    private var noticed = false to false
    private lateinit var bubble: DevUi.ToggleRow
    private lateinit var hide: Button
    private lateinit var hideBox: View
    private lateinit var anywhere: DevUi.ToggleRow
    private lateinit var assistant: DevUi.ValueRow
    private lateinit var apps: DevUi.ValueRow
    private var watching: Job? = null
    private var askedAt = 0L

    override fun build(col: LinearLayout): Unit = with(ui) {
        val s = app.settings.load()
        notices = col.item {}
        noticed = false to false
        col.card {
            item {
                bubble = toggleRow("Show the bubble", "", app.bubbleStatus.value.running)
                bubble.onChange(::show)
                hideBox = item {
                    setPadding(dp(16), 0, dp(16), dp(10))
                    hide = action(HIDE) {
                        val away = app.bubbleStatus.value.snoozedUntilMs != null
                        tell(if (away) MurmurService.ACTION_UNSNOOZE else MurmurService.ACTION_SNOOZE)
                    }
                }
            }
        }
        col.card {
            anywhere = toggleRow("Show without a text field", "", s.bubbleEverywhere)
            anywhere.onChange { on -> host.applyNow { copy(bubbleEverywhere = on) } }
            sliderRow(
                "Size", "",
                min = Settings.BUBBLE_SIZE_PERCENT.first, max = Settings.BUBBLE_SIZE_PERCENT.last,
                step = Settings.BUBBLE_SIZE_STEP_PERCENT,
                value = SettingsSummary.bubbleSizePercent(s.bubbleScale),
            ) { "$it%" }.onChange { pct -> host.applyNow { copy(bubbleScale = Settings.bubbleScaleOf(pct / 100f)) } }
            toggleRow("Show words as I speak", "Uses more battery", s.livePreview)
                .onChange { on -> host.applyNow { copy(livePreview = on) } }
            item { silence(s) }
        }
        col.card {
            navRow(null, HoldPage.TITLE) { SettingsActivity.open(host, Page.HOLD) }
            // D172: the system's assistant choice is the opt-in; this row only opens it.
            assistant = valueRow(null, Assistant.ROW, "") { openAssistantSettings() }
            apps = valueRow(null, HiddenAppsPage.TITLE, "") { SettingsActivity.open(host, Page.APPS) }
        }
    }

    /** What keeps the bubble from working well, each only while it is true, with the button that ends it. */
    private fun notice(stopped: Boolean, silent: Boolean) = with(ui) {
        if (noticed == stopped to silent) return
        noticed = stopped to silent
        notices.removeAllViews()
        if (stopped || silent) notices.card {
            if (stopped) actionLine("Android may stop Murmur in the background.", "Fix" to { SetupEntry.keepRunning(host, ui) })
            if (silent) actionLine("Notifications are off.", "Allow" to {
                askedAt = SystemClock.elapsedRealtime()
                SetupEntry.act(host, Item.NOTIFICATIONS)
            })
        }.apply { setPadding(paddingLeft, dp(8), paddingRight, paddingBottom) }
    }

    /** A stored silence off the slider's 0.1 s steps (1.234 s) is kept until the slider moves: it rounds the display only. */
    private fun LinearLayout.silence(s: Settings) = with(ui) {
        // What the switch turns back on: the stored silence, else the recommended one.
        var lastOn = if (s.endpointSilenceMs > 0) s.endpointSilenceMs else Settings.RECOMMENDED_ENDPOINT_SILENCE_MS
        val auto = toggleRow("Stop when I go quiet", "", s.endpointSilenceMs > 0)
        val after = sliderRow("After", "", Settings.ENDPOINT_RANGE_MS.first, Settings.ENDPOINT_RANGE_MS.last, SILENCE_STEP_MS, lastOn) { "${SettingsSummary.seconds(it)} s" }
        after.row.setPaddingRelative(dp(36), after.row.paddingTop, after.row.paddingEnd, after.row.paddingBottom)
        after.row.visibility = if (auto.isChecked) View.VISIBLE else View.GONE
        auto.onChange { on ->
            after.row.visibility = if (on) View.VISIBLE else View.GONE
            host.applyNow { copy(endpointSilenceMs = if (on) lastOn else 0) }
        }
        after.onChange { ms -> lastOn = ms; host.applyNow { copy(endpointSilenceMs = ms) } }
    }

    override fun refresh() {
        val s = app.settings.load()
        val state = SetupEntry.state(host)
        notice(stopped = !state.batteryExempt, silent = !state.notifications)
        // Back at once and still off: Android no longer asks, only its own page can allow them.
        if (!state.notifications && askedAt > 0 && SystemClock.elapsedRealtime() - askedAt < NOT_ASKED_MS) SetupEntry.openFirst(
            host, Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, host.packageName),
        )
        askedAt = 0
        anywhere.setDescription(if (s.shrinkBubble && s.shrinkToDot) "A small dot" else "A small bubble")
        assistant.set(if (Assistant.held(host)) "On" else Assistant.OFF)
        apps.set(s.userDenylist.size.let { if (it == 0) "None" else "$it" })
        // A shake, the time or the notification can bring it back while this page is open.
        if (watching == null) watching = MainScope().launch { app.bubbleStatus.collect(::draw) }
    }

    override fun onPause() { watching?.cancel(); watching = null }

    private fun draw(b: BubbleStatus) {
        bubble.isChecked = b.running
        bubble.setDescription(b.snoozedUntilMs?.let { "Hidden until ${DateFormat.getTimeFormat(host).format(Date(it))}" }.orEmpty())
        hide.text = if (b.snoozedUntilMs != null) MurmurService.SHOW_NOW else HIDE
        // What asks for a repair has to stay on screen.
        hideBox.visibility = if (b.running && (!b.repair || b.snoozedUntilMs != null)) View.VISIBLE else View.GONE
    }

    private fun tell(action: String) { runCatching { host.startService(Intent(host, MurmurService::class.java).setAction(action)) } }

    private fun show(on: Boolean) {
        // The switch also follows the service ([draw]): nothing to do then.
        if (on == app.bubbleStatus.value.running) return
        if (!on) tell(MurmurService.ACTION_STOP)
        else if (!start()) { bubble.isChecked = false; return }
        // The service may still refuse to start (or be slow): show what really runs.
        bubble.row.postDelayed({ bubble.isChecked = app.bubbleStatus.value.running }, CHECK_MS)
    }

    private fun start(): Boolean {
        if (!android.provider.Settings.canDrawOverlays(host)) {
            host.startActivity(SetupEntry.finishIntent(host))
            return false
        }
        return runCatching { host.startForegroundService(Intent(host, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW)) }.isSuccess
    }

    private fun openAssistantSettings() {
        runCatching { host.startActivity(Assistant.settingsIntent()) }.recoverCatching { host.startActivity(Assistant.defaultAppsIntent()) }
    }

    private companion object {
        const val HIDE = "Hide for 15 minutes"
        const val CHECK_MS = 1_500L
        const val NOT_ASKED_MS = 1_000L
        /** The slider's range is 0.3 to 10 s ([Settings.ENDPOINT_RANGE_MS]). */
        const val SILENCE_STEP_MS = 100
    }
}
