package dev.murmur.ui.settings

import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.widget.LinearLayout
import dev.murmur.core.CleanupLevel
import dev.murmur.data.Functions.Fn
import dev.murmur.data.LanguageDefault
import dev.murmur.data.LlmOutcome
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.service.SpeechPlayer
import dev.murmur.ui.DevUi
import dev.murmur.ui.FunctionsPage
import dev.murmur.ui.SettingsActivity
import kotlin.math.roundToInt

/** One function's page: its engine and its options ([FunctionsPage]), then the rest of its settings (D193); without a function, the list. */
internal class FunctionPageHost(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    private val fn = FunctionsPage.fnOf(host.intent)
    override val title = fn?.title ?: SettingsPages.TITLES.getValue(Page.FUNCTIONS)
    private val engine = FunctionsPage(
        host, ui, update = { f -> host.applyNow(f) }, pickTranslateTo = host::pickTranslateTo, translateName = host::translateName, fn = fn,
    )
    /** The rows below the engine that follow what is stored. */
    private var below: () -> Unit = {}
    private val main = Handler(Looper.getMainLooper())
    /** A model loads, or a key or address is saved elsewhere, while the page is open. */
    private val poll = object : Runnable {
        override fun run() { engine.refresh(); main.postDelayed(this, 2_000) }
    }

    override fun build(col: LinearLayout) {
        engine.render(col)
        when (fn) {
            Fn.CLEANUP -> col.cleanupSections()
            Fn.READ_ALOUD -> col.readAloudSections()
            else -> Unit
        }
    }

    override fun refresh() {
        below()
        main.removeCallbacks(poll)
        poll.run()
    }

    override fun onPause() = main.removeCallbacks(poll)

    private fun LinearLayout.cleanupSections() = with(ui) {
        val s = app.settings.load()
        sectionLabel("STRENGTH")
        lateinit var strength: DevUi.ChoiceGroup<CleanupLevel>
        card {
            strength = choiceRows(
                listOf(
                    DevUi.Choice(CleanupLevel.LIGHT, "Light", "Punctuation and fillers"),
                    DevUi.Choice(CleanupLevel.MEDIUM, "Medium"),
                    DevUi.Choice(CleanupLevel.HIGH, "High", "Rewrite for clarity"),
                ),
                SettingsPages.shownStrength(s.cleanup),
            ) { l -> host.applyNow { copy(cleanup = l) } }
        }
        // One limit for every engine, the cloud's own limits included.
        sectionLabel("GIVE UP AFTER")
        card {
            choiceRows(
                // Plus a stored one that is none of these (an organization's, D225).
                (Settings.GIVE_UP_AFTER_MS + s.llmTimeoutMs).distinct().sorted().map { DevUi.Choice(it, "${LlmOutcome.seconds(it)} seconds") },
                s.llmTimeoutMs, onPick = host::saveGiveUpAfter,
            )
        }
        lateinit var translate: DevUi.NavRow
        card { translate = navRow(null, "Translate into") { host.pickTranslateTo { refresh() } } }
        below = {
            strength.isEnabled = app.settings.load().llmEnabled || app.dev.load().effective().offPhoneCleanup
            translate.setSubtitle(host.translateName(app.settings.load().translateTo))
        }
    }

    private fun LinearLayout.readAloudSections() = with(ui) {
        sectionLabel("READING")
        card {
            sliderRow(
                "Reading speed", "",
                min = 50, max = 200, step = 25, value = (SpeechPlayer.rate(app.settings.load().readAloudSpeed) * 100).roundToInt(),
            ) { SettingsSummary.speed(it / 100f) }
                .onChange { pct -> host.applyNow { copy(readAloudSpeed = pct / 100f) } }
        }
        sectionLabel("VOICE PER LANGUAGE")
        val rows = card { }
        var labels = emptyMap<String, String>()
        below = {
            rows.removeAllViews()
            val s = app.settings.load()
            for (lang in SettingsPages.readAloudLanguages(s, app.keyboardLanguages())) {
                val v = s.readAloudVoices[lang]
                rows.navRow(null, LanguageDefault.name(lang), v?.let { labels[it] ?: it } ?: "Automatic") { openVoice(lang) }
            }
        }
        SpeechPlayer.installedVoices(host) { if (!host.isDestroyed) { labels = SpeechPlayer.labels(it); below() } }
    }

    private fun openVoice(lang: String) =
        host.startActivity(SettingsActivity.intent(host, Page.VOICE).putExtra(SettingsActivity.EXTRA_LANG, lang))
}
