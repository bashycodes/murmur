package dev.murmur.ui

import dev.murmur.core.CloudKeyInfo
import dev.murmur.core.CustomModels
import dev.murmur.core.DevText
import dev.murmur.core.HealthReport
import dev.murmur.data.CloudText
import dev.murmur.data.DevSettings
import dev.murmur.data.EngineStatus
import dev.murmur.data.OpenRouter
import dev.murmur.data.ServerHealth
import dev.murmur.ui.EnginesActivity.Companion.OWN_AI
import dev.murmur.ui.EnginesActivity.Companion.SERVER
import kotlin.concurrent.thread

/**
 * D207: a place's page checks each set-up place quietly when it opens, with the manual Tests' own calls
 * ([Probes]): the server's health probe, the AI server's model list and OpenRouter's free key info
 * (never a completion). A result younger than its max age is reused; one check per engine at a time.
 */
class QuietCheck(
    private val tests: EngineStatus.Tests,
    private val health: ServerHealth,
    private val probes: Probes,
    private val nowMs: () -> Long = System::currentTimeMillis,
    private val launch: (() -> Unit) -> Unit = { f -> thread(name = "engines-quiet-check") { f() } },
) {
    /** The calls Test makes, and what is saved now (read again when a result lands). */
    interface Probes {
        /** The speech engine has loaded: OpenRouter's key, and a stored AI server key, live in it. */
        fun ready(): Boolean
        /** The saved server's effective settings; null = none saved. */
        fun savedServer(): DevSettings?
        fun routerHealth(): HealthReport?
        fun server(d: DevSettings): HealthReport
        /** The AI server's saved address, normalised; null = none. */
        fun ownUrl(): String?
        fun ownSetup(): String
        fun ownKeyStored(): Boolean
        fun ownModels(url: String): CustomModels
        /** What the page sees of the stored OpenRouter key; null = none. */
        fun openRouterSetup(): String?
        fun keyInfo(): CloudKeyInfo
    }

    /**
     * Starts the checks that are due; [changed] runs on a check's thread as it starts and ends. True: some wait
     * for the engine; [again] = only those (a server that just failed is not asked again each time).
     */
    fun start(again: Boolean = false, changed: () -> Unit): Boolean {
        val now = nowMs()
        var waiting = false
        if (!again) probes.savedServer()?.let { d ->
            if (ServerHealth.needsProbe(health.latest(d, probes.routerHealth()), now)) run(SERVER, changed) {
                health.check(d, probes.routerHealth(), nowMs, { probes.server(d) }) { probes.savedServer()?.let { ServerHealth.sameServer(it, d) } == true }
            }
        }
        probes.ownUrl()?.let { url ->
            val setup = probes.ownSetup()
            when {
                !tests.stale(OWN_AI, setup, now) -> Unit
                // A stored key is lent only by the engine; without it the server would refuse us.
                probes.ownKeyStored() && !probes.ready() -> waiting = true
                else -> run(OWN_AI, changed) { ownResult(setup, now, probes.ownModels(url)) }
            }
        }
        probes.openRouterSetup()?.let { setup ->
            when {
                !tests.stale(OpenRouter.NAME, setup, now) -> Unit
                !probes.ready() -> waiting = true
                else -> run(OpenRouter.NAME, changed) { keyResult(setup, now, probes.keyInfo()) }
            }
        }
        return waiting
    }

    /** The AI server's model list for [setup], from a check started at [startedAt] (Test's too). */
    fun ownResult(setup: String, startedAt: Long, m: CustomModels) =
        tests.record(OWN_AI, setup, m.error == null, CloudText.customModelsLine(m), m.error, startedAt, probes::ownSetup)

    /** OpenRouter's key info for [setup], from a check started at [startedAt] (Test's too). */
    fun keyResult(setup: String, startedAt: Long, k: CloudKeyInfo) =
        tests.record(OpenRouter.NAME, setup, k.error == null, DevText.keyInfo(k), k.error, startedAt, { probes.openRouterSetup().orEmpty() }, k.limitRemaining)

    private fun run(engine: String, changed: () -> Unit, check: () -> Unit) =
        launch { if (tests.quietly(engine) { changed(); check() }) changed() }
}
