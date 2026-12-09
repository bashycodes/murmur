package dev.murmur.data

import dev.murmur.data.DevSettings.Route

/**
 * The Cloud page's state changes (ui/CloudActivity, ui/ModelPickerActivity), pure for
 * the JVM tests. Each use has its own opt-in and its own consent record: turning one on never
 * turns the other on, and turning a use off keeps its consent (turning it on again asks nothing).
 *
 * D78: one Cloud provider at a time, OpenRouter or LiteLLM ([CleanupProvider.CUSTOM], the D52
 * server). LiteLLM does AI cleanup only, so cloud speech is off while it is picked. This is the
 * app's settings rule, kept on [CloudSettings.sttAvailable] / [DevSettings.oneCloudProvider]; the
 * shared router still accepts the mix.
 */
object CloudPage {
    /** Speech-to-text needs the consent dialog first. */
    fun sttNeedsConsent(s: DevSettings) = !s.cloud.stt.consentOk
    /**
     * Only OpenRouter asks before text is sent. D121: the user's own server asks nothing (its
     * address is the consent, recorded by [enableCleanup] / [useOwnServer]) unless
     * [cleanupBlockedByKey].
     */
    fun cleanupNeedsConsent(s: DevSettings) = !s.cloud.customProvider && !s.cloud.cleanup.consentOk

    /**
     * D121: the own server has no consent for its address while a key is saved: the key is bound
     * to the host it was typed (and tested) with, so the address is never consent then. Cleanup
     * stays off and the page asks for this server's key ([KEY_FOR_ANOTHER_ADDRESS]).
     */
    fun cleanupBlockedByKey(s: DevSettings, keySaved: Boolean) =
        s.cloud.customProvider && keySaved && !s.cloud.customCleanup.consentOk

    /** [KEY_FOR_ANOTHER_ADDRESS] when [cleanupBlockedByKey] (the caller keeps cleanup off and shows it), else null. */
    fun keyElsewhere(s: DevSettings, keySaved: Boolean): String? = KEY_FOR_ANOTHER_ADDRESS.takeIf { cleanupBlockedByKey(s, keySaved) }

    /** D78: cloud speech exists only with OpenRouter as the Cloud provider. */
    fun sttAvailable(s: DevSettings) = s.cloud.sttAvailable

    /** D78: [s] with cloud speech off when LiteLLM is the provider ([DevSettings.oneCloudProvider]). */
    fun oneProvider(s: DevSettings): DevSettings = s.oneCloudProvider()

    /**
     * STT on (after its consent): the cloud goes first in the route order (§3.1 step 4). D78: with
     * LiteLLM as the provider nothing changes (the caller says [CloudText.LITELLM_NO_STT]).
     */
    fun enableStt(s: DevSettings, nowMs: Long): DevSettings = if (!sttAvailable(s)) s else s.copy(
        allowCloud = true,
        routeOrder = if (Route.CLOUD in s.routeOrder) s.routeOrder else DevSettings.withCloudFirst(s.routeOrder),
        cloud = if (s.cloud.stt.consentOk) s.cloud else s.cloud.copy(stt = s.cloud.stt.withConsent(nowMs)),
    )

    /** STT off: the route stays in the stored order (hidden while off), the consent is kept. */
    fun disableStt(s: DevSettings) = s.copy(allowCloud = false)

    /**
     * Cleanup on (after its own consent): the cloud entry of the cleanup order switched on where
     * it stands (D36: the order itself is set on Settings → AI cleanup). D52: the consent recorded
     * is the selected provider's (a custom server's for its current host).
     */
    fun enableCleanup(s: DevSettings, nowMs: Long): DevSettings = s.copy(
        allowCloudCleanup = true,
        cleanupOrder = DevSettings.fullCleanupOrder(s.cleanupOrder),
        cloud = when {
            s.cloud.cleanupConsentOk -> s.cloud
            s.cloud.customProvider -> s.cloud.copy(customCleanup = s.cloud.customCleanup.withConsent(nowMs))
            else -> s.cloud.copy(cleanup = s.cloud.cleanup.withConsent(nowMs))
        },
    )

