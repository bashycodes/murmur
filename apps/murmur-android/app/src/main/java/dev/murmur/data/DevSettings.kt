package dev.murmur.data

import org.json.JSONObject

/**
 * Developer settings (docs/hybrid-architecture.md §5): the engine router's configuration.
 * Serialises to murmur_router `RouterConfig` JSON — `crates/murmur-router/fixtures/router_config_*.json`
 * are the spec (RouterJsonTest). Plain JVM logic; persistence is [DevStore].
 */
data class DevSettings(
    val allowServer: Boolean,
    val allowClient: Boolean,
    /**
     * Engines in try order (§1.3 primary → fallback). The router's `prefer` is derived from it.
     * A list, not a flag, so a later opt-in route (e.g. a user-keyed cloud STT provider, network
     * flavours only) can slot in without reshaping settings, prefs or the UI.
     */
    val routeOrder: List<Route> = DEFAULT_ORDER,
    /** As typed: an optional scheme (`https://` / `wss://` = TLS, `http://` / `ws://` / none = plain) + the host. */
    val host: String = "",
    val port: Int = DEFAULT_PORT,
    /** 64 lowercase hex chars (colons stripped), or "" for none. */
    val tlsPinSha256: String = "",
    /** Bearer token; never logged, never exported (lives in [TokenVault] at rest). */
    val token: String = "",
    val connectTimeoutMs: Long = DEFAULT_CONNECT_TIMEOUT_MS,
    val commitTimeoutBaseMs: Long = 3_000,
    val keepLocalWarm: Boolean = true,
    /**
     * D18 (docs/cloud-stt.md): third-party cloud STT. Off by default; used only when this is on
     * AND [Route.CLOUD] is in [routeOrder] AND the active provider has consent and a key.
     */
    val allowCloud: Boolean = false,
    /** D28: the one OpenRouter config (no key: that lives in [CloudKeyStore] under [OpenRouter.ID]). */
    val cloud: CloudSettings = CloudSettings(),
    /**
     * D28: opt-in cloud text cleanup (its own consent in [CleanupSettings]). Off by default.
     * D36: this is the cloud entry's switch in [cleanupOrder] (router `allow_cloud_cleanup`).
     */
    val allowCloudCleanup: Boolean = false,
    /**
     * D36 `cleanup_order`: every [CleanupRoute], in the order they are tried (the first enabled one
     * that can clean does; the rest are fallbacks). Always the full list ([fullCleanupOrder]).
     */
    val cleanupOrder: List<CleanupRoute> = DEFAULT_CLEANUP_ORDER,
    /** D36: the local / server entries switched off (they keep their place). The cloud's switch is [allowCloudCleanup]. */
    val cleanupOff: Set<CleanupRoute> = emptySet(),
    /** D126: who runs Command Mode and transforms (router `command_route`). */
    val commandRoute: CommandRoute = CommandRoute.CLEANUP,
    /** D178: each function's one engine, chosen on its own page (router `functions`; wins over the lists above). */
    val functions: Map<Functions.Fn, Functions.Engine> = emptyMap(),
    /**
     * D178: the functions whose OpenRouter use was consented to, each on its own (Hebrew's yes never
     * covers Speech). One on OpenRouter without it is sent to the router as Off ([Functions.forRouter]).
     */
    val openRouterConsent: Set<Functions.Fn> = emptySet(),
) {
    /** `murmur_router::CommandRoute`. Never the server. */
    enum class CommandRoute(val wire: String) {
        CLEANUP("cleanup"), OWN_SERVER("own_server"), OPENROUTER("openrouter"), LOCAL("local");

        companion object {
            /** Missing or unknown (a newer build's) = [CLEANUP], like the router's `serde(other)`. */
            fun fromWire(w: String?) = entries.firstOrNull { it.wire == w } ?: CLEANUP
        }
    }

    /** `murmur_router::CleanupRoute`. */
    enum class CleanupRoute(val wire: String) { LOCAL("local"), SERVER("server"), CLOUD("cloud") }

    /** D36: the entry's switch (the router may still skip it: no phone model, no server LLM, no consent / key). */
    fun cleanupOn(r: CleanupRoute): Boolean = if (r == CleanupRoute.CLOUD) allowCloudCleanup else r !in cleanupOff

    /** D36: [r]'s switch set to [on] (the cloud: [allowCloudCleanup]; its consent is the caller's). */
    fun withCleanup(r: CleanupRoute, on: Boolean): DevSettings =
        if (r == CleanupRoute.CLOUD) copy(allowCloudCleanup = on)
        else copy(cleanupOff = if (on) cleanupOff - r else cleanupOff + r)

    /**
     * D36: some engine off the phone may clean this dictation ([CleanupEngines.planned] without the
     * phone: cloud on, consented and usable, or the server on and set up), so the LLM step runs even with the on-device AI off ([Settings.cleanupFor]).
     * Call on the effective settings.
     */
    val offPhoneCleanup: Boolean
        get() = CleanupEngines.planned(this, phoneAi = false).isNotEmpty()

    enum class Prefer(val wire: String) { SERVER("server"), CLIENT("client") }

    /** A dictation route. */
    enum class Route(val wire: String, val needsNetwork: Boolean) {
        SERVER("server", true),
        CLIENT("client", false),
        /** D18: only in the order once the user put it there. */
        CLOUD("cloud", true),
    }

    /** murmur_router `prefer`: whichever of server / client comes first in [routeOrder]. */
    val prefer: Prefer
        get() = if (routeOrder.firstOrNull { it == Route.SERVER || it == Route.CLIENT } == Route.CLIENT) Prefer.CLIENT else Prefer.SERVER

    /**
     * What the router runs with (§1.3 "effective flags"). TLS follows the Host field's scheme: plain
     * `ws://` to the user's own server is allowed at any address (D111). No rule today (D200 retired
     * D78's one Cloud provider); the ~30 router-facing call sites keep this name so a future rule
     * lands in one place.
     */
    fun effective() = this

    /** Cloud cleanup is on and in the order (the router still checks consent, key, circuit and budget per call). */
    val cloudCleanupRouted: Boolean get() = allowCloudCleanup && CleanupRoute.CLOUD in cleanupOrder

    /** The cloud is a route the router may take (it still checks consent, key and budget). */
    val cloudRouted: Boolean get() = allowCloud && Route.CLOUD in routeOrder

    /**
     * D113: the route the next dictation most likely takes: the first one in [routeOrder] that is
     * on and set up and whose breaker is closed ([serverOpen] / [cloudOpen]); null = none. Call
     * it on [effective] settings. D171: if it fails, nothing else is tried.
     */
    fun expectedRoute(serverOpen: Boolean = false, cloudOpen: Boolean = false): Route? = functions[Functions.Fn.SPEECH]?.let(Functions::routeOf) ?: routeOrder.firstOrNull {
        when (it) {
            Route.SERVER -> allowServer && serverConfigured && !serverOpen
            Route.CLIENT -> allowClient
            Route.CLOUD -> cloudRouted && !cloudOpen
        }
    }

    /** The cloud route comes before every other enabled route. */
    val cloudFirst: Boolean
        get() = cloudRouted && routeOrder.firstOrNull { it == Route.CLOUD || (it == Route.SERVER && allowServer) || (it == Route.CLIENT && allowClient) } == Route.CLOUD

    /**
     * Debug log `route_order`: the routes the router may take, in
     * try order (`client,server` = phone first). "" = none on.
     */
    fun routeOrderWire(): String = effective().let { e ->
        e.routeOrder.filter {
            when (it) {
                Route.SERVER -> e.allowServer
                Route.CLIENT -> e.allowClient
                Route.CLOUD -> e.cloudRouted
            }
        }.joinToString(",") { it.wire }
    }

    /** No route can dictate ("both off" predates the cloud route; a cloud-only setup is not off). */
    val bothOff: Boolean get() = !allowServer && !allowClient && !cloudRouted
    val serverConfigured: Boolean get() = host.isNotBlank()

    /** Encryption follows the scheme in [host] ([HostRules.tls]). */
    val tls: Boolean get() = HostRules.tls(host)

    /** [host] without its scheme or IPv6 brackets: what the router connects to. */
    val bareHost: String get() = HostRules.bare(HostRules.withoutScheme(host))

    fun toServerConfigJson(): JSONObject = JSONObject().apply {
        put("host", bareHost)
        put("port", port)
        put("tls", tls)
        put("tls_pin_sha256", tlsPinSha256.ifEmpty { null } ?: JSONObject.NULL)
        put("token", token)
        put("connect_timeout_ms", connectTimeoutMs)
        put("commit_timeout_base_ms", commitTimeoutBaseMs)
        put("health_ttl_s", HEALTH_TTL_S)
    }

    fun toRouterConfigJson(): JSONObject = JSONObject().apply {
        put("allow_server", allowServer)
        put("allow_client", allowClient)
        put("prefer", prefer.wire)
        put("server", toServerConfigJson())
        put("keep_local_warm", keepLocalWarm)
        // Cloud fields only once the cloud is touched: pre-cloud fixtures stay byte-identical,
        // like the router's `skip_serializing_if = default`. `order` (when set) replaces `prefer`.
        if (allowCloud || allowCloudCleanup || !cloud.isDefault || Route.CLOUD in routeOrder) {
            put("allow_cloud", allowCloud)
            put("cloud", cloud.routerJson())
        }
        // D36: the whole cleanup order, switched-off entries in `cleanup_off` (an empty order is the
        // router's pre-D36 behaviour). A build that can only clean on the phone sends none.
        if (cleanupOrder.any { it != CleanupRoute.LOCAL }) {
            put("allow_cloud_cleanup", allowCloudCleanup)
            put("cleanup_order", org.json.JSONArray(cleanupOrder.map { it.wire }))
            put("cleanup_off", org.json.JSONArray(cleanupOrder.filter { !cleanupOn(it) }.map { it.wire }))
        }
        if (Route.CLOUD in routeOrder) put("order", org.json.JSONArray(routeOrder.map { it.wire }))
        // Omitted while default, like the router's `skip_serializing_if`.
        if (commandRoute != CommandRoute.CLEANUP) put("command_route", commandRoute.wire)
        Functions.forRouter(functions, cloud, openRouterConsent).takeIf { it.isNotEmpty() }?.let { put("functions", Functions.toJson(it)) }
        Functions.unconsented(functions, openRouterConsent).takeIf { it.isNotEmpty() }?.let { u -> put("functions_unconsented", org.json.JSONArray(u.map { it.wire })) }
    }

    /** What the router gets: the [effective] settings. */
    fun routerConfig(): String = effective().routerJson()

    /** These settings as the router gets them; D173: a Hebrew dictation's failure names Hebrew speech, the phone's own function. */
    fun routerJson(): String = toRouterConfigJson().put("hebrew_speech", true).toString()

    /** Never print the token. */
    override fun toString(): String =
        "DevSettings(server=$allowServer client=$allowClient prefer=${prefer.wire} host=$host:$port tls=$tls " +
            "pin=${tlsPinSha256.isNotEmpty()} token=${if (token.isEmpty()) "none" else "set"} timeouts=$connectTimeoutMs/$commitTimeoutBaseMs warm=$keepLocalWarm " +
            "cloud=$allowCloud cleanup=${cleanupOrder.joinToString(",") { it.wire + if (cleanupOn(it)) "" else "(off)" }} order=${routeOrder.joinToString(",") { it.wire }})"

    companion object {
        /** D24: was 800 ms, too tight through a VPN relay (3+ round trips of 150-300 ms). */
        const val DEFAULT_CONNECT_TIMEOUT_MS = 2500L
        const val OLD_DEFAULT_CONNECT_TIMEOUT_MS = 800L

        /** D24: one-time move of an untouched stored 800 ms (the old default) to [DEFAULT_CONNECT_TIMEOUT_MS]. */
        fun migrateConnectTimeout(stored: Long?, migrated: Boolean): Long = when {
            stored == null -> DEFAULT_CONNECT_TIMEOUT_MS
            !migrated && stored == OLD_DEFAULT_CONNECT_TIMEOUT_MS -> DEFAULT_CONNECT_TIMEOUT_MS
            else -> stored
        }

        const val DEFAULT_PORT = 7313
        /** The router's health-probe cache; fixed, no longer a setting. */
        const val HEALTH_TTL_S = 30L
        const val MIN_TOKEN_LEN = 16
        val DEFAULT_ORDER = listOf(Route.SERVER, Route.CLIENT)

        fun orderFor(p: Prefer) = if (p == Prefer.CLIENT) listOf(Route.CLIENT, Route.SERVER) else DEFAULT_ORDER

        /**
         * Stored form `server,client[,cloud]`; unknown names (from a newer build) are skipped, missing
         * server / client appended. The cloud is never appended: it is in the order only when the
         * user put it there (enable flow, §3.1 step 4).
         */
        fun parseOrder(csv: String?): List<Route> {
            val named = csv.orEmpty().split(',').mapNotNull { n -> Route.entries.firstOrNull { it.wire == n.trim() } }.distinct()
            return named + Route.entries.filter { it !in named && it != Route.CLOUD }
        }

        /** Stored `cleanup_order` (`local,server,cloud`); unknown names skipped. */
        fun parseCleanupOrder(csv: String?): List<CleanupRoute> =
            csv.orEmpty().split(',').mapNotNull { n -> CleanupRoute.entries.firstOrNull { it.wire == n.trim() } }.distinct()

        /** D36 default: the phone's AI, then the Murmur server, then OpenRouter (off until the user opts in). */
        val DEFAULT_CLEANUP_ORDER = listOf(CleanupRoute.LOCAL, CleanupRoute.SERVER, CleanupRoute.CLOUD)

        /**
         * D36: a stored or received order made whole. Empty = the default. A pre-D36 order
         * (`cloud,local`, `local,cloud`, `cloud`) keeps cloud vs phone as the user had them; the
         * server goes right after the phone; anything still missing is appended.
         */
        fun fullCleanupOrder(listed: List<CleanupRoute>): List<CleanupRoute> {
            val l = listed.distinct().toMutableList()
            if (l.isEmpty()) return DEFAULT_CLEANUP_ORDER
            if (CleanupRoute.LOCAL !in l) l += CleanupRoute.LOCAL
            if (CleanupRoute.SERVER !in l) l.add(l.indexOf(CleanupRoute.LOCAL) + 1, CleanupRoute.SERVER)
            return l + CleanupRoute.entries.filter { it !in l }
        }

        /** D36: the cleanup part of [DevSettings] from stored / received values. */
        data class CleanupPrefs(val order: List<CleanupRoute>, val off: Set<CleanupRoute>, val cloudOn: Boolean)

        /**
         * D36 migration rule, for prefs and router JSON alike. A pre-D36 value (the order lacks
         * `server`) keeps the phone and the server on, and the cloud on only if it was allowed AND
         * in the order (what the router used to require). A D36 value is taken as stored.
         */
        fun cleanupFrom(order: List<CleanupRoute>, off: List<CleanupRoute>, allowCloudCleanup: Boolean): CleanupPrefs {
            val legacy = CleanupRoute.SERVER !in order
            return CleanupPrefs(
                order = fullCleanupOrder(order),
                off = if (legacy) emptySet() else off.toSet() - CleanupRoute.CLOUD,
                cloudOn = allowCloudCleanup && CleanupRoute.CLOUD in order && CleanupRoute.CLOUD !in off,
            )
        }

        /** §3.1 step 4: enabling the cloud puts it first, keeping the previous server / client order. */
        fun withCloudFirst(order: List<Route>) = listOf(Route.CLOUD) + (order - Route.CLOUD)

        /** §5 defaults: server and client on. */
        fun defaults() = DevSettings(allowServer = true, allowClient = true)

        /** Parses `RouterConfig` JSON (serde defaults for missing keys, like `#[serde(default)]`). */
        fun fromRouterConfigJson(json: String): DevSettings {
            val o = JSONObject(json)
            val d = defaults()
            val s = o.optJSONObject("server") ?: JSONObject()
            val order = o.optJSONArray("order")?.let { a -> (0 until a.length()).map { a.optString(it) } }.orEmpty()
            fun routes(k: String) = o.optJSONArray(k)?.let { a -> parseCleanupOrder((0 until a.length()).joinToString(",") { a.optString(it) }) }.orEmpty()
            val cleanup = cleanupFrom(routes("cleanup_order"), routes("cleanup_off"), o.optBoolean("allow_cloud_cleanup", false))
            return DevSettings(
                allowServer = o.optBoolean("allow_server", d.allowServer),
                allowClient = o.optBoolean("allow_client", d.allowClient),
                routeOrder = if (order.isNotEmpty()) parseOrder(order.joinToString(","))
                else orderFor(Prefer.entries.firstOrNull { it.wire == o.optString("prefer") } ?: Prefer.SERVER),
                host = HostRules.withTls(s.optString("host", ""), s.optBoolean("tls", false)),
                port = s.optInt("port", DEFAULT_PORT),
                tlsPinSha256 = if (s.isNull("tls_pin_sha256")) "" else s.optString("tls_pin_sha256"),
                token = s.optString("token", ""),
                connectTimeoutMs = s.optLong("connect_timeout_ms", DEFAULT_CONNECT_TIMEOUT_MS),
                commitTimeoutBaseMs = s.optLong("commit_timeout_base_ms", 3_000),
                keepLocalWarm = o.optBoolean("keep_local_warm", true),
                allowCloud = o.optBoolean("allow_cloud", false),
                cloud = CloudSettings.fromJson(o.optJSONObject("cloud")),
                allowCloudCleanup = cleanup.cloudOn,
                cleanupOrder = cleanup.order,
                cleanupOff = cleanup.off,
                commandRoute = CommandRoute.fromWire(o.optString("command_route")),
                functions = Functions.fromJson(o.optJSONObject("functions")),
            )
        }
    }
}

