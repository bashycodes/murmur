package dev.murmur.ui

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.Toast
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.AppVersion
import dev.murmur.data.ModelPages
import dev.murmur.data.SettingsPages
import dev.murmur.data.SetupChecklist
import dev.murmur.data.ShellPages
import dev.murmur.data.ShellPages.Extra
import dev.murmur.data.ShellPages.Tab
import dev.murmur.server.AppUpdates
import dev.murmur.service.MurmurService
import kotlin.concurrent.thread

/**
 * The app shell (launcher; AndroidHome / AndroidNav / AndroidDrawer.dc.html): top bar with the
 * menu button, the selected tab, bottom navigation (Home / Dictionary / Style / Snippets) and the
 * drawer (stats, engines, Settings / Permissions / Help, the features the design has no slot for, such as Plugins,
 * version). Back closes the drawer first.
 *
 * Tabs: [createTab] maps each [Tab] to an embedded [ShellTab] (Home, Dictionary, Style, Snippets);
 * [LaunchTab] remains for a destination that has to be its own activity.
 */
class MainActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    internal lateinit var frame: ShellFrame
        private set
    private val tabs = HashMap<Tab, ShellTab>()
    internal var current = Tab.HOME
        private set
    private val main = Handler(Looper.getMainLooper())
    private var shown: String? = null
    private var resumed = false
    private var backCallback: OnBackInvokedCallback? = null

    /** Re-check setup / engine state while the shell is in front (the Home notices follow it). */
    private val refresh = object : Runnable {
        override fun run() {
            val sig = signature()
            if (sig != shown) { shown = sig; updateNotices() }
            main.postDelayed(this, 2_000)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        frame = ShellFrame(this, ui, ::pick)
        frame.onDrawerChanged = ::drawerChanged
        window.decorView.setBackgroundColor(ui.t.bg)
        setContentView(frame.root)
        frame.root.requestApplyInsets()
        show(ShellPages.tabOf(savedInstanceState?.getString(STATE_TAB) ?: intent.getStringExtra(EXTRA_TAB)).takeIf { tab(it).launchIntent() == null } ?: Tab.HOME)
        backToSettings = savedInstanceState?.getBoolean(STATE_BACK_TO_SETTINGS) ?: intent.getBooleanExtra(EXTRA_BACK_TO_SETTINGS, false)
    }

    /** singleTask: [intent] with [EXTRA_TAB] (Settings → Writing style) brings the shell back on that tab. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.getStringExtra(EXTRA_TAB)?.let { pick(ShellPages.tabOf(it)) }
        backToSettings = intent.getBooleanExtra(EXTRA_BACK_TO_SETTINGS, false)
    }

    /**
     * Opened from Settings: singleTask cleared Settings off the task, so Back opens it again. Used once;
     * cleared when the shell is left ([onStop]) or the tab changes, except for a trip to Style per app.
     */
    private var backToSettings = false

    /** Set by the Style tab before it opens Style per app: the next [onStop] keeps [backToSettings]. */
    var keepBackToSettingsOnce = false

    override fun onStop() {
        if (!keepBackToSettingsOnce) backToSettings = false
        keepBackToSettingsOnce = false
        super.onStop()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(STATE_TAB, current.name)
        outState.putBoolean(STATE_BACK_TO_SETTINGS, backToSettings)
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        tab(current).onShow()
        shown = null
        refresh.run()
        app.updates.opened(updateScreen)
        if (frame.drawerOpen) fillDrawer()
        // D181: once after the upgrade from 1.x (the page marks it seen).
        if (app.settings.whatsNewPending) SettingsActivity.open(this, SettingsPages.Page.WHATS_NEW)
    }

    override fun onPause() {
        resumed = false
        main.removeCallbacks(refresh)
        app.updates.closed(updateScreen)
        tab(current).onHide()
        super.onPause()
    }

    override fun onDestroy() {
        backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
        super.onDestroy()
    }

    // ---- tabs ----

    /** The extension point: which [ShellTab] hosts each bottom-nav destination. */
    private fun createTab(t: Tab): ShellTab = when (t) {
        Tab.HOME -> HomeTab(this, ui)
        Tab.DICTIONARY -> dev.murmur.ui.tabs.DictionaryTab(this, ui)
        Tab.STYLE -> dev.murmur.ui.tabs.StyleTab(this, ui)
        Tab.SNIPPETS -> dev.murmur.ui.tabs.SnippetsTab(this, ui)
    }

    internal fun tab(t: Tab): ShellTab = tabs.getOrPut(t) { createTab(t) }

    private fun pick(t: Tab) {
        val st = tab(t)
        st.launchIntent()?.let { startActivity(it); return }
        if (t == current) return
        backToSettings = false
        if (resumed) tab(current).onHide()
        show(t)
        if (resumed) st.onShow()
    }

    private fun show(t: Tab) {
        current = t
        val st = tab(t)
        frame.select(t)
        frame.setTopBar(st.title, st.actions())
        frame.setContent(st.createView())
        if (t == Tab.HOME) updateNotices()
    }

    // ---- Home notices ----

    private fun signature() = listOf(
        PermissionsActivity.setupState(this), app.engine.state.value, app.engine.libraryState()::class.simpleName,
    ).joinToString("|") { if (it is EngineHolder.State.Ready) "ready" else it.toString() }

    private fun updateNotices() {
        val home = tabs[Tab.HOME] as? HomeTab ?: return
        val out = ArrayList<HomeTab.Notice>()
        val setup = PermissionsActivity.setupState(this)
        SetupChecklist.banner(setup)?.takeIf { it.blocking }?.let { b ->
            val (lead, text) = ShellPages.callout(b.text)
            out += HomeTab.Notice(lead, text.replace(" below.", " in Permissions."), onClick = ::openPermissions)
        }
        when (val lib = app.engine.libraryState()) {
            is NativeMurmurCore.LibraryState.Unavailable -> out += HomeTab.Notice(
                "Speech engine unavailable.",
                lib.message,
            ) { startActivity(SettingsActivity.intent(this)) }
            is NativeMurmurCore.LibraryState.Loaded -> NativeMurmurCore.capabilities()?.let { c ->
                // The app needs the phone engine and the server route (D123); tools/build-native.sh builds both.
                if (!c.local || !c.remote) out += HomeTab.Notice(
                    "Native library mismatch.",
                    "Rebuild it with tools/build-native.sh.",
                ) {}
            }
        }
        (app.engine.state.value as? EngineHolder.State.Failed)?.let { f ->
            out += HomeTab.Notice("Speech engine failed.", f.message) { openEngines() }
        }
        // D225: a phone with nothing set up yet, or one whose organization setup still misses its speech model.
        if (!app.engine.phoneSpeechReady()) app.org.view()?.let { v ->
            if (v.modelPending) out += HomeTab.Notice(FINISH_ORG, FINISH_ORG_TEXT) { startActivity(OrgSetupActivity.intent(this)) }
            else if (!app.dev.load().serverConfigured) out += HomeTab.Notice("${OrgSetupActivity.TITLE}.", OrgSetupActivity.SUBTITLE) { startActivity(OrgSetupActivity.intent(this)) }
        }
        // D121: optional, until some cleanup engine works or it is dismissed (no step for anyone).
        val ready = app.engine.state.value as? EngineHolder.State.Ready
        if (dev.murmur.data.CloudPage.showSetupCleanupCard(
                app.dev.setupCleanupDismissed, app.dev.load(),
                serverAi = app.engine.router()?.cleanupStatus()?.serverLlm == true,
                phoneAi = ready?.llm is dev.murmur.data.EnginePlan.LlmStatus.Loaded,
            )) out += HomeTab.Notice(SETUP_CLEANUP, SETUP_CLEANUP_TEXT, "Dismiss", { app.dev.setupCleanupDismissed = true; updateNotices() }) {
            EnginesActivity.open(this, dev.murmur.data.Functions.Engine.OWN_AI)
        }
        val update = app.updates.view
        if (update != AppUpdates.View.None) out += HomeTab.Notice(
            update.lead, update.text, update.button, { app.updates.press() },
            onClick = (update as? AppUpdates.View.Available)?.offer?.takeIf { it.notes.isNotEmpty() }?.let { o ->
                { ui.confirm("Murmur ${o.version}", o.notes.joinToString("\n\n"), AppUpdates.UPDATE, onYes = { app.updates.update() }) }
            },
        )
        home.setNotices(out)
    }

    // ---- app updates (D233) ----

    private val updateScreen = object : AppUpdates.Screen {
        override fun updateChanged(v: AppUpdates.View) {
            updateNotices()
            if (v is AppUpdates.View.Failed || v is AppUpdates.View.NotAllowed || v is AppUpdates.View.Waiting || v is AppUpdates.View.Unanswered) ui.announce("${v.lead} ${v.text}")
        }

        @Suppress("DEPRECATION")
        override fun askToInstall() = try {
            startActivityForResult(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", packageName, null)), REQ_INSTALLS)
        } catch (_: ActivityNotFoundException) {
            startActivityForResult(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)), REQ_INSTALLS)
        }

        override fun askMobileData(bytes: Long, yes: () -> Unit) {
            ui.confirm("Download ${ModelPages.size(bytes)}?", "This is mobile data or a limited connection.", "Download", onYes = yes)
        }

        override fun startActivity(intent: Intent) = this@MainActivity.startActivity(intent)
    }

    @Deprecated("platform Activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_INSTALLS) app.updates.answered()
    }

    // ---- drawer ----

    private fun drawerChanged(open: Boolean) {
        if (open) {
            fillDrawer()
            if (backCallback == null) backCallback = OnBackInvokedCallback { frame.closeDrawer() }.also {
                onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, it)
            }
        } else {
            backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
            backCallback = null
        }
    }

    /** Back closes the drawer first (when predictive back is off; [backCallback] when it is on). */
    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        when {
            frame.drawerOpen -> frame.closeDrawer()
            backToSettings -> { backToSettings = false; startActivity(SettingsActivity.intent(this)) }
            else -> @Suppress("DEPRECATION") super.onBackPressed()
        }
    }

    /** Close the drawer, then go. */
    private fun go(f: () -> Unit) { frame.closeDrawer(); f() }

    private fun fillDrawer(): Unit = with(ui) {
        val setup = PermissionsActivity.setupState(this@MainActivity)
        val dev = app.dev.load()
        val settings = app.settings.load()
        val (scroll, _) = scrollColumn(null, topDp = 24) {
            addView(tv(ShellPages.APP_NAME, TypeScale.TITLE, p.text, TypeScale.W_BOLD).apply {
                letterSpacing = TypeScale.TITLE_TRACKING
                setPadding(dp(8), 0, dp(8), dp(8))
                isAccessibilityHeading = true
            })
            val stats = statRow(listOf("–" to "words", "–" to "wpm", "–" to "day streak"))
            thread(name = "drawer-stats") {
                val s = runCatching { app.insights.summary() }.getOrNull() ?: return@thread
                runOnUiThread { ShellPages.stats(s).forEachIndexed { i, (n, u) -> stats.set(i, n, u) } }
            }
            val models = app.serverModels(dev)
            enginesCard(
                ShellPages.speechLine(dev, app.engine.phoneSpeechReady(settings), models),
                ShellPages.cleanupLine(dev, models, phoneAi = app.settings.llmModelPath != null),
            )
            card {
                navRow(R.drawable.ic_lw_settings, "Settings", chevron = false) { go { startActivity(SettingsActivity.intent(this@MainActivity)) } }
                // Re-read on every drawer open and on resume while open (fillDrawer), so a grant made in
                // system settings shows on return. The subtitle names what is missing.
                val rows = SetupChecklist.rows(setup)
                val perm = navRow(R.drawable.ic_lw_check, "Permissions", ShellPages.missing(rows), chevron = false) { go(::openPermissions) }
                ShellPages.toFix(rows)?.let { fix ->
                    (perm.view as LinearLayout).addView(badge(fix, DevUi.BadgeTone.WARNING))
                    perm.view.contentDescription = "Permissions, $fix: ${ShellPages.missing(rows)}"
                }
                navRow(R.drawable.ic_lw_help, "Help", chevron = false) {
                    go { openInBrowser(ShellPages.PROJECT_URL) }
                }
            }
            sectionLabel("More")
            card {
                for (e in Extra.entries) if (e == Extra.BUBBLE) bubbleRow() else navRow(EXTRA_ICONS.getValue(e), e.title, if (e == Extra.PLUGINS) PluginsActivity.summary(app.settings.voiceActions) else e.subtitle, chevron = false) { go { extra(e) } }
            }
            note(ShellPages.versionLine(AppVersion.current.version), p.muted, TypeScale.META).apply { setPadding(dp(8), dp(8), dp(8), 0) }
        }
        frame.drawerContent.removeAllViews()
        frame.drawerContent.addView(scroll, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    /** "ENGINES" card: speech + cleanup lines with their status dots; each line opens its own page ([ShellPages.EngineLine.page]). */
    private fun LinearLayout.enginesCard(vararg lines: ShellPages.EngineLine): Unit = with(ui) {
        val box = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(p.surface, 24)
            setPadding(dp(8), dp(16), dp(8), dp(8))
            addView(tv("Engines", TypeScale.SECTION, p.muted, TypeScale.W_SEMIBOLD).apply {
                isAllCaps = true; letterSpacing = TypeScale.SECTION_TRACKING
                setPadding(dp(12), 0, dp(12), 0)
                isAccessibilityHeading = true
            })
            for (l in lines) addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                background = ripple(rounded(p.surface, 16), 16)
                setPadding(dp(12), dp(8), dp(12), dp(8))
                isClickable = true; isFocusable = true
                minimumHeight = dp(48)
                setOnClickListener { go { startActivity(l.fn?.let { FunctionsPage.intent(this@MainActivity, it) } ?: SettingsActivity.intent(this@MainActivity, l.page)) } }
                addView(tv(l.label, TypeScale.META, p.muted))
                addView(LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
                    addView(dot(dotColor(l.dot)).apply { (layoutParams as LinearLayout.LayoutParams).marginEnd = dp(8) })
                    addView(tv(l.text, 16f, p.text, TypeScale.W_MEDIUM))
                })
                contentDescription = l.description
                for (i in 0 until childCount) getChildAt(i).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(2) })
        }
        addView(box, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(12); bottomMargin = dp(12) })
    }

    private fun dotColor(d: ShellPages.Dot) = when (d) {
        ShellPages.Dot.OK -> ui.t.dotOk
        ShellPages.Dot.CLOUD -> ui.t.dotWarn
        ShellPages.Dot.OFF -> ui.t.ink2
        ShellPages.Dot.BAD -> ui.t.danger
    }

    private fun openPermissions() = startActivity(PermissionsActivity.intent(this))

    /** Which engine runs speech to text is chosen on Settings → Functions. */
    private fun openEngines() = SettingsActivity.open(this, SettingsPages.Page.FUNCTIONS)

    private fun extra(e: Extra) {
        when (e) {
            Extra.NOTES -> startActivity(Intent(this, NotesActivity::class.java))
            Extra.INSIGHTS -> startActivity(Intent(this, InsightsActivity::class.java))
            Extra.HISTORY -> startActivity(Intent(this, HistoryActivity::class.java))
            Extra.CALLS -> startActivity(Intent(this, CallsActivity::class.java))
            Extra.PLUGINS -> startActivity(Intent(this, PluginsActivity::class.java))
            Extra.BUBBLE -> Unit
        }
    }

    /** UX A14: one switch for the bubble service (was Start / Stop rows); it stays open, as a switch should. */
    private fun LinearLayout.bubbleRow() = with(ui) {
        val row = toggleRow(Extra.BUBBLE.title, Extra.BUBBLE.subtitle, MurmurService.running)
        row.onChange { on ->
            if (!on) { if (MurmurService.running) runCatching { startService(Intent(this@MainActivity, MurmurService::class.java).setAction(MurmurService.ACTION_STOP)) } }
            else if (!startBubble()) row.isChecked = false
            // The service may still refuse to start (or stop slowly): show what really runs.
            else main.postDelayed({ if (row.isChecked != MurmurService.running) row.isChecked = MurmurService.running }, BUBBLE_CHECK_MS)
        }
    }

    private fun startBubble(): Boolean {
        if (!Settings.canDrawOverlays(this)) {
            Toast.makeText(this, "Allow Display over other apps first (Permissions).", Toast.LENGTH_LONG).show()
            return false
        }
        return runCatching { startForegroundService(Intent(this, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW)) }.isSuccess
    }

    companion object {
        private const val STATE_TAB = "tab"
        private const val BUBBLE_CHECK_MS = 1_500L
        private const val REQ_INSTALLS = 1
        const val EXTRA_TAB = "tab"
        const val EXTRA_BACK_TO_SETTINGS = "back_to_settings"
        private const val STATE_BACK_TO_SETTINGS = "back_to_settings"

        /** The shell on [tab]; [backToSettings]: Back reopens Settings. */
        fun intent(ctx: android.content.Context, tab: Tab, backToSettings: Boolean = false): Intent =
            Intent(ctx, MainActivity::class.java).putExtra(EXTRA_TAB, tab.name).putExtra(EXTRA_BACK_TO_SETTINGS, backToSettings)
        /** D121 Home card (lead, text). */
        const val SETUP_CLEANUP = "Set up AI cleanup."
        const val SETUP_CLEANUP_TEXT = "Optional: tidy dictations with the AI server."
        /** D225 Home card (lead, text). */
        const val FINISH_ORG = "Your speech model is missing."
        const val FINISH_ORG_TEXT = "Finish your organization's setup."
        private val EXTRA_ICONS = mapOf(
            Extra.NOTES to R.drawable.ic_scr_snippet, Extra.INSIGHTS to R.drawable.ic_scr_chart,
            Extra.HISTORY to R.drawable.ic_set_history, Extra.CALLS to R.drawable.ic_scr_file,
            Extra.PLUGINS to R.drawable.ic_lw_plugin_auto,
        )
    }
}
