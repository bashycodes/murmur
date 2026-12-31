package dev.murmur.ui.settings

import android.app.Activity
import dev.murmur.MurmurApp
import dev.murmur.data.DevSettings
import dev.murmur.data.FunctionStatus
import dev.murmur.data.Functions.Engine
import dev.murmur.data.OpenRouter
import dev.murmur.data.ServerHealth
import dev.murmur.ui.EnginesActivity
import kotlin.concurrent.thread

/** What is known about the engines set up here, for the pages that say so; [onChecked] runs on the main thread after a probe. */
internal class ServerCheck(private val activity: Activity, private val onChecked: () -> Unit) {
    private val app get() = MurmurApp.of(activity)
    /** A probe of the saved server runs. */
    private var checking = false

    /** The engines whose last check failed, with its error code: the Murmur server's newest probe, the others' Tests. */
    fun engineErrors(d: DevSettings): Map<Engine, String> {
        val now = System.currentTimeMillis()
        return listOfNotNull(
            app.serverReport(d)?.takeIf { !it.ok }?.let { Engine.SERVER to it.error.orEmpty() },
            app.engineTests.error(EnginesActivity.OWN_AI, app.ownAiSetup(d), now)?.let { Engine.OWN_AI to it },
            app.engineTests.error(OpenRouter.NAME, app.cloudKeys.masked(OpenRouter.ID), now)?.let { Engine.OPENROUTER to it },
        ).toMap()
    }

    /**
     * Refreshes the Murmur server's state ([MurmurApp.serverReport]): one probe of the saved config when
     * the last one is old (off the main thread; a few bytes over your LAN / VPN).
     */
    fun checkServer() {
        val d = app.dev.load()
        // Any function counts: Read aloud alone leaves the old switches off.
        val used = d.allowServer || FunctionStatus.usedBy(d, Engine.SERVER).isNotEmpty()
        if (!used || !d.serverConfigured || checking) return
        val e = d.effective()
        val r = app.engine.router() ?: return
        checking = true
        thread(name = "settings-health") {
            // probeSaved reaches the router's config: share it only while that is still the saved one.
            app.serverHealth.check(e, app.routerHealth(), System::currentTimeMillis, r::probeSaved) {
                app.engine.router() === r && ServerHealth.sameServer(app.dev.load().effective(), e)
            }
            activity.runOnUiThread {
                checking = false
                if (!activity.isFinishing && !activity.isDestroyed) onChecked()
            }
        }
    }
}