/**
 * Kotlin twin of `murmur_router::net::validate_host` (§5). The router validates again; this one
 * drives inline errors before anything reaches native code. There is no address-class rule for the
 * server: plain `ws://` goes to any address (D111).
 */
object HostRules {
    /** The Host field's optional scheme (any case) → TLS. */
    private val SCHEMES = mapOf("https://" to true, "wss://" to true, "http://" to false, "ws://" to false)

    private fun scheme(host: String): String? = SCHEMES.keys.firstOrNull { host.trim().startsWith(it, ignoreCase = true) }

    /** `https://` or `wss://` = TLS; `http://`, `ws://` or no scheme = plain. */
    fun tls(host: String): Boolean = scheme(host)?.let(SCHEMES::getValue) ?: false

    fun withoutScheme(host: String): String = host.trim().let { h -> scheme(h)?.let { h.substring(it.length) } ?: h }

    /**
     * D222's `same_server` (`org_connect.rs`): a key saved for [savedHost]:[savedPort] may go to [host]:[port]:
     * the same name and port, also with `https://` added, not with it taken away.
     */
    fun sameServer(host: String, port: Int, savedHost: String, savedPort: Int): Boolean =
        bare(withoutScheme(host)).equals(bare(withoutScheme(savedHost)), ignoreCase = true) && port == savedPort && (tls(host) || !tls(savedHost))

