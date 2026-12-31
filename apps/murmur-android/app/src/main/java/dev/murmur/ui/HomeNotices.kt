package dev.murmur.ui

import android.app.Activity
import android.os.Handler
import android.os.Looper
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.CloudPage
import dev.murmur.data.EnginePlan
import dev.murmur.data.Functions.Engine
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.ShellPages
import dev.murmur.data.ShellPages.Tab
import dev.murmur.server.AppUpdates

/** The problems (and offers) above Home's cards: works out which there are and hands them to [show]; re-checked while Home is in front. */
internal class HomeNotices(private val activity: Activity, private val ui: DevUi, private val show: (List<HomeTab.Notice>) -> Unit) {
    private val app get() = MurmurApp.of(activity)
    private val main = Handler(Looper.getMainLooper())
    private var shown: String? = null
    private val poll = object : Runnable {
        override fun run() {
            val sig = signature()
            if (sig != shown) { shown = sig; update() }
            main.postDelayed(this, 2_000)
        }
    }

    fun start() { stop(); shown = null; poll.run() }

    fun stop() = main.removeCallbacks(poll)

    private fun signature() = listOf(
        PermissionsActivity.setupState(activity), app.engine.state.value, app.engine.libraryState()::class.simpleName,
    ).joinToString("|") { if (it is EngineHolder.State.Ready) "ready" else it.toString() }

    fun update() {
        val out = ArrayList<HomeTab.Notice>()
        ShellPages.permissionsCallout(PermissionsActivity.setupState(activity))?.let { (lead, text) ->
            out += HomeTab.Notice(lead, text) { activity.startActivity(PermissionsActivity.intent(activity)) }
        }
        when (val lib = app.engine.libraryState()) {
            is NativeMurmurCore.LibraryState.Unavailable -> out += HomeTab.Notice(
                "Speech engine unavailable.",
                lib.message,
            ) { activity.startActivity(MainActivity.intent(activity, Tab.SETTINGS)) }
            is NativeMurmurCore.LibraryState.Loaded -> NativeMurmurCore.capabilities()?.let { c ->
                // The app needs the phone engine and the server route (D123); tools/build-native.sh builds both.
                if (!c.local || !c.remote) out += HomeTab.Notice(
                    "Native library mismatch.",
                    "Rebuild it with tools/build-native.sh.",
                ) {}
            }
        }
        (app.engine.state.value as? EngineHolder.State.Failed)?.let { f ->
            out += HomeTab.Notice("Speech engine failed.", f.message) { SettingsActivity.open(activity, Page.FUNCTIONS) }
        }
        // D225: the organization setup still misses its speech model.
        if (!app.engine.phoneSpeechReady() && app.org.view()?.modelPending == true)
            out += HomeTab.Notice(MainActivity.FINISH_ORG, MainActivity.FINISH_ORG_TEXT) { activity.startActivity(OrgSetupActivity.intent(activity)) }
        // D121: optional, until some cleanup engine works or it is dismissed (no step for anyone).
        val ready = app.engine.state.value as? EngineHolder.State.Ready
        if (CloudPage.showSetupCleanupCard(
                app.dev.setupCleanupDismissed, app.dev.load(),
                serverAi = app.engine.router()?.cleanupStatus()?.serverLlm == true,
                phoneAi = ready?.llm is EnginePlan.LlmStatus.Loaded,
            )) out += HomeTab.Notice(SETUP_CLEANUP, SETUP_CLEANUP_TEXT, "Dismiss", { app.dev.setupCleanupDismissed = true; update() }) {
            EnginesActivity.open(activity, Engine.OWN_AI)
        }
        val update = app.updates.view
        if (update != AppUpdates.View.None) out += HomeTab.Notice(
            update.lead, update.text, update.button, { app.updates.press() },
            onClick = (update as? AppUpdates.View.Available)?.offer?.takeIf { it.notes.isNotEmpty() }?.let { o ->
                { ui.confirm("Murmur ${o.version}", o.notes.joinToString("\n\n"), AppUpdates.UPDATE, onYes = { app.updates.update() }) }
            },
        )
        show(out)
    }

    companion object {
        /** D121 Home card (lead, text). */
        const val SETUP_CLEANUP = "Set up AI cleanup."
        const val SETUP_CLEANUP_TEXT = "Optional: tidy dictations with the AI server."
    }
}
