package dev.murmur.data

import dev.murmur.core.HealthReport
import dev.murmur.core.Lockout

/**
 * What is known about a server outside the router (one per app, [dev.murmur.MurmurApp.serverHealth]).
 *
 * The router's own newest contact with the saved server always wins (D254, [latest]): it counts every
 * probe and dictation, in order. This holds only what the router can't know: a Test of another
 * server's typed values, and a probe made before the router loaded.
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
     * What is known about the server [d] names, whatever its age: the router's newest contact with it
     * ([router]; null = none, or [d] is not the saved server), else this process's own probe. No
     * network; callers judge freshness.
     */
    fun latest(d: DevSettings, router: HealthReport?): Probe? {
        val own = last?.takeIf { it.key == key(d) }
        if (router == null) return own?.probe
        // The router knows this server now: the own probe must not come back when it reloads.
        if (own != null && last === own) last = null
        return probe(router)
    }

    /**
     * Blocking (off the main thread): [d]'s newest probe ([latest] with the router's own [router]
     * health), probing again with [probe] when due ([needsProbe]); the new probe is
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

        /** D112: the server refuses this address for a while; the router says so on any failure meanwhile. */
        private fun lockedOut(h: HealthReport) = !h.ok && (h.error == Lockout.CODE || h.retryAfterS != null)

        /** [maxAgeMs], or a lockout's wait when that is longer (D112). */
        fun maxAge(h: HealthReport, maxAgeMs: Long = MAX_AGE_MS): Long {
            if (!lockedOut(h)) return maxAgeMs
            // Capped like the router's, so a huge Retry-After cannot overflow or park the check.
            val waitS = (h.retryAfterS ?: 0).coerceIn(0, Lockout.MAX_WAIT_S)
            return maxOf(maxAgeMs, waitS * 1000)
        }

        /**
         * A page that opens asks the server again when [p] is missing, stale or a failure (a brief drop
         * may be over); not inside a lockout (D112).
         */
        fun needsProbe(p: Probe?, nowMs: Long): Boolean =
            p == null || !isFresh(p.atMs, nowMs, maxAge(p.report)) || !(p.report.ok || lockedOut(p.report))

        private fun probe(router: HealthReport) = Probe(router, router.checkedAtMs ?: Long.MIN_VALUE)

        // The token only as its hash: the key never holds the secret itself.
        private fun key(d: DevSettings) = listOf(d.host, d.port, d.tls, d.tlsPinSha256, d.token.hashCode()).joinToString("|")
    }
}
