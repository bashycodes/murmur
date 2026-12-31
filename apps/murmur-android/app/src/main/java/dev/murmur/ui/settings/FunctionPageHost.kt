package dev.murmur.ui.settings

import android.app.Activity
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.LinearLayout
import dev.murmur.core.CleanupLevel
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.LanguageDefault
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.server.PhoneModels
import dev.murmur.service.SpeechPlayer
import dev.murmur.ui.DevUi
import dev.murmur.ui.FunctionsPage
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.namedValue
import java.util.Locale
import kotlin.math.roundToInt

/** One job's page: where it runs and its model ([FunctionsPage]), then the rest of its settings; without a job, the list. */
internal class FunctionPageHost(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    private val fn = FunctionsPage.fnOf(host.intent)
    override val title = fn?.title ?: SettingsPages.TITLES.getValue(Page.FUNCTIONS)
    /** The rows below the place that follow what is stored. */
    private var below: () -> Unit = {}
    private val place = FunctionsPage(host, ui, update = { f -> host.applyNow(f) }, fn = fn, onChange = { below() })
    private val main = Handler(Looper.getMainLooper())
    /** A model loads, or a key or address is saved elsewhere, while the page is open. */
    private val poll = object : Runnable {
        override fun run() { place.refresh(); main.postDelayed(this, 2_000) }
    }

    override fun build(col: LinearLayout) {
        place.render(col)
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

    override fun onResult(req: Int, result: Int, data: Intent?) = place.onResult(req, result == Activity.RESULT_OK)

    private fun LinearLayout.cleanupSections() = with(ui) {
        val label = sectionLabel("STRENGTH")
        val strength = card {
            choiceRows(
                listOf(
                    DevUi.Choice(CleanupLevel.LIGHT, "Light", "Punctuation and fillers"),
                    DevUi.Choice(CleanupLevel.MEDIUM, "Medium"),
                    DevUi.Choice(CleanupLevel.HIGH, "High", "Rewrite for clarity"),
                ),
                SettingsPages.shownStrength(app.settings.load().cleanup),
            ) { l -> host.applyNow { copy(cleanup = l) } }
        }
        val rows = card { }
        var shown: List<String>? = null
        below = {
            val d = app.dev.load()
            val on = Functions.engine(d, Fn.CLEANUP).let { it != null && it != Engine.OFF }
            for (v in listOf(label, strength)) v.visibility = if (on) View.VISIBLE else View.GONE
            // They run by themselves, so they stay while AI cleanup is off.
            val jobs = listOf(Fn.TRANSLATE, Fn.COMMANDS)
            val now = listOf(translateInto(app.settings.load().translateTo)) + jobs.map { (Functions.engine(d, it) ?: Engine.OFF).label }
            if (now != shown) {
                shown = now
                rows.removeAllViews()
                namedValue(rows, "Translate into", now[0]) { pickTranslateInto() }
                jobs.forEachIndexed { i, f -> namedValue(rows, f.title, now[i + 1]) { host.startActivity(FunctionsPage.intent(host, f)) } }
            }
        }
    }

    private fun translateInto(code: String) = if (code.isEmpty()) "Automatic" else LanguageDefault.name(code)

    /** The languages as the Language page orders them: the person's own first. */
    private fun pickTranslateInto() {
        val now = app.settings.load().translateTo
        val l = SettingsPages.languageRows(now, app.keyboardLanguages(), Locale.getDefault().language)
        val codes = (l.first + l.rest).filter { it.first.isNotEmpty() && it.first != Settings.LANGUAGE_AUTO }
        ui.choose(
            "Translate into", listOf(DevUi.Choice("", "Automatic", "Your other keyboard language")) + codes.map { DevUi.Choice(it.first, it.second) }, now,
        ) { code -> host.applyNow { copy(translateTo = code) } }
    }

    private fun LinearLayout.readAloudSections() = with(ui) {
        card {
            sliderRow(
                "Speed", "",
                min = 50, max = 200, step = 25, value = (SpeechPlayer.rate(app.settings.load().readAloudSpeed) * 100).roundToInt(),
            ) { SettingsSummary.speed(it / 100f) }
                .onChange { pct -> host.applyNow { copy(readAloudSpeed = pct / 100f) } }
        }
        val rows = card { }
        var labels = emptyMap<String, String>()
        var shown: List<Pair<String, String>>? = null
        below = {
            // The phone's own voices: a server that can't read a text leaves it to them.
            val saved = app.settings.load().readAloudVoices
            val now = (PhoneModels.languages(app) + saved.keys).map { Settings.voiceLanguage(Locale.forLanguageTag(it)) }.distinct()
                .map { lang -> lang to (saved[lang]?.let { labels[it] ?: it } ?: "Automatic") }
            if (now != shown) {
                shown = now
                rows.removeAllViews()
                for ((lang, voice) in now) namedValue(rows, "${LanguageDefault.name(lang)} voice", voice) { openVoice(lang) }
            }
        }
        SpeechPlayer.installedVoices(host) { if (!host.isDestroyed) { labels = SpeechPlayer.labels(it); below() } }
    }

    private fun openVoice(lang: String) =
        host.startActivity(SettingsActivity.intent(host, Page.VOICE).putExtra(SettingsActivity.EXTRA_LANG, lang))
}
