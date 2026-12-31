package dev.murmur.ui

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import dev.murmur.MurmurApp
import dev.murmur.data.ShellPages
import dev.murmur.data.ShellPages.Tab
import dev.murmur.server.AppUpdates
import dev.murmur.ui.tabs.DictionaryTab
import dev.murmur.ui.tabs.PluginsTab
import dev.murmur.ui.tabs.SettingsTab

/**
 * The app shell (launcher; AndroidHome / AndroidNav.dc.html): the selected tab under its top bar, over the
 * bottom navigation (Home / Dictionary / Plugins / Settings). Back goes to Home first, then leaves.
 */
class MainActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    internal lateinit var frame: ShellFrame
        private set
    private val tabs = HashMap<Tab, ShellTab>()
    internal var current = Tab.HOME
        private set
    private var resumed = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        frame = ShellFrame(this, ui, ::pick)
        window.decorView.setBackgroundColor(ui.t.bg)
        setContentView(frame.root)
        frame.root.requestApplyInsets()
        show(ShellPages.tabOf(savedInstanceState?.getString(STATE_TAB) ?: intent.getStringExtra(EXTRA_TAB)))
    }

    /** singleTask: [intent] with [EXTRA_TAB] brings the shell back on that tab. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.getStringExtra(EXTRA_TAB)?.let { pick(ShellPages.tabOf(it)) }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(STATE_TAB, current.name)
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        tab(current).onShow()
        app.updates.opened(updateScreen)
        if (app.settings.whatsNewPending) app.settings.whatsNewPending = false
        // D239: over Home until it is done; also after a tap on the icon, which closed it (singleTask).
        if (app.settings.firstRun.isNotEmpty()) startActivity(FirstRunActivity.intent(this))
    }

    override fun onPause() {
        resumed = false
        app.updates.closed(updateScreen)
        tab(current).onHide()
        super.onPause()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        @Suppress("DEPRECATION")
        if (current != Tab.HOME) pick(Tab.HOME) else super.onBackPressed()
    }

    // ---- tabs ----

    private fun createTab(t: Tab): ShellTab = when (t) {
        Tab.HOME -> HomeTab(this, ui)
        Tab.DICTIONARY -> DictionaryTab(this, ui)
        Tab.PLUGINS -> PluginsTab(this, ui)
        Tab.SETTINGS -> SettingsTab(this, ui)
    }

    internal fun tab(t: Tab): ShellTab = tabs.getOrPut(t) { createTab(t) }

    private fun pick(t: Tab) {
        if (t == current) return
        if (resumed) tab(current).onHide()
        show(t)
        if (resumed) tab(t).onShow()
    }

    private fun show(t: Tab) {
        current = t
        val st = tab(t)
        frame.select(t)
        frame.setTopBar(st.title, st.actions())
        frame.setContent(st.createView())
    }

    // ---- app updates (D233) ----

    private val updateScreen = object : AppUpdates.Screen {
        override fun updateChanged(v: AppUpdates.View) {
            (tabs[Tab.HOME] as? HomeTab)?.problems?.update()
            if (v is AppUpdates.View.Failed || v is AppUpdates.View.NotAllowed || v is AppUpdates.View.Waiting || v is AppUpdates.View.Unanswered) ui.announce("${v.lead} ${v.text}")
        }

        @Suppress("DEPRECATION")
        override fun askToInstall() = try {
            startActivityForResult(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", packageName, null)), REQ_INSTALLS)
        } catch (_: ActivityNotFoundException) {
            startActivityForResult(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)), REQ_INSTALLS)
        }

        override fun askMobileData(bytes: Long, yes: () -> Unit) = ui.askMobileData(bytes, yes)

        override fun startActivity(intent: Intent) = this@MainActivity.startActivity(intent)
    }

    @Deprecated("platform Activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_INSTALLS) app.updates.answered()
    }

    companion object {
        private const val STATE_TAB = "tab"
        private const val REQ_INSTALLS = 1
        const val EXTRA_TAB = "tab"

        /** The shell on [tab]. */
        fun intent(ctx: Context, tab: Tab): Intent = Intent(ctx, MainActivity::class.java).putExtra(EXTRA_TAB, tab.name)
        /** D225 Home card (lead, text). */
        const val FINISH_ORG = "Your speech model is missing."
        const val FINISH_ORG_TEXT = "Finish your organization's setup."
    }
}
