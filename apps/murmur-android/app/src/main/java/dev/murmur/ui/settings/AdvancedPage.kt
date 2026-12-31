package dev.murmur.ui.settings

import android.view.View
import android.widget.LinearLayout
import dev.murmur.BuildConfig
import dev.murmur.data.LlmOutcome
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity

/** Limits, how the resting bubble looks, and which speech models stay in memory. */
internal class AdvancedPage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.ADVANCED)
    private lateinit var giveUp: ValueLine
    private lateinit var resting: ValueLine
    private lateinit var keepBoth: DevUi.ToggleRow
    private lateinit var keepWarm: DevUi.ToggleRow
    private lateinit var warmUndo: LinearLayout
    private lateinit var mock: DevUi.ToggleRow

    override fun build(col: LinearLayout): Unit = with(ui) {
        val s = app.settings.load()
        col.card {
            stepperRow("Longest dictation", 1, 20, s.capMinutes, { "$it min" }) { m -> host.applyNow { copy(capMinutes = m) } }
            giveUp = valueLine(this, GIVE_UP) { pickGiveUp() }
            resting = valueLine(this, RESTING) { pickResting() }
            toggleRow("Shake to bring it back", "", s.shakeToReveal).onChange { on -> host.applyNow { copy(shakeToReveal = on) } }
            // D54: applies at the next dictation (it reloads once then).
            keepBoth = rare(toggleRow("Keep both languages loaded", "", s.keepBothLanguages))
            keepBoth.onChange { on -> host.applyNow { copy(keepBothLanguages = on) } }
            keepWarm = rare(toggleRow(KEEP_WARM, "Uses more memory. Dictation can start on this phone while it loads.", app.dev.load().keepLocalWarm))
            keepWarm.onChange(::warm)
            warmUndo = item { visibility = View.GONE }
            mock = rare(toggleRow("Mock engine", "Inserts a fixed sentence, for tests without a model", s.mockEngine))
            mock.onChange { on -> host.applyNow { copy(mockEngine = on) } }
        }
        refresh()
    }

    /** A row for few phones: out of sight until [refresh] finds a reason ([once]). */
    private fun rare(r: DevUi.ToggleRow) = r.also { it.row.visibility = View.GONE }

    /** [now], or it was since the page opened: in the intent, so that turning the phone keeps it. */
    private fun once(row: String, now: Boolean): Boolean {
        if (now) host.intent.putExtra(row, true)
        return host.intent.getBooleanExtra(row, false)
    }

    override fun refresh() {
        val s = app.settings.load()
        giveUp.show(seconds(s.llmTimeoutMs))
        resting.show(restingOf(s).title)
        keepBoth.isChecked = s.keepBothLanguages
        val two = app.engine.hebrewModel() != null && app.engine.defaultModelInstalled(s)
        keepBoth.setDescription(SettingsSummary.keepBothLanguages(two, two))
        if (once("keep_both", two || s.keepBothLanguages)) keepBoth.row.visibility = View.VISIBLE
        val warm = app.dev.load().keepLocalWarm
        keepWarm.isChecked = warm
        // On for everyone: only who turned it off sees it, and can take back turning it on.
        val undo = once("keep_warm", !warm) && warm
        keepWarm.row.visibility = if (warm) View.GONE else View.VISIBLE
        warmUndo.visibility = if (undo) View.VISIBLE else View.GONE
        if (!undo) warmUndo.removeAllViews()
        else if (warmUndo.childCount == 0) with(ui) { warmUndo.actionLine("The phone's model stays loaded.", "Undo" to { warm(false) }) }
        mock.isChecked = s.mockEngine
        if (once("mock", BuildConfig.DEBUG || s.mockEngine)) mock.row.visibility = View.VISIBLE
    }

    private fun warm(on: Boolean) {
        if (on == app.dev.load().keepLocalWarm) return
        app.dev.save(app.dev.load().copy(keepLocalWarm = on))
        app.engine.applyDevSettings(app.dev.load())
        refresh()
    }

    private fun seconds(ms: Long) = "${LlmOutcome.seconds(ms)} s"

    /** One limit for every place, the cloud's own limits included. A stored one that is none of these stays (an organization's, D225). */
    private fun pickGiveUp() = app.settings.load().llmTimeoutMs.let { old ->
        ui.choose(GIVE_UP, (Settings.GIVE_UP_AFTER_MS + old).distinct().sorted().map { DevUi.Choice(it, seconds(it)) }, old, host::saveGiveUpAfter)
    }

    private enum class Resting(val title: String) { DOT("Small dot"), SMALL("Small bubble"), FULL("Full size") }

    private fun restingOf(s: Settings) = if (!s.shrinkBubble) Resting.FULL else if (s.shrinkToDot) Resting.DOT else Resting.SMALL

    private fun pickResting() = ui.choose(RESTING, Resting.entries.map { DevUi.Choice(it, it.title) }, restingOf(app.settings.load())) { r ->
        // Full size keeps the stored dot: it also decides the look without a text field.
        host.applyNow { if (r == Resting.FULL) copy(shrinkBubble = false) else copy(shrinkBubble = true, shrinkToDot = r == Resting.DOT) }
    }

    companion object {
        const val GIVE_UP = "Give up on AI cleanup after"
        const val RESTING = "Resting bubble"
        const val KEEP_WARM = "Keep the phone's model loaded"
    }
}
