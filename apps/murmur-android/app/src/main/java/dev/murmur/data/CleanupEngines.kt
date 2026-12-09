package dev.murmur.data

import dev.murmur.data.DevSettings.CleanupRoute

/**
 * AI cleanup's engine as the summaries show it. D178: the engine chosen on Settings → Functions;
 * without a choice, the D36 order (D167: the first switched-on engine that is set up: phone model
 * loaded; server set up and not known to lack an AI model; the cloud allowed and set up). Either
 * way no other engine is tried: when it fails, the formatting rules alone.
 *
 * The phone's entry is also the on-device AI itself ([Settings.llmEnabled]: off unloads the model).
 */
object CleanupEngines {
    fun on(d: DevSettings, s: Settings, r: CleanupRoute): Boolean = when (r) {
        CleanupRoute.LOCAL -> s.llmEnabled && d.cleanupOn(r)
        CleanupRoute.SERVER -> d.cleanupOn(r)
        CleanupRoute.CLOUD -> d.cloudCleanupRouted
    }

    /**
     * The engines a dictation's AI cleanup will try, in order, as the router plans it ([d] = the
     * effective settings; [phoneAi] = the on-device AI is on in a build that has it): switched on,
     * the server set up and not known to lack an AI model ([serverLlm] = `cleanup_status.server_llm`,
     * null = not known yet), the cloud switched on and set up (its consent and key are checked per
     * call, so a missing one is the cloud's failure, as in the router). Empty = no AI cleanup. D167: at
     * most one, the router's engine for AI cleanup (`RouterConfig::engine`); the rest are never tried.
     * [phoneAi] means on with a model: while that model is still loading it isn't set up, so the
     * router's engine is the next one that is (as `RouterConfig::engine` decides).
     */
    fun planned(d: DevSettings, phoneAi: Boolean, serverLlm: Boolean? = null): List<CleanupRoute> =
        // D178: a chosen engine is the plan, set up or not (its failure names it).
        d.functions[Functions.Fn.CLEANUP]?.let { e -> listOf(Functions.cleanupRouteOf(e)).filter { it != CleanupRoute.LOCAL || phoneAi } }
            ?: d.cleanupOrder.filter {
        d.cleanupOn(it) && when (it) {
            CleanupRoute.LOCAL -> phoneAi
            CleanupRoute.SERVER -> d.serverConfigured && serverLlm != false
            CleanupRoute.CLOUD -> d.cloudCleanupRouted && !d.cloud.customNotSetUp
        }
    }.take(1)

    /**
     * [planned] for these settings: the phone's AI counts only when it is on.
     * The one plan every cleanup summary (Settings row, drawer line) is formatted from.
     */
    fun plannedFor(s: Settings, d: DevSettings, serverLlm: Boolean? = null): List<CleanupRoute> =
        planned(d, s.llmEnabled, serverLlm)

    /** A [planned] engine in a summary line: "this phone" / "your server" / "cloud" (D78: whichever provider). */
    fun planName(r: CleanupRoute): String = when (r) {
        CleanupRoute.LOCAL -> "this phone"
        CleanupRoute.SERVER -> "your server"
        CleanupRoute.CLOUD -> SettingsSummary.CLOUD.lowercase()
    }

    /**
     * A cleanup model made active when [hadModel] was false (none before): the phone engine is switched
     * on, both its row ([DevSettings.cleanupOff]) and the on-device AI ([Settings.llmEnabled]). Null
     * when it is on already or a model was there before (a switch turned off with a model stays off).
     */
    fun phoneOnForFirstModel(hadModel: Boolean, s: Settings, d: DevSettings): Pair<Settings, Set<CleanupRoute>>? =
        if (hadModel || (s.llmEnabled && d.cleanupOn(CleanupRoute.LOCAL))) null
        else s.copy(llmEnabled = true) to d.withCleanup(CleanupRoute.LOCAL, true).cleanupOff
}
