package dev.murmur.data

import dev.murmur.data.DevSettings.CleanupRoute
import dev.murmur.data.DevSettings.CommandRoute
import dev.murmur.data.DevSettings.Route
import org.json.JSONObject

/**
 * Settings → Functions (D178): each function's one engine (D167), chosen on that page only. Stored
 * in the `dev` prefs as [DevSettings.functions] and sent to the router as `RouterConfig.functions`,
 * where it wins over the old ranked lists and switches (D171, D173). Read aloud's choice is the
 * phone's ([dev.murmur.service.ReadAloud]); Calls always run on this phone (D46) and store nothing.
 *
 *  * [migrate]: once, each function without a choice gets the engine it runs on today ([today]),
 *    so an upgrade changes nothing.
 *  * [set]: the page's write. It keeps the old lists and switches in step (the chosen engine first
 *    and on), so what loads at start (the phone's models, the server probe) agrees with the choice.
 *  * [followProvider]: the phone has one Cloud provider (D78) for AI cleanup and Translate; a
 *    provider change moves their cloud choice with it.
 */
object Functions {
    /** `murmur_core::engines::Function`, the ones the phone has, in page order. */
    enum class Fn(val wire: String, val title: String) {
        SPEECH("speech", "Speech to text"),
        HEBREW_SPEECH("hebrew_speech", "Hebrew speech"),
        CLEANUP("cleanup", "AI cleanup"),
        COMMANDS("commands", "Commands & plugins"),
        TRANSLATE("translate", "Translate"),
        READ_ALOUD("read_aloud", "Read aloud"),
        CALLS("calls", "Calls"),
    }

    /** `murmur_core::engines::Engine`. */
    enum class Engine(val wire: String, val label: String) {
        DEVICE("device", "This phone"),
        SERVER("server", "Your server"),
        OWN_AI("own_ai", LiteLLM.NAME),
        OPENROUTER("openrouter", OpenRouter.NAME),
    }

    /** What the page knows of the setup besides [DevSettings] and [Settings] (never a key itself). */
    data class Setup(
        val openRouterKey: Boolean = false,
        /** The phone can transcribe ([SpeechEngines.phoneReady]). */
        val phoneSpeech: Boolean = true,
        val hebrewModel: Boolean = false,
        /** An AI model (GGUF) is imported. */
        val phoneAi: Boolean = false,
    )

    private val TEXT = setOf(Fn.CLEANUP, Fn.TRANSLATE)
    private fun speechLike(f: Fn) = f == Fn.SPEECH || f == Fn.HEBREW_SPEECH
    private fun textLike(f: Fn) = f == Fn.CLEANUP || f == Fn.TRANSLATE || f == Fn.COMMANDS

    /** The engines [f]'s dropdown lists: commands never your server, Read aloud never OpenRouter, calls only the phone. */
    fun offered(f: Fn): List<Engine> = when (f) {
        Fn.SPEECH, Fn.HEBREW_SPEECH -> listOf(Engine.DEVICE, Engine.SERVER, Engine.OPENROUTER)
        Fn.CLEANUP, Fn.TRANSLATE -> Engine.entries
        Fn.COMMANDS -> listOf(Engine.DEVICE, Engine.OWN_AI, Engine.OPENROUTER)
        Fn.READ_ALOUD -> listOf(Engine.DEVICE, Engine.SERVER, Engine.OWN_AI)
        Fn.CALLS -> listOf(Engine.DEVICE)
    }

    /** Why [e] can't run [f] yet (the option is disabled, with "Set up in Engines"); null = set up. */
    fun missing(d: DevSettings, setup: Setup, f: Fn, e: Engine): String? = when (e) {
        Engine.DEVICE -> when {
            f == Fn.SPEECH && !setup.phoneSpeech -> "No speech model"
            f == Fn.HEBREW_SPEECH && !setup.hebrewModel -> "No Hebrew model"
            textLike(f) && !setup.phoneAi -> "No AI model"
            else -> null
        }
        Engine.SERVER -> NOT_SET_UP.takeIf { !d.serverConfigured || (f == Fn.READ_ALOUD && d.token.isBlank()) }
        Engine.OWN_AI -> NOT_SET_UP.takeIf {
            if (f == Fn.READ_ALOUD) d.cloud.customCleanup.baseUrl.isBlank() else !d.cloud.customCleanup.ready
        }
        Engine.OPENROUTER -> NOT_SET_UP.takeIf { !setup.openRouterKey }
    }