    /** A bare [host] as the Host field stores it: `wss://` in front when [tls] (IPv6 in brackets). */
    fun withTls(host: String, tls: Boolean): String = when {
        !tls || host.isBlank() || scheme(host) != null -> host
        bare(host).contains(':') -> "wss://[${bare(host)}]"
        else -> "wss://${host.trim()}"
    }

    fun bare(host: String): String {
        val h = host.trim()
        return if (h.startsWith("[") && h.endsWith("]")) h.substring(1, h.length - 1) else h
    }

    /**
     * Normalised Host field: an optional scheme (lowercased) + the trimmed host (IPv6 without
     * brackets, or in brackets after a scheme), or an error message.
     */
    fun validate(host: String): Result<String> {
        val prefix = scheme(host)?.lowercase()
        return validateBare(withoutScheme(host).removeSuffix("/")).map { h ->
            if (prefix == null) h else prefix + if (h.contains(':')) "[$h]" else h
        }
    }

    private fun validateBare(host: String): Result<String> {
        val h = host.trim()
        fun err(m: String) = Result.failure<String>(IllegalArgumentException(m))
        if (h.isEmpty()) return err("host is empty")
        if (h.any { it.isWhitespace() }) return err("host must not contain whitespace")
        if (h.contains("://") || h.contains('/')) return err("enter the host only: https:// or http:// in front is fine, no path")
        val b = bare(h)
        if (b.contains(':')) return if (parseIpv6(b) != null) Result.success(b) else err("not a valid IPv6 address (and ports go in the port field)")
        if (b != h) return err("brackets are only for IPv6 addresses")
        val parts = h.split('.')
        if (parts.size == 4 && parts.all { p -> p.isNotEmpty() && p.all { it in '0'..'9' } }) {
            for (p in parts) {
                if (p.length > 1 && p.startsWith('0')) return err("IPv4 parts must not have leading zeros")
                if (p.length > 3 || p.toInt() > 255) return err("IPv4 parts must be 0-255")
            }
            return Result.success(h)
        }
        if (h.length > 253) return err("hostname longer than 253 characters")
        val name = h.removeSuffix(".")
        val labels = name.split('.')
        for (l in labels) {
            if (l.isEmpty() || l.length > 63) return err("hostname labels must be 1-63 characters")
            if (!l.all { it.isAsciiAlnum() || it == '-' }) return err("hostnames may contain only letters, digits, '-' and '.'")
            if (l.startsWith('-') || l.endsWith('-')) return err("hostname labels must not start or end with '-'")
        }
        if (labels.all { l -> l.all { it in '0'..'9' } }) return err("not a valid IPv4 address")
        return Result.success(h)
    }

