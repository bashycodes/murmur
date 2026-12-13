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
 *  * [providerMoves]: the phone has one Cloud provider (D78) for AI cleanup and Translate; a pick
 *    or a provider switch that moves another function asks first, with every consent it needs.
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
    enum class Engine(val wire: String, val label: String, val inSentence: String = label) {
        DEVICE("device", "This phone", "this phone"),
        SERVER("server", "Murmur server", "the Murmur server"),
        OWN_AI("own_ai", LiteLLM.NAME, "the AI server"),
        OPENROUTER("openrouter", OpenRouter.NAME),
        /** Turned off: AI cleanup doesn't clean, any other function fails with [noEngine]. Never a place to run. */
        OFF("off", "Off", "off"),
    }

    /** `murmur_core::engines::no_engine`: [f] is [Engine.OFF] (or has no choice). */
    fun noEngine(f: Fn) = "${f.title} has no engine chosen. Pick one in Settings › Functions."

    /** What the page knows of the setup besides [DevSettings] and [Settings] (never a key itself). */
    data class Setup(
        val openRouterKey: Boolean = false,
        /** The phone can transcribe ([SpeechEngines.phoneReady]). */
        val phoneSpeech: Boolean = true,
        val hebrewModel: Boolean = false,
        /** An AI model (GGUF) is imported. */
        val phoneAi: Boolean = false,
        /** Murmur server transcribes Hebrew ([serverHebrew]); null = not known. */
        val serverHebrew: Boolean? = null,
    )

    /**
     * Does the Murmur server read Hebrew, from its last health report this process saw (D98 `models`)?
     * Yes with a Hebrew model or a Whisper default (multilingual); no only when it names its speech
     * model and that is neither; null when unknown (no report, or an older server that names none).
     */
    fun serverHebrew(h: dev.murmur.core.HealthReport?): Boolean? {
        val m = h?.takeIf { it.ok }?.models ?: return null
        val speech = m.speech ?: return null
        return "he" in m.languages || speech.id.contains("whisper", ignoreCase = true)
    }

    private val TEXT = setOf(Fn.CLEANUP, Fn.TRANSLATE)
    private fun speechLike(f: Fn) = f == Fn.SPEECH || f == Fn.HEBREW_SPEECH
    private fun textLike(f: Fn) = f == Fn.CLEANUP || f == Fn.TRANSLATE || f == Fn.COMMANDS

    /** The engines [f]'s dropdown lists: commands never the Murmur server, Read aloud never OpenRouter, calls only the phone. */
    fun offered(f: Fn): List<Engine> = when (f) {
        Fn.SPEECH, Fn.HEBREW_SPEECH -> listOf(Engine.DEVICE, Engine.SERVER, Engine.OPENROUTER)
        Fn.CLEANUP, Fn.TRANSLATE -> listOf(Engine.DEVICE, Engine.SERVER, Engine.OWN_AI, Engine.OPENROUTER)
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
        Engine.OFF -> null
    }

    const val NOT_SET_UP = "Not set up"

    private fun engineOf(r: CleanupRoute, d: DevSettings) = when (r) {
        CleanupRoute.LOCAL -> Engine.DEVICE
        CleanupRoute.SERVER -> Engine.SERVER
        CleanupRoute.CLOUD -> providerEngine(d.cloud)
    }

    /** The cloud engine the text functions' gate uses: the D78 Cloud provider. */
    fun providerEngine(c: CloudSettings) = if (c.customProvider) Engine.OWN_AI else Engine.OPENROUTER

    /** Null = [Engine.OFF]. */
    fun routeOf(e: Engine) = when (e) {
        Engine.DEVICE -> Route.CLIENT
        Engine.SERVER -> Route.SERVER
        Engine.OWN_AI, Engine.OPENROUTER -> Route.CLOUD
        Engine.OFF -> null
    }

    /** Null = [Engine.OFF]. */
    fun cleanupRouteOf(e: Engine) = when (e) {
        Engine.DEVICE -> CleanupRoute.LOCAL
        Engine.SERVER -> CleanupRoute.SERVER
        Engine.OWN_AI, Engine.OPENROUTER -> CleanupRoute.CLOUD
        Engine.OFF -> null
    }

    /**
     * What [f] runs on with the old lists and switches alone (any choice ignored), as the router and
     * Read aloud decide it today: speech D171's rule (the first allowed route that is set up, else the
     * first allowed one; Hebrew speech the same), the text functions `RouterConfig::engine` (D167:
     * the first entry switched on and set up; translation with this phone last; commands their
     * `command_route`), Read aloud D173's. Null = nothing is on.
     *
     * OpenRouter counts only with its key and consent and the own AI server only when ready: a cloud
     * entry first in a list without them is skipped to the next engine, so a working function never
     * becomes a failing one on upgrade. Hebrew speech: the router sends it where speech goes; only
     * when the Murmur server is known not to read Hebrew ([Setup.serverHebrew] false) and the phone has its
     * Hebrew model does it move to the phone. Unknown keeps speech's engine.
     */
    fun today(d0: DevSettings, s: Settings, setup: Setup, f: Fn): Engine? {
        val d = d0.copy(functions = emptyMap()).effective()
        val phoneAi = s.llmEnabled && setup.phoneAi
        fun firstCleaner(order: List<CleanupRoute>) = order.firstOrNull { r ->
            d.cleanupOn(r) && when (r) {
                CleanupRoute.LOCAL -> phoneAi
                CleanupRoute.SERVER -> d.serverConfigured
                CleanupRoute.CLOUD -> d.cloudCleanupRouted && cloudReady(d, setup, providerEngine(d.cloud))
            }
        }?.let { engineOf(it, d) }
        return when (f) {
            Fn.HEBREW_SPEECH -> today(d0, s, setup, Fn.SPEECH).let { if (it == Engine.SERVER && setup.hebrewModel && setup.serverHebrew == false) Engine.DEVICE else it }
            Fn.SPEECH -> {
                val allowed = SpeechEngines.on(d)
                val r = allowed.firstOrNull {
                    when (it) {
                        Route.SERVER -> d.serverConfigured
                        Route.CLIENT -> true
                        Route.CLOUD -> d.cloud.stt.consentOk && setup.openRouterKey
                    }
                } ?: allowed.firstOrNull { it != Route.CLOUD } // never OpenRouter without key and consent: Off
                when (r) {
                    null -> null
                    Route.SERVER -> Engine.SERVER
                    Route.CLIENT -> Engine.DEVICE
                    Route.CLOUD -> Engine.OPENROUTER
                }
            }
            Fn.CLEANUP -> firstCleaner(d.cleanupOrder)
            Fn.TRANSLATE -> firstCleaner(d.cleanupOrder.filter { it != CleanupRoute.LOCAL } + CleanupRoute.LOCAL)
            Fn.COMMANDS -> when {
                d.commandRoute == CommandRoute.OWN_SERVER && cloudReady(d, setup, Engine.OWN_AI) -> Engine.OWN_AI
                d.commandRoute == CommandRoute.OPENROUTER && cloudReady(d, setup, Engine.OPENROUTER) -> Engine.OPENROUTER
                d.commandRoute == CommandRoute.LOCAL -> Engine.DEVICE
                else -> firstCleaner(d.cleanupOrder.filter { it != CleanupRoute.SERVER })
            }
            Fn.READ_ALOUD -> when {
                s.readAloudMurmurVoice != Settings.SERVER_VOICE_OFF && d.serverConfigured && d.token.isNotBlank() -> Engine.SERVER
                s.readAloudServerModel.isNotBlank() -> Engine.OWN_AI
                else -> Engine.DEVICE
            }
            Fn.CALLS -> Engine.DEVICE
        }
    }

    /** A text function can use cloud engine [e]: OpenRouter with its key and text consent, the own AI server set up. */
    private fun cloudReady(d: DevSettings, setup: Setup, e: Engine) =
        if (e == Engine.OWN_AI) d.cloud.customCleanup.ready else setup.openRouterKey && d.cloud.cleanup.consentOk

    /** The phone's AI model is needed (and loaded, [Settings.llmEnabled]) only while a text function runs on this phone. */
    fun phoneAiUsed(m: Map<Fn, Engine>) = m.any { (f, e) -> textLike(f) && e == Engine.DEVICE }

    /** [f]'s engine: the choice (after the migration the only truth; null = none chosen). */
    fun engine(d: DevSettings, f: Fn): Engine? =
        if (f == Fn.CALLS) Engine.DEVICE else d.functions[f]

    /** Read aloud's engine from the saved choices [m]: missing once others are chosen is Off (`Function::off_in`, as the page shows it); null = no choice at all. */
    fun readAloud(m: Map<Fn, Engine>): Engine? = m[Fn.READ_ALOUD] ?: Engine.OFF.takeIf { m.isNotEmpty() }

    /** Every function gets an explicit engine: its choice, else [today]'s, else [Engine.OFF]. Calls store nothing. */
    fun migrate(d: DevSettings, s: Settings, setup: Setup): Map<Fn, Engine> =
        Fn.entries.filter { it != Fn.CALLS }.associateWith { f -> d.functions[f] ?: today(d, s, setup, f) ?: Engine.OFF }

    /** What [set] changed. */
    data class Change(val dev: DevSettings, val settings: Settings)

    /**
     * What a pick or a Cloud provider switch also does, asked in one dialog first ([confirmText]):
     * [moves] = other functions moving with the one Cloud provider (D78), [audio] / [text] = OpenRouter consents asked for what newly
     * lands there (always, even with an older consent stored). Nothing to ask = [ask] false.
     */
    data class Plan(val moves: Map<Fn, Engine> = emptyMap(), val audio: Boolean = false, val text: Boolean = false) {
        val ask get() = moves.isNotEmpty() || audio || text
    }

    sealed interface Outcome {
        data class Done(val change: Change) : Outcome
        data class Refused(val message: String) : Outcome
        /** Ask with [confirmText], then [set] again with `confirmed`. */
        data class Confirm(val plan: Plan) : Outcome
    }

    /**
     * The other functions that move when the Cloud provider becomes [p]: AI cleanup's and Translate's
     * cloud choice follows it (one gate), and speech on OpenRouter can't stay with the own AI server
     * (no cloud speech then, [DevSettings.oneCloudProvider]): it goes to what its old list runs, else Off.
     */
    fun providerMoves(d: DevSettings, s: Settings, setup: Setup, p: CleanupProvider): Map<Fn, Engine> {
        val to = if (p == CleanupProvider.CUSTOM) Engine.OWN_AI else Engine.OPENROUTER
        val after = CloudPage.withProvider(d, p).copy(functions = emptyMap())
        return d.functions.mapNotNull { (f, e) ->
            when {
                f in TEXT && (e == Engine.OWN_AI || e == Engine.OPENROUTER) && e != to -> f to to
                speechLike(f) && e == Engine.OPENROUTER && to == Engine.OWN_AI -> f to (today(after, s, setup, f) ?: Engine.OFF)
                else -> null
            }
        }.toMap()
    }

    /** [moves] asked about, [landing] (the moves plus the pick) checked for OpenRouter's consents. */
    private fun plan(moves: Map<Fn, Engine>, landing: Map<Fn, Engine>): Plan {
        val toOr = landing.filterValues { it == Engine.OPENROUTER }.keys
        return Plan(
            moves,
            // An old stored consent never covers a new use: every function newly on OpenRouter asks.
            audio = toOr.any { speechLike(it) },
            text = toOr.any { !speechLike(it) },
        )
    }

    /** The cloud provider switch (top of Engines): what to ask first; nothing to ask = [switchProvider] at once. */
    fun providerPlan(d: DevSettings, s: Settings, setup: Setup, p: CleanupProvider): Plan =
        providerMoves(d, s, setup, p).let { plan(it, it) }

    /** The provider switch, after [providerPlan]'s yes: the moves applied, the consents recorded. */
    fun switchProvider(d: DevSettings, s: Settings, setup: Setup, p: CleanupProvider, nowMs: Long): Change =
        apply(d, s, providerPlan(d, s, setup, p), p, emptyMap(), nowMs)

    /**
     * The page's write: [f] runs on [e] from now on ([Engine.OFF]: none; AI cleanup then doesn't clean).
     * Anything else it does (other functions moving with the Cloud provider, OpenRouter consent) is
     * [Outcome.Confirm]ed first; [confirmed] = the user said yes to that dialog.
     */
    fun set(d: DevSettings, s: Settings, setup: Setup, f: Fn, e: Engine, confirmed: Boolean, nowMs: Long): Outcome {
        if (e == Engine.OFF && f != Fn.CALLS) {
            val fns = d.functions + (f to Engine.OFF)
            val n0 = d.copy(functions = fns, openRouterConsent = d.openRouterConsent - f)
            val n = if (f != Fn.CLEANUP) n0
            else n0.copy(allowCloudCleanup = false, cleanupOff = setOf(CleanupRoute.LOCAL, CleanupRoute.SERVER))
            return Outcome.Done(Change(n, s.copy(llmEnabled = phoneAiUsed(fns))))
        }
        if (e !in offered(f) || f == Fn.CALLS) return Outcome.Refused("${f.title} can't run on ${e.inSentence}.")
        if (missing(d, setup, f, e) != null) return Outcome.Refused("Set up ${e.inSentence} in Engines first.")
        // One Cloud provider (D78): the pick decides it for the text functions' gate and cloud speech.
        val p = when {
            e == Engine.OWN_AI && f in TEXT -> CleanupProvider.CUSTOM
            e == Engine.OPENROUTER && (f in TEXT || speechLike(f)) -> CleanupProvider.OPENROUTER
            else -> null
        }
        val moves = p?.let { providerMoves(d, s, setup, it) - f }.orEmpty()
        val pl = plan(moves, moves + (f to e))
        if (pl.ask && !confirmed) return Outcome.Confirm(pl)
        val c = apply(d, s, pl, p, mapOf(f to e), nowMs)
        var n = c.dev
        var st = c.settings
        // The old lists, in step: the chosen engine first and on.
        val r = routeOf(e) ?: return Outcome.Done(c)
        when (f) {
            Fn.SPEECH -> n = on(n.copy(routeOrder = listOf(r) + n.routeOrder.filter { it != r }), r)
            Fn.HEBREW_SPEECH -> n = on(if (r in n.routeOrder) n else n.copy(routeOrder = n.routeOrder + r), r)
            Fn.CLEANUP -> {
                val cr = cleanupRouteOf(e) ?: return Outcome.Done(c)
                n = n.copy(cleanupOrder = listOf(cr) + DevSettings.fullCleanupOrder(n.cleanupOrder).filter { it != cr })
                n = if (cr == CleanupRoute.CLOUD) CloudPage.enableCleanup(n, nowMs) else n.withCleanup(cr, true)
            }
            Fn.COMMANDS -> n = n.copy(commandRoute = when (e) {
                Engine.DEVICE -> CommandRoute.LOCAL
                Engine.OWN_AI -> CommandRoute.OWN_SERVER
                else -> CommandRoute.OPENROUTER
            })
            Fn.READ_ALOUD -> if (e == Engine.SERVER && s.readAloudMurmurVoice == Settings.SERVER_VOICE_OFF) st = st.copy(readAloudMurmurVoice = "")
            Fn.TRANSLATE, Fn.CALLS -> Unit
        }
        return Outcome.Done(Change(n, st))
    }

    /**
     * [pl] said yes to: its consents recorded, the provider [p] set, [pl]'s moves and [picked]
     * stored. The own AI server never asks (consent only for third parties, D121); its consent is
     * recorded for the router's gate. The phone's AI model loads only while a text function uses it.
     */
    private fun apply(d: DevSettings, s: Settings, pl: Plan, p: CleanupProvider?, picked: Map<Fn, Engine>, nowMs: Long): Change {
        var c = d.cloud
        if (pl.audio) c = c.copy(stt = c.stt.withConsent(nowMs))
        if (pl.text) c = c.copy(cleanup = c.cleanup.withConsent(nowMs))
        var n = d.copy(cloud = c)
        if (p != null) n = CloudPage.withProvider(n, p)
        val fns = n.functions + pl.moves + picked
        // Every function newly on OpenRouter was asked ([plan]): its own consent, kept only while it stays there.
        val asked = (pl.moves + picked).filterValues { it == Engine.OPENROUTER }.keys
        n = n.copy(functions = fns, openRouterConsent = (n.openRouterConsent + asked).filter { fns[it] == Engine.OPENROUTER }.toSet())
        if (n.functions.containsValue(Engine.OWN_AI) && n.cloud.customCleanup.ready && !n.cloud.customCleanup.consentOk) {
            n = CloudPage.withCustom(n) { withConsent(nowMs) }
        }
        return Change(n, s.copy(llmEnabled = phoneAiUsed(n.functions)))
    }

    /** The one dialog before a pick or provider switch whose [Plan.ask] is true: title, body, button. */
    fun confirmText(pl: Plan, stt: SttSettings): Triple<String, String, String> {
        val consents = listOfNotNull(CloudText.sttConsentBody(stt).takeIf { pl.audio }, CloudText.cleanupConsentBody().takeIf { pl.text })
        if (pl.moves.isEmpty()) return when {
            pl.audio && pl.text -> Triple("Send your voice and text to OpenRouter?", consents.joinToString("\n\n"), "Send to OpenRouter")
            pl.audio -> Triple(CloudText.STT_CONSENT_TITLE, consents.single(), CloudText.STT_CONSENT_BUTTON)
            else -> CloudText.cleanupConsent()
        }
        val moved = pl.moves.entries.joinToString("; ") { (f, e) -> "${f.title} → ${e.label}" }
        val body = "The phone uses one cloud provider, so this also moves: $moved." + consents.joinToString("") { "\n\n$it" }
        return Triple("Move other functions too?", body, if (consents.isEmpty()) "Move" else "Move and send to OpenRouter")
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

    /** csv of function wires; unknown ones dropped. */
    fun parseFns(raw: String?): Set<Fn> = raw.orEmpty().split(',').mapNotNull { w -> Fn.entries.firstOrNull { it.wire == w } }.toSet()

    fun parse(raw: String?): Map<Fn, Engine> = raw?.let { runCatching { fromJson(JSONObject(it)) }.getOrNull() } ?: emptyMap()

    /**
     * What the router gets: the choices, Off included (D178: with any choice there, a function
     * missing or Off has no engine and fails naming that; nothing falls back to the old lists).
     * Calls stay out (the phone runs them). The own AI server chosen but not set up is sent as
     * chosen and fails naming it. A cloud choice for AI cleanup or Translate that isn't the provider
     * sent is sent as Off (the router refuses the whole config for it): that only happens when the
     * own AI server's saved address or model is malformed ([CloudSettings.routerJson]), and so is
     * OpenRouter for a function without its own consent ([DevSettings.openRouterConsent]).
     */
    /** On OpenRouter without their own OK: Off for the router, which says they need it (`functions_unconsented`). */
    fun unconsented(m: Map<Fn, Engine>, consented: Set<Fn>): Set<Fn> =
        m.filter { (f, e) -> f != Fn.CALLS && e == Engine.OPENROUTER && f !in consented }.keys

    /** `murmur_core::engines::needs_consent`. */
    fun needsConsent(f: Fn) = "${f.title} needs your OK to send to OpenRouter — pick OpenRouter again in Settings › Functions."

    fun forRouter(m: Map<Fn, Engine>, c: CloudSettings, consented: Set<Fn>): Map<Fn, Engine> {
        val sent = if (c.customProvider && !c.customCleanup.routable) Engine.OPENROUTER else providerEngine(c)
        return m.filterKeys { it != Fn.CALLS }.mapValues { (f, e) ->
            val wrongCloud = f in TEXT && (e == Engine.OWN_AI || e == Engine.OPENROUTER) && e != sent
            val unconsented = e == Engine.OPENROUTER && f !in consented
            if (wrongCloud || unconsented || (speechLike(f) && e == Engine.OWN_AI)) Engine.OFF else e
        }
    }
}
