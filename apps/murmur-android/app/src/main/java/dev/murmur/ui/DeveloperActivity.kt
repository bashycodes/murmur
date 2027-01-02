package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.CommitStatus
import dev.murmur.core.CoreException
import dev.murmur.core.DevText
import dev.murmur.core.NativeMurmurCore
import dev.murmur.core.SessionConfig
import dev.murmur.data.OpenRouter
import dev.murmur.data.LiteLLM
import dev.murmur.data.DevPages
import dev.murmur.data.DevPages.Page
import dev.murmur.data.DevSettingsForm
import dev.murmur.data.DevSummary
import dev.murmur.data.EnginePlan
import dev.murmur.data.FunctionStatus
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Fn
import dev.murmur.data.SettingsPages
import java.text.DateFormat
import java.util.Date
import kotlin.concurrent.thread

/**
 * Developer settings (docs/hybrid-architecture.md §5) as a hub + focused sub-pages, one
 * activity instance per page ([EXTRA_PAGE]), under the design's top bar (back, title):
 *   hub      status card (route in use, last dictation engine + client_ms, circuit), the engine
 *            card (formerly on Permissions, A20) and one
 *            row per page showing its current value; build info, reset, lock
 *   engines  Test session. Which engine each function uses: Settings → Functions
 *   server   moved to Settings → Engines ([EnginesActivity]); opening it lands there
 *   debug    debug log, keep last dictation audio (both apply at once)
 *   status   active engine, circuits, server info, native capabilities; Reset circuit
 * The hub's CONNECTION card opens Engines › Murmur server and Engines › OpenRouter (with the cloud settings, D193).
 */
class DeveloperActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private lateinit var page: Page
    private val refreshers = ArrayList<() -> Unit>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        page = intent.getStringExtra(EXTRA_PAGE)?.let { n -> Page.entries.firstOrNull { it.name == n } } ?: Page.HUB
        // The Server page moved to Settings → Engines: an old link lands there.
        if (page == Page.SERVER) { EnginesActivity.open(this, dev.murmur.data.Functions.Engine.SERVER); finish(); return }
        ui = DevUi(this)
        title = TITLES.getValue(page)
        when (page) {
            Page.HUB -> renderHub()
            Page.ENGINES -> renderEngines()
            Page.SERVER -> Unit
            Page.DEBUG -> renderDebug()
            Page.STATUS -> renderStatus()
        }
    }

    override fun onResume() {
        super.onResume()
        refresh()
    }

    private fun refresh() { for (r in refreshers) r() }

    private val main = android.os.Handler(android.os.Looper.getMainLooper())

    /** The engine reloads after a Mock engine toggle: refresh until it has loaded (at most [left] × 0.5 s). */
    private fun refreshUntilSettled(left: Int = 20) {
        refresh()
        val st = app.engine.state.value
        if (left > 0 && !isDestroyed && (st == EngineHolder.State.Loading || st == EngineHolder.State.NotLoaded))
            main.postDelayed({ refreshUntilSettled(left - 1) }, 500)
    }

    private fun page(build: LinearLayout.() -> Unit): LinearLayout = with(ui) {
        screen(header = { topBar(TITLES.getValue(page), DevUi.TopNav.BACK, onNav = ::finish) }, build = build)
    }

    // =====================================================================================
    // Hub
    // =====================================================================================

    private fun renderHub() = with(ui) {
        app.migrateCloud()
        page {
            cloudNotice()
            sectionLabel("STATUS")
            card {
                val route = infoRow("Route in use")
                val last = infoRow("Last dictation")
                val circuit = infoRow("Circuit")
                val warn = note("", p.danger, 14f).apply { visibility = View.GONE; accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
                navRow(R.drawable.ic_dev_status, "Status & server info", "Engines, circuits, last probe") { open(Page.STATUS) }
                refreshers += {
                    val s = app.dev.load()
                    route.text = FunctionStatus.text(Fn.SPEECH, s, app.serverModels(s))
                    val l = app.lastRoute.value
                    last.text = l?.let { d ->
                        DevSummary.lastShort(d.result) + " · " +
                            DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(d.atMs))
                    } ?: "No dictation yet"
                    circuit.text = circuitText()
                    val w = DevPages.warningsFor(Page.HUB, DevSettingsForm.validate(DevSettingsForm.Input.of(s)).warnings)
                    warn.text = w.joinToString("\n"); warn.visibility = if (w.isEmpty()) View.GONE else View.VISIBLE
                }
            }
            engineStatus()

            sectionLabel("DICTATION")
            card {
                val speech = navRow(R.drawable.ic_dev_route, "Speech to text", "") { SettingsActivity.open(this@DeveloperActivity, dev.murmur.data.SettingsPages.Page.FUNCTIONS) }
                navRow(R.drawable.ic_dev_engine, TITLES.getValue(Page.ENGINES), TEST_SESSION_NOTE) { open(Page.ENGINES) }
                refreshers += {
                    speech.setSubtitle("Engine · " + FunctionStatus.text(Fn.SPEECH, app.dev.load(), app.serverModels()))
                }
            }

            sectionLabel("CONNECTION")
            card {
                val server = navRow(R.drawable.ic_dev_server, EnginesActivity.SERVER) { EnginesActivity.open(this@DeveloperActivity, dev.murmur.data.Functions.Engine.SERVER) }
                val cloud = navRow(R.drawable.ic_dev_cloud, OpenRouter.NAME) { EnginesActivity.open(this@DeveloperActivity, dev.murmur.data.Functions.Engine.OPENROUTER) }
                refreshers += {
                    val s = app.dev.load()
                    server.setSubtitle(DevSummary.server(s) + if (s.serverConfigured) "\n" + DevSummary.timeouts(s) else "")
                    cloud.setSubtitle(DevSummary.cloud(s, app.cloudKeys.has(OpenRouter.ID)))
                }
            }

            sectionLabel("DIAGNOSTICS")
            card {
                val debug = navRow(R.drawable.ic_dev_debug, "Debug log & audio") { open(Page.DEBUG) }
                refreshers += { debug.setSubtitle(DevSummary.debug(app.dev.debugLog, app.dev.keepDebugAudio)) }
                // UX A26: a test switch, out of the main Settings.
                val mock = toggleRow("Mock engine", "Inserts a fixed sentence; for testing without a model", app.settings.load().mockEngine)
                mock.onChange { on -> if (SettingsActivity.applySettings(this@DeveloperActivity) { copy(mockEngine = on) }) refreshUntilSettled() }
                refreshers += { app.settings.load().mockEngine.let { if (mock.isChecked != it) mock.isChecked = it } }
                // English 1 spike: the probe screen exists only in debug builds (src/debug),
                // so the row shows only where the activity resolves. It never touches dictation routing.
                probeIntent()?.let { i ->
                    navRow(R.drawable.ic_dev_debug, "English speech probe", "Gemini Nano (ML Kit GenAI) and the on-device recognizer") { startActivity(i) }
                }
            }

            sectionLabel("BUILD")
            card {
                infoRow("Version", dev.murmur.data.AppVersion.current.detail())
                infoRow("Native library", capabilitiesLine())
                navRow(R.drawable.ic_dev_reset, "Reset to defaults", "Server, engine and OpenRouter key settings", danger = true, chevron = false) { confirmResetDefaults() }
            }
        }
    }

    private fun open(p: Page) = open(this, p)

    private fun probeIntent(): Intent? = Intent().setClassName(this, PROBE_ACTIVITY)
        .takeIf { dev.murmur.BuildConfig.DEBUG && packageManager.resolveActivity(it, 0) != null }

    /**
     * D28 one-time notice (another provider was removed / the model changed) until dismissed.
     * A router that migrated a legacy config itself hands its notice over here too.
     */
    private fun LinearLayout.cloudNotice() = with(ui) {
        app.engine.router()?.let { r -> r.cloudNotice()?.let { n -> app.dev.addCloudNotice(n); r.ackCloudNotice() } }
        val text = app.dev.cloudNotice ?: return@with
        val b = banner()
        b.show(text, Tone.WARN)
        chipRow(
            chip("Open ${OpenRouter.NAME}") { EnginesActivity.open(this@DeveloperActivity, dev.murmur.data.Functions.Engine.OPENROUTER) },
            chip("Dismiss") { app.dev.cloudNotice = null; b.show(""); (it.parent as? View)?.visibility = View.GONE }.apply { contentDescription = "Dismiss the cloud notice" },
        )
    }

    // =====================================================================================
    // Engine test (each function's engine: Settings → Functions)
    // =====================================================================================

    private var sessionResult: DevUi.Result? = null

    private fun renderEngines() = with(ui) {
        page {
            note("Which engine each function uses: Settings → Functions.")
            action("Test session") { onTestSession() }
            sessionResult = result()
            note("$TEST_SESSION_NOTE; expect EMPTY (no_speech).")
        }
    }

    /** 1 s of silence through the full router path with the saved toggles: expect EMPTY no_speech. */
    private fun onTestSession() {
        val line = sessionResult ?: return
        line.show("Test session…")
        thread(name = "dev-test-session") {
            val (text, ok) = try {
                val core = app.engine.current()
                core.startSession(SessionConfig(maxSamples = 16_000L * 10))
                core.pushAudio(ShortArray(16_000))
                val r = core.commit()
                val ok = r.status == CommitStatus.EMPTY
                ((if (ok) "OK: " else "Unexpected: ") + DevText.lastDictation(r)) to ok
            } catch (e: CoreException) {
                app.debugLog.event("test_session", e.message, e)
                "Failed: ${dev.murmur.core.RouterErrors.userMessage(e.kind, e.message ?: "error")}" to false
            }
            runOnUiThread { line.show(text, if (ok) Tone.OK else Tone.BAD); refresh() }
        }
    }

    // =====================================================================================
    // Debug log + audio (D21; device-local, includes transcripts). Apply at once.
    // =====================================================================================

    private var debugCount: TextView? = null
    private var audioCount: TextView? = null

    private fun renderDebug() = with(ui) {
        var debugToggle: DevUi.ToggleRow? = null
        page {
            sectionLabel("DEBUG LOG")
            card {
                debugToggle = toggleRow("Debug log", "Includes transcripts", app.dev.debugLog)
                note("Stays on this phone unless you tap Share.")
                debugCount = infoRow("Entries")
                chipRow(
                    chip("View") { onViewDebugLog() }.apply { contentDescription = "View the debug log" },
                    chip("Share") { onShareDebugLog() }.apply { contentDescription = "Share or export the debug log" },
                    chip("Clear") { clearDebugLog() }.apply { contentDescription = "Clear the debug log" },
                )
            }
            sectionLabel("DICTATION AUDIO")
            card {
                val keep = toggleRow("Keep last dictation audio", "WAVs of the last ${dev.murmur.debug.DebugAudioStore.MAX_FILES} dictations", app.dev.keepDebugAudio)
                note("Deleted after ${dev.murmur.debug.DebugAudioStore.MAX_AGE_MS / 3_600_000} hours. Never sent anywhere.")
                audioCount = infoRow("Files")
                chipRow(chip("Clear audio") { clearDebugAudio() }.apply { contentDescription = "Clear kept dictation audio" })
                keep.onChange { on -> app.dev.keepDebugAudio = on; refreshAudioCount() }
            }
            note("These switches apply immediately.")
        }
        debugToggle?.onChange { on -> onDebugToggle(on) }
        refreshers += { refreshDebugCount(); refreshAudioCount() }
    }

    private fun refreshAudioCount() {
        val v = audioCount ?: return
        thread(name = "dev-audio-count") {
            val n = runCatching { app.debugAudio.prune(); app.debugAudio.list().size }.getOrDefault(0)
            val line = "$n file${if (n == 1) "" else "s"} kept" + if (app.dev.keepDebugAudio) "" else " · off"
            runOnUiThread { v.text = line }
        }
    }

    private fun clearDebugAudio() {
        thread(name = "dev-audio-clear") {
            runCatching { app.debugAudio.clear() }
            runOnUiThread { Toast.makeText(this, "Debug audio cleared", Toast.LENGTH_SHORT).show(); refreshAudioCount() }
        }
    }

    private fun onDebugToggle(on: Boolean) {
        app.dev.debugLog = on
        if (on) { refreshDebugCount(); return }
        thread(name = "dev-debug-count") {
            val n = runCatching { app.debugFile.size() }.getOrDefault(0)
            runOnUiThread {
                if (n == 0 || isFinishing) { refreshDebugCount(); return@runOnUiThread }
                AlertDialog.Builder(this)
                    .setTitle("Clear the debug log?")
                    .setMessage("Logging is off. The file still holds $n entries with your transcripts.")
                    .setPositiveButton("Clear") { _, _ -> clearDebugLog() }
                    .setNegativeButton("Keep") { _, _ -> refreshDebugCount() }
                    .show()
            }
        }
    }

    private fun refreshDebugCount() {
        val v = debugCount ?: return
        thread(name = "dev-debug-count") {
            val n = runCatching { app.debugFile.size() }.getOrDefault(0)
            val errs = app.debugLog.errors.get(); val dropped = app.debugLog.dropped.get()
            val extra = listOfNotNull(errs.takeIf { it > 0 }?.let { "$it write errors" }, dropped.takeIf { it > 0 }?.let { "$it dropped" })
            val line = "$n entries (newest ${dev.murmur.debug.DebugLogFile.MAX_ENTRIES} kept)" + extra.joinToString("") { " · $it" } +
                if (app.dev.debugLog) "" else " · logging off"
            runOnUiThread { v.text = line }
        }
    }

    private fun onViewDebugLog() {
        thread(name = "dev-debug-view") {
            val rows = runCatching { app.debugFile.newestFirst().map(dev.murmur.debug.DebugFormat::summary) }.getOrElse { listOf("Could not read the log: ${it.message}") }
            runOnUiThread {
                if (isFinishing) return@runOnUiThread
                val tv = TextView(this).apply {
                    text = if (rows.isEmpty()) "No entries yet." else rows.joinToString("\n\n")
                    textSize = 12f; setTextIsSelectable(true); setPadding(dp(16), dp(8), dp(16), dp(8))
                }
                AlertDialog.Builder(this)
                    .setTitle("Debug log (newest first)")
                    .setView(android.widget.ScrollView(this).apply { addView(tv) })
                    .setPositiveButton("Close", null)
                    .show()
            }
        }
    }

    private fun onShareDebugLog() {
        thread(name = "dev-debug-share") {
            val n = runCatching { app.debugFile.size() }.getOrDefault(0)
            runOnUiThread {
                if (n == 0) Toast.makeText(this, "The debug log is empty", Toast.LENGTH_SHORT).show()
                else runCatching { startActivity(DebugLogProvider.shareIntent(this)) }
                    .onFailure { Toast.makeText(this, "No app to share with", Toast.LENGTH_SHORT).show() }
            }
        }
    }

    private fun clearDebugLog() {
        thread(name = "dev-debug-clear") {
            runCatching { app.debugFile.clear() }
            runOnUiThread { Toast.makeText(this, "Debug log cleared", Toast.LENGTH_SHORT).show(); refreshDebugCount() }
        }
    }

    // =====================================================================================
    // Status
    // =====================================================================================

    private fun renderStatus() = with(ui) {
        page {
            sectionLabel("LAST DICTATION")
            lateinit var last: TextView
            card { last = infoRow("Active engine") }
            sectionLabel("CIRCUITS")
            lateinit var circuit: TextView
            var cloudCircuit: TextView? = null
            var cleanupCircuit: TextView? = null
            var cleanup: TextView? = null
            card {
                circuit = infoRow("Server / on-device circuit")
                cloudCircuit = infoRow("Cloud speech-to-text circuit")
                cleanupCircuit = infoRow("Cloud cleanup circuit")
            }
            sectionLabel("CLOUD CLEANUP")
            card { cleanup = infoRow("Status") }
            chipRow(chip("Reset circuit") { onResetCircuit() })
            sectionLabel("SERVER INFO (LAST PROBE)")
            lateinit var info: TextView
            card { info = infoRow("Server") }
            sectionLabel("BUILD")
            card {
                infoRow("Version", dev.murmur.data.AppVersion.current.detail())
                infoRow("Native library", capabilitiesLine())
            }
            refreshers += {
                val l = app.lastRoute.value
                last.text = DevText.lastDictation(l?.result, app.dev.load().cloud.cleanupProviderName) +
                    (l?.let { " · " + DateFormat.getTimeInstance().format(Date(it.atMs)) } ?: "")
                circuit.text = circuitText()
                val rs = routeStatus()
                val cc = rs?.cloudCircuit
                cloudCircuit?.text = if (cc == null) "Not loaded" else DevText.circuit(cc, System.currentTimeMillis(), "the key or model changes") { DateFormat.getTimeInstance().format(Date(it)) }
                val lc = rs?.cleanupCircuit
                cleanupCircuit?.text = if (lc == null) "Not loaded" else DevText.circuit(lc, System.currentTimeMillis(), "the key or cleanup settings change") { DateFormat.getTimeInstance().format(Date(it)) }
                cleanup?.text = app.engine.router()?.let { DevText.cleanupStatus(it.cleanupStatus()) } ?: "Not loaded"
                info.text = DevText.serverInfo(app.serverReport())
            }
        }
    }

    /**
     * ENGINE (formerly Permissions' Status card, A20; INSTALL.md's device checklist reads it): native
     * library, speech engine, language, AI cleanup from Functions ([FunctionStatus]), and the phone's AI
     * model only while a function runs on this phone. Lines link to their Settings page.
     */
    private fun LinearLayout.engineStatus(): Unit = with(ui) {
        sectionLabel("ENGINE")
        card {
            when (val lib = app.engine.libraryState()) {
                is NativeMurmurCore.LibraryState.Loaded -> infoRow("Native engine", lib.version).setTextColor(p.ok)
                is NativeMurmurCore.LibraryState.Unavailable -> infoRow("Native engine", "Unavailable. ${lib.message}").setTextColor(p.danger)
            }
            val speech = infoRow("Speech engine")
            val lang = link("Language", SettingsActivity.intent(this@DeveloperActivity, SettingsPages.Page.LANGUAGE), SettingsPages.TITLES.getValue(SettingsPages.Page.LANGUAGE))
            val cleanup = link("AI cleanup", FunctionsPage.intent(this@DeveloperActivity, Fn.CLEANUP), Fn.CLEANUP.title)
            val llm = link(LLM, FunctionsPage.intent(this@DeveloperActivity, Fn.CLEANUP), Fn.CLEANUP.title)
            refreshers += {
                val st = app.engine.state.value
                speech.text = when (st) {
                    is EngineHolder.State.Ready -> "Loaded: ${st.description}"
                    EngineHolder.State.Loading -> app.engine.loadingLabel ?: "Loading model…"
                    is EngineHolder.State.Failed -> st.message
                    EngineHolder.State.NotLoaded -> "Not loaded"
                }
                speech.setTextColor(if (st is EngineHolder.State.Ready) p.ok else if (st is EngineHolder.State.Failed) p.danger else p.text)
                val settings = app.settings.load()
                val d = app.dev.load()
                lang.setValue(app.resolveLanguage(settings, app.dictationGoesOffPhone()).let { dev.murmur.data.LanguageDefault.label(settings.language, it.language, it.source) })
                cleanup.setValue(FunctionStatus.text(Fn.CLEANUP, d, app.serverModels(d)))
                // The phone's AI model matters only while a function runs on it.
                val l = (st as? EngineHolder.State.Ready)?.llm
                llm.view.visibility = if (Functions.phoneAiUsed(d.functions) && l != null) View.VISIBLE else View.GONE
                when (l) {
                    null -> Unit
                    EnginePlan.LlmStatus.Off -> llm.setValue("Off")
                    EnginePlan.LlmStatus.NoModel -> llm.setValue("No GGUF model imported", bad = true)
                    is EnginePlan.LlmStatus.Loaded -> llm.setValue(l.name)
                    is EnginePlan.LlmStatus.Failed -> llm.setValue("Failed to load: ${l.message}", bad = true)
                }
            }
        }
    }

    /** A status line that opens its Settings page; one 48 dp+ row for TalkBack. */
    private inner class Link(val row: DevUi.NavRow, val title: String, val pageTitle: String) {
        val view get() = row.view
        fun setValue(value: String, bad: Boolean = false) {
            row.setSubtitle(value)
            row.subtitle.setTextColor(if (bad) ui.p.danger else ui.p.muted)
            row.view.contentDescription = "$title: $value. Opens $pageTitle settings"
        }
    }

    private fun LinearLayout.link(title: String, page: Intent, pageTitle: String): Link = with(ui) {
        Link(navRow(null, title, "") { startActivity(page) }, title, pageTitle)
    }

    private fun routeStatus() = app.engine.router()?.let { runCatching { it.routeStatus() }.getOrNull() }

    private fun circuitText(): String {
        val rs = routeStatus() ?: return "router not loaded (${app.engine.state.value::class.simpleName})"
        return DevText.circuit(rs.circuit, System.currentTimeMillis()) { DateFormat.getTimeInstance().format(Date(it)) }
    }

    private fun onResetCircuit() {
        val r = app.engine.router()
        if (r == null) { Toast.makeText(this, "No router loaded", Toast.LENGTH_SHORT).show(); return }
        runCatching { r.resetCircuit() }
        refresh()
    }

    private fun capabilitiesLine(): String {
        val c = NativeMurmurCore.capabilities() ?: return "native library not loaded"
        val cc = NativeMurmurCore.cloudCapabilities()
        // The app needs every engine (D123); tools/build-native.sh builds them all.
        val mismatch = if (!c.local || !c.remote || !cc.cloud) " · ⚠ native library mismatch" else ""
        return "native: local=${c.local} remote=${c.remote} cloud=${cc.cloud} asr=${c.asrEngines.joinToString("/").ifEmpty { "-" }} llm=${c.llm} proto=${c.proto} core ${c.coreVersion}$mismatch"
    }

    private fun confirmResetDefaults() {
        AlertDialog.Builder(this)
            .setTitle("Reset server & diagnostics settings?")
            .setMessage("Restores defaults, turns the cloud off and deletes API keys.")
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Reset") { _, _ -> onResetDefaults() }
            .show()
    }

    /** Also forgets the OpenRouter, custom server and plugins' webhook keys (sealed copies and their Keystore keys). */
    private fun onResetDefaults() {
        app.cloudKeys.remove(OpenRouter.ID); app.engine.keyChanged(OpenRouter.ID)
        app.cloudKeys.remove(LiteLLM.ID); app.engine.keyChanged(LiteLLM.ID)
        dev.murmur.data.Plugins.keyed(app.settings.voiceActions)?.forEach { app.cloudKeys.remove(dev.murmur.data.Plugins.keyId(it.id)) }
        app.dev.reset()
        app.org.forget()
        app.migrateFunctions() // D178: the defaults' engines become the explicit choices again
        app.engine.applyDevSettings(app.dev.load())
        recreate()
    }

    companion object {
        const val EXTRA_PAGE = "page"
        const val LLM = "AI model on this phone"
        private const val TEST_SESSION_NOTE = "Sends 1 s of silence through the saved routes"
        private const val PROBE_ACTIVITY = "dev.murmur.probe.EnglishProbeActivity"

        val TITLES = mapOf(
            Page.HUB to "Server & diagnostics", Page.ENGINES to "Engine test",
            Page.DEBUG to "Debug log & audio", Page.STATUS to "Status",
        )

        /** [Page.SERVER] is Settings → Engines now. */
        fun open(ctx: Context, p: Page) =
            if (p == Page.SERVER) EnginesActivity.open(ctx, dev.murmur.data.Functions.Engine.SERVER) else ctx.startActivity(Intent(ctx, DeveloperActivity::class.java).putExtra(EXTRA_PAGE, p.name))

        private fun String.cap() = replaceFirstChar { it.uppercase() }
    }
}