    private fun Char.isAsciiAlnum() = this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9'

    /** Strict dotted quad (as Rust's `Ipv4Addr::from_str`: no leading zeros), or null. */
    fun parseIpv4(s: String): IntArray? {
        val p = s.split('.')
        if (p.size != 4) return null
        return IntArray(4) { i ->
            val x = p[i]
            if (x.isEmpty() || x.length > 3 || !x.all { it in '0'..'9' } || (x.length > 1 && x[0] == '0')) return null
            x.toInt().takeIf { it <= 255 } ?: return null
        }
    }

    /** RFC 4291 text form (`::` compression, trailing dotted quad), as Rust's `Ipv6Addr::from_str`; no zone ids. */
    fun parseIpv6(s: String): IntArray? {
        if (s.isEmpty() || s.count { it == ':' } < 2) return null
        val dbl = s.indexOf("::")
        if (dbl >= 0 && s.indexOf("::", dbl + 1) >= 0) return null
        fun groups(part: String, allowV4: Boolean): List<Int>? {
            if (part.isEmpty()) return emptyList()
            val g = part.split(':')
            val out = ArrayList<Int>()
            for ((i, x) in g.withIndex()) {
                if (i == g.lastIndex && allowV4 && x.contains('.')) {
                    val v4 = parseIpv4(x) ?: return null
                    out += (v4[0] shl 8) or v4[1]; out += (v4[2] shl 8) or v4[3]
                    continue
                }
                if (x.isEmpty() || x.length > 4 || !x.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) return null
                out += x.toInt(16)
            }
            return out
        }
        return if (dbl < 0) {
            groups(s, true)?.takeIf { it.size == 8 }?.toIntArray()
        } else {
            val head = groups(s.substring(0, dbl), false) ?: return null
            val tail = groups(s.substring(dbl + 2), true) ?: return null
            if (head.size + tail.size > 7) return null
            (head + List(8 - head.size - tail.size) { 0 } + tail).toIntArray()
        }
    }
}

