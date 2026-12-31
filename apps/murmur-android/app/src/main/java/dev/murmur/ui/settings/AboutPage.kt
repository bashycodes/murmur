package dev.murmur.ui.settings

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.view.View
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import dev.murmur.BuildConfig
import dev.murmur.EngineHolder
import dev.murmur.R
import dev.murmur.core.CircuitStatus
import dev.murmur.core.DevText
import dev.murmur.core.Lockout
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.AppVersion
import dev.murmur.data.DevSettings
import dev.murmur.data.DevSummary
import dev.murmur.data.EnginePlan
import dev.murmur.data.FunctionStatus
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.data.PlaceFailure
import dev.murmur.data.Plugins
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SetupChecklist
import dev.murmur.data.ShellPages
import dev.murmur.debug.DebugAudioStore
import dev.murmur.debug.DebugFormat
import dev.murmur.ui.DebugLogProvider
import dev.murmur.ui.DevUi
import dev.murmur.ui.InsightsActivity
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.SetupEntry
import dev.murmur.ui.dp
import dev.murmur.ui.openInBrowser
import java.text.DateFormat
import java.util.Date
import kotlin.concurrent.thread

/** The version, whether each part works, what a bug report needs, Insights, help, and the reset. */
internal class AboutPage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.ABOUT)
    private val check = ServerCheck(host, ::showStatus)
    private lateinit var speech: TextView
    private lateinit var cleanup: TextView
    private lateinit var bubble: TextView
    private lateinit var insights: ValueLine
    private lateinit var log: DevUi.ToggleRow
    private lateinit var logActions: View
    private lateinit var audio: DevUi.ToggleRow
    private lateinit var audioItem: View
    private lateinit var audioActions: View

    override fun build(col: LinearLayout): Unit = with(ui) {
        col.card {
            navRow(null, "${ShellPages.APP_NAME} ${AppVersion.current.version}", chevron = false) { copy(AppVersion.current.label()) }
            speech = infoRow(Fn.SPEECH.title)
            cleanup = infoRow(Fn.CLEANUP.title)
            bubble = infoRow(SettingsPages.TITLES.getValue(Page.BUBBLE))
        }
        col.action(COPY_REPORT) { copy(report()) }
        col.card {
            insights = valueLine(this, InsightsActivity.TITLE) { host.startActivity(Intent(host, InsightsActivity::class.java)) }
            // Only a brand with steps of its own: Android's own permission is in the setup.
            if (SetupEntry.hasMakerSteps()) navRow(null, "Keep Murmur running") { SetupEntry.keepRunning(host, ui) }
            navRow(null, "Help", endIcon = R.drawable.ic_lw_external) { host.openInBrowser(ShellPages.PROJECT_URL) }
        }
        col.card {
            item {
                log = toggleRow("Debug log", "Contains your text", app.dev.debugLog)
                log.onChange(::onLog)
                logActions = chipRow(
                    chip("View") { viewLog() }.apply { contentDescription = "View the debug log" },
                    chip("Share") { shareLog() }.apply { contentDescription = "Share the debug log" },
                    chip("Clear") { clearLog() }.apply { contentDescription = CLEAR_LOG },
                )
            }
            audioItem = item {
                val hours = DebugAudioStore.MAX_AGE_MS / 3_600_000
                audio = toggleRow("Keep last audio", "Your last ${DebugAudioStore.MAX_FILES} dictations, for $hours hours", app.dev.keepDebugAudio)
                audio.onChange { on -> if (on != app.dev.keepDebugAudio) { app.dev.keepDebugAudio = on; showDebug() } }
                audioActions = chipRow(chip("Clear") { clearAudio() }.apply { contentDescription = CLEAR_AUDIO })
            }.apply { visibility = View.GONE }
        }
        logActions.visibility = View.GONE; audioActions.visibility = View.GONE
        col.card { navRow(null, RESET, danger = true, chevron = false) { confirmReset() } }
        showStatus()
    }

    override fun refresh() {
        showStatus()
        check.checkServer()
        showDebug()
        thread(name = "about-insights") {
            val words = runCatching { app.insights.summary().totalWords }.getOrNull() ?: return@thread
            host.runOnUiThread { insights.show("${ShellPages.compact(words)} words") }
        }
    }

    private fun copy(text: String) {
        host.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(ShellPages.APP_NAME, text))
        Toast.makeText(host, "Copied", Toast.LENGTH_SHORT).show()
    }

    // ---- does it work? ----

    private fun showStatus() {
        val d = app.dev.load()
        val last = app.failures.speech.value
        show(speech, problem(d, Fn.SPEECH, last) ?: if (hebrewCounts(d)) problem(d, Fn.HEBREW_SPEECH, last)?.let { "${Fn.HEBREW_SPEECH.title}: $it" } else null)
        show(cleanup, problem(d, Fn.CLEANUP, app.failures.cleanup.value) ?: Functions.waiting(d, Fn.CLEANUP).firstOrNull()?.let { "${it.title}: ${problem(d, it, null)}" })
        val missing = SetupChecklist.rows(SetupEntry.state(host)).filter { !it.ok && it.action != null && it.need == SetupChecklist.Need.REQUIRED }
        show(bubble, if (missing.isNotEmpty()) "Needs: " + missing.joinToString(", ") { it.title } else bubbleValue(app).takeIf { it != "On" })
    }

    /** Hebrew speech has a place of its own; one that is off or on this phone matters only to who dictates Hebrew. */
    private fun hebrewCounts(d: DevSettings): Boolean {
        val inUse = (app.keyboardLanguages() + app.settings.load().language).any(HebrewModels::isHebrew)
        val e = Functions.engine(d, Fn.HEBREW_SPEECH) ?: return false // it goes where Speech to text goes
        // Waiting for OpenRouter's OK, it fails also where Speech to text works.
        return Fn.HEBREW_SPEECH in Functions.waiting(d, Fn.SPEECH) || Functions.hebrewShown(d, inUse) && (inUse || e != Engine.OFF)
    }

    private fun show(v: TextView, problem: String?) { (problem ?: "Works").let { if (v.text.toString() != it) v.text = it } }

    /** Why [f] doesn't work now, as far as it is known; null = no problem known. */
    private fun problem(d: DevSettings, f: Fn, last: PlaceFailure?): String? {
        val e = Functions.engine(d, f) ?: Engine.OFF
        if (e == Engine.OFF) return "Off"
        val place = e.inSentence.replaceFirstChar(Char::uppercase)
        cantStart(d, app.functionsSetup(), f)?.let { return if (it.startsWith(NEEDS)) "$place ${it.replaceFirstChar(Char::lowercase)}" else it }
        val report = if (e == Engine.SERVER) app.serverReport(d) else null
        return when {
            e == Engine.DEVICE -> when (val st = app.engine.state.value) {
                is EngineHolder.State.Failed -> st.message.takeIf { f != Fn.CLEANUP }
                is EngineHolder.State.Ready -> "The AI model didn't load".takeIf { f == Fn.CLEANUP && st.llm is EnginePlan.LlmStatus.Failed }
                else -> null
            }
            check.engineErrors(d)[e] != null -> when (check.engineErrors(d)[e]) {
                "connect_failed", "timeout" -> "$place isn't answering"
                "auth_failed" -> "$place rejects the key"
                Lockout.CODE -> "$place has locked this phone out"
                else -> "$place gives an error"
            }
            // The last dictation failed there, and the place has not answered since.
            last?.engine == e && (report?.checkedAtMs ?: 0) < last.atMs -> last.reason.removeSuffix(".")
            e == Engine.SERVER && report == null -> "Not checked yet"
            else -> null
        }
    }

    // ---- the report ----

    /** For a bug report: versions, places, circuits and the last dictation's timing. Never what was said, an address or a key. */
    private fun report(): String {
        val d = app.dev.load()
        val names = app.serverModels(d)
        val router = app.engine.router()
        val rs = router?.let { runCatching { it.routeStatus() }.getOrNull() }
        fun circuit(c: CircuitStatus?) = if (c == null) "not loaded" else
            DevText.circuit(c, System.currentTimeMillis()) { DateFormat.getTimeInstance().format(Date(it)) }
        val library = when (val l = app.engine.libraryState()) {
            is NativeMurmurCore.LibraryState.Loaded -> l.version
            is NativeMurmurCore.LibraryState.Unavailable -> "unavailable: ${l.message}"
        }
        val engine = when (val st = app.engine.state.value) {
            is EngineHolder.State.Ready -> "loaded: ${st.description}"
            is EngineHolder.State.Failed -> "failed: ${st.message}"
            EngineHolder.State.Loading -> "loading"
            EngineHolder.State.NotLoaded -> "not loaded"
        }
        val server = app.serverReport(d)
        val last = app.lastRoute.value
        return listOfNotNull(
            "${ShellPages.APP_NAME} ${AppVersion.current.detail()}",
            "Android ${android.os.Build.VERSION.RELEASE}, ${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL}",
            "Library: $library",
            capabilities(),
            "Speech engine: $engine",
            *Fn.entries.filter { Functions.engine(d, it) != null }.map { FunctionStatus.line(it, d, names) }.toTypedArray(),
            "${SettingsPages.TITLES.getValue(Page.LANGUAGE)}: ${app.settings.load().language.ifEmpty { "phone" }}",
            "Last dictation: " + (last?.let { "${DevSummary.lastShort(it.result)} · ${it.result.status}" } ?: "none"),
            "Circuits: server ${circuit(rs?.circuit)}, speech ${circuit(rs?.cloudCircuit)}, cleanup ${circuit(rs?.cleanupCircuit)}",
            router?.let { "AI cleanup: " + DevText.cleanupStatus(it.cleanupStatus().copy(host = "")) },
            // Its message can name the address.
            server?.let { "Murmur server: " + if (it.ok) DevText.serverInfo(it) else "last check failed, ${it.error}" },
            "OpenRouter: " + DevSummary.cloud(d, app.cloudKeys.has(OpenRouter.ID)),
        ).joinToString("\n")
    }

    private fun capabilities(): String {
        val c = NativeMurmurCore.capabilities() ?: return "Native library not loaded"
        val cc = NativeMurmurCore.cloudCapabilities()
        // The app needs every engine (D123); tools/build-native.sh builds them all.
        val mismatch = if (!c.local || !c.remote || !cc.cloud) " · native library mismatch" else ""
        return "native: local=${c.local} remote=${c.remote} cloud=${cc.cloud} asr=${c.asrEngines.joinToString("/").ifEmpty { "-" }} " +
            "llm=${c.llm} proto=${c.proto} core ${c.coreVersion}$mismatch"
    }

    // ---- debug log and audio (D21: on this phone only, with what was said) ----

    /** The switches, and what can be done with what is still here. The files are read off the main thread. */
    private fun showDebug() {
        log.isChecked = app.dev.debugLog
        audio.isChecked = app.dev.keepDebugAudio
        thread(name = "about-debug") {
            val entries = runCatching { app.debugFile.size() }.getOrDefault(0)
            val files = runCatching { app.debugAudio.prune(); app.debugAudio.list().size }.getOrDefault(0)
            host.runOnUiThread {
                logActions.visibility = if (app.dev.debugLog || entries > 0) View.VISIBLE else View.GONE
                if (BuildConfig.DEBUG || app.dev.keepDebugAudio || files > 0) audioItem.visibility = View.VISIBLE
                audioActions.visibility = if (files > 0) View.VISIBLE else View.GONE
            }
        }
    }

    private fun onLog(on: Boolean) {
        if (on == app.dev.debugLog) return
        app.dev.debugLog = on
        showDebug()
        if (!on) thread(name = "about-debug-count") {
            val n = runCatching { app.debugFile.size() }.getOrDefault(0)
            host.runOnUiThread {
                if (n > 0 && !host.isFinishing) ui.confirm("Clear the debug log?", "It is off now. $n entries with your text are still here.", "Clear", onYes = ::clearLog)
            }
        }
    }

    private fun viewLog() {
        thread(name = "about-debug-view") {
            val rows = runCatching { app.debugFile.newestFirst().map(DebugFormat::summary) }.getOrElse { listOf("Couldn't read the log: ${it.message}") }
            host.runOnUiThread {
                if (host.isFinishing) return@runOnUiThread
                val text = TextView(host).apply {
                    text = if (rows.isEmpty()) "No entries yet." else rows.joinToString("\n\n")
                    textSize = 12f; setTextIsSelectable(true); setPadding(host.dp(16), host.dp(8), host.dp(16), host.dp(8))
                }
                android.app.AlertDialog.Builder(host).setTitle("Debug log (newest first)")
                    .setView(ScrollView(host).apply { addView(text) }).setPositiveButton("Close", null).show()
            }
        }
    }

    private fun shareLog() {
        thread(name = "about-debug-share") {
            val n = runCatching { app.debugFile.size() }.getOrDefault(0)
            host.runOnUiThread {
                if (n == 0) toast("The debug log is empty")
                else runCatching { host.startActivity(DebugLogProvider.shareIntent(host)) }.onFailure { toast("No app to share with") }
            }
        }
    }

    private fun clearLog() = clear("Debug log cleared") { app.debugFile.clear() }
    private fun clearAudio() = clear("Kept audio deleted") { app.debugAudio.clear() }

    private fun clear(done: String, f: () -> Unit) {
        thread(name = "about-debug-clear") {
            val ok = runCatching(f).isSuccess
            host.runOnUiThread { toast(if (ok) done else "Couldn't delete it"); showDebug() }
        }
    }

    private fun toast(text: String) = Toast.makeText(host, text, Toast.LENGTH_SHORT).show()

    // ---- reset ----

    private fun confirmReset() = ui.confirm(
        "$RESET?", "This resets or deletes:\n" + RESET_GROUPS.joinToString("\n") { "• $it" } + "\n\n$RESET_KEEPS", "Reset", onYes = ::reset,
    )

    /** What [RESET_GROUPS] says: every key with its Keystore key, the places, and the organization's setup. */
    private fun reset() {
        for (id in listOf(OpenRouter.ID, LiteLLM.ID)) { app.cloudKeys.remove(id); app.engine.keyChanged(id) }
        Plugins.keyed(app.settings.voiceActions)?.forEach { app.cloudKeys.remove(Plugins.keyId(it.id)) }
        val warm = app.dev.load().keepLocalWarm
        app.dev.reset()
        app.org.forget()
        app.migrateFunctions() // D178: the defaults' engines become the explicit choices again
        // Neither a place nor a key.
        if (!warm) app.dev.save(app.dev.load().copy(keepLocalWarm = false))
        app.engine.applyDevSettings(app.dev.load())
        host.rebuild()
        ui.announce("Places and keys are reset")
    }

    companion object {
        const val COPY_REPORT = "Copy report"
        const val CLEAR_LOG = "Clear the debug log"
        const val CLEAR_AUDIO = "Delete the kept audio"
        const val RESET = "Reset places and keys"
        val RESET_GROUPS = listOf(
            "Where things run", "Server and AI server addresses, and the server's time limits", "All keys, also those of plugins and automation apps", "OpenRouter settings",
            "Your organization's setup", "Tile plugin, debug log and debug audio switches",
        )
        const val RESET_KEEPS = "Dictations, dictionary, notes and plugins stay."
    }
}
