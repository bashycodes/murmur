package dev.murmur.ui.tabs

import android.app.Activity
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.LinearLayout
import dev.murmur.MurmurApp
import dev.murmur.data.AppVersion
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.ui.CallsActivity
import dev.murmur.ui.DevUi
import dev.murmur.ui.EnginesActivity
import dev.murmur.ui.FunctionsPage
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.ShellTab
import dev.murmur.ui.settings.ServerCheck
import dev.murmur.ui.settings.ValueLine
import dev.murmur.ui.settings.bubbleValue
import dev.murmur.ui.settings.cantStart
import dev.murmur.ui.settings.valueLine

/** Settings tab: one row per page with its current value. */
internal class SettingsTab(private val activity: Activity, private val ui: DevUi) : ShellTab {
    private val app get() = MurmurApp.of(activity)
    override val title = "Settings"
    private val check = ServerCheck(activity, ::refresh)
    private var view: View? = null
    /** The rows that show a value, each with how to read it. */
    private val values = ArrayList<(Settings, DevSettings) -> Unit>()
    private lateinit var bubble: ValueLine
    private var setup = Functions.Setup()
    private val main = Handler(Looper.getMainLooper())
    /** The bubble starts, stops and comes back while the tab is open. The other rows change on their pages only. */
    private val poll = object : Runnable {
        override fun run() { bubble.show(bubbleValue(app)); main.postDelayed(this, POLL_MS) }
    }

    override fun createView(): View = view ?: ui.scrollColumn(ui.t.bg) { rows() }.first.also { view = it }

    private fun LinearLayout.rows(): Unit = with(ui) {
        card { for (f in listOf(Fn.SPEECH, Fn.CLEANUP, Fn.READ_ALOUD)) place(f) }
        card {
            page(Page.LANGUAGE) { s, _ -> SettingsPages.languageRows(s.language, emptyList(), null).first.last().second }
            page(Page.STYLE)
            bubble = page(Page.BUBBLE) { _, _ -> bubbleValue(app) }
            row("Call recordings") { activity.startActivity(Intent(activity, CallsActivity::class.java)) }
        }
        card {
            row(THEME, { s, _ -> SettingsActivity.THEMES.first { it.value == s.theme }.title }) { pickTheme() }
            page(Page.PRIVACY)
            page(Page.ADVANCED)
            page(Page.ABOUT) { _, _ -> AppVersion.current.version }
        }
        // Remove when Speech to text, AI cleanup and Read aloud hold everything these two lists do.
        card {
            val functions = navRow(null, SettingsPages.TITLES.getValue(Page.FUNCTIONS)) { SettingsActivity.open(activity, Page.FUNCTIONS) }
            val engines = navRow(null, EnginesActivity.TITLE) { EnginesActivity.open(activity) }
            values += { s, d ->
                functions.update(SettingsSummary.functions(d, app.serverModels(d)))
                engines.update(SettingsSummary.engines(d, setup, check.engineErrors(d)))
            }
        }
    }

    private fun DevUi.NavRow.update(text: String) { if (subtitle.text.toString() != text) setSubtitle(text) }

    /** Where [f] runs, or why it doesn't (About Murmur names the cause). */
    private fun LinearLayout.place(f: Fn) {
        val r = ui.valueLine(this, f.title) { activity.startActivity(FunctionsPage.intent(activity, f)) }
        values += { _, d ->
            val e = Functions.engine(d, f) ?: Engine.OFF
            val problem = cantStart(d, setup, f) ?: CANT_REACH.takeIf { e in check.engineErrors(d) }
            r.show(problem ?: e.label)
            r.value.setTextColor(if (problem != null) ui.p.danger else ui.p.muted)
            if (problem != null) r.view.contentDescription =
                "${f.title}, " + if (e.label in problem) problem else "${e.label}, ${problem.replaceFirstChar(Char::lowercase)}"
        }
    }

    private fun LinearLayout.page(p: Page, value: (Settings, DevSettings) -> String = { _, _ -> "" }) =
        row(SettingsPages.TITLES.getValue(p), value) { SettingsActivity.open(activity, p) }

    private fun LinearLayout.row(title: String, value: (Settings, DevSettings) -> String = { _, _ -> "" }, onClick: () -> Unit): ValueLine {
        val r = ui.valueLine(this, title, onClick = onClick)
        values += { s, d -> r.show(value(s, d)) }
        return r
    }

    override fun onShow() {
        refresh()
        main.removeCallbacks(poll)
        main.postDelayed(poll, POLL_MS)
        check.checkServer()
        // The team dictionary may have changed on the server, or the server itself.
        app.team.refresh()
    }

    override fun onHide() = main.removeCallbacks(poll)

    private fun refresh() {
        val s = app.settings.load()
        val d = app.dev.load()
        setup = app.functionsSetup(s)
        for (v in values) v(s, d)
    }

    private fun pickTheme() = ui.choose(THEME, SettingsActivity.THEMES, app.settings.load().theme) { t ->
        SettingsActivity.applyAndSay(activity) { copy(theme = t) }
        refresh()
    }

    companion object {
        const val THEME = "Theme"
        const val CANT_REACH = "Can't reach it"
        private const val POLL_MS = 2_000L
    }
}