    /**
     * D78 provider switch. LiteLLM is saved as soon as it is picked, set up or not (the router is
     * sent OpenRouter without cleanup consent until it is ready, [CloudSettings.routerJson]), and
     * picking it turns cloud speech off ([oneProvider]).
     */
    fun withProvider(s: DevSettings, p: CleanupProvider): DevSettings =
        oneProvider(s.copy(cloud = s.cloud.copy(cleanupProvider = p)))

    fun withCustom(s: DevSettings, f: CustomCleanupSettings.() -> CustomCleanupSettings) =
        s.copy(cloud = s.cloud.copy(customCleanup = s.cloud.customCleanup.f()))

    /** What LiteLLM still needs before cleanup can use it, or null when it is ready. */
    fun customMissing(c: CustomCleanupSettings): String? = when {
        LiteLLM.normalizeBaseUrl(c.baseUrl) == null -> "Set the server's address first"
        !LiteLLM.validModelId(c.model.trim()) -> "Set the model first"
        else -> null
    }

    /** AI cleanup › Give up after: both cloud providers' own limits follow it, each within its range (as on Windows). */
    fun withCleanupTimeouts(s: DevSettings, ms: Long) = s.copy(
        cloud = s.cloud.copy(
            cleanup = s.cloud.cleanup.copy(timeoutMs = ms.coerceIn(OpenRouter.CLEANUP_TIMEOUT_MIN, OpenRouter.CLEANUP_TIMEOUT_MAX)),
            customCleanup = s.cloud.customCleanup.copy(timeoutMs = ms.coerceIn(LiteLLM.TIMEOUT_MIN, LiteLLM.TIMEOUT_MAX)),
        ),
    )

    /**
     * The one-time move to Give up after as the only limit: with cloud cleanup on, the stored
     * [giveUpMs] rises to the first choice that keeps the cloud's own limit, so it never waits less.
     */
    fun giveUpAfterFrom(giveUpMs: Long, s: DevSettings): Long {
        if (!s.allowCloudCleanup) return giveUpMs
        val keep = Settings.GIVE_UP_AFTER_MS.firstOrNull { it >= s.cloud.cleanupTimeoutMs } ?: Settings.GIVE_UP_AFTER_MS.last()
        return maxOf(giveUpMs, keep)
    }

    fun disableCleanup(s: DevSettings) = s.copy(allowCloudCleanup = false)

    // ---- D121: the user's own AI server, set up with an address, a key and Test connection ----

    /** The saved key is not sent to another address (the router would not lend it there either). */
    const val KEY_FOR_ANOTHER_ADDRESS = "Type this server's API key: the saved one is for another address."

    /**
     * The address field's new value, or null to leave it as the user left it: once they edited it
     * on this page (even to empty) nothing replaces it. Otherwise the saved address, else the one
     * their Murmur server recommends ([dev.murmur.core.CleanupStatus.serverAiUrl]), which is saved
     * only by a good Test connection.
     */
    fun ownAddressValue(saved: String, edited: Boolean, recommended: String?): String? =
        if (edited) null else saved.ifBlank { recommended?.trim().orEmpty() }

    /**
     * A test without a typed key while the saved key is bound to another host: nothing is sent
     * ([KEY_FOR_ANOTHER_ADDRESS]). The router's `saved_key_allowed_for` rule, said before the call
     * instead of as a 401.
     */
    fun savedKeyWithheld(typedKey: String?, keySaved: Boolean, c: CustomCleanupSettings, baseUrl: String): Boolean =
        typedKey.isNullOrBlank() && keySaved && !(c.consentOk && LiteLLM.host(baseUrl).equals(c.consentHost, ignoreCase = true))

    /**
     * D121 on load (Windows' `imply_own_server_consent`): settings from before D121 may have the own
     * server picked with no consent recorded; its address is the consent, so it is recorded for
     * the address's host. Never with a saved key: that one is bound to the host it was typed with.
     */
    fun implyOwnServerConsent(s: DevSettings, keySaved: Boolean, nowMs: Long): DevSettings {
        val c = s.cloud.customCleanup
        if (!s.cloud.customProvider || keySaved || c.consentOk || c.host.isEmpty()) return s
        return s.copy(cloud = s.cloud.copy(customCleanup = c.withConsent(nowMs)))
    }

