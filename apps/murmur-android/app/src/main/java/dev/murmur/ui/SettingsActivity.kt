package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.view.View
import android.widget.LinearLayout
import android.widget.Toast
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.assistant.Assistant
import dev.murmur.core.AsrEngine
import dev.murmur.core.HealthReport
import dev.murmur.data.AppTheme
import dev.murmur.data.Backup
import dev.murmur.data.BackupIo
import dev.murmur.data.Carousel
import dev.murmur.data.CloudUsage
import dev.murmur.data.DevPages
import dev.murmur.data.DevSettingsForm
import dev.murmur.data.OpenRouter
import dev.murmur.data.LanguageDefault
import dev.murmur.data.Retention
import dev.murmur.data.RetryLogic
import dev.murmur.data.ServerHealth
import dev.murmur.data.Settings
import dev.murmur.data.SettingsDraft
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Field
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.data.WhatsNew
import dev.murmur.data.serverModelNames
import dev.murmur.data.ShellPages
import dev.murmur.service.SpeechPlayer
import java.io.File
import kotlin.concurrent.thread
import kotlin.math.roundToInt

/**
 * Settings (docs/design/app-design/AndroidSettings.dc.html) as a hub + focused sub-pages, one
 * activity instance per page ([EXTRA_PAGE]), each under the design's 64 dp top bar (back, title,
 * Save as the trailing action on form pages):
 *   hub       General (language, writing style, bubble size, excluded apps, timing), Models (speech
 *             to text, AI cleanup), Connections (Engines: your server's state from the router's health
 *             probe; Cloud: OpenRouter's key + this month's cost), Data & privacy (keep history, learn
 *             from my edits, debug log), back up & restore, Developer settings + Mock engine,
 *             About (version, 7-tap unlock; source on GitHub). Warnings sit in a callout at the top.
 *   language  dictation language, auto-format
 *   style     writing style per bucket (personal / work / email / other), D27
 *   app_styles  per-app bucket overrides: app list + "Add app" picker, from the style page
 *   functions each function's one engine and its own options (D178, [FunctionsPage])
 *   speech    the phone's model (AndroidSpeech.dc.html, [SpeechPage]); its engine is on Functions
 *   engine    whisper / Parakeet, model imports, from Speech to text           (not in `remote`)
 *   cleanup   GGUF model, strength, give up after; its engine is on Functions (not in `remote`)
 *   timing    hands-free stop after silence, session limit                               [Save]
 *   bubble    "Carousel" (D168): what the wheel shows and its order, Translate into, the bubble's look
 *   read_aloud  Reading speed, a voice per language (the engine and its voice: Functions)
 *   voice     one language's offline voices with a play-sample button ([EXTRA_LANG]), from Read aloud
 *   apps      excluded apps (package names)                                              [Save]
 *   history   retention (asks before deleting)
 * The design's "Bubble opacity" and "Use what's on screen" rows are left out: no such settings.
 * Save rule ([SettingsPages]): pages with typed fields have Save in the top bar (changed + valid,
 * Discard prompt); switches and choices apply at once.
 */
class SettingsActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private lateinit var page: Page
    private var draft: SettingsDraft? = null
    private val fieldRows = LinkedHashMap<Field, DevUi.FieldRow>()
    private var saveButton: View? = null
    private var backCallback: OnBackInvokedCallback? = null
    private val refreshers = ArrayList<() -> Unit>()
    /** Hub warnings callout: the engine loads / reloads while the page is open, so it is polled. */
    private var status: (() -> Unit)? = null
    private var speech: SpeechPage? = null
    /** The Voice page's play-sample player, stopped when the page is left (onPause). */
    private var sampler: SpeechPlayer? = null
    /** The router's last server health probe (Your server row, Speech to text, AI cleanup's Engines). */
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
        if (SettingsPages.hasForm(page)) draft = SettingsDraft.of(app.settings.load(), page)
        when (page) {
            Page.HUB -> renderHub()
            Page.LANGUAGE -> renderLanguage()
            Page.STYLE -> renderStyle()
            Page.APP_STYLES -> renderAppStyles()
            Page.SPEECH -> renderSpeech()
            Page.ENGINE -> renderEngine()
            Page.CLEANUP -> renderCleanup()
            Page.TIMING -> renderTiming()
            Page.BUBBLE -> renderBubble()
            Page.READ_ALOUD -> renderReadAloud()
            Page.VOICE -> renderVoice()
            Page.APPS -> renderApps()
            Page.HISTORY -> renderHistory()
            Page.FUNCTIONS -> renderFunctions()
            Page.WHATS_NEW -> renderWhatsNew()
        }
        if (draft != null) {
            backCallback = OnBackInvokedCallback { confirmLeave() }.also {
                onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, it)
            }
            validate()
        }
    }

    override fun onDestroy() {
        backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
        super.onDestroy()
    }

    override fun onResume() {
        super.onResume()
        // A sub-page, the model import or Developer settings may have changed things meanwhile.
        draft = draft?.rebase(app.settings.load())
        if (draft != null) validate()
        refresh()
        if (status != null) poll.run()
        if (page == Page.HUB) checkServer()
        // The team dictionary may have changed on the server, or the server itself (Your server).
        if (page == Page.HUB) app.team.refresh()
    }

    override fun onPause() {
        main.removeCallbacks(poll)
        sampler?.stop()
        super.onPause()
    }

    private fun refresh() { for (r in refreshers) r() }

    private fun open(p: Page) = open(this, p)

    private fun fileName(path: String?) = path?.let { File(it).name }

    /**
     * This page's column under the top bar, which stays put while the column scrolls: back (asks
     * first with unsaved edits) and, on a form page, Save as the trailing action (enabled once
     * something changed and everything validates).
     */
    private fun page(build: LinearLayout.() -> Unit): LinearLayout = with(ui) {
        screen(header = {
            val bar = topBar(
                title.toString(), DevUi.TopNav.BACK, onNav = ::onBack,
                actions = if (draft != null) listOf(DevUi.TopAction(R.drawable.ic_lw_check, "Save $title") { onSave() }) else emptyList(),
            )
            saveButton = bar.actions.firstOrNull()
        }, build = build)
    }

    private fun onBack() { if (draft != null) confirmLeave() else finish() }

    // ---- apply at once (switches, choices) ----

    /** Writes the whole [Settings] from what is stored now with [f] applied, then its effects. */
    private fun applyNow(f: Settings.() -> Settings) {
        val old = app.settings.load()
        val n = old.f()
        if (n == old) return
        app.settings.save(n)
        effects(old, n)
        refresh()
        status?.invoke()
    }

    private fun effects(old: Settings, n: Settings) {
        val e = SettingsPages.effects(old, n)
        // Database work off the main thread (the engine reload is non-blocking).
        if (e.purgeHistory) thread(name = "history-purge") { runCatching { app.history.purge(n.retention) } }
        if (e.pruneRecordings) thread(name = "history-recordings") { runCatching { app.history.pruneAudio(n.retryAudioKeep) } }
        if (n.theme != old.theme) ThemeMode.apply(this, n.theme)
        if (e.reloadEngine) app.engine.reload()
        // Hebrew with a Hebrew model installed loads that model instead (one model in RAM).
        else if (n.language != old.language) app.engine.ensureLanguage()
        if (n.llmEnabled && !old.llmEnabled && app.settings.llmModelPath == null) {
            Toast.makeText(this, "AI cleanup needs a GGUF model: import one first.", Toast.LENGTH_LONG).show()
        }
    }

    /**
     * Your server's state: the newer of the shared probe ([MurmurApp.serverHealth]: Test connection,
     * Save) and the router's own health when recent, else one probe of the saved config (off the
     * main thread; a few bytes over your LAN / VPN). A shared probe shows at once, also while the
     * router is still reopening after a Save.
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

    private fun refreshServer() {
        speech?.refresh()
        refresh()
    }

    // ---- Save (pages with typed fields) ----

    private fun confirmLeave() {
        if (draft?.dirty != true) { finish(); return }
        AlertDialog.Builder(this)
            .setTitle("Discard changes?")
            .setMessage("Your changes on this page are not saved.")
            .setNegativeButton("Keep editing", null)
            .setPositiveButton("Discard") { _, _ -> finish() }
            .show()
    }

    private fun readViews(i: SettingsPages.Input): SettingsPages.Input = i.copy(
        endpointMs = fieldRows[Field.ENDPOINT]?.text ?: i.endpointMs,
        capMinutes = fieldRows[Field.CAP]?.text ?: i.capMinutes,
        denylist = fieldRows[Field.DENYLIST]?.text ?: i.denylist,
    )

    private fun validate(): SettingsPages.Result? {
        val d = draft ?: return null
        val now = d.edit { readViews(this) }
        draft = now
        val stored = app.settings.load()
        val r = now.result(stored)
        for ((f, row) in fieldRows) row.setError(r.errors[f])
        val can = now.canSave(stored)
        saveButton?.let { if (it.isEnabled != can) { it.isEnabled = can; it.alpha = if (can) 1f else 0.35f } }
        return r
    }

    private fun onSave() {
        val d = draft ?: return
        val r = validate() ?: return
        val n = r.settings ?: return
        if (!d.dirty) return
        val old = app.settings.load()
        app.settings.save(n)
        effects(old, n)
        Toast.makeText(this, "Saved", Toast.LENGTH_SHORT).show()
        draft = SettingsDraft.of(app.settings.load(), page).edit { readViews(this) }
        validate()
    }

    // =====================================================================================
    // Hub (AndroidSettings.dc.html)
    // =====================================================================================

    /** A row in a card of its own (the design's General / Models / Connections rows). */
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
            val style = rowCard("Writing style") { open(Page.STYLE) }
            val bubble = rowCard(SettingsPages.TITLES.getValue(Page.BUBBLE)) { open(Page.BUBBLE) }
            val readAloud = rowCard(SettingsPages.TITLES.getValue(Page.READ_ALOUD)) { open(Page.READ_ALOUD) }
            val apps = rowCard("Excluded apps") { open(Page.APPS) }
            val timing = rowCard("Timing and limits") { open(Page.TIMING) }
            val plugins = rowCard(PluginsActivity.TITLE) { startActivity(Intent(this@SettingsActivity, PluginsActivity::class.java)) }

            // D172: the system's assistant choice is the opt-in; this row only opens it.
            sectionLabel(Assistant.TITLE)
            lateinit var assistant: DevUi.NavRow
            card {
                assistant = navRow(null, Assistant.ROW, endIcon = R.drawable.ic_lw_external) {
                    runCatching { startActivity(Assistant.settingsIntent()) }.recoverCatching { startActivity(Assistant.defaultAppsIntent()) }
                }
            }
            note(Assistant.NOTE)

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

            sectionLabel("Models")
            val speechRow = rowCard("Speech to text") { open(Page.SPEECH) }
            val cleanup = rowCard("AI cleanup") { open(Page.CLEANUP) }

            sectionLabel("Connections")
            val functions = rowCard(SettingsPages.TITLES.getValue(Page.FUNCTIONS)) { open(Page.FUNCTIONS) }
            val engines = rowCard(EnginesActivity.TITLE) { EnginesActivity.open(this@SettingsActivity) }
            val cloudRow = rowCard(CloudActivity.TITLE) { CloudActivity.open(this@SettingsActivity) }

            sectionLabel("Data & privacy")
            lateinit var history: DevUi.NavRow
            lateinit var debug: DevUi.ToggleRow
            card {
                history = navRow(null, "Keep history") { open(Page.HISTORY) }
                toggleRow(
                    "Learn from my edits",
                    "After a dictation, re-reads that field for up to 45 s; words you correct show up as suggestions in Dictionary. Never password fields; nothing is added until you tap Add",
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
                bubble.setSubtitle(SettingsSummary.bubble(s))
                readAloud.setSubtitle(SettingsSummary.readAloud(s, SpeechPlayer.rate(s.readAloudSpeed)))
                apps.setSubtitle(SettingsSummary.apps(s))
                timing.setSubtitle(SettingsSummary.timing(s))
                plugins.setSubtitle(PluginsActivity.summary(app.settings.voiceActions))
                assistant.setSubtitle(if (Assistant.held(this@SettingsActivity)) Assistant.ON else Assistant.OFF)
                val st = if (d.serverConfigured) app.engine.router()?.cleanupStatus() else null
                val models = health.serverModelNames(st?.serverLlmModel)
                speechRow.setSubtitle(SettingsSummary.speech(d, app.engine.phoneSpeechReady(s), models))
                cleanup.setSubtitle(SettingsSummary.cleanupRow(s, d.effective(), serverLlm = st?.serverLlm, server = models))
                functions.setSubtitle(SettingsSummary.functions(d))
                engines.setSubtitle("Your server: " + SettingsSummary.server(d, health, checking))
                cloudRow.setSubtitle(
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
                navRow(null, "Server & diagnostics", "Engine test, debug log, status") {
                    startActivity(Intent(this@SettingsActivity, DeveloperActivity::class.java))
                }
                val mock = toggleRow("Mock engine", "Inserts a fixed sentence; for testing without a model", app.settings.load().mockEngine)
                mock.onChange { on -> applyNow { copy(mockEngine = on) } }
            }

            sectionLabel("About")
            card {
                infoRow(ShellPages.APP_NAME, dev.murmur.data.AppVersion.current.label())
                navRow(null, WhatsNew.TITLE) { open(Page.WHATS_NEW) }
                navRow(null, ShellPages.SOURCE_TITLE, endIcon = R.drawable.ic_lw_external) {
                    openInBrowser(ShellPages.PROJECT_URL)
                }.view.contentDescription = ShellPages.SOURCE_DESCRIPTION
            }
        }
    }

    // =====================================================================================
    // Speech to text (AndroidSpeech.dc.html)
    // =====================================================================================

    private fun renderSpeech() {
        val sp = SpeechPage(this, ui, update = { f -> applyNow(f) }, openEngine = { open(Page.ENGINE) }, openFunctions = { open(Page.FUNCTIONS) })
        speech = sp
        val col = page { }
        sp.render(col)
        refreshers += sp::refresh
    }

    // =====================================================================================
    // Functions (D178)
    // =====================================================================================

    private fun renderFunctions() {
        val fp = FunctionsPage(this, ui, update = { f -> applyNow(f) }, open = ::open, pickTranslateTo = ::pickTranslateTo, translateName = ::translateName, fn = FunctionsPage.fnOf(intent))
        val col = page { }
        fp.render(col)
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
                        "\n\nWhat this backup holds replaces what the app has now; this can't be undone. " + Backup.SECRETS_NOTE,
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
                toggleRow("Auto-format", "Punctuation, quotes, fillers and corrections (\"comma\", \"quote … unquote\", \"um\", \"scratch that\", \"five dollars\"); runs with or without AI cleanup. Off = exactly what you said", s.spokenCleanup)
                    .onChange { on -> applyNow { copy(spokenCleanup = on) } }
            }
            sectionLabel("DICTATION LANGUAGE")
            val effective = note("")
            card {
                val choices = SettingsPages.languageChoices(s.language, phone, app.keyboardLanguage()).map { (code, name) ->
                    DevUi.Choice(
                        code, name,
                        when (code) {
                            Settings.LANGUAGE_AUTO -> "Detected from your speech; a Hebrew keyboard uses the Hebrew model when one is imported"
                            Settings.LANGUAGE_KEYBOARD -> "Follows the keyboard you type with (e.g. Hebrew on Gboard → Hebrew), read when you start dictating"
                            Settings.LANGUAGE_UNSET -> "If the speech model supports it, else Automatic"
                            else -> ""
                        },
                    )
                }
                choiceRows(choices, s.language) { code -> applyNow { copy(language = code) } }
            }
            note("Parakeet and *.en whisper models are English only. Changes apply at once.")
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
    // Writing style (D27)
    // =====================================================================================

    private fun renderStyle() = with(ui) {
        val s = app.settings.load()
        page {
            note("The style depends on the app you dictate into. Changes apply at once.")
            for (b in dev.murmur.data.WritingStyle.BUCKETS) {
                sectionLabel(b.title.uppercase())
                card {
                    val current = b.get(s.styles)
                    choiceRows(
                        dev.murmur.data.WritingStyle.choicesFor(current).map { DevUi.Choice(it.style, it.name, it.description) },
                        current,
                    ) { st -> applyNow { copy(styles = b.set(styles, st)) } }
                }
                note(b.examples)
            }
            sectionLabel("APPS")
            card {
                val apps = navRow(R.drawable.ic_set_style, "Style per app") { open(Page.APP_STYLES) }
                refreshers += {
                    val n = app.settings.load().appBuckets.size
                    apps.setSubtitle(if (n == 0) "Built-in list only" else if (n == 1) "1 app moved to another group" else "$n apps moved to another group")
                }
            }
        }
        refresh()
    }

    /** Per-app overrides as an app list ([AppStylesPage]); changes apply at once. */
    private fun renderAppStyles() {
        val list = AppStylesPage(this, ui) { f -> applyNow(f) }
        list.render { with(ui) { topBar(SettingsPages.TITLES.getValue(page), DevUi.TopNav.BACK, onNav = ::onBack) } }
        refreshers += list::refresh
    }

    // =====================================================================================
    // Speech engine (on-device builds)
    // =====================================================================================

    private fun renderEngine() = with(ui) {
        val s = app.settings.load()
        page {
            sectionLabel("ON-DEVICE ENGINE")
            card {
                choiceRows(
                    listOf(
                        DevUi.Choice(AsrEngine.WHISPER, "Whisper", "Many languages; uses the imported speech model"),
                        DevUi.Choice(AsrEngine.PARAKEET, "Parakeet", "English only, more accurate; needs the imported model folder and ~1 GB RAM. Falls back to whisper if it can't load"),
                    ),
                    if (s.asrEngine == AsrEngine.PARAKEET) AsrEngine.PARAKEET else AsrEngine.WHISPER,
                ) { e -> applyNow { copy(asrEngine = e) } }
            }
            note("Changes apply at once and reload the engine.")
            sectionLabel("MODELS")
            card {
                val whisper = navRow(R.drawable.ic_set_mic, "Speech model (whisper)") { startActivity(Intent(this@SettingsActivity, ModelImportActivity::class.java)) }
                val parakeet = navRow(R.drawable.ic_set_mic, "Parakeet model folder") { startActivity(ModelImportActivity.parakeetIntent(this@SettingsActivity)) }
                val hebrew = navRow(R.drawable.ic_set_language, "Hebrew model") { startActivity(ModelImportActivity.hebrewIntent(this@SettingsActivity)) }
                refreshers += {
                    whisper.setSubtitle(fileName(app.settings.modelPath) ?: "None imported")
                    parakeet.setSubtitle(fileName(app.settings.parakeetPath) ?: "None imported")
                    hebrew.setSubtitle(SettingsSummary.hebrewModel(app.engine.hebrewModel()?.second?.label))
                }
            }
        }
    }

    // =====================================================================================
    // AI cleanup (on-device builds)
    // =====================================================================================

    private fun renderCleanup() = with(ui) {
        val s = app.settings.load()
        page {
            note(
                "Formatting rules always run while Auto-format (Language page) is on: spoken punctuation, " +
                    "quotes and brackets, fillers, \"scratch that\", numbers, lists and your writing style. " +
                    "AI cleanup also polishes each transcript (run-on sentences, leftover fillers, corrections) with the " +
                    "engine chosen in Functions: a small model on this phone (pick it under Model below: import a GGUF " +
                    "file or download one from your server; adds 1–3 s), your server's, your own AI server's or OpenRouter's. It is skipped when the text is already clean, and if it takes too " +
                    "long, or changes too much, the formatted transcript is inserted instead. Dictionary replacements and " +
                    "snippets apply either way.",
            )
            lateinit var strength: DevUi.ChoiceGroup<dev.murmur.core.CleanupLevel>
            // D178: the engine is chosen on Functions; this row says which and opens it.
            sectionLabel("ENGINE")
            card {
                val engine = navRow(R.drawable.ic_set_sparkle, SettingsSummary.ENGINE_ROW, "") { open(Page.FUNCTIONS) }
                refreshers += { engine.setSubtitle(SettingsSummary.functionLine(dev.murmur.data.Functions.Fn.CLEANUP, app.dev.load())) }
            }
            val anyOn = { app.settings.load().llmEnabled || app.dev.load().effective().offPhoneCleanup }
            refreshers += { strength.isEnabled = anyOn() }
            sectionLabel("MODEL")
            card {
                val model = navRow(R.drawable.ic_set_sparkle, "AI cleanup model") { startActivity(ModelImportActivity.llmIntent(this@SettingsActivity)) }
                // The short name ("qwen2.5-0.5b") on one line: a long file name wrapped mid-word (the page shows the full name).
                model.subtitle.apply { isSingleLine = true; ellipsize = android.text.TextUtils.TruncateAt.MIDDLE }
                refreshers += { model.setSubtitle(SettingsSummary.shortModel(fileName(app.settings.llmModelPath)) ?: "None imported") }
            }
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
            note("How long the AI engine may take; after that, you get the text with the formatting rules only. A slow AI server may need longer. OpenRouter stops at 8 s.")
        }
    }

    // =====================================================================================
    // Timing & limits (Save)
    // =====================================================================================

    private fun renderTiming() = with(ui) {
        val i = draft!!.draft
        page {
            sectionLabel("HANDS-FREE")
            card {
                fieldRows[Field.ENDPOINT] = fieldRow(
                    "Stop after silence (ms)", i.endpointMs, InputType.TYPE_CLASS_NUMBER,
                    help = "Tap-to-talk ends by itself after this much silence and inserts the text. 300–10000; 0 = only when you tap.",
                ) { validate() }
            }
            sectionLabel("SESSION LIMIT")
            card {
                fieldRows[Field.CAP] = fieldRow("Longest dictation (minutes)", i.capMinutes, InputType.TYPE_CLASS_NUMBER, help = "1–20") { validate() }
            }
            note("Save is at the top right.")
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
            note("Hold the bubble to open the Carousel: the items switched on, in this order. Each item shows only where it works: Read aloud with selected text, Command Mode and Translate in a text field, Copy last after a dictation. Plugins that are off are not listed.")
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
                toggleRow("Live preview", "The transcript while you speak (more battery)", s.livePreview)
                    .onChange { on -> applyNow { copy(livePreview = on) } }
            }
            note("Never on the lock screen, in banking apps, in apps you exclude, or over Murmur itself. Drag the bubble onto the target at the bottom of the screen to snooze it for 10 minutes.")
            note("Command Mode and Translate use the engines chosen in Settings → Functions; if Translate's fails, the dictation is typed as said. Never in password, sensitive or banking fields.")
        }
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
                Carousel.COMMAND -> "Command Mode" to "In a text field: say what to do with the selection (\"make it shorter\") or what to write"
                Carousel.TRANSLATE -> "Translate" to "In a text field: speak, and it is typed translated"
                Carousel.COPY_LAST -> "Copy last" to "Copies your last dictation again"
                Carousel.AUTO -> "Auto" to "Say what you want: picks the plugin that fits, or types it as a dictation"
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

    private fun renderReadAloud() = with(ui) {
        val s = app.settings.load()
        page {
            card {
                sliderRow(
                    "Reading speed", "How fast \"read this to me\" reads the selection",
                    min = 50, max = 200, step = 25, value = (SpeechPlayer.rate(s.readAloudSpeed) * 100).roundToInt(),
                ) { SettingsSummary.speed(it / 100f) }
                    .onChange { pct -> applyNow { copy(readAloudSpeed = pct / 100f) } }
            }
            // D178: which engine reads (and its voice) is chosen on Functions.
            card {
                val engine = navRow(R.drawable.ic_scr_play, SettingsSummary.ENGINE_ROW, "") { open(Page.FUNCTIONS) }
                refreshers += { engine.setSubtitle(SettingsSummary.functionLine(dev.murmur.data.Functions.Fn.READ_ALOUD, app.dev.load())) }
            }
            sectionLabel("VOICE PER LANGUAGE")
            val rows = card { }
            note("When this phone reads (or your server's voice doesn't read the selection's language), the voice for that language reads it; Automatic picks one for that language. Only voices installed on the phone read aloud; a voice that needs the internet is never used.")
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
            note("Changes apply at once.")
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
                empty.text = "No ${LanguageDefault.name(lang)} voice is installed on this phone. Add one in Android Settings → Text-to-speech output → the engine's settings → Install voice data."
                empty.visibility = if (mine.isEmpty()) View.VISIBLE else View.GONE
            }
            rows(emptyList())
            SpeechPlayer.installedVoices(this@SettingsActivity) { if (!isDestroyed) rows(it) }
            note("▶ plays a short sample at your Reading speed. Changes apply at once.")
        }
    }

    private fun voiceLang(): String = intent.getStringExtra(EXTRA_LANG).orEmpty()

    private fun openVoice(lang: String) = startActivity(intent(this, Page.VOICE).putExtra(EXTRA_LANG, lang))

    // =====================================================================================
    // Excluded apps (Save)
    // =====================================================================================

    private fun renderApps() = with(ui) {
        val i = draft!!.draft
        page {
            note("The bubble stays hidden in these apps, in addition to the built-in banking and payment list.")
            card {
                fieldRows[Field.DENYLIST] = fieldRow(
                    "Package names, one per line", i.denylist,
                    InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                    help = "Find an app's package name in Android Settings → Apps → the app → App details, or its Play Store link (id=…).",
                    hint = "com.example.app", minLines = 4,
                ) { validate() }
            }
            note("Save is at the top right.")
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
            note("History stays on this phone. Changes apply at once.")
            sectionLabel("KEEP RECORDINGS FOR RETRY")
            card {
                choiceRows(
                    RetryLogic.KEEP_CHOICES.map { DevUi.Choice(it, RetryLogic.keepLabel(it)) },
                    RetryLogic.KEEP_CHOICES.minByOrNull { kotlin.math.abs(it - s.retryAudioKeep) } ?: RetryLogic.DEFAULT_KEEP,
                ) { n -> applyNow { copy(retryAudioKeep = n) } }
            }
            note(
                "The recordings of your newest dictations stay on this phone, so History can transcribe them " +
                    "again with your current settings. Never from password or protected fields; deleted with their dictation.",
            )
        }
    }

    companion object {
        const val EXTRA_PAGE = "page"
        /** The Voice page's language (a [Settings.voiceLanguage] key). */
        const val EXTRA_LANG = "lang"
        private const val REQ_BACKUP_EXPORT = 30
        private const val REQ_BACKUP_IMPORT = 31
        /** "Translate into" choices (D90): "" = the other keyboard language. */
        val TRANSLATE_INTO = listOf(
            "" to "Your other keyboard language", "en" to "English", "he" to "Hebrew", "ar" to "Arabic",
            "ru" to "Russian", "fr" to "French", "de" to "German", "es" to "Spanish",
        )

        fun intent(ctx: Context, p: Page = Page.HUB): Intent = Intent(ctx, SettingsActivity::class.java).putExtra(EXTRA_PAGE, p.name)

        fun open(ctx: Context, p: Page) = ctx.startActivity(intent(ctx, p))
    }
}