    const val NOT_SET_UP = "Not set up"

    private fun engineOf(r: CleanupRoute, d: DevSettings) = when (r) {
        CleanupRoute.LOCAL -> Engine.DEVICE
        CleanupRoute.SERVER -> Engine.SERVER
        CleanupRoute.CLOUD -> providerEngine(d.cloud)
    }

    /** The cloud engine the text functions' gate uses: the D78 Cloud provider. */
    fun providerEngine(c: CloudSettings) = if (c.customProvider) Engine.OWN_AI else Engine.OPENROUTER

    fun routeOf(e: Engine) = when (e) {
        Engine.DEVICE -> Route.CLIENT
        Engine.SERVER -> Route.SERVER
        Engine.OWN_AI, Engine.OPENROUTER -> Route.CLOUD
    }

    fun cleanupRouteOf(e: Engine) = when (e) {
        Engine.DEVICE -> CleanupRoute.LOCAL
        Engine.SERVER -> CleanupRoute.SERVER
        Engine.OWN_AI, Engine.OPENROUTER -> CleanupRoute.CLOUD
    }

    /**
     * What [f] runs on with the old lists and switches alone (any choice ignored), as the router and
     * Read aloud decide it today: speech D171's rule (the first allowed route that is set up, else the
     * first allowed one; Hebrew speech the same), the text functions `RouterConfig::engine` (D167:
     * the first entry switched on and set up; translation with this phone last; commands their
     * `command_route`), Read aloud D173's. Null = nothing is on.
     */
    fun today(d0: DevSettings, s: Settings, setup: Setup, f: Fn): Engine? {
        val d = d0.copy(functions = emptyMap()).effective()
        val phoneAi = s.llmEnabled && setup.phoneAi
        fun firstCleaner(order: List<CleanupRoute>) = order.firstOrNull { r ->
            d.cleanupOn(r) && when (r) {
                CleanupRoute.LOCAL -> phoneAi
                CleanupRoute.SERVER -> d.serverConfigured
                CleanupRoute.CLOUD -> d.cloudCleanupRouted && !d.cloud.customNotSetUp
            }
        }?.let { engineOf(it, d) }
        return when (f) {
            Fn.SPEECH, Fn.HEBREW_SPEECH -> {
                val allowed = SpeechEngines.on(d)
                val r = allowed.firstOrNull {
                    when (it) {
                        Route.SERVER -> d.serverConfigured
                        Route.CLIENT -> true
                        Route.CLOUD -> d.cloud.stt.consentOk && setup.openRouterKey
                    }
                } ?: allowed.firstOrNull()
                when (r) {
                    null -> null
                    Route.SERVER -> Engine.SERVER
                    Route.CLIENT -> Engine.DEVICE
                    Route.CLOUD -> Engine.OPENROUTER
                }
            }
            Fn.CLEANUP -> firstCleaner(d.cleanupOrder)
            Fn.TRANSLATE -> firstCleaner(d.cleanupOrder.filter { it != CleanupRoute.LOCAL } + CleanupRoute.LOCAL)
            Fn.COMMANDS -> when (d.commandRoute) {
                CommandRoute.OWN_SERVER -> Engine.OWN_AI
                CommandRoute.OPENROUTER -> Engine.OPENROUTER
                CommandRoute.LOCAL -> Engine.DEVICE
                CommandRoute.CLEANUP -> firstCleaner(d.cleanupOrder.filter { it != CleanupRoute.SERVER })
            }
            Fn.READ_ALOUD -> when {
                s.readAloudMurmurVoice != Settings.SERVER_VOICE_OFF && d.serverConfigured && d.token.isNotBlank() -> Engine.SERVER
                s.readAloudServerModel.isNotBlank() -> Engine.OWN_AI
                else -> Engine.DEVICE
            }
            Fn.CALLS -> Engine.DEVICE
        }
    }

