package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.drawable.Drawable
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.CheckBox
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.assistant.Assistant
import dev.murmur.core.AsrEngine
import dev.murmur.core.HealthReport
import dev.murmur.data.AppStyles
import dev.murmur.data.AppTheme
import dev.murmur.data.Backup
import dev.murmur.data.BackupIo
import dev.murmur.data.Carousel
import dev.murmur.data.CloudUsage
import dev.murmur.data.DevPages
import dev.murmur.data.DevSettingsForm
import dev.murmur.data.LanguageDefault
import dev.murmur.data.OpenRouter
import dev.murmur.data.Retention
import dev.murmur.data.RetryLogic
import dev.murmur.data.ServerHealth
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.data.ShellPages
import dev.murmur.data.WhatsNew
import dev.murmur.data.serverModelNames
import dev.murmur.policy.PolicyLists
import dev.murmur.service.SpeechPlayer
import java.io.File
import kotlin.concurrent.thread
import kotlin.math.roundToInt

/**
 * Settings (docs/design/app-design/AndroidSettings.dc.html) as a hub + focused sub-pages, one
 * activity instance per page ([EXTRA_PAGE]), each under the design's 64 dp top bar (back, title):
 *   hub       General (language, writing style (opens the Style tab), style per app, Bubble & Carousel, excluded apps, timing, plugins), Engines &
 *             functions (D193: Engines with the Murmur server's state from the router's health probe;
 *             Functions), Data & privacy (keep history, learn from my edits, debug log), back up &
 *             restore, Server & diagnostics, About (version, build on tap; source on GitHub).
 *             Warnings sit in a callout at the top.
 *   language  dictation language, auto-format
 *   app_styles  per-app bucket overrides (D27): app list + "Add app" picker, from the Style tab
 *   functions the list of functions; with [FunctionsPage.EXTRA_FN] one function's page: its engine,
 *             its options and (D193) the rest of its settings, formerly their own pages: AI cleanup's
 *             strength and give up after, Read aloud's speed and voice per language
 *   timing    hands-free stop after silence (switch + seconds slider), session limit (stepper)
 *   bubble    "Bubble & Carousel" (D168): what the wheel shows and its order, Translate into, the bubble's look
 *   voice     one language's offline voices with a play-sample button ([EXTRA_LANG]), from Functions › Read aloud
 *   apps      excluded apps: the built-in banking list, then a searchable list of launcher apps
 *   history   retention (asks before deleting)
 * The design's "Bubble opacity" and "Use what's on screen" rows are left out: no such settings.
 * Save rule ([SettingsPages]): every change applies at once, then a short "Saved".
 */
class SettingsActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private lateinit var page: Page
    private val refreshers = ArrayList<() -> Unit>()
    /** Hub warnings callout: the engine loads / reloads while the page is open, so it is polled. */
    private var status: (() -> Unit)? = null
    /** The Voice page's play-sample player, stopped when the page is left (onPause). */
    private var sampler: SpeechPlayer? = null
    /** The router's last server health probe (Murmur server row, Speech to text, AI cleanup's Engines). */
    private var health: HealthReport? = null
    private var checking = false
    private val main = Handler(Looper.getMainLooper())
    private val poll = object : Runnable {
        override fun run() { status?.invoke(); main.postDelayed(this, 2_000) }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        page = intent.getStringExtra(EXTRA_PAGE)?.let { n -> Page.entries.firstOrNull { it.name == n } } ?: Page.HUB
        ui = DevUi(this)
        title = if (page == Page.VOICE) "${LanguageDefault.name(voiceLang())} voice" else FunctionsPage.fnOf(intent)?.title ?: SettingsPages.TITLES.getValue(page)
        when (page) {
            Page.HUB -> renderHub()
            Page.LANGUAGE -> renderLanguage()
            Page.APP_STYLES -> renderAppStyles()
            Page.TIMING -> renderTiming()
            Page.BUBBLE -> renderBubble()
            Page.VOICE -> renderVoice()
            Page.APPS -> renderApps()
            Page.HISTORY -> renderHistory()
            Page.FUNCTIONS -> renderFunctions()
            Page.WHATS_NEW -> renderWhatsNew()
        }
    }

    override fun onResume() {
        super.onResume()
        // A sub-page, the model import or Developer settings may have changed things meanwhile.
        refresh()
        if (status != null) poll.run()
        if (page == Page.HUB) checkServer()
        // The team dictionary may have changed on the server, or the server itself (Murmur server).
        if (page == Page.HUB) app.team.refresh()
    }

    override fun onDestroy() {
        main.removeCallbacks(showSaved)
        super.onDestroy()
    }

    override fun onPause() {
        main.removeCallbacks(poll)
        sampler?.stop()
        super.onPause()
    }

    private fun refresh() { for (r in refreshers) r() }

    private fun open(p: Page) = open(this, p)

    private fun fileName(path: String?) = path?.let { File(it).name }

    /** This page's column under the top bar (back, title), which stays put while the column scrolls. */
    private fun page(build: LinearLayout.() -> Unit): LinearLayout = with(ui) {
        screen(header = { topBar(title.toString(), DevUi.TopNav.BACK, onNav = ::onBack) }, build = build)
    }

    private fun onBack() = finish()

    // ---- apply at once (switches, choices) ----

    /** Writes the whole [Settings] from what is stored now with [f] applied, then its effects, then "Saved". */
    private fun applyNow(f: Settings.() -> Settings) {
        if (!applySettings(this, f)) return
        refresh()
        status?.invoke()
        saved()
    }

    private var savedToast: Toast? = null
    private val showSaved = Runnable { savedToast?.cancel(); savedToast = Toast.makeText(this, SAVED, Toast.LENGTH_SHORT).also { it.show() } }

    /** One short "Saved" once a burst of changes (a slider drag) settles. */
    private fun saved() { main.removeCallbacks(showSaved); main.postDelayed(showSaved, SAVED_DELAY_MS) }

    /**
     * The Murmur server's state: the newer of the shared probe ([MurmurApp.serverHealth]: Test connection,
     * a server save in Engines) and the router's own health when recent, else one probe of the saved
     * config (off the main thread; a few bytes over your LAN / VPN). A shared probe shows at once,
     * also while the router is still reopening after a save.
     */
    private fun checkServer() {
        val d = app.dev.load()
        // Also when only AI cleanup uses the server (its Engines row shows this state too).
        val used = d.allowServer || d.cleanupOn(dev.murmur.data.DevSettings.CleanupRoute.SERVER)
        if (!used || !d.serverConfigured || checking) return
        val e = d.effective()
        val shared = app.serverHealth.fresh(e, System.currentTimeMillis())
        shared?.let { health = it.report }
        val r = app.engine.router()
        if (r == null) { refreshServer(); return }
        checking = true
        refreshServer()
        thread(name = "settings-health") {
            var p = app.serverHealth.latest(e, runCatching { r.routeStatus().health }.getOrNull())
            if (ServerHealth.needsProbe(p, System.currentTimeMillis())) {
                runCatching { r.probeSaved() }.getOrNull()?.let { h ->
                    val now = System.currentTimeMillis()
                    p = ServerHealth.Probe(h, now)
                    // probeSaved reaches the router's config: share it only while that is still the saved one.
                    if (app.engine.router() === r && ServerHealth.sameServer(app.dev.load().effective(), e)) app.serverHealth.record(e, h, now)
                }
            }
            runOnUiThread {
                checking = false
                p?.let { health = it.report }
                if (alive()) refreshServer()
            }
        }
    }

    private fun refreshServer() = refresh()

    // =====================================================================================
    // Hub (AndroidSettings.dc.html)
    // =====================================================================================

    /** A row in a card of its own (the design's General rows). */
    private fun LinearLayout.rowCard(title: String, onClick: () -> Unit): DevUi.NavRow = with(ui) {
        lateinit var r: DevUi.NavRow
        card { r = navRow(null, title, onClick = onClick) }
        r
    }

    private fun renderHub() = with(ui) {
        page {
            val warn = callout("").apply { visibility = View.GONE; accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
            status = {
                val s = app.settings.load()
                val w = SettingsSummary.warnings(
                    s, parakeet = fileName(app.settings.parakeetPath), llm = fileName(app.settings.llmModelPath),
                ) + listOfNotNull((app.engine.state.value as? EngineHolder.State.Failed)?.message) +
                    DevPages.warningsFor(DevPages.Page.HUB, DevSettingsForm.validate(DevSettingsForm.Input.of(app.dev.load())).warnings).map { DevPages.NO_ENGINE }
                // Only touch the view when it changed (TalkBack / scroll position stay put while polling).
                val t = w.joinToString("\n")
                if (warn.text.toString() != t) warn.text = t
                warn.visibility = if (w.isEmpty()) View.GONE else View.VISIBLE
            }

            sectionLabel("General")
            val language = rowCard(SettingsPages.TITLES.getValue(Page.LANGUAGE)) { open(Page.LANGUAGE) }
            // UX A22: the Style tab is the one place to pick styles.
            val style = rowCard("Style") { startActivity(MainActivity.intent(this@SettingsActivity, ShellPages.Tab.STYLE, backToSettings = true)) }
            val appStyles = rowCard(SettingsPages.TITLES.getValue(Page.APP_STYLES)) { open(Page.APP_STYLES) }
            val bubble = rowCard(SettingsPages.TITLES.getValue(Page.BUBBLE)) { open(Page.BUBBLE) }
            val apps = rowCard(SettingsPages.TITLES.getValue(Page.APPS)) { open(Page.APPS) }
            val timing = rowCard(SettingsPages.TITLES.getValue(Page.TIMING)) { open(Page.TIMING) }
            val plugins = rowCard(PluginsActivity.TITLE) { startActivity(Intent(this@SettingsActivity, PluginsActivity::class.java)) }

            // D172: the system's assistant choice is the opt-in; this row only opens it.
            sectionLabel(Assistant.TITLE)
            lateinit var assistant: DevUi.NavRow
            card {
                assistant = navRow(null, Assistant.ROW, endIcon = R.drawable.ic_lw_external) { openAssistantSettings() }
                expandRow(null, Assistant.HOW, "") {
                    for (step in Assistant.STEPS) addView(tv(step, TypeScale.SUB, p.text).apply { setPadding(dp(20), dp(2), dp(20), dp(2)) })
                    Assistant.sideKeyIntent(packageManager)?.let { i ->
                        addView(outlinedButton(Assistant.SIDE_KEY_BUTTON) { runCatching { startActivity(i) }.onFailure { openAssistantSettings() } },
                            LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { setMargins(dp(20), dp(10), dp(20), 0) })
                    }
                }
            }

            sectionLabel("Theme")
            card {
                choiceRows(
                    listOf(
                        DevUi.Choice(AppTheme.DARK, "Dark"),
                        DevUi.Choice(AppTheme.LIGHT, "Light"),
                        DevUi.Choice(AppTheme.SYSTEM, "System", "Follows the phone's dark theme setting"),
                    ),
                    app.settings.load().theme,
                ) { t -> applyNow { copy(theme = t) } }
            }

            // D193: where things run (Engines) and what runs where (Functions), in one group.
            sectionLabel(ENGINES_AND_FUNCTIONS)
            lateinit var engines: DevUi.NavRow
            lateinit var functions: DevUi.NavRow
            card {
                engines = navRow(null, EnginesActivity.TITLE) { EnginesActivity.open(this@SettingsActivity) }
                functions = navRow(null, SettingsPages.TITLES.getValue(Page.FUNCTIONS)) { open(Page.FUNCTIONS) }
            }

            sectionLabel("Data & privacy")
            lateinit var history: DevUi.NavRow
            lateinit var debug: DevUi.ToggleRow
            card {
                history = navRow(null, "Keep history") { open(Page.HISTORY) }
                toggleRow(
                    "Learn from my edits",
                    "Suggest words you correct after dictating",
                    app.settings.load().learnFromEdits,
                ).onChange { on -> applyNow { copy(learnFromEdits = on) } }
                debug = toggleRow("Debug log", SettingsSummary.DEBUG_LOG_DESC, app.dev.debugLog)
                debug.onChange { on -> app.dev.debugLog = on }
            }

            refreshers += {
                val s = app.settings.load()
                val d = app.dev.load()
                language.setSubtitle(SettingsSummary.language(s, app.effectiveLanguage(s)))
                style.setSubtitle(dev.murmur.data.WritingStyle.summary(s))
                appStyles.setSubtitle(appStylesSummary(s.appBuckets.size))
                bubble.setSubtitle(SettingsSummary.bubble(s, carouselItems()))
                apps.setSubtitle(SettingsSummary.apps(s))
                timing.setSubtitle(SettingsSummary.timing(s))
                plugins.setSubtitle(PluginsActivity.summary(app.settings.voiceActions))
                assistant.setSubtitle(if (Assistant.held(this@SettingsActivity)) Assistant.ON else Assistant.OFF)
                functions.setSubtitle(SettingsSummary.functions(d, app.serverModels(d)))
                engines.setSubtitle(
                    "Murmur server: " + SettingsSummary.serverUse(d, health, checking) + "\n" +
                        SettingsSummary.cloud(d, app.cloudKeys.has(OpenRouter.ID), CloudUsage.decode(app.engine.router()?.cloudUsageJson() ?: app.dev.cloudUsageJson)),
                )
                history.setSubtitle(SettingsSummary.keepHistory(s.retention))
                if (debug.isChecked != app.dev.debugLog) debug.isChecked = app.dev.debugLog
            }

            sectionLabel("Back up & restore")
            card {
                navRow(R.drawable.ic_scr_share, "Export all data", "Notes, History, Dictionary, Insights and settings in one file", chevron = false) { exportBackup() }
                navRow(R.drawable.ic_scr_import, "Restore from a backup", "Replaces this app's data with a backup file", chevron = false) { pickBackup() }
            }
            note(Backup.SECRETS_NOTE)

            sectionLabel("Advanced")
            card {
                navRow(null, "Server & diagnostics", "Engine test, debug log, Mock engine") {
                    startActivity(Intent(this@SettingsActivity, DeveloperActivity::class.java))
                }
            }

            sectionLabel("About")
            card {
                // UX A26: a tap shows / hides the build hash; a long press copies the line for bug reports.
                val build = dev.murmur.data.AppVersion.current
                infoRow(ShellPages.APP_NAME, build.versionLabel()).apply {
                    setTextIsSelectable(false)
                    val v = this
                    (parent as View).apply {
                        background = ripple(null); isClickable = true; isFocusable = true; isLongClickable = true
                        setOnClickListener { v.text = if (v.text == build.label()) build.versionLabel() else build.label() }
                        setOnLongClickListener {
                            getSystemService(android.content.ClipboardManager::class.java)?.setPrimaryClip(android.content.ClipData.newPlainText(ShellPages.APP_NAME, build.label()))
                            Toast.makeText(this@SettingsActivity, "Copied", Toast.LENGTH_SHORT).show()
                            true
                        }
                    }
                }
                navRow(null, WhatsNew.TITLE) { open(Page.WHATS_NEW) }
                navRow(null, ShellPages.SOURCE_TITLE, endIcon = R.drawable.ic_lw_external) {
                    openInBrowser(ShellPages.PROJECT_URL)
                }.view.contentDescription = ShellPages.SOURCE_DESCRIPTION
            }
        }
    }

    /** "Style per app" row: "Built-in list only", "1 app moved to another group". */
    private fun appStylesSummary(n: Int) = when (n) { 0 -> "Built-in list only"; 1 -> "1 app moved to another group"; else -> "$n apps moved to another group" }

    private fun openAssistantSettings() {
        runCatching { startActivity(Assistant.settingsIntent()) }.recoverCatching { startActivity(Assistant.defaultAppsIntent()) }
    }

    // =====================================================================================
    // Functions (D178)
    // =====================================================================================

    private fun renderFunctions() {
        val fn = FunctionsPage.fnOf(intent)
        val fp = FunctionsPage(this, ui, update = { f -> applyNow(f) }, pickTranslateTo = ::pickTranslateTo, translateName = ::translateName, fn = fn)
        val col = page { }
        fp.render(col)
        // D193: the rest of the function's settings, formerly its own page.
        when (fn) {
            dev.murmur.data.Functions.Fn.CLEANUP -> col.cleanupSections()
            dev.murmur.data.Functions.Fn.READ_ALOUD -> col.readAloudSections()
            else -> Unit
        }
        refreshers += fp::refresh
        // A model loads, or a key or address is saved elsewhere, while the page is open.
        status = fp::refresh
    }

    // =====================================================================================
    // What's new in Murmur 2.0 (D181): once after the upgrade, then from About
    // =====================================================================================

    private fun renderWhatsNew() = with(ui) {
        app.settings.whatsNewPending = false
        page {
            card {
                for (item in WhatsNew.Item.entries) navRow(null, item.title, item.body) {
                    when (item) {
                        WhatsNew.Item.ENGINES -> EnginesActivity.open(this@SettingsActivity)
                        WhatsNew.Item.FUNCTIONS -> open(Page.FUNCTIONS)
                        WhatsNew.Item.CAROUSEL -> open(Page.BUBBLE)
                        WhatsNew.Item.PLUGINS -> startActivity(Intent(this@SettingsActivity, PluginsActivity::class.java))
                        WhatsNew.Item.ASSISTANT -> runCatching { startActivity(Assistant.settingsIntent()) }
                            .recoverCatching { startActivity(Assistant.defaultAppsIntent()) }
                            .onFailure { Toast.makeText(this@SettingsActivity, WhatsNew.NO_ASSISTANT_SETTINGS, Toast.LENGTH_LONG).show() }
                    }
                }
            }
            note(WhatsNew.KEPT)
            addView(filledButton("Got it") { finish() })
        }
    }

    // =====================================================================================
    // Back up & restore (SAF: the user picks the file; no storage permission)
    // =====================================================================================

    @Suppress("DEPRECATION")
    private fun exportBackup() = startActivityForResult(
        Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/json")
            .putExtra(Intent.EXTRA_TITLE, Backup.fileName(java.time.LocalDate.now())),
        REQ_BACKUP_EXPORT,
    )

    @Suppress("DEPRECATION")
    private fun pickBackup() = startActivityForResult(
        Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), REQ_BACKUP_IMPORT,
    )

    @Deprecated("platform Activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val uri = data?.data ?: return
        if (resultCode != RESULT_OK) return
        when (requestCode) {
            REQ_BACKUP_EXPORT -> writeBackup(uri)
            REQ_BACKUP_IMPORT -> readBackup(uri)
        }
    }

    private fun alive() = !isFinishing && !isDestroyed

    private fun writeBackup(uri: android.net.Uri) {
        Toast.makeText(this, "Exporting…", Toast.LENGTH_SHORT).show()
        thread(name = "backup-export") {
            val r = runCatching {
                val json = BackupIo(app).export()
                contentResolver.openOutputStream(uri, "wt")!!.use { it.write(json.toByteArray(Charsets.UTF_8)) }
            }
            runOnUiThread {
                val msg = r.fold({ "Backup saved. API keys and the server token are not in it." }, { "Export failed: ${it.message}" })
                Toast.makeText(this, msg, Toast.LENGTH_LONG).show()
            }
        }
    }

    /** Parse and check the whole file first; nothing is written until the user confirms. */
    private fun readBackup(uri: android.net.Uri) {
        thread(name = "backup-read") {
            val parsed = runCatching {
                contentResolver.openInputStream(uri)!!.use { input ->
                    val bytes = input.readNBytes(Backup.MAX_BYTES + 1)
                    if (bytes.size > Backup.MAX_BYTES) Backup.Parsed.Rejected("This file is too large to be a Murmur backup.")
                    else Backup.decode(bytes.toString(Charsets.UTF_8))
                }
            }.getOrElse { Backup.Parsed.Rejected("Couldn't read the file: ${it.message}") }
            runOnUiThread { if (alive()) confirmRestore(parsed) }
        }
    }

    private fun confirmRestore(p: Backup.Parsed) {
        when (p) {
            is Backup.Parsed.Rejected -> AlertDialog.Builder(this)
                .setTitle("Can't restore this file")
                .setMessage(p.reason + "\n\nNothing was changed.")
                .setPositiveButton("OK", null)
                .show()
            is Backup.Parsed.Ok -> AlertDialog.Builder(this)
                .setTitle("Replace your data with this backup?")
                .setMessage(
                    Backup.summary(p.meta, p.data).joinToString("\n") +
                        "\n\nThis replaces your data and can't be undone. " + Backup.SECRETS_NOTE,
                )
                .setNegativeButton("Cancel", null)
                .setPositiveButton("Replace") { _, _ -> restore(p.data) }
                .show()
        }
    }

    private fun restore(d: Backup.Data) {
        Toast.makeText(this, "Restoring…", Toast.LENGTH_SHORT).show()
        thread(name = "backup-restore") {
            val r = runCatching { BackupIo(app).restore(d) }
            runOnUiThread {
                if (r.isSuccess) {
                    Toast.makeText(this, "Restored. Enter your API keys again if you use them.", Toast.LENGTH_LONG).show()
                    // The backup's theme (or the kept System of an older one) applies now, not at the next start.
                    ThemeMode.apply(this, app.settings.load().theme)
                    if (alive()) recreate()
                } else if (alive()) {
                    AlertDialog.Builder(this)
                        .setTitle("Restore failed")
                        .setMessage("${r.exceptionOrNull()?.message}\n\nPart of your data may already be restored. The backup file is unchanged: restore it again to finish.")
                        .setPositiveButton("OK", null)
                        .show()
                }
            }
        }
    }

    // =====================================================================================
    // Language
    // =====================================================================================

    private fun renderLanguage() = with(ui) {
        val s = app.settings.load()
        val phone = java.util.Locale.getDefault().getDisplayLanguage(java.util.Locale.ENGLISH)
        page {
            sectionLabel("FORMATTING")
            card {
                toggleRow("Auto-format", "Punctuation, fillers and spoken corrections", s.spokenCleanup)
                    .onChange { on -> applyNow { copy(spokenCleanup = on) } }
            }
            sectionLabel("DICTATION LANGUAGE")
            val effective = note("")
            card {
                val choices = SettingsPages.languageChoices(s.language, phone, app.keyboardLanguage()).map { (code, name) ->
                    DevUi.Choice(
                        code, name,
                        when (code) {
                            Settings.LANGUAGE_AUTO -> "Detected from your speech"
                            Settings.LANGUAGE_KEYBOARD -> "Follows your keyboard's language"
                            Settings.LANGUAGE_UNSET -> "If the speech model supports it, else Automatic"
                            else -> ""
                        },
                    )
                }
                choiceRows(choices, s.language) { code -> applyNow { copy(language = code) } }
            }
            val hebrew = note("")
            refreshers += {
                val n = app.settings.load()
                val r = app.resolveLanguage(n, app.dictationGoesOffPhone())
                val eff = r.language
                effective.text = "Next dictation: " + LanguageDefault.label(n.language, eff, r.source)
                val h = SettingsPages.hebrewNote(eff, app.engine.hebrewModel()?.second?.label)
                hebrew.text = h.orEmpty()
                hebrew.visibility = if (h == null) View.GONE else View.VISIBLE
            }
        }
        refresh()
    }

    // =====================================================================================
    // Style per app (D27), from the Style tab
    // =====================================================================================

    /** Per-app overrides as an app list ([AppStylesPage]); changes apply at once. */
    private fun renderAppStyles() {
        val list = AppStylesPage(this, ui) { f -> applyNow(f) }
        list.render { with(ui) { topBar(SettingsPages.TITLES.getValue(page), DevUi.TopNav.BACK, onNav = ::onBack) } }
        refreshers += list::refresh
    }

    // =====================================================================================
    // AI cleanup's settings, below its engine on Functions › AI cleanup (D193)
    // =====================================================================================

    private fun LinearLayout.cleanupSections() = with(ui) {
        val s = app.settings.load()
        run {
            lateinit var strength: DevUi.ChoiceGroup<dev.murmur.core.CleanupLevel>
            val anyOn = { app.settings.load().llmEnabled || app.dev.load().effective().offPhoneCleanup }
            refreshers += { strength.isEnabled = anyOn() }
            sectionLabel("STRENGTH")
            card {
                strength = choiceRows(
                    listOf(
                        DevUi.Choice(dev.murmur.core.CleanupLevel.LIGHT, "Light", "Punctuation and fillers"),
                        DevUi.Choice(dev.murmur.core.CleanupLevel.MEDIUM, "Medium"),
                        DevUi.Choice(dev.murmur.core.CleanupLevel.HIGH, "High", "Rewrite for clarity"),
                    ),
                    SettingsPages.shownStrength(s.cleanup),
                ) { l -> applyNow { copy(cleanup = l) } }
                strength.isEnabled = anyOn()
            }
            // Windows' Advanced › Give up after: one limit for every engine, the cloud's own limits included.
            sectionLabel("GIVE UP AFTER")
            card {
                choiceRows(
                    Settings.GIVE_UP_AFTER_MS.map { DevUi.Choice(it, "${dev.murmur.data.LlmOutcome.seconds(it)} seconds") },
                    s.llmTimeoutMs,
                ) { ms ->
                    applyNow { copy(llmTimeoutMs = ms) }
                    app.dev.saveCloud(cloud = dev.murmur.data.CloudPage.withCleanupTimeouts(app.dev.load(), ms).cloud)
                    app.engine.applyDevSettings(app.dev.load())
                }
            }
        }
    }

    // =====================================================================================
    // Timing & limits
    // =====================================================================================

    /** A stored silence off the slider's 0.1 s steps (1.234 s) is kept until the slider moves: it rounds the display only. */
    private fun renderTiming() = with(ui) {
        val s = app.settings.load()
        // What the switch turns back on: the stored silence, else the recommended one.
        var lastOn = if (s.endpointSilenceMs > 0) s.endpointSilenceMs else Settings.RECOMMENDED_ENDPOINT_SILENCE_MS
        page {
            sectionLabel("HANDS-FREE")
            card {
                val auto = toggleRow("Stop by itself after silence", "", s.endpointSilenceMs > 0)
                val after = sliderRow("After", "", Settings.ENDPOINT_RANGE_MS.first, Settings.ENDPOINT_RANGE_MS.last, SILENCE_STEP_MS, lastOn) { "${SettingsSummary.seconds(it)} s" }
                after.row.visibility = if (auto.isChecked) View.VISIBLE else View.GONE
                auto.onChange { on ->
                    after.row.visibility = if (on) View.VISIBLE else View.GONE
                    applyNow { copy(endpointSilenceMs = if (on) lastOn else 0) }
                }
                after.onChange { ms -> lastOn = ms; applyNow { copy(endpointSilenceMs = ms) } }
            }
            sectionLabel("SESSION LIMIT")
            card {
                stepperRow("Longest dictation", 1, 20, s.capMinutes, { "$it min" }) { m -> applyNow { copy(capMinutes = m) } }
            }
        }
    }

    // =====================================================================================
    // Bubble
    // =====================================================================================

    /** Carousel page: "Change order" shows ↑ / ↓ instead of the switches. */
    private var reorderingCarousel = false

    /** D168: Settings → Carousel: what the wheel shows, in what order, and the bubble's look in one card. */
    private fun renderBubble() = with(ui) {
        val s = app.settings.load()
        page {
            note(CAROUSEL_INTRO)
            sectionLabel("ON THE CAROUSEL")
            lateinit var box: LinearLayout
            lateinit var order: DevUi.OrderRow
            card {
                box = LinearLayout(ctx).apply {
                    orientation = LinearLayout.VERTICAL
                    dividerDrawable = this@card.dividerDrawable
                    showDividers = LinearLayout.SHOW_DIVIDER_MIDDLE
                }.also(::addView)
                order = OrderRow { reorderingCarousel = !reorderingCarousel; fillCarousel(box); order.show(reorderingCarousel); reorderingCarousel }
                addView(order.view)
            }
            fillCarousel(box)
            sectionLabel("BUBBLE")
            card {
                choiceRows(
                    listOf(
                        DevUi.Choice(true, "Everywhere", "Over any app; with no text field, a small dot"),
                        DevUi.Choice(false, "In text fields", "Only while the keyboard is open"),
                    ),
                    s.bubbleEverywhere,
                ) { v -> applyNow { copy(bubbleEverywhere = v) } }
                sliderRow(
                    "Bubble size", "",
                    min = Settings.BUBBLE_SIZE_PERCENT.first, max = Settings.BUBBLE_SIZE_PERCENT.last,
                    step = Settings.BUBBLE_SIZE_STEP_PERCENT,
                    value = SettingsSummary.bubbleSizePercent(s.bubbleScale),
                ) { "$it%" }.onChange { pct -> applyNow { copy(bubbleScale = Settings.bubbleScaleOf(pct / 100f)) } }
                lateinit var dot: DevUi.ToggleRow
                toggleRow("Shrink bubble", "After 5 s without use", s.shrinkBubble)
                    .onChange { on -> dot.isEnabled = on; applyNow { copy(shrinkBubble = on) } }
                dot = toggleRow("Shrink to a dot", "Instead of a smaller bubble", s.shrinkToDot, enabled = s.shrinkBubble)
                    .also { it.onChange { on -> applyNow { copy(shrinkToDot = on) } } }
                toggleRow("Shake to restore", "Brings a snoozed or hidden bubble back", s.shakeToReveal)
                    .onChange { on -> applyNow { copy(shakeToReveal = on) } }
                toggleRow("Live preview", "Shows words as you speak", s.livePreview)
                    .onChange { on -> applyNow { copy(livePreview = on) } }
            }
        }
    }

    /** How many items the Carousel shows now (Settings row summary). */
    private fun carouselItems(): Int {
        val ids = dev.murmur.data.Plugins.rows(app.settings.voiceActions).getOrNull().orEmpty().filter { it.offered }.map { it.id }
        val c = app.settings.load().carousel
        return c.keys(ids, ids.size).count(c::shows)
    }

    /** The Carousel's rows: a show / hide switch each (Translate with its language), or ↑ / ↓ while reordering. */
    private fun fillCarousel(box: LinearLayout): Unit = with(ui) {
        box.removeAllViews()
        val plugins = dev.murmur.data.Plugins.rows(app.settings.voiceActions).getOrNull().orEmpty().filter { it.offered }
        // D170: Auto goes last the first time it is listed, and stays there.
        val routable = plugins.size
        val s = app.settings.load().let { s -> s.carousel.withAutoPlaced(plugins.map { it.id }, routable)?.let { s.copy(carousel = it).also(app.settings::save) } ?: s }
        val keys = s.carousel.keys(plugins.map { it.id }, routable)
        keys.forEachIndexed { i, key ->
            val p = plugins.firstOrNull { Carousel.plugin(it.id) == key }
            val (title, desc) = when (key) {
                Carousel.READ_ALOUD -> "Read aloud" to "With selected text: reads it to you"
                Carousel.COMMAND -> "Command Mode" to "Say what to write or change"
                Carousel.TRANSLATE -> "Translate" to "Types what you say, translated"
                Carousel.COPY_LAST -> "Copy last" to "Copies your last dictation again"
                Carousel.AUTO -> "Auto" to "Picks the plugin that fits what you say"
                else -> (p?.name ?: key) to (p?.let(dev.murmur.data.Plugins::does) ?: "")
            }
            if (reorderingCarousel) box.addView(orderRow(i, keys.size, title) { dir ->
                applyNow { copy(carousel = carousel.moved(keys, key, dir)) }
                fillCarousel(box)
            }) else {
                box.toggleRow(title, desc, s.carousel.shows(key)).onChange { on -> applyNow { copy(carousel = carousel.withShown(key, on)) } }
                if (key == Carousel.TRANSLATE) box.navRow(null, "Translate into", translateName(s.translateTo)) { pickTranslateTo { fillCarousel(box) } }
            }
        }
    }

    /** One item while reordering: its place, its name, ↑ and ↓ (as on AI cleanup's engine list). */
    private fun orderRow(i: Int, n: Int, title: String, move: (Int) -> Unit): View = with(ui) {
        LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = android.view.Gravity.CENTER_VERTICAL
            minimumHeight = (DevUi.ROW_MIN_DP * resources.displayMetrics.density).toInt()
            val d = resources.displayMetrics.density
            setPadding((20 * d).toInt(), (10 * d).toInt(), (8 * d).toInt(), (10 * d).toInt())
            addView(rankSquare(i + 1).apply { (layoutParams as? LinearLayout.LayoutParams)?.marginEnd = (14 * d).toInt() })
            addView(tv(title, TypeScale.ROW, p.text, TypeScale.W_MEDIUM).apply {
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(iconButton(R.drawable.ic_dev_up, "Move $title up") { move(-1) }.apply { isEnabled = i > 0; alpha = if (i > 0) 1f else 0.3f })
            addView(iconButton(R.drawable.ic_dev_down, "Move $title down") { move(+1) }.apply { isEnabled = i < n - 1; alpha = if (i < n - 1) 1f else 0.3f })
            isFocusable = true
            contentDescription = "${i + 1}. $title"
        }
    }

    private fun translateName(code: String) = TRANSLATE_INTO.firstOrNull { it.first == code }?.second ?: LanguageDefault.name(code)

    /** "Translate into" (D90), on the Carousel's Translate row and the Functions page's Translate tile; [done] redraws. */
    private fun pickTranslateTo(done: () -> Unit) {
        val now = TRANSLATE_INTO.indexOfFirst { it.first == app.settings.load().translateTo }
        AlertDialog.Builder(this)
            .setTitle("Translate into")
            .setSingleChoiceItems(TRANSLATE_INTO.map { it.second }.toTypedArray(), now) { d, w ->
                applyNow { copy(translateTo = TRANSLATE_INTO[w].first) }
                d.dismiss()
                done()
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    // =====================================================================================
    // Read aloud, and one language's voice
    // =====================================================================================

    /** Read aloud's settings, below its engine on Functions › Read aloud (D193). */
    private fun LinearLayout.readAloudSections() = with(ui) {
        val s = app.settings.load()
        run {
            sectionLabel("READING")
            card {
                sliderRow(
                    "Reading speed", "",
                    min = 50, max = 200, step = 25, value = (SpeechPlayer.rate(s.readAloudSpeed) * 100).roundToInt(),
                ) { SettingsSummary.speed(it / 100f) }
                    .onChange { pct -> applyNow { copy(readAloudSpeed = pct / 100f) } }
            }
            sectionLabel("VOICE PER LANGUAGE")
            val rows = card { }
            var labels = emptyMap<String, String>()
            refreshers += {
                rows.removeAllViews()
                val n = app.settings.load()
                for (lang in SettingsPages.readAloudLanguages(n, app.keyboardLanguages())) {
                    val v = n.readAloudVoices[lang]
                    rows.navRow(null, LanguageDefault.name(lang), v?.let { labels[it] ?: it } ?: "Automatic") { openVoice(lang) }
                }
            }
            SpeechPlayer.installedVoices(this@SettingsActivity) { if (!isDestroyed) { labels = SpeechPlayer.labels(it); refresh() } }
        }
    }

    /** The [EXTRA_LANG] language's offline voices, Automatic first; each with a play-sample button at the Reading speed. */
    private fun renderVoice() = with(ui) {
        val lang = voiceLang()
        val player = SpeechPlayer(applicationContext).also { sampler = it }
        fun play(name: String) = player.speak(SpeechPlayer.sample(lang), lang, app.settings.load().readAloudSpeed, name, notice = {}) { error ->
            if (error != null && !isDestroyed) Toast.makeText(this@SettingsActivity, error, Toast.LENGTH_SHORT).show()
        }
        fun playButton(name: String, label: String) = iconButton(R.drawable.ic_scr_play, "Play a sample of $label") { play(name) }
        page {
            val list = card { }
            val empty = note("").apply { visibility = View.GONE }
            fun rows(installed: List<SpeechPlayer.Installed>) {
                list.removeAllViews()
                val mine = installed.filter { Settings.voiceLanguage(it.locale) == lang }
                val labels = SpeechPlayer.labels(mine)
                val current = app.settings.load().readAloudVoices[lang].orEmpty()
                val missing = current.takeIf { c -> c.isNotEmpty() && mine.none { it.name == c } }
                val choices = listOf(DevUi.Choice("", "Automatic", "A ${LanguageDefault.name(lang)} voice the phone picks")) +
                    mine.map { DevUi.Choice(it.name, labels.getValue(it.name), it.name) } +
                    listOfNotNull(missing?.let { DevUi.Choice(it, it, "Not installed now: reads as Automatic") })
                list.choiceRows(choices, current, trailing = { name -> playButton(name, if (name.isEmpty()) "Automatic" else labels[name] ?: name) }) { v ->
                    applyNow { copy(readAloudVoices = if (v.isEmpty()) readAloudVoices - lang else readAloudVoices + (lang to v)) }
                }
                empty.text = "No ${LanguageDefault.name(lang)} voice. Add one in text-to-speech settings."
                empty.visibility = if (mine.isEmpty()) View.VISIBLE else View.GONE
            }
            rows(emptyList())
            SpeechPlayer.installedVoices(this@SettingsActivity) { if (!isDestroyed) rows(it) }
        }
    }

    private fun voiceLang(): String = intent.getStringExtra(EXTRA_LANG).orEmpty()

    private fun openVoice(lang: String) = startActivity(intent(this, Page.VOICE).putExtra(EXTRA_LANG, lang))

    // =====================================================================================
    // Excluded apps
    // =====================================================================================

    /**
     * The built-in banking list (read-only), then the launcher apps with a checkbox each, the saved
     * ones first ([SettingsPages.excludedRows]); a saved package not on this phone is a row too.
     */
    private fun renderApps() = with(ui) {
        // The order is fixed while the page is open: a tick never moves a row from under the finger.
        val savedAtOpen = app.settings.load().userDenylist
        val apps = AppStylesPage(this@SettingsActivity, ui) { f -> applyNow(f) }
        var query = ""
        lateinit var list: LinearLayout
        fun fill() {
            list.removeAllViews()
            val installed = apps.apps ?: run { list.note("Loading apps…"); return }
            val rows = SettingsPages.excludedRows(installed, savedAtOpen, PolicyLists::isRestricted, query)
            if (rows.isEmpty()) { list.note(if (query.isBlank()) "No other apps." else "No app matches “$query”."); return }
            for (a in rows) list.addView(excludedRow(a, apps.icon(a.pkg)))
        }
        apps.onLoaded = { fill() }
        page {
            note("The bubble stays hidden in these apps.")
            sectionLabel("ALWAYS HIDDEN")
            card { navRow(null, "Banking and payment apps", "Built in", chevron = false) {}.view.apply { isClickable = false; isFocusable = false; background = null } }
            sectionLabel("YOUR APPS")
            searchField("Search apps") { q -> query = q; fill() }
            list = card { }
        }
        fill()
        apps.load()
    }

    /** Icon, name and a checkbox; the row toggles and reads to TalkBack as one checkbox. */
    private fun excludedRow(a: AppStyles.App, icon: Drawable?): View = with(ui) {
        val box = CheckBox(this@SettingsActivity).apply {
            isChecked = a.pkg in app.settings.load().userDenylist
            isClickable = false; isFocusable = false
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            buttonTintList = ColorStateList(arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()), intArrayOf(p.text, p.muted))
        }
        LinearLayout(this@SettingsActivity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(56)
            setPadding(dp(20), dp(6), dp(12), dp(6))
            background = ripple(null); isClickable = true; isFocusable = true
            addView(ImageView(this@SettingsActivity).apply {
                if (icon != null) setImageDrawable(icon) else { setImageResource(R.drawable.ic_set_style); imageTintList = ColorStateList.valueOf(p.muted) }
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }, LinearLayout.LayoutParams(dp(36), dp(36)).apply { marginEnd = dp(16) })
            addView(tv(a.label, TypeScale.ROW, p.text).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END },
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(box)
            contentDescription = a.label
            setOnClickListener {
                box.toggle()
                applyNow { copy(userDenylist = if (box.isChecked) userDenylist + a.pkg else userDenylist - a.pkg) }
            }
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.className = CheckBox::class.java.name
                    info.isCheckable = true; info.isChecked = box.isChecked
                }
            }
        }
    }

    // =====================================================================================
    // History
    // =====================================================================================

    private fun renderHistory() = with(ui) {
        val s = app.settings.load()
        page {
            sectionLabel("KEEP DICTATIONS")
            lateinit var group: DevUi.ChoiceGroup<Retention>
            card {
                group = choiceRows(
                    listOf(
                        DevUi.Choice(Retention.KEEP, "Keep", "Until you delete them in History"),
                        DevUi.Choice(Retention.DAY, "24 hours", "Older dictations are deleted"),
                        DevUi.Choice(Retention.NEVER, "Never save", "Nothing is written; saved history is deleted"),
                    ),
                    s.retention,
                ) { r ->
                    val old = app.settings.load().retention
                    if (!SettingsPages.deletesHistory(old, r)) applyNow { copy(retention = r) }
                    else AlertDialog.Builder(this@SettingsActivity)
                        .setTitle(if (r == Retention.NEVER) "Delete all history?" else "Delete older history?")
                        .setMessage(if (r == Retention.NEVER) "Every saved dictation is deleted now, and new ones are not saved." else "Dictations older than 24 hours are deleted now.")
                        .setNegativeButton("Cancel") { _, _ -> group.select(old) }
                        .setOnCancelListener { group.select(old) }
                        .setPositiveButton("Delete") { _, _ -> applyNow { copy(retention = r) } }
                        .show()
                }
            }
            sectionLabel("KEEP RECORDINGS FOR RETRY")
            card {
                choiceRows(
                    RetryLogic.KEEP_CHOICES.map { DevUi.Choice(it, RetryLogic.keepLabel(it)) },
                    RetryLogic.KEEP_CHOICES.minByOrNull { kotlin.math.abs(it - s.retryAudioKeep) } ?: RetryLogic.DEFAULT_KEEP,
                ) { n -> applyNow { copy(retryAudioKeep = n) } }
            }
            note("Lets History transcribe recent dictations again.")
        }
    }

    companion object {
        const val EXTRA_PAGE = "page"
        const val SAVED = "Saved"
        private const val SAVED_DELAY_MS = 400L
        /** Timing's seconds slider: 0.3–10 s ([Settings.ENDPOINT_RANGE_MS]) in 0.1 s steps. */
        private const val SILENCE_STEP_MS = 100
        /** The Voice page's language (a [Settings.voiceLanguage] key). */
        const val EXTRA_LANG = "lang"
        /** The hub's group with Engines and Functions (D193). */
        const val ENGINES_AND_FUNCTIONS = "Engines & functions"
        /** UX A13: Bubble & Carousel's first line, above the list. */
        const val CAROUSEL_INTRO = "Hold the bubble to open the Carousel: these items, in this order."
        private const val REQ_BACKUP_EXPORT = 30
        private const val REQ_BACKUP_IMPORT = 31
        /** "Translate into" choices (D90): "" = the other keyboard language. */
        val TRANSLATE_INTO = listOf(
            "" to "Your other keyboard language", "en" to "English", "he" to "Hebrew", "ar" to "Arabic",
            "ru" to "Russian", "fr" to "French", "de" to "German", "es" to "Spanish",
        )

        fun intent(ctx: Context, p: Page = Page.HUB): Intent = Intent(ctx, SettingsActivity::class.java).putExtra(EXTRA_PAGE, p.name)

        fun open(ctx: Context, p: Page) = ctx.startActivity(intent(ctx, p))

        /** Writes the whole [Settings] from what is stored now with [f] applied, then its effects; false if nothing changed. */
        internal fun applySettings(a: Activity, f: Settings.() -> Settings): Boolean {
            val app = MurmurApp.of(a)
            val old = app.settings.load()
            val n = old.f()
            if (n == old) return false
            app.settings.save(n)
            val e = SettingsPages.effects(old, n)
            // Database work off the main thread (the engine reload is non-blocking).
            if (e.purgeHistory) thread(name = "history-purge") { runCatching { app.history.purge(n.retention) } }
            if (e.pruneRecordings) thread(name = "history-recordings") { runCatching { app.history.pruneAudio(n.retryAudioKeep) } }
            if (n.theme != old.theme) ThemeMode.apply(a, n.theme)
            if (e.reloadEngine) app.engine.reload()
            // Hebrew with a Hebrew model installed loads that model instead (one model in RAM).
            else if (n.language != old.language) app.engine.ensureLanguage()
            if (n.llmEnabled && !old.llmEnabled && app.settings.llmModelPath == null) {
                Toast.makeText(a, "AI cleanup needs a GGUF model: import one first.", Toast.LENGTH_LONG).show()
            }
            return true
        }
    }
}