    /**
     * D121: moving the own server to the address just tested with a typed key, in an order where
     * the router never holds one host's key with another host's address or consent: the old key
     * goes first ([setKey] null), then the settings ([apply]), then the new key. Without a typed
     * key the saved one already belongs to this host ([savedKeyWithheld]), so only [apply] runs.
     */
    fun bindKeyInOrder(typedKey: String?, setKey: (String?) -> Unit, apply: () -> Unit) {
        if (typedKey == null) { apply(); return }
        setKey(null); apply(); setKey(typedKey)
    }

    /**
     * D121 Home card "Set up AI cleanup": shown until it is dismissed or some
     * cleanup engine works: the cloud with its consent, the server's AI, or the phone's.
     */
    fun showSetupCleanupCard(dismissed: Boolean, s: DevSettings, serverAi: Boolean, phoneAi: Boolean): Boolean =
        !dismissed && !serverAi && !phoneAi &&
            !(s.cloudCleanupRouted && s.cloud.cleanupConsentOk && !s.cloud.customNotSetUp)

    /** Ids that are not chat models: speech, embeddings, images, moderation (Windows' own-ai-server.ts). */
    private val NOT_CHAT = Regex("embed|whisper|transcri|tts|speech|audio|rerank|moderation|dall-?e|image|vision-only", RegexOption.IGNORE_CASE)

    /** The cleanup model to preselect: the saved one while listed (or nothing is listed), else the first chat model, else the first id. */
    fun pickCleanupModel(ids: List<String>, saved: String): String =
        if (saved.isNotEmpty() && (ids.isEmpty() || saved in ids)) saved
        else ids.firstOrNull { !NOT_CHAT.containsMatchIn(it) } ?: ids.firstOrNull().orEmpty()

    /**
     * After a good Test connection of [url] (normalised; the caller has checked [savedKeyWithheld],
     * and saves a typed key with this): the address saved, consent recorded for its host (the
     * typed address is the consent; a typed key is bound to it), the model preselected from [ids],
     * the own server picked. When it first becomes ready, the cloud cleaner moves first in the D36
     * order and is switched on; the other engines keep their order after it as fallbacks. Later
     * tests keep the user's order and switch.
     */
    fun useOwnServer(s: DevSettings, url: String, ids: List<String>, nowMs: Long): DevSettings {
        val wasReady = s.cloud.customProvider && s.cloud.customCleanup.ready
        val c = s.cloud.customCleanup.copy(baseUrl = url, model = pickCleanupModel(ids, s.cloud.customCleanup.model))
        val next = withProvider(s, CleanupProvider.CUSTOM).let { it.copy(cloud = it.cloud.copy(customCleanup = if (c.consentOk) c else c.withConsent(nowMs))) }
        if (wasReady || !next.cloud.customCleanup.ready) return next
        return next.copy(
            allowCloudCleanup = true,
            cleanupOrder = listOf(DevSettings.CleanupRoute.CLOUD) + DevSettings.fullCleanupOrder(s.cleanupOrder).filter { it != DevSettings.CleanupRoute.CLOUD },
        )
    }

    /**
     * D174: Settings → Engines' Test connection of the own AI server: [useOwnServer], unless an OpenRouter
     * use is on (D78: one Cloud provider; D178: a function on OpenRouter counts). Then only its address, model and consent are saved, and
     * OpenRouter stays the Cloud provider until the user picks the own server on the Cloud page.
     */
    fun ownServerTested(s: DevSettings, url: String, ids: List<String>, nowMs: Long): DevSettings {
        val openRouterUsed = s.allowCloud || s.allowCloudCleanup || Functions.Engine.OPENROUTER in s.functions.values
        if (s.cloud.customProvider || !openRouterUsed) return useOwnServer(s, url, ids, nowMs)
        val c = s.cloud.customCleanup.copy(baseUrl = url, model = pickCleanupModel(ids, s.cloud.customCleanup.model))
        return s.copy(cloud = s.cloud.copy(customCleanup = if (c.consentOk) c else c.withConsent(nowMs)))
    }