    /** [f]'s engine now: the choice, else [today]. */
    fun engine(d: DevSettings, s: Settings, setup: Setup, f: Fn): Engine? =
        if (f == Fn.CALLS) Engine.DEVICE else d.functions[f] ?: today(d, s, setup, f)

    /** Each function without a choice gets [today]'s engine (none when nothing is on). Calls store nothing. */
    fun migrate(d: DevSettings, s: Settings, setup: Setup): Map<Fn, Engine> =
        Fn.entries.filter { it != Fn.CALLS }.mapNotNull { f -> (d.functions[f] ?: today(d, s, setup, f))?.let { f to it } }.toMap()

    /**
     * D78: AI cleanup's and Translate's cloud choice follows the Cloud provider (one gate), and
     * speech on OpenRouter is dropped while the own AI server is the provider (it turns cloud speech
     * off on the phone, [DevSettings.oneCloudProvider]): speech then runs on what the old lists pick.
     */
    fun followProvider(m: Map<Fn, Engine>, c: CloudSettings): Map<Fn, Engine> {
        val p = providerEngine(c)
        return m.mapValues { (f, e) -> if (f in TEXT && (e == Engine.OWN_AI || e == Engine.OPENROUTER)) p else e }
            .filter { (f, e) -> !(speechLike(f) && e == Engine.OPENROUTER && c.customProvider) }
    }

    /** What [set] changed. [note]: other functions moved with the cloud provider. */
    data class Change(val dev: DevSettings, val settings: Settings, val note: String? = null)

    sealed interface Outcome {
        data class Done(val change: Change) : Outcome
        data class Refused(val message: String) : Outcome
        /** OpenRouter has no consent yet for this use: ask, then [set] again with consent. */
        data class AskConsent(val audio: Boolean) : Outcome
    }

    /**
     * The page's write: [f] runs on [e] from now on (null: AI cleanup off, its only "no engine").
     * [consent] = the user just accepted sending audio (speech) or text to OpenRouter.
     */
    fun set(d: DevSettings, s: Settings, setup: Setup, f: Fn, e: Engine?, consent: Boolean, nowMs: Long): Outcome {
        if (e == null) {
            if (f != Fn.CLEANUP) return Outcome.Refused("${f.title} needs an engine.")
            val fns = d.functions - f
            val keepAi = fns[Fn.COMMANDS] == Engine.DEVICE || fns[Fn.TRANSLATE] == Engine.DEVICE
            return Outcome.Done(Change(
                d.copy(functions = fns, allowCloudCleanup = false, cleanupOff = setOf(CleanupRoute.LOCAL, CleanupRoute.SERVER)),
                s.copy(llmEnabled = keepAi),
            ))
        }
        if (e !in offered(f) || f == Fn.CALLS) return Outcome.Refused("${f.title} can't run on ${e.label.lowercase()}.")
        if (missing(d, setup, f, e) != null) return Outcome.Refused("Set up ${e.label.lowercase()} in Engines first.")
        var n = d
        if (e == Engine.OPENROUTER && f != Fn.READ_ALOUD) {
            val audio = speechLike(f)
            val ok = if (audio) n.cloud.stt.consentOk else n.cloud.cleanup.consentOk
            if (!ok && !consent) return Outcome.AskConsent(audio)
            if (!ok) n = n.copy(cloud = if (audio) n.cloud.copy(stt = n.cloud.stt.withConsent(nowMs)) else n.cloud.copy(cleanup = n.cloud.cleanup.withConsent(nowMs)))
        }
        // One Cloud provider (D78): the pick decides it for the text functions' gate and cloud speech.
        if (e == Engine.OWN_AI && f in TEXT) n = CloudPage.withProvider(n, CleanupProvider.CUSTOM)
        if (e == Engine.OPENROUTER && (f in TEXT || speechLike(f))) n = CloudPage.withProvider(n, CleanupProvider.OPENROUTER)
        val before = n.functions + (f to e)
        val fns = followProvider(before, n.cloud)
        val moved = Fn.entries.filter { it != f && before[it] != null && fns[it] != before[it] }
        n = n.copy(functions = fns)
        var st = s
        // The old lists, in step: the chosen engine first and on.
        when (f) {
            Fn.SPEECH -> {
                val r = routeOf(e)
                n = on(n.copy(routeOrder = listOf(r) + n.routeOrder.filter { it != r }), r)
            }
            Fn.HEBREW_SPEECH -> n = on(if (routeOf(e) in n.routeOrder) n else n.copy(routeOrder = n.routeOrder + routeOf(e)), routeOf(e))
            Fn.CLEANUP -> {
                val r = cleanupRouteOf(e)
                n = n.copy(cleanupOrder = listOf(r) + DevSettings.fullCleanupOrder(n.cleanupOrder).filter { it != r })
                n = if (r == CleanupRoute.CLOUD) CloudPage.enableCleanup(n, nowMs) else n.withCleanup(r, true)
            }
            Fn.COMMANDS -> n = n.copy(commandRoute = when (e) {
                Engine.DEVICE -> CommandRoute.LOCAL
                Engine.OWN_AI -> CommandRoute.OWN_SERVER
                else -> CommandRoute.OPENROUTER
            })
            Fn.READ_ALOUD -> if (e == Engine.SERVER && s.readAloudMurmurVoice == Settings.SERVER_VOICE_OFF) st = st.copy(readAloudMurmurVoice = "")
            Fn.TRANSLATE, Fn.CALLS -> Unit
        }
        if (e == Engine.DEVICE && textLike(f)) st = st.copy(llmEnabled = true)
        val note = moved.takeIf { it.isNotEmpty() }?.let { m ->
            Prose.list(m.map { it.title }, "and") + " moved too: the phone uses one cloud provider."
        }
        return Outcome.Done(Change(n, st, note))
    }

