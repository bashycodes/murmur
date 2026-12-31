package dev.murmur.data

import dev.murmur.data.DevSettings.Route

/**
 * The cloud settings' state changes (ui/CloudSection, ui/ModelPickerActivity), pure for
 * the JVM tests. Each use has its own opt-in and its own consent record: turning one on never
 * turns the other on, and turning a use off keeps its consent (turning it on again asks nothing).
 *
 * D200: OpenRouter and the AI server ([CleanupProvider.CUSTOM], the D52 server) are separate
 * engines; [CloudSettings.cleanupProvider] is AI cleanup's cloud engine only.
 */
object CloudPage {

    /**
     * D121: the own server has no consent for its address while a key is saved: the key is bound
     * to the host it was typed (and tested) with ([DevStore.load]), so the address is never consent then. Nothing
     * runs there until the page got this server's key: [KEY_FOR_ANOTHER_ADDRESS], else null.
     */
    fun keyElsewhere(s: DevSettings, keySaved: Boolean): String? =
        KEY_FOR_ANOTHER_ADDRESS.takeIf { keySaved && s.cloud.customCleanup.run { host.isNotEmpty() && !consentOk } }

    fun withCustom(s: DevSettings, f: CustomCleanupSettings.() -> CustomCleanupSettings) =
        s.copy(cloud = s.cloud.copy(customCleanup = s.cloud.customCleanup.f()))

    /** What LiteLLM still needs before cleanup can use it, or null when it is ready. */
    fun customMissing(c: CustomCleanupSettings): String? = when {
        LiteLLM.normalizeBaseUrl(c.baseUrl) == null -> "Set the server's address first"
        !LiteLLM.validModelId(c.model.trim()) -> "Set the model first"
        else -> null
    }

    /** Advanced › Give up on AI cleanup after: both cloud providers' own limits follow it, each within its range (as on Windows). */
    fun withCleanupTimeouts(s: DevSettings, ms: Long) = s.copy(
        cloud = s.cloud.copy(
            cleanup = s.cloud.cleanup.copy(timeoutMs = ms.coerceIn(OpenRouter.CLEANUP_TIMEOUT_MIN, OpenRouter.CLEANUP_TIMEOUT_MAX)),
            customCleanup = s.cloud.customCleanup.copy(timeoutMs = ms.coerceIn(LiteLLM.TIMEOUT_MIN, LiteLLM.TIMEOUT_MAX)),
        ),
    )

    /**
     * The one-time move to Give up on AI cleanup after as the only limit: with cloud cleanup on, the stored
     * [giveUpMs] rises to the first choice that keeps the cloud's own limit, so it never waits less.
     */
    fun giveUpAfterFrom(giveUpMs: Long, s: DevSettings): Long {
        if (!s.allowCloudCleanup) return giveUpMs
        val keep = Settings.GIVE_UP_AFTER_MS.firstOrNull { it >= s.cloud.cleanupTimeoutMs } ?: Settings.GIVE_UP_AFTER_MS.last()
        return maxOf(giveUpMs, keep)
    }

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
     * D121 (Windows' `imply_own_server_consent`): the own AI server never asks (consent is for third
     * parties), its address is the consent. So while a function uses it (or, in settings from before
     * D178, cleanup's provider is it), that is recorded for the address's host, for the router's
     * gate. Never with a saved key ([keySaved]): that one belongs to the host it was typed for, and
     * the consent would lend it to this one.
     */
    fun implyOwnServerConsent(s: DevSettings, keySaved: Boolean, nowMs: Long): DevSettings {
        val used = s.cloud.customProvider || s.functions.containsValue(Functions.Engine.OWN_AI)
        val c = s.cloud.customCleanup
        return if (!used || keySaved || c.consentOk || c.host.isEmpty()) s else withCustom(s) { withConsent(nowMs) }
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
     * D178: the AI server's page only tests and saves its setup:
     * the address [url] (normalised; the caller has checked [CloudKeyStore.aiKeyElsewhere]), the model preselected
     * from [ids], and its consent (D121: the typed address is it; a typed key is bound to it). Which
     * function uses it is chosen on the function's own page only.
     */
    fun ownServerTested(s: DevSettings, url: String, ids: List<String>, nowMs: Long): DevSettings {
        val c = s.cloud.customCleanup.copy(baseUrl = url, model = pickCleanupModel(ids, s.cloud.customCleanup.model))
        return s.copy(cloud = s.cloud.copy(customCleanup = if (c.consentOk) c else c.withConsent(nowMs)))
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
}
