package dev.murmur.data

import dev.murmur.core.HealthReport

/**
 * The process's last server health probe (one per app, [dev.murmur.MurmurApp.serverHealth]):
 * Test connection, the probe after Save and Settings' own check record it, every page reads it, so
 * they agree on the server's state.
 *
 * A probe counts only for the server it reached: host, port, TLS, pin and token must match the
 * settings asked about, so testing unsaved values never colours the saved server's row.
 */
class ServerHealth {
    /** A probe result and when it finished (wall clock, like [HealthReport.checkedAtMs]). */
    data class Probe(val report: HealthReport, val atMs: Long)

    private class Entry(val key: String, val probe: Probe)

    @Volatile private var last: Entry? = null

    /** [d] = the effective settings of the server that was probed. */
    fun record(d: DevSettings, h: HealthReport, nowMs: Long) { last = Entry(key(d), Probe(h, nowMs)) }

    /**
     * The newest known state of the server [d] names, whatever its age: this process's recorded probe
     * or the router's own last health ([router], [newer]). No network; callers judge freshness.
     */
    fun latest(d: DevSettings, router: HealthReport?): Probe? =
        newer(last?.takeIf { it.key == key(d) }?.probe, router)

    /**
     * Blocking (off the main thread): [d]'s newest probe ([latest] with the router's own [router]
     * health), probing again with [probe] when missing or stale ([needsProbe]); the new probe is
     * shared only while [stillSaved]. Settings' hub and Engines' quiet check (D207) both use it.
     */
    fun check(d: DevSettings, router: HealthReport?, nowMs: () -> Long, probe: () -> HealthReport, stillSaved: () -> Boolean): Probe? {
        val p = latest(d, router)
        if (!needsProbe(p, nowMs())) return p
        val h = runCatching(probe).getOrElse { HealthReport(ok = false, error = "error", message = it.message) }
        return Probe(h, nowMs()).also { if (stillSaved()) record(d, h, it.atMs) }
    }

    companion object {
        /** A probe younger than this is not repeated ([needsProbe]). */
        const val MAX_AGE_MS = 60_000L

        /** [a] and [b] reach the same server (the fields a probe depends on). */
        fun sameServer(a: DevSettings, b: DevSettings) = key(a) == key(b)

        fun isFresh(atMs: Long?, nowMs: Long, maxAgeMs: Long = MAX_AGE_MS) = atMs != null && nowMs - atMs in 0..maxAgeMs

        /** [maxAgeMs], or a lockout's wait when that is longer (D112). */
        fun maxAge(h: HealthReport, maxAgeMs: Long = MAX_AGE_MS): Long {
            if (h.error != dev.murmur.core.Lockout.CODE) return maxAgeMs
            // Capped like the router's, so a huge Retry-After cannot overflow or park the check.
            val waitS = (h.retryAfterS ?: 0).coerceIn(0, dev.murmur.core.Lockout.MAX_WAIT_S)
            return maxOf(maxAgeMs, waitS * 1000)
        }

        /** Settings probes again only when [p] is missing or stale; a lockout stays fresh for its wait (D112). */
        fun needsProbe(p: Probe?, nowMs: Long): Boolean = p == null || !isFresh(p.atMs, nowMs, maxAge(p.report))

        /**
         * The newer of the shared probe ([shared]) and the router's own last health ([router], timed by
         * its [HealthReport.checkedAtMs]), so an old "Connected" never hides a newer failure, or the reverse.
         */
        fun newer(shared: Probe?, router: HealthReport?): Probe? {
            val r = router?.let { Probe(it, it.checkedAtMs ?: Long.MIN_VALUE) }
            return when {
                shared == null -> r
                r == null -> shared
                r.atMs > shared.atMs -> r
                else -> shared
            }
        }

        // The token only as its hash: the key never holds the secret itself.
        private fun key(d: DevSettings) = listOf(d.host, d.port, d.tls, d.tlsPinSha256, d.token.hashCode()).joinToString("|")
    }
}