    private fun on(d: DevSettings, r: Route) = when (r) {
        Route.SERVER -> d.copy(allowServer = true)
        Route.CLIENT -> d.copy(allowClient = true)
        Route.CLOUD -> d.copy(allowCloud = true)
    }

    // ---- prefs and router JSON: `{"speech": "server", …}` ----

    fun toJson(m: Map<Fn, Engine>): JSONObject = JSONObject().apply { for ((f, e) in m) put(f.wire, e.wire) }

    /** An unknown function or engine (a newer build's) is dropped, like the router's. */
    fun fromJson(o: JSONObject?): Map<Fn, Engine> {
        if (o == null) return emptyMap()
        return o.keys().asSequence().mapNotNull { k ->
            val f = Fn.entries.firstOrNull { it.wire == k } ?: return@mapNotNull null
            val e = Engine.entries.firstOrNull { it.wire == o.optString(k) } ?: return@mapNotNull null
            f to e
        }.toMap()
    }

    fun parse(raw: String?): Map<Fn, Engine> = raw?.let { runCatching { fromJson(JSONObject(it)) }.getOrNull() } ?: emptyMap()

    /**
     * What the router gets: the choices it can take. Calls stay out (the phone runs them), and a
     * cloud choice for AI cleanup or Translate that isn't the provider the router is sent (the own
     * AI server not set up is sent as OpenRouter, [CloudSettings.routerJson]) is left out, since
     * the router refuses the whole config for it; that function then runs on its old list.
     * shortcut: the left-out choice fails quietly on the old list instead of naming the own AI server; upgrade when each function has its own cloud gate.
     */
    fun forRouter(m: Map<Fn, Engine>, c: CloudSettings): Map<Fn, Engine> {
        val sent = if (c.customNotSetUp) Engine.OPENROUTER else providerEngine(c)
        return m.filter { (f, e) ->
            f != Fn.CALLS && !(f in TEXT && (e == Engine.OWN_AI || e == Engine.OPENROUTER) && e != sent) &&
                !(speechLike(f) && e == Engine.OWN_AI)
        }
    }
}
