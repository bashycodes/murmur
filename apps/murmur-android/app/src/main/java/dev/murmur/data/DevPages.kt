package dev.murmur.data

import dev.murmur.core.CommitResult
import dev.murmur.data.DevSettings.Route
import dev.murmur.data.DevSettingsForm.Input

/**
 * The Murmur server's form (ui/EnginesActivity) edits its slice of the one [DevSettingsForm.Input];
 * Save validates and writes the whole [DevSettings].
 *
 * Which engine each function uses is chosen on its own page (D178); [engines] and
 * [engineOn] read the old speech list for a function with no choice.
 */
object DevPages {
    /** D28: the cloud has its own section (ui/CloudSection, on OpenRouter's page), not a sub-page of this form. */
    enum class Page { SERVER }

    /** [base] with the inputs [p] edits taken from [edits]. The cloud part is never page-owned. */
    fun merge(base: Input, edits: Input, p: Page): Input = when (p) {
        Page.SERVER -> base.copy(
            host = edits.host, port = edits.port, pin = edits.pin, token = edits.token,
            connectTimeoutMs = edits.connectTimeoutMs, commitTimeoutBaseMs = edits.commitTimeoutBaseMs,
        )
    }

    /**
     * The old speech list: the stored order. The cloud is in the stored order only once it was
     * turned on or moved, so until then it is listed last.
     */
    fun engines(s: DevSettings): List<Route> {
        val listed = s.routeOrder.distinct()
        return listed + Route.entries.filter { it !in listed }
    }

    /** The engine's switch (the cloud counts as on once it is allowed and in the order). */
    fun engineOn(s: DevSettings, r: Route) = when (r) {
        Route.SERVER -> s.allowServer
        Route.CLIENT -> s.allowClient
        Route.CLOUD -> s.cloudRouted
    }
}

data class DevDraft(val saved: Input, val draft: Input, val page: DevPages.Page) {
    val dirty: Boolean get() = draft != saved

    fun edit(f: Input.() -> Input) = copy(draft = draft.f())

    fun result() = DevSettingsForm.validate(draft)

    /** The top-bar Save: something changed and the whole form is valid. */
    fun canSave() = dirty && result().canSave

    /**
     * What leaving the page (back, the top-bar arrow, the app going to the background) does
     * with the edits: nothing to keep, save them, or ask because they do not validate yet.
     * Never a silent drop.
     */
    fun onLeave(): Leave = when {
        !dirty -> Leave.CLOSE
        canSave() -> Leave.SAVE
        else -> Leave.ASK
    }

    enum class Leave { CLOSE, SAVE, ASK }

    /** The store changed under the page (consent, the organization's setup): keep this page's edits. */
    fun rebase(stored: DevSettings): DevDraft {
        val s = Input.of(stored)
        if (!dirty) return DevDraft(s, s, page)
        // An order this page did not change follows the store (the cloud settings put the cloud first).
        var edits = if (draft.routeOrder == saved.routeOrder) draft.copy(routeOrder = s.routeOrder) else draft
        // Another server was saved meanwhile: an edit of the old one's address or key is for a server that is gone.
        if (s.server != saved.server) edits = edits.copy(host = s.host, port = s.port, pin = s.pin, token = s.token)
        return DevDraft(s, DevPages.merge(s, edits, page), page)
    }

    /** These belong together: never one server's address with another's key. */
    private val Input.server get() = listOf(host, port, pin, token)

    companion object {
        fun of(s: DevSettings, page: DevPages.Page) = Input.of(s).let { DevDraft(it, it, page) }
    }
}

/** The settings behind the places in a line each, for the copied report and the server's card. Never the token or a key. */
object DevSummary {
    private fun hostPort(s: DevSettings) = (if (s.bareHost.contains(':')) "[${s.bareHost}]" else s.bareHost) + ":" + s.port

    fun server(s: DevSettings): String {
        if (!s.serverConfigured) return "Not set"
        if (!s.allowServer) return "Off · ${hostPort(s)}"
        val e = s.effective()
        return listOfNotNull(
            hostPort(s), if (e.tls) "TLS" else "unencrypted", if (e.tls && s.tlsPinSha256.isNotEmpty()) "pinned" else null,
            if (s.token.isEmpty()) "no key" else "key set",
        ).joinToString(" · ")
    }

    /** OpenRouter row: "Speech on · Cleanup off · budget $5.00" (+ "no key"). */
    fun cloud(s: DevSettings, hasKey: Boolean): String {
        fun use(on: Boolean, consent: Boolean) = when { !on -> "off"; !consent -> "on, no consent"; else -> "on" }
        return listOfNotNull(
            "Speech ${use(s.cloudRouted, s.cloud.stt.consentOk)}",
            "Cleanup ${use(s.cloudCleanupRouted, s.cloud.cleanupConsentOk)}",
            if (!hasKey) "no key" else null,
            s.cloud.monthlyBudgetUsd?.let { "budget ${CloudText.usd(it)}" },
        ).joinToString(" · ")
    }

    /** Status card: engine of the last dictation + the phone-side latency (client_ms), else total. */
    fun lastShort(r: CommitResult?): String? {
        if (r == null) return null
        val route = r.route
        val engine = when (route?.engine) {
            "remote" -> "Murmur server"
            "local", null -> "On-device"
            "cloud" -> "Cloud (${OpenRouter.NAME})"
            else -> route.engine
        } + (route?.fallback?.let { " (fallback: $it)" } ?: "")
        val ms = route?.clientMs?.let { "client $it ms" } ?: "total ${r.timings.totalMs} ms"
        return "$engine · $ms"
    }
}
