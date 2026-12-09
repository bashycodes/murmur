package dev.murmur.data

import dev.murmur.data.DevSettings.Route

/**
 * Which speech-to-text engines a dictation can use, as [CleanupEngines] is for AI cleanup: the one
 * plan the Settings hub's Speech to text row and the drawer's line are both formatted from, so
 * they cannot disagree, and neither calls an engine ready that has nothing to run with.
 */
object SpeechEngines {
    /**
     * The phone can transcribe: the mock engine, or what [set] (the engine holder's load set for the
     * current language, [LoadSet.of]) loads is installed. A language's own model ([LoadSet.Language],
     * [LoadSet.Both]) is only planned when installed; the default one needs [defaultInstalled]
     * ([EnginePlan.defaultInstalled]: whisper, or Parakeet when selected).
     */
    fun phoneReady(s: Settings, set: LoadSet, defaultInstalled: () -> Boolean): Boolean = s.mockEngine || when (set) {
        LoadSet.Default -> defaultInstalled()
        is LoadSet.Language, LoadSet.Both -> true
    }

    /** The engines switched on, in try order ([d] = the stored settings). */
    fun on(d: DevSettings): List<Route> {
        // D178: a chosen engine is the only one.
        d.functions[Functions.Fn.SPEECH]?.let { return listOfNotNull(Functions.routeOf(it)) }
        val e = d.effective()
        return DevPages.engines(e).filter { DevPages.engineOn(e, it) }
    }

    /**
     * The engines a dictation will try, in order: switched on and able to run ([phoneReady] for the
     * phone, a server address for your server, consent for the cloud). Empty = dictation cannot work yet.
     */
    fun planned(d: DevSettings, phoneReady: Boolean): List<Route> {
        val e = d.effective()
        return on(d).filter {
            when (it) {
                Route.SERVER -> e.serverConfigured
                Route.CLIENT -> phoneReady
                Route.CLOUD -> e.cloud.stt.consentOk
            }
        }
    }

    /** What an engine that is on but not [planned] still needs, when none can run ("Not set up: …"). */
    fun setupHint(r: Route): String = when (r) {
        Route.SERVER -> "add your server"
        Route.CLIENT -> "import a speech model"
        Route.CLOUD -> "allow ${OpenRouter.NAME}"
    }

    /** An engine that is on but not [planned], next to the ones that run ("This phone · server not set up"). */
    fun notReady(r: Route): String = when (r) {
        Route.SERVER -> "server not set up"
        Route.CLIENT -> "no phone model"
        Route.CLOUD -> "${OpenRouter.NAME} not allowed"
    }
}