    /** The Cloud page's "Set up in Engines →" row: the picked provider's setup at a glance (never a key). */
    fun setupLine(s: DevSettings, openRouterKey: Boolean): String {
        val c = s.cloud.customCleanup
        return when {
            !s.cloud.customProvider -> "${OpenRouter.NAME} · ${if (openRouterKey) "key saved" else "no key"}"
            s.cloud.customNotSetUp -> "${LiteLLM.NAME} · not set up"
            else -> "${LiteLLM.NAME} · ${c.host} · ${c.model}"
        }
    }

    /** Picker choice for one use. [sttPath] (STT only): auto | transcriptions | chat_audio. */
    fun withModel(s: DevSettings, use: CloudCatalog.Use, id: String, sttPath: String = "auto"): DevSettings {
        val m = id.trim()
        require(OpenRouter.validModelId(m)) { "invalid model id" }
        return when (use) {
            CloudCatalog.Use.STT -> s.copy(cloud = s.cloud.copy(stt = s.cloud.stt.copy(model = m, sttPath = sttPath)))
            CloudCatalog.Use.CLEANUP -> s.copy(cloud = s.cloud.copy(cleanup = s.cloud.cleanup.copy(model = m)))
        }
    }

    fun model(s: DevSettings, use: CloudCatalog.Use) = when (use) {
        CloudCatalog.Use.STT -> s.cloud.stt.model
        CloudCatalog.Use.CLEANUP -> s.cloud.cleanup.model
    }

    fun withPrivacy(s: DevSettings, zdr: Boolean = s.cloud.privacy.zdr, denyCollection: Boolean = s.cloud.privacy.denyDataCollection) =
        s.copy(cloud = s.cloud.copy(privacy = CloudPrivacy(zdr, if (denyCollection) "deny" else "allow")))

    fun withCleanup(s: DevSettings, f: CleanupSettings.() -> CleanupSettings) = s.copy(cloud = s.cloud.copy(cleanup = s.cloud.cleanup.f()))
    fun withStt(s: DevSettings, f: SttSettings.() -> SttSettings) = s.copy(cloud = s.cloud.copy(stt = s.cloud.stt.f()))

    /** Whether the catalogue may be fetched in the background: only while a cloud use is on (spec §2.2). */
    fun mayRefreshInBackground(s: DevSettings) = s.allowCloud || s.allowCloudCleanup

    /** Consent line of one use ([host]: the one it was given for). */
    fun consentLine(okAtMs: Long, ok: Boolean, what: String, date: (Long) -> String, host: String = OpenRouter.HOST): String =
        if (ok) "Given on ${date(okAtMs)} for $host" else "Not given yet: turning $what on asks first"

    /** The cleanup consent line of the selected provider. */
    fun cleanupConsentLine(c: CloudSettings, date: (Long) -> String): String =
        if (c.customProvider) {
            if (c.customCleanup.consentOk) consentLine(c.customCleanup.consentAtMs, true, "cleanup", date, c.customCleanup.host)
            else "Not needed for your own server" // D121
        }
        else consentLine(c.cleanup.consentAtMs, c.cleanup.consentOk, "cleanup", date)

    /** One line for the Cloud page's two uses: "Speech on · Cleanup on (llama-3.3-70b-instruct)". */
    fun settingsSummary(s: DevSettings, hasKey: Boolean): String {
        val speech = if (s.cloudRouted && s.cloud.stt.consentOk) "Speech on" else "Speech off"
        val cleanup = when {
            s.cloud.customNotSetUp && s.allowCloudCleanup -> "Cleanup off (your own AI server not set up)"
            s.cloudCleanupRouted && s.cloud.cleanupConsentOk -> "Cleanup on (${cleanupWho(s.cloud)})"
            else -> "Cleanup off"
        }
        // A custom server's key is optional: only OpenRouter uses need [hasKey].
        val needsKey = s.allowCloud || (s.allowCloudCleanup && !s.cloud.customProvider)
        return "$speech · $cleanup" + if (!hasKey && needsKey) " · no key" else ""
    }

    /** The cleanup model in summaries: OpenRouter's without its author, a custom server's model and host. */
    private fun cleanupWho(c: CloudSettings) =
        if (c.customProvider) "${c.customCleanup.model} on ${c.customCleanup.host}" else c.cleanup.model.substringAfter('/')
}