/**
 * The Developer page's raw text inputs → validated [DevSettings] (§5 table). Save stays
 * disabled while [Result.errors] is non-empty; [Result.warnings] never block saving.
 */
object DevSettingsForm {
    enum class Field { HOST, PORT, PIN, TOKEN, CONNECT_TIMEOUT, COMMIT_TIMEOUT }

    data class Input(
        val allowServer: Boolean,
        val allowClient: Boolean,
        val routeOrder: List<DevSettings.Route>,
        val host: String,
        val port: String,
        val pin: String,
        val token: String,
        val connectTimeoutMs: String,
        val commitTimeoutBaseMs: String,
        val keepLocalWarm: Boolean,
        /** The cloud part is edited on the places' pages (applies at once); the form passes it through. */
        val allowCloud: Boolean = false,
        val cloud: CloudSettings = CloudSettings(),
        val allowCloudCleanup: Boolean = false,
        val cleanupOrder: List<DevSettings.CleanupRoute> = DevSettings.DEFAULT_CLEANUP_ORDER,
        val cleanupOff: Set<DevSettings.CleanupRoute> = emptySet(),
        val commandRoute: DevSettings.CommandRoute = DevSettings.CommandRoute.CLEANUP,
        val functions: Map<Functions.Fn, Functions.Engine> = emptyMap(),
        val openRouterConsent: Set<Functions.Fn> = emptySet(),
    ) {
        companion object {
            fun of(s: DevSettings) = Input(
                s.allowServer, s.allowClient, s.routeOrder, s.host, s.port.toString(), s.tlsPinSha256, s.token,
                s.connectTimeoutMs.toString(), s.commitTimeoutBaseMs.toString(), s.keepLocalWarm,
                s.allowCloud, s.cloud, s.allowCloudCleanup, s.cleanupOrder, s.cleanupOff, s.commandRoute, s.functions, s.openRouterConsent,
            )
        }
    }

