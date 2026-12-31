package dev.murmur.data

import dev.murmur.data.DevSettings.CleanupRoute
import dev.murmur.data.DevSettings.CommandRoute
import dev.murmur.data.DevSettings.Route
import org.json.JSONObject

/**
 * Each function's one engine (D167, D178), chosen on its own page. Stored
 * in the `dev` prefs as [DevSettings.functions] and sent to the router as `RouterConfig.functions`,
 * where it wins over the old ranked lists and switches (D171, D173). Read aloud's choice is the
 * phone's ([dev.murmur.service.ReadAloud]); Calls always run on this phone (D46) and store nothing.
 *
 *  * [migrate]: once, each function without a choice gets the engine it runs on today ([today]),
 *    so an upgrade changes nothing.
 *  * [set]: the page's write. It keeps the old lists and switches in step (the chosen engine first
 *    and on), so what loads at start (the phone's models, the server probe) agrees with the choice.
 *  * D200: the AI server and OpenRouter are separate engines; each function picks either, and a
 *    pick never moves another function. OpenRouter asks its consent first.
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

    /** `murmur_core::engines::no_engine` as [ShellPages.uiPath] writes it: [f] is [Engine.OFF] (or has no choice). */
    fun noEngine(f: Fn) = "${f.title} is off. Choose where it runs in Settings."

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
        /** A key for the AI server is saved. */
        val ownAiKey: Boolean = false,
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

    /** Why [e] can't run [f] yet (its page is opened instead); null = set up. */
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

    /** The cloud engine of the old cleanup order's cloud entry: the stored provider (AI cleanup's cloud engine, D200). */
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
        // The retired D78 rule, so a migration still sees what ran then: no cloud speech with the AI server as provider.
        val d = d0.copy(functions = emptyMap()).let { if (it.cloud.customProvider) it.copy(allowCloud = false) else it }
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

    /** Hebrew speech gets a row of its own: its place differs from Speech to text's, and it is off the phone or Hebrew is [inUse]. */
    fun hebrewShown(d: DevSettings, inUse: Boolean): Boolean {
        // Without a place of its own it goes along with Speech to text.
        val he = engine(d, Fn.HEBREW_SPEECH) ?: return false
        return he != engine(d, Fn.SPEECH) && (he != Engine.DEVICE || inUse)
    }

    /** The jobs reached through [f]'s page: Settings has no row for them. */
    fun under(f: Fn): List<Fn> = when (f) {
        Fn.CLEANUP -> listOf(Fn.TRANSLATE, Fn.COMMANDS)
        Fn.SPEECH -> listOf(Fn.HEBREW_SPEECH)
        else -> emptyList()
    }

    /** [f] and the jobs [under] it that are on OpenRouter without its OK: one question covers them all. */
    fun waiting(d: DevSettings, f: Fn): List<Fn> = (listOf(f) + under(f)).filter { it in unconsented(d.functions, d.openRouterConsent) }

    /**
     * The jobs still on [from] after [f] moved to [to] that can follow it there: the text jobs AI cleanup leads,
     * and Hebrew speech after Speech to text (only when it has a row of its own, [hebrewInUse]).
     */
    fun stillOn(d: DevSettings, setup: Setup, f: Fn, from: Engine, to: Engine, hebrewInUse: Boolean): List<Fn> {
        val group = under(f).filter { it != Fn.HEBREW_SPEECH || hebrewShown(d, hebrewInUse) }
        return if (from == Engine.OFF) emptyList() else group.filter { engine(d, it) == from && to in offered(it) && missing(d, setup, it, to) == null }
    }

    /** What a place that can't run a job yet says under its name: nothing is there, or only a model or key is missing. */
    fun needs(d: DevSettings, setup: Setup, f: Fn, e: Engine): String? = when {
        missing(d, setup, f, e) == null -> null
        e == Engine.DEVICE || (e == Engine.OWN_AI && d.cloud.customCleanup.baseUrl.isNotBlank()) -> "Needs a model"
        e == Engine.SERVER && d.serverConfigured -> "Needs a key"
        else -> "Set up"
    }

    /** Read aloud's engine from the saved choices [m]: missing once others are chosen is Off (`Function::off_in`, as the page shows it); null = no choice at all. */
    fun readAloud(m: Map<Fn, Engine>): Engine? = m[Fn.READ_ALOUD] ?: Engine.OFF.takeIf { m.isNotEmpty() }

    /** Every function gets an explicit engine: its choice, else [today]'s, else [Engine.OFF]. Calls store nothing. */
    fun migrate(d: DevSettings, s: Settings, setup: Setup): Map<Fn, Engine> =
        Fn.entries.filter { it != Fn.CALLS }.associateWith { f -> d.functions[f] ?: today(d, s, setup, f) ?: Engine.OFF }

    /** What [set] changed. */
    data class Change(val dev: DevSettings, val settings: Settings)

    /** OpenRouter consents a pick asks for first ([confirmText]): [audio] / [text] for what newly lands there (always, even with an older consent stored). */
    data class Plan(val audio: Boolean = false, val text: Boolean = false) {
        val ask get() = audio || text
    }

    /** What [f] on OpenRouter asks. */
    fun openRouterPlan(f: Fn) = Plan(audio = speechLike(f), text = !speechLike(f))

    sealed interface Outcome {
        data class Done(val change: Change) : Outcome
        data class Refused(val message: String) : Outcome
        /** Ask with [confirmText], then [set] again with `confirmed`. */
        data class Confirm(val plan: Plan) : Outcome
    }

    /**
     * The page's write: [f] runs on [e] from now on ([Engine.OFF]: none; AI cleanup then doesn't clean).
     * OpenRouter's consent is [Outcome.Confirm]ed first; [confirmed] = the user said yes to that dialog.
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
        if (missing(d, setup, f, e) != null) return Outcome.Refused("Set up ${e.inSentence} in Settings first.")
        // D200: AI cleanup's cloud engine is kept as the stored provider (the old cleanup order's cloud entry).
        val p = when {
            f == Fn.CLEANUP && e == Engine.OWN_AI -> CleanupProvider.CUSTOM
            f == Fn.CLEANUP && e == Engine.OPENROUTER -> CleanupProvider.OPENROUTER
            else -> null
        }
        // An old stored consent never covers a new use: a function newly on OpenRouter asks.
        val toOr = e == Engine.OPENROUTER
        val pl = if (toOr) openRouterPlan(f) else Plan()
        if (pl.ask && !confirmed) return Outcome.Confirm(pl)
        val c = apply(d, s, setup, pl, p, f, e, nowMs)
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
                // The consent, if one is due, was recorded by [apply].
                n = n.withCleanup(cr, true)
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
     * [pl] said yes to: its consents recorded, the provider [p] set, [f] on [e] stored
     * ([CloudPage.implyOwnServerConsent] for the own AI server). The phone's AI model loads only while a text function uses it.
     */
    private fun apply(d: DevSettings, s: Settings, setup: Setup, pl: Plan, p: CleanupProvider?, f: Fn, e: Engine, nowMs: Long): Change {
        var c = d.cloud
        if (pl.audio) c = c.copy(stt = c.stt.withConsent(nowMs))
        if (pl.text) c = c.copy(cleanup = c.cleanup.withConsent(nowMs))
        var n = d.copy(cloud = c)
        if (p != null) n = n.copy(cloud = n.cloud.copy(cleanupProvider = p))
        val fns = n.functions + (f to e)
        // A function newly on OpenRouter was asked: its own consent, kept only while it stays there.
        val asked = setOfNotNull(f.takeIf { e == Engine.OPENROUTER })
        n = n.copy(functions = fns, openRouterConsent = (n.openRouterConsent + asked).filter { fns[it] == Engine.OPENROUTER }.toSet())
        n = CloudPage.implyOwnServerConsent(n, setup.ownAiKey, nowMs)
        return Change(n, s.copy(llmEnabled = phoneAiUsed(n.functions)))
    }

    /** The one dialog before a pick of [f] whose [Plan.ask] is true: title, body, button. */
    fun confirmText(pl: Plan, stt: SttSettings, f: Fn = Fn.CLEANUP): Triple<String, String, String> =
        if (pl.audio) Triple(CloudText.STT_CONSENT_TITLE, CloudText.sttConsentBody(stt), CloudText.STT_CONSENT_BUTTON)
        else CloudText.cleanupConsent(f)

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
     * chosen and fails naming it; one whose saved address or model is malformed is sent as Off
     * (the router would refuse the whole config, [CloudSettings.routerJson]), and so is
     * OpenRouter for a function without its own consent ([DevSettings.openRouterConsent]).
     */
    /** On OpenRouter without their own OK: Off for the router, which says they need it (`functions_unconsented`). */
    fun unconsented(m: Map<Fn, Engine>, consented: Set<Fn>): Set<Fn> =
        m.filter { (f, e) -> f != Fn.CALLS && e == Engine.OPENROUTER && f !in consented }.keys

    /** `murmur_core::engines::needs_consent` as [ShellPages.uiPath] writes it. */
    fun needsConsent(f: Fn) = "${f.title} needs your OK to send to OpenRouter. Pick it again in Settings."

    fun forRouter(m: Map<Fn, Engine>, c: CloudSettings, consented: Set<Fn>): Map<Fn, Engine> {
        return m.filterKeys { it != Fn.CALLS }.mapValues { (f, e) ->
            val unroutable = e == Engine.OWN_AI && !c.customCleanup.routable
            val unconsented = e == Engine.OPENROUTER && f !in consented
            if (unroutable || unconsented || (speechLike(f) && e == Engine.OWN_AI)) Engine.OFF else e
        }
    }
}
