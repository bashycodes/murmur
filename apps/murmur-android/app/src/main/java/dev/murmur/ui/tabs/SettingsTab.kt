package dev.murmur.ui.tabs

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.data.AppVersion
import dev.murmur.data.DevPages
import dev.murmur.data.DevSettingsForm
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.service.MurmurService
import dev.murmur.ui.CallsActivity
import dev.murmur.ui.DevUi
import dev.murmur.ui.EnginesActivity
import dev.murmur.ui.FunctionsPage
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.ShellTab
import dev.murmur.ui.settings.ServerCheck
import java.io.File

/** Settings tab: what is wrong with the setup, then one row per page with its current value. */
internal class SettingsTab(private val activity: Activity, private val ui: DevUi) : ShellTab {
    private val app get() = MurmurApp.of(activity)
    override val title = "Settings"
    private val check = ServerCheck(activity, ::refresh)
    private var view: View? = null
    private lateinit var warnings: TextView
    /** The rows that show a value, each with how to read it. */
    private val values = ArrayList<() -> Unit>()
    private val main = Handler(Looper.getMainLooper())
    /** The engine loads or reloads, and the bubble starts or stops, while the tab is open. */
    private val poll = object : Runnable {
        override fun run() { refresh(); main.postDelayed(this, 2_000) }
    }

    override fun createView(): View = view ?: ui.scrollColumn(ui.t.bg) { rows() }.first.also { view = it }

    private fun LinearLayout.rows(): Unit = with(ui) {
        warnings = callout("").apply { visibility = View.GONE; accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        card {
            for (f in listOf(Fn.SPEECH, Fn.CLEANUP, Fn.READ_ALOUD))
                row(f.title, { (Functions.engine(app.dev.load(), f) ?: Engine.OFF).label }) { activity.startActivity(FunctionsPage.intent(activity, f)) }
        }
        card {
            page(Page.LANGUAGE) {
                val s = app.settings.load()
                SettingsSummary.language(s, app.resolveLanguage(s, app.dictationGoesOffPhone()).language)
            }
            page(Page.STYLE)
            page(Page.BUBBLE) { if (MurmurService.running) "On" else "Off" }
            row("Call recordings") { activity.startActivity(Intent(activity, CallsActivity::class.java)) }
        }
        card {
            row(THEME, { SettingsActivity.THEMES.first { it.value == app.settings.load().theme }.title }) { pickTheme() }
            page(Page.PRIVACY)
            page(Page.ADVANCED)
            page(Page.ABOUT) { AppVersion.current.version }
        }
        // ux-2027: remove in WP8
        card {
            val functions = navRow(null, SettingsPages.TITLES.getValue(Page.FUNCTIONS)) { SettingsActivity.open(activity, Page.FUNCTIONS) }
            val engines = navRow(null, EnginesActivity.TITLE) { EnginesActivity.open(activity) }
            values += {
                val d = app.dev.load()
                functions.update(SettingsSummary.functions(d, app.serverModels(d)))
                engines.update(SettingsSummary.engines(d, app.functionsSetup(app.settings.load()), check.engineErrors(d)))
            }
        }
    }

    private fun DevUi.NavRow.update(text: String) { if (subtitle.text.toString() != text) setSubtitle(text) }

    private fun LinearLayout.page(p: Page, value: () -> String = { "" }) =
        row(SettingsPages.TITLES.getValue(p), value) { SettingsActivity.open(activity, p) }

    private fun LinearLayout.row(title: String, value: () -> String = { "" }, onClick: () -> Unit) = with(ui) {
        // Beside a value at a large font the title breaks inside a word: the value goes under it.
        if (activity.resources.configuration.fontScale > 1.3f) {
            val r = navRow(null, title, onClick = onClick)
            values += { r.update(value()) }
        } else {
            val r = valueRow(null, title, "", onClick = onClick)
            values += { value().let { if (r.value.text.toString() != it) r.set(it) } }
        }
    }

    override fun onShow() {
        main.removeCallbacks(poll)
        poll.run()
        check.checkServer()
        // The team dictionary may have changed on the server, or the server itself.
        app.team.refresh()
    }

    override fun onHide() = main.removeCallbacks(poll)

    /** Only touches a view whose text changed: TalkBack's place and the scroll stay put while polling. */
    private fun refresh() {
        for (v in values) v()
        val s = app.settings.load()
        fun name(path: String?) = path?.let { File(it).name }
        val w = SettingsSummary.warnings(s, parakeet = name(app.settings.parakeetPath), llm = name(app.settings.llmModelPath)) +
            listOfNotNull((app.engine.state.value as? EngineHolder.State.Failed)?.message) +
            DevPages.warningsFor(DevPages.Page.HUB, DevSettingsForm.validate(DevSettingsForm.Input.of(app.dev.load())).warnings).map { DevPages.NO_ENGINE }
        val text = w.joinToString("\n")
        if (warnings.text.toString() != text) warnings.text = text
        warnings.visibility = if (w.isEmpty()) View.GONE else View.VISIBLE
    }

    private fun pickTheme() {
        val themes = SettingsActivity.THEMES
        AlertDialog.Builder(activity).setTitle(THEME)
            .setSingleChoiceItems(
                themes.map { listOf(it.title, it.description).filter(String::isNotEmpty).joinToString(" · ") }.toTypedArray(),
                themes.indexOfFirst { it.value == app.settings.load().theme },
            ) { d, i ->
                d.dismiss()
                SettingsActivity.applySettings(activity) { copy(theme = themes[i].value) }
                refresh()
            }
            .setNegativeButton("Cancel", null).show()
    }

    companion object {
        const val THEME = "Theme"
    }
}
