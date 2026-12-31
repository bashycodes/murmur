package dev.murmur.ui.settings

import android.widget.LinearLayout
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
    private lateinit var keepBoth: DevUi.ToggleRow
    private lateinit var keepWarm: DevUi.ToggleRow

    override fun build(col: LinearLayout): Unit = with(ui) {
        val s = app.settings.load()
        col.card {
            stepperRow("Longest dictation", 1, 20, s.capMinutes, { "$it min" }) { m -> host.applyNow { copy(capMinutes = m) } }
        }
        // One limit for every engine, the cloud's own limits included.
        col.sectionLabel("GIVE UP AFTER")
        col.card {
            choiceRows(
                // Plus a stored one that is none of these (an organization's, D225).
                (Settings.GIVE_UP_AFTER_MS + s.llmTimeoutMs).distinct().sorted().map { DevUi.Choice(it, "${LlmOutcome.seconds(it)} seconds") },
                s.llmTimeoutMs, onPick = host::saveGiveUpAfter,
            )
        }
        col.card {
            lateinit var dot: DevUi.ToggleRow
            toggleRow("Shrink bubble", "After 5 s without use", s.shrinkBubble)
                .onChange { on -> dot.isEnabled = on; host.applyNow { copy(shrinkBubble = on) } }
            dot = toggleRow("Shrink to a dot", "Instead of a smaller bubble", s.shrinkToDot, enabled = s.shrinkBubble)
                .also { it.onChange { on -> host.applyNow { copy(shrinkToDot = on) } } }
            toggleRow("Shake to restore", "Brings a snoozed or hidden bubble back", s.shakeToReveal)
                .onChange { on -> host.applyNow { copy(shakeToReveal = on) } }
        }
        col.card {
            // D54: applies at the next dictation (it reloads once then).
            keepBoth = toggleRow("Keep both languages loaded", "", s.keepBothLanguages)
            keepBoth.onChange { on -> host.applyNow { copy(keepBothLanguages = on) } }
            keepWarm = toggleRow("Keep loaded while the server is used", "Faster switch, more memory", app.dev.load().keepLocalWarm)
            keepWarm.onChange { on ->
                if (on == app.dev.load().keepLocalWarm) return@onChange
                app.dev.save(app.dev.load().copy(keepLocalWarm = on))
                app.engine.applyDevSettings(app.dev.load())
            }
        }
    }

    override fun refresh() {
        val s = app.settings.load()
        keepBoth.isChecked = s.keepBothLanguages
        keepBoth.setDescription(SettingsSummary.keepBothLanguages(app.engine.hebrewModel() != null, app.engine.defaultModelInstalled(s)))
        keepWarm.isChecked = app.dev.load().keepLocalWarm
    }
}