    data class Result(
        val settings: DevSettings?,
        val errors: Map<Field, String>,
        val warnings: List<String>,
    ) {
        val canSave: Boolean get() = errors.isEmpty() && settings != null
    }

    const val BOTH_OFF = "Dictation disabled: turn on Allow server or Allow client."
    const val NO_HOST = "The Murmur server has no address yet, so it's skipped."
    const val PLAINTEXT = "Unencrypted. Use https:// if the Murmur server has TLS."
    const val CLOUD_NO_CONSENT = "Cloud speech has no consent yet. Pick OpenRouter again in Settings › Speech to text."
    const val CLOUD_NOT_IN_ORDER = "Cloud allowed but not in the route order: it will not be used."
    const val NO_TOKEN = "No Murmur key: a server with keys (the default) will refuse the connection."

    fun validate(i: Input): Result {
        val errors = LinkedHashMap<Field, String>()
        val warnings = ArrayList<String>()
        val hostRaw = i.host.trim()
        var host = ""
        if (hostRaw.isNotEmpty()) {
            HostRules.validate(hostRaw).onSuccess { host = it }.onFailure { errors[Field.HOST] = it.message ?: "invalid host" }
        }
        fun num(f: Field, raw: String, lo: Long, hi: Long, label: String): Long? {
            val v = raw.trim().toLongOrNull()
            if (v == null || v !in lo..hi) { errors[f] = "$label must be a whole number $lo-$hi"; return null }
            return v
        }
        val port = num(Field.PORT, i.port, 1, 65_535, "Port")
        val pin = i.pin.trim().replace(":", "").lowercase()
        if (pin.isNotEmpty() && (pin.length != 64 || !pin.all { it in '0'..'9' || it in 'a'..'f' })) {
            errors[Field.PIN] = "Certificate pin must be 64 hex characters (SHA-256 of the leaf certificate)"
        }
        val token = i.token.trim()
        if (token.isNotEmpty() && token.length < DevSettings.MIN_TOKEN_LEN) errors[Field.TOKEN] = "The Murmur key must be at least ${DevSettings.MIN_TOKEN_LEN} characters"
        val ct = num(Field.CONNECT_TIMEOUT, i.connectTimeoutMs, 100, 10_000, "Connect timeout (ms)")
        val cb = num(Field.COMMIT_TIMEOUT, i.commitTimeoutBaseMs, 500, 60_000, "Commit timeout (ms)")
        val allowServer = i.allowServer
        val allowClient = i.allowClient
        val allowCloud = i.allowCloud
        val order = i.routeOrder
        val cloudRouted = allowCloud && DevSettings.Route.CLOUD in order
        if (!allowServer && !allowClient && !cloudRouted) warnings += BOTH_OFF
        if (allowCloud) {
            if (!i.cloud.stt.consentOk) warnings += CLOUD_NO_CONSENT
            if (DevSettings.Route.CLOUD !in order) warnings += CLOUD_NOT_IN_ORDER
            CloudText.orderWarning(order)?.let { warnings += it }
        }
        if (allowServer && host.isEmpty() && Field.HOST !in errors) warnings += NO_HOST
        val tls = HostRules.tls(host)
        if (allowServer && host.isNotEmpty() && !tls) warnings += PLAINTEXT
        if (allowServer && host.isNotEmpty() && token.isEmpty()) warnings += NO_TOKEN
        val settings = if (errors.isEmpty()) DevSettings(
            allowServer = allowServer, allowClient = allowClient, host = host, port = port!!.toInt(),
            tlsPinSha256 = if (tls) pin else "", token = token, connectTimeoutMs = ct!!, commitTimeoutBaseMs = cb!!,
            keepLocalWarm = i.keepLocalWarm,
            allowCloud = allowCloud, routeOrder = i.routeOrder,
            cloud = i.cloud, allowCloudCleanup = i.allowCloudCleanup, cleanupOrder = i.cleanupOrder, cleanupOff = i.cleanupOff,
            commandRoute = i.commandRoute, functions = i.functions, openRouterConsent = i.openRouterConsent,
        ) else null
        return Result(settings, errors, warnings)
    }
}

/** The last commit, for the Developer page's "Active engine" row and the bubble badge. In-memory only. */
data class LastDictation(val result: dev.murmur.core.CommitResult, val atMs: Long) {
    companion object {
        fun of(r: dev.murmur.core.CommitResult, atMs: Long) = LastDictation(r, atMs)
    }
}
