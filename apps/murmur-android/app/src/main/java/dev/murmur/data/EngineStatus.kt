package dev.murmur.data

import dev.murmur.core.Lockout

/**
 * Settings → Engines (ui/EnginesActivity): each engine card's status badge, as on Windows. A
 * connection engine is "Not set up" until its address or key is saved, then "Not tested" until a
 * Test of those saved settings ran: "Connected", or "Error" with the cause beside it. D207: opening
 * Engines checks each set-up engine quietly ([Tests.quietly]), so "Checking…" stands in only while
 * nothing is known yet.
 */
object EngineStatus {
    enum class Badge(val text: String) {
        NOT_SET_UP("Not set up"), NOT_TESTED("Not tested"), CONNECTED("Connected"), ERROR("Error"), READY("Ready"),
        CHECKING("Checking…"),
    }

    /** [test]: the last Test of the saved settings, null = none since they were saved; [checking]: a quiet check runs. */
    fun of(setUp: Boolean, test: Boolean?, checking: Boolean = false): Badge = when {
        !setUp -> Badge.NOT_SET_UP
        test == null -> if (checking) Badge.CHECKING else Badge.NOT_TESTED
        test -> Badge.CONNECTED
        else -> Badge.ERROR
    }

    /** [e]'s address or key is saved (This phone: [phone]). */
    fun setUp(d: DevSettings, e: Functions.Engine, openRouterKey: Boolean): Boolean = when (e) {
        Functions.Engine.SERVER -> d.serverConfigured
        Functions.Engine.OWN_AI -> LiteLLM.normalizeBaseUrl(d.cloud.customCleanup.baseUrl) != null
        Functions.Engine.OPENROUTER -> openRouterKey
        Functions.Engine.DEVICE, Functions.Engine.OFF -> false
    }

    /** A failed check's [error] code in a word or two, where the cause has no room; the engine's page names it. */
    fun short(error: String): String = when (error) {
        Lockout.CODE -> "locked out"
        "auth_failed" -> "key rejected"
        "connect_failed", "timeout" -> "not reachable"
        else -> "error"
    }

    /** A job's page, first line: its place [e] failed its last check with [error]. */
    fun sentence(e: Functions.Engine, error: String): String = when (short(error)) {
        "locked out" -> Lockout.LEAD
        "key rejected" -> "${e.inSentence.replaceFirstChar(Char::uppercase)} doesn't accept the key."
        else -> if (e == Functions.Engine.OPENROUTER) "OpenRouter isn't answering." else "Can't reach ${e.inSentence}."
    }

    /** This phone: ready once it has a speech model to dictate with. */
    fun phone(speechReady: Boolean): Badge = if (speechReady) Badge.READY else Badge.NOT_SET_UP

    /** What TalkBack reads for a card: "OpenRouter, Error: key rejected". */
    fun spoken(engine: String, badge: Badge, cause: String?): String =
        "$engine, ${badge.text}" + (cause?.takeIf { badge == Badge.ERROR && it.isNotBlank() }?.let { ": $it" } ?: "")

    /**
     * The last Test of the own AI server and of OpenRouter, for the saved setup it ran against
     * ([setup]: what the page can see of it, a masked key at most, never a secret). A Test of
     * other settings, or new settings saved since, leaves the engine "Not tested".
     */
    class Tests {
        private data class Entry(val setup: String, val ok: Boolean, val cause: String?, val error: String?, val atMs: Long)
        private val last = HashMap<String, Entry>()
        private val running = HashSet<String>()

        /**
         * [atMs]: when the check started. Kept only while [current] (the saved setup now) is still
         * [setup], and never over a result of a check that started later (D207: a slow quiet check
         * cannot undo a newer Test). [error]: a failure's code, for [short].
         */
        @Synchronized fun record(
            engine: String, setup: String, ok: Boolean, cause: String? = null, error: String? = null,
            atMs: Long = System.currentTimeMillis(), current: (() -> String)? = null,
        ) {
            if (current != null && current() != setup) return
            if ((last[engine]?.atMs ?: Long.MIN_VALUE) > atMs) return
            last[engine] = Entry(setup, ok, cause, error, atMs)
        }

        /** No result for [setup] younger than [maxAgeMs]: a quiet check would ask again. */
        @Synchronized fun stale(engine: String, setup: String, nowMs: Long, maxAgeMs: Long = CHECK_MAX_AGE_MS): Boolean =
            last[engine]?.takeIf { it.setup == setup && nowMs - it.atMs in 0..maxAgeMs } == null

        @Synchronized fun checking(engine: String): Boolean = engine in running

        /**
         * D207: [check] (blocking: call it off the main thread; it records its own result, as Test does)
         * unless a check of [engine] already runs; false when it did not run.
         */
        fun quietly(engine: String, check: () -> Unit): Boolean {
            synchronized(this) { if (!running.add(engine)) return false }
            try { check() } finally { synchronized(this) { running.remove(engine) } }
            return true
        }

        @Synchronized fun forget(engine: String) { last.remove(engine) }

        /** The result for [setup], null = not tested since it was saved. */
        @Synchronized fun result(engine: String, setup: String): Boolean? = last[engine]?.takeIf { it.setup == setup }?.ok

        @Synchronized fun cause(engine: String, setup: String): String? = last[engine]?.takeIf { it.setup == setup && !it.ok }?.cause

        /** The code of [setup]'s last check when that failed ("" = none given); null also once it is [stale]: it may work again. */
        @Synchronized fun error(engine: String, setup: String, nowMs: Long): String? =
            last[engine]?.takeIf { !it.ok && !stale(engine, setup, nowMs) }?.let { it.error.orEmpty() }
    }

    /** D207: a quiet check's result is reused this long, so reopening Engines does not ask again. */
    const val CHECK_MAX_AGE_MS = 5 * 60_000L
}
