package dev.murmur.data

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** The few SharedPreferences operations [DevStore] needs (an in-memory twin backs the JVM tests). */
interface KeyValue {
    fun getString(k: String): String?
    fun getBoolean(k: String, d: Boolean): Boolean
    fun getLong(k: String, d: Long): Long
    fun getInt(k: String, d: Int): Int
    fun contains(k: String): Boolean
    fun edit(block: Editor.() -> Unit)

    interface Editor {
        fun putString(k: String, v: String?)
        fun putBoolean(k: String, v: Boolean)
        fun putLong(k: String, v: Long)
        fun putInt(k: String, v: Int)
        fun remove(k: String)
        fun clear()
    }
}

class PrefsKeyValue(private val sp: SharedPreferences) : KeyValue {
    override fun getString(k: String) = sp.getString(k, null)
    override fun getBoolean(k: String, d: Boolean) = sp.getBoolean(k, d)
    override fun getLong(k: String, d: Long) = sp.getLong(k, d)
    override fun getInt(k: String, d: Int) = sp.getInt(k, d)
    override fun contains(k: String) = sp.contains(k)
    override fun edit(block: KeyValue.Editor.() -> Unit) {
        val e = sp.edit()
        object : KeyValue.Editor {
            override fun putString(k: String, v: String?) { e.putString(k, v) }
            override fun putBoolean(k: String, v: Boolean) { e.putBoolean(k, v) }
            override fun putLong(k: String, v: Long) { e.putLong(k, v) }
            override fun putInt(k: String, v: Int) { e.putInt(k, v) }
            override fun remove(k: String) { e.remove(k) }
            override fun clear() { e.clear() }
        }.block()
        e.commit() // the router must see the new config on the very next session
    }
}

/** Encrypts secrets at rest (the server token and the OpenRouter API key). */
interface SecretBox {
    fun seal(plain: String): String
    /** Null when the ciphertext can't be opened (key lost after a restore, tampering). */
    fun open(sealed: String): String?
    /** Forget the wrapping key (provider deleted); default: nothing to forget. */
    fun destroy() = Unit
}

/** Where a [SecretVault]'s AES key lives: the Android Keystore on a device, a JVM fake in tests. */
interface VaultKeys {
    /** The AES-256 key for [alias], created on first use. */
    fun key(alias: String): SecretKey
    fun delete(alias: String)
}

/** Non-exportable Android Keystore AES-GCM keys (§2.5 / D18 §8.1). */
object AndroidKeystoreKeys : VaultKeys {
    private fun store() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    override fun key(alias: String): SecretKey {
        (store().getKey(alias, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(
                KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build(),
            )
        }.generateKey()
    }

    override fun delete(alias: String) {
        runCatching { store().deleteEntry(alias) }
    }
}

/**
 * AES-GCM under the Keystore key [alias]; only ciphertext ("iv:ct", base64) is stored.
 * `murmur_dev_token` seals the server token (D17 §2.5); `murmur_cloud_<id>` a cloud API key (D18
 * §8.1). D28: the only id is `openrouter`; the one-time migration moves a legacy OpenRouter
 * entry's key there and destroys every other provider's vault.
 */
class SecretVault(val alias: String, private val keys: VaultKeys = AndroidKeystoreKeys) : SecretBox {
    override fun seal(plain: String): String {
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, keys.key(alias)) }
        val ct = c.doFinal(plain.toByteArray(Charsets.UTF_8))
        val b = Base64.getEncoder()
        return b.encodeToString(c.iv) + ":" + b.encodeToString(ct)
    }

    override fun open(sealed: String): String? = runCatching {
        val (iv, ct) = sealed.split(':', limit = 2).map { Base64.getDecoder().decode(it) }
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.DECRYPT_MODE, keys.key(alias), GCMParameterSpec(128, iv)) }
        String(c.doFinal(ct), Charsets.UTF_8)
    }.getOrNull()

    override fun destroy() = keys.delete(alias)

    override fun toString() = "SecretVault($alias)"

    companion object {
        fun cloudAlias(providerId: String) = "murmur_cloud_$providerId"
    }
}

/**
 * D228: a stored key and the address it was saved for, `<sealed>\n<address>` in one value, so that no
 * backup, crash or half-read settings can put one key with another's address. Without the second line
 * it is from before D228 ([DevStore.bindOldKeys]); an empty one is for no server.
 */
private object Addressed {
    fun join(sealed: String, address: String) = "$sealed\n$address"
    fun sealed(stored: String) = stored.substringBefore('\n')
    fun address(stored: String): String? = if ('\n' in stored) stored.substringAfter('\n') else null
}

/** §2.5: the server token's vault (same format as before the generalisation). */
val TokenVault: SecretBox = SecretVault("murmur_dev_token")

/**
 * D18: cloud API keys at rest. One [SecretVault] (`murmur_cloud_<id>`) per id; the
 * `dev` prefs hold the ciphertext and, in clear, the address the key is for ([Addressed],
 * `cloud.key_sealed.<id>`, in no backup). Keys never
 * enter [DevSettings], router JSON, logs or exports; they reach native code only through
 * `NativeMurmurCore.setCloudKey`. D28: one key, id [OpenRouter.ID].
 */
class CloudKeyStore(private val kv: KeyValue, private val vaultFor: (String) -> SecretBox) {
    constructor(context: Context) : this(
        PrefsKeyValue(context.getSharedPreferences(DevStore.FILE, Context.MODE_PRIVATE)),
        { id -> SecretVault(SecretVault.cloudAlias(id)) },
    )

    private fun k(id: String) = "$PREFIX$id"

    /** A key and the address it was saved for; no `toString`, it holds the key. */
    class Saved(val key: String, val address: String)

    fun saved(id: String): Saved? = kv.getString(k(id))?.let { v ->
        vaultFor(id).open(Addressed.sealed(v))?.takeIf { it.isNotEmpty() }?.let { Saved(it, Addressed.address(v).orEmpty()) }
    }

    fun get(id: String): String? = saved(id)?.key

    fun has(id: String) = kv.contains(k(id))

    /** D228: an AI server key is saved, but not for the server at [url]: that one never gets it. */
    fun aiKeyElsewhere(url: String): Boolean =
        kv.getString(AI_KEY)?.let { !LiteLLM.keyMayGo(Addressed.address(it).orEmpty(), url) } ?: false

    /** Blank clears. [address]: the server an AI server key is for (D228); OpenRouter's has one fixed host. */
    fun set(id: String, key: String?, address: String = "") {
        val v = key?.trim().orEmpty()
        if (v.isEmpty()) remove(id) else sealed(id, v, address)()
    }

    /** [set] in two steps: seals now, which can throw; the result stores it. */
    fun sealed(id: String, key: String, address: String): () -> Unit {
        val sealed = vaultFor(id).seal(key)
        return { kv.edit { putString(k(id), Addressed.join(sealed, address)) } }
    }

    /** Provider deleted: drop the ciphertext and its Keystore key. */
    fun remove(id: String) {
        kv.edit { remove(k(id)) }
        runCatching { vaultFor(id).destroy() }
    }

    /** UI: `••••abcd` or "no key". */
    fun masked(id: String) = CloudText.mask(get(id))

    /**
     * D28 migration: re-seal [from]'s key under [to] (its own vault) and destroy [from]. A key
     * that can no longer be opened is dropped. Idempotent: nothing stored under [from] = no-op.
     */
    fun move(from: String, to: String) {
        if (from == to) return
        if (has(from)) {
            val k = get(from)
            if (k != null && !has(to)) set(to, k)
        }
        remove(from)
    }

    companion object {
        const val PREFIX = "cloud.key_sealed."
        const val AI_KEY = PREFIX + LiteLLM.ID
    }
}

/**
 * Developer settings at rest: SharedPreferences file `dev` (backup is disabled app-wide).
 * Keys mirror `RouterConfig` minus the token, which is stored sealed by [SecretBox].
 * A value that is missing (fresh install) falls back to [DevSettings.defaults].
 */
class DevStore(private val kv: KeyValue, private val box: SecretBox) {
    constructor(context: Context) : this(PrefsKeyValue(context.getSharedPreferences(FILE, Context.MODE_PRIVATE)), TokenVault)

    fun load(): DevSettings {
        val d = DevSettings.defaults()
        // D36: a pre-D36 order (no `server`) is migrated on read ([DevSettings.cleanupFrom]); the next save stores the full list.
        val cleanup = DevSettings.cleanupFrom(
            DevSettings.parseCleanupOrder(kv.getString(CLEANUP_ORDER)), DevSettings.parseCleanupOrder(kv.getString(CLEANUP_OFF)),
            kv.getBoolean(ALLOW_CLOUD_CLEANUP, false),
        )
        migrateTlsToScheme()
        val host = kv.getString(HOST) ?: d.host
        val port = kv.getLong(PORT, d.port.toLong()).toInt()
        return DevSettings(
            allowServer = kv.getBoolean("allow_server", d.allowServer),
            allowClient = kv.getBoolean("allow_client", d.allowClient),
            routeOrder = kv.getString("route_order")?.let(DevSettings::parseOrder) ?: d.routeOrder,
            host = host,
            port = port,
            tlsPinSha256 = kv.getString("server.tls_pin_sha256") ?: "",
            token = kv.getString(TOKEN)?.takeIf { tokenIsFor(it, host, port) }?.let { box.open(Addressed.sealed(it)) } ?: "",
            connectTimeoutMs = loadConnectTimeout(),
            commitTimeoutBaseMs = kv.getLong("server.commit_timeout_base_ms", d.commitTimeoutBaseMs),
            keepLocalWarm = kv.getBoolean("keep_local_warm", d.keepLocalWarm),
            allowCloud = kv.getBoolean("allow_cloud", false),
            cloud = consentOfKey(kv.getString("cloud")?.let { runCatching { CloudSettings.fromJson(org.json.JSONObject(it)) }.getOrNull() } ?: CloudSettings()),
            allowCloudCleanup = cleanup.cloudOn,
            cleanupOrder = cleanup.order,
            cleanupOff = cleanup.off,
            commandRoute = DevSettings.CommandRoute.fromWire(kv.getString(COMMAND_ROUTE)),
            functions = functions(),
            openRouterConsent = Functions.parseFns(kv.getString(FUNCTIONS_OR_CONSENT)),
        )
    }

    /** [DevSettings.serverConfigured], cheap: no token to open. */
    fun hasServer() = !kv.getString(HOST).isNullOrBlank()

    /** The stored token when it is [host]:[port]'s and [load] hides it, another server being saved (D228); else "". */
    fun hiddenToken(host: String, port: Int): String {
        val stored = kv.getString(TOKEN)?.takeIf { tokenIsFor(it, host, port) } ?: return ""
        val saved = load()
        return if (tokenIsFor(stored, saved.host, saved.port)) "" else box.open(Addressed.sealed(stored)).orEmpty()
    }

    /** D228: the stored token may go to [host]:[port] ([HostRules.sameServer]); one from before D228 may. */
    private fun tokenIsFor(stored: String, host: String, port: Int): Boolean {
        val (p, h) = (Addressed.address(stored) ?: return true).split(' ', limit = 2)
        return HostRules.sameServer(host, port, savedHost = h, savedPort = p.toInt())
    }

    /**
     * D228: with an AI server key saved, that key's own address is the consent (D121), whatever the
     * settings say (a restored backup names another server and brings that one's consent). So nothing
     * runs on a server the key isn't for ([CloudPage.keyElsewhere]).
     */
    private fun consentOfKey(cloud: CloudSettings): CloudSettings {
        val c = cloud.customCleanup
        val at = kv.getString(CloudKeyStore.AI_KEY)?.let(Addressed::address) ?: return cloud
        // The usual case, without loading the native library at each start.
        if (at == c.baseUrl && c.consentAtMs > 0 && c.consentHost.isNotEmpty() && c.consentHost in at) return cloud
        return cloud.copy(
            customCleanup = if (LiteLLM.keyMayGo(at, c.baseUrl)) c.withConsent(maxOf(c.consentAtMs, 1)) else c.copy(consentHost = "", consentAtMs = 0),
        )
    }

    /**
     * D228, once for each key from before it: it is for the server that is set up now, an AI server only
     * with its consent. Runs before anything can restore a backup, so no backup decides whose key it is.
     */
    fun bindOldKeys() {
        fun bind(k: String, address: (DevSettings) -> String?) {
            val old = kv.getString(k)?.takeIf { Addressed.address(it) == null } ?: return
            val now = address(load()) ?: return
            kv.edit { putString(k, Addressed.join(old, now)) }
        }
        bind(TOKEN, ::tokenAddress)
        bind(CloudKeyStore.AI_KEY) { s ->
            s.cloud.customCleanup.run {
                // Null: without the native library no address can be read, this one's consent neither. The next start tries again.
                if (consentOk) baseUrl else "".takeIf { LiteLLM.validModelId("m") }
            }
        }
    }

    private fun tokenAddress(s: DevSettings) = "${s.port} ${s.host}"

    /** D178: each function's chosen engine (cheap: no token to open; Read aloud reads it on the main thread). */
    fun functions(): Map<Functions.Fn, Functions.Engine> = Functions.parse(kv.getString(FUNCTIONS))

    /** D178, once: each function without a choice gets the engine [migrated] says it runs on today. */
    fun migrateFunctions(migrated: (DevSettings) -> Map<Functions.Fn, Functions.Engine>) {
        if (kv.getBoolean(FUNCTIONS_MIGRATED, false)) return
        val m = migrated(load())
        // Migrated onto OpenRouter only with its key and consent ([Functions.today]): that consent is theirs.
        kv.edit { putFunctions(m); putOrConsent(m.filterValues { it == Functions.Engine.OPENROUTER }.keys); putBoolean(FUNCTIONS_MIGRATED, true) }
    }

    /** D178: after a restore no function keeps an OpenRouter consent: one on OpenRouter asks again (until then it is Off for the router). */
    fun clearOpenRouterConsents() {
        val d = load()
        kv.edit {
            putString("cloud", d.cloud.copy(stt = d.cloud.stt.withoutConsent(), cleanup = d.cloud.cleanup.withoutConsent()).let { if (it.isDefault) null else it.toJson().toString() })
            putOrConsent(emptySet())
        }
    }

    private fun KeyValue.Editor.putOrConsent(fns: Set<Functions.Fn>) =
        if (fns.isEmpty()) remove(FUNCTIONS_OR_CONSENT) else putString(FUNCTIONS_OR_CONSENT, fns.joinToString(",") { it.wire })

    /** Missing = none chosen. After the migration the choices are the only truth: only a pick changes them (D178). */
    private fun KeyValue.Editor.putFunctions(m: Map<Functions.Fn, Functions.Engine>) =
        if (m.isEmpty()) remove(FUNCTIONS) else putString(FUNCTIONS, Functions.toJson(m).toString())

    /**
     * D36, once: stores the full cleanup order so later loads never re-run the pre-D36 rule.
     * An upgrade whose AI cleanup was off ([phoneAiWasOn] false and no cloud cleanup) gets the
     * new server entry switched off, so upgrading never turns cleanup on (user decision); a fresh
     * install (nothing stored yet) keeps the default, server on.
     */
    fun migrateCleanupD36(phoneAiWasOn: Boolean) {
        val order = DevSettings.parseCleanupOrder(kv.getString(CLEANUP_ORDER))
        if (DevSettings.CleanupRoute.SERVER in order) return
        val upgrade = listOf(CONNECT_TIMEOUT_MIGRATED, CLEANUP_ORDER, ALLOW_CLOUD_CLEANUP, "allow_server").any(kv::contains)
        val c = DevSettings.cleanupFrom(order, emptyList(), kv.getBoolean(ALLOW_CLOUD_CLEANUP, false))
        val off = if (upgrade && !phoneAiWasOn && !c.cloudOn) c.off + DevSettings.CleanupRoute.SERVER else c.off
        kv.edit { putCleanup(c.cloudOn, c.order, off) }
    }

    /** The stored `cloud` JSON when it is still D18 schema 1 (one-time [CloudMigration] input), else null. */
    fun legacyCloudJson(): org.json.JSONObject? = kv.getString("cloud")?.let { raw ->
        runCatching { org.json.JSONObject(raw) }.getOrNull()?.takeIf(CloudSettings::isLegacy)
    }

    /** D24: an untouched stored 800 ms (the pre-D24 default) becomes 2500 ms, once. */
    private fun loadConnectTimeout(): Long {
        val stored = if (kv.contains(CONNECT_TIMEOUT)) kv.getLong(CONNECT_TIMEOUT, DevSettings.DEFAULT_CONNECT_TIMEOUT_MS) else null
        val migrated = kv.getBoolean(CONNECT_TIMEOUT_MIGRATED, false)
        val v = DevSettings.migrateConnectTimeout(stored, migrated)
        if (!migrated) kv.edit {
            putBoolean(CONNECT_TIMEOUT_MIGRATED, true)
            if (stored != null && v != stored) putLong(CONNECT_TIMEOUT, v)
        }
        return v
    }

    /**
     * Once: the removed "Use TLS" switch moves into the Host field's scheme (`server.tls` true +
     * a host without one → `wss://<host>`; false stays bare = plain), and the keys of the other
     * removed settings (health cache, engine badge, Parakeet decoding) are dropped.
     */
    private fun migrateTlsToScheme() {
        if (kv.getBoolean(TLS_SCHEME_MIGRATED, false)) return
        val host = kv.getString(HOST)
        kv.edit {
            if (host != null) putString(HOST, HostRules.withTls(host, kv.getBoolean(OLD_TLS, false)))
            for (k in listOf(OLD_TLS, "server.health_ttl_s", "show_engine_badge", "parakeet_decoding")) remove(k)
            putBoolean(TLS_SCHEME_MIGRATED, true)
        }
    }

    fun save(s: DevSettings) {
        // A token [load] doesn't show is another server's (D228): it stays for when that one is back.
        val hidden = s.token.isEmpty() && kv.contains(TOKEN) && load().token.isEmpty()
        kv.edit { put(s, keepToken = hidden) }
    }

    private fun KeyValue.Editor.put(s: DevSettings, keepToken: Boolean) {
        putBoolean(CONNECT_TIMEOUT_MIGRATED, true)
        putBoolean("allow_server", s.allowServer)
        putBoolean("allow_client", s.allowClient)
        putString("route_order", s.routeOrder.joinToString(",") { it.wire })
        putString(HOST, s.host)
        putLong(PORT, s.port.toLong())
        putString("server.tls_pin_sha256", s.tlsPinSha256)
        if (!keepToken) putString(TOKEN, if (s.token.isEmpty()) null else Addressed.join(box.seal(s.token), tokenAddress(s)))
        putLong("server.connect_timeout_ms", s.connectTimeoutMs)
        putLong("server.commit_timeout_base_ms", s.commitTimeoutBaseMs)
        putBoolean("keep_local_warm", s.keepLocalWarm)
        putBoolean("allow_cloud", s.allowCloud)
        putString("cloud", if (s.cloud.isDefault) null else s.cloud.toJson().toString())
        putCleanup(s.allowCloudCleanup, s.cleanupOrder, s.cleanupOff)
        putCommandRoute(s.commandRoute)
        putFunctions(s.functions)
        putOrConsent(s.openRouterConsent)
    }

    /** Missing = the default, so old files and backups read unchanged. */
    private fun KeyValue.Editor.putCommandRoute(r: DevSettings.CommandRoute) =
        if (r == DevSettings.CommandRoute.CLEANUP) remove(COMMAND_ROUTE) else putString(COMMAND_ROUTE, r.wire)

    /** D36: the full order, the switched-off entries (cloud included, for a reader of this file) and the cloud's switch. */
    private fun KeyValue.Editor.putCleanup(allowCloudCleanup: Boolean, order: List<DevSettings.CleanupRoute>, off: Set<DevSettings.CleanupRoute>) {
        val full = DevSettings.fullCleanupOrder(order)
        putBoolean(ALLOW_CLOUD_CLEANUP, allowCloudCleanup)
        putString(CLEANUP_ORDER, full.joinToString(",") { it.wire })
        putString(CLEANUP_OFF, full.filter { it in off || (it == DevSettings.CleanupRoute.CLOUD && !allowCloudCleanup) }.joinToString(",") { it.wire })
    }

    /** Only the cloud part (Engines, consent dialogs, migration), leaving unsaved form fields alone. */
    fun saveCloud(
        allowCloud: Boolean? = null, cloud: CloudSettings, routeOrder: List<DevSettings.Route>? = null,
        allowCloudCleanup: Boolean? = null, cleanupOrder: List<DevSettings.CleanupRoute>? = null,
        cleanupOff: Set<DevSettings.CleanupRoute>? = null,
    ) {
        // Read before the edit: load() may write its own one-time migration flag.
        val cur = if (allowCloudCleanup != null || cleanupOrder != null || cleanupOff != null) load() else null
        kv.edit {
            allowCloud?.let { putBoolean("allow_cloud", it) }
            // Always written once touched: a schema-2 value marks the D28 migration as done.
            putString("cloud", cloud.toJson().toString())
            routeOrder?.let { o -> putString("route_order", o.joinToString(",") { it.wire }) }
            if (cur != null) putCleanup(allowCloudCleanup ?: cur.allowCloudCleanup, cleanupOrder ?: cur.cleanupOrder, cleanupOff ?: cur.cleanupOff)
        }
    }

    /** D28: the one-time migration notice, shown as a banner until dismissed. Use [addCloudNotice] to add one. */
    var cloudNotice: String?
        get() = kv.getString(CLOUD_NOTICE)
        set(v) = kv.edit { putString(CLOUD_NOTICE, v) }

    /**
     * Adds [n] to the banner without losing one not yet dismissed (D28 migration, D78 one-provider fix,
     * the router's own): notices are kept in order, one per paragraph, each once.
     */
    fun addCloudNotice(n: String) {
        val cur = cloudNotice
        if (cur.isNullOrEmpty()) cloudNotice = n
        else if (n !in cur.split(NOTICE_SEP)) cloudNotice = cur + NOTICE_SEP + n
    }

    /**
     * "Reset to defaults": everything except this month's cloud usage
     * (sealed cloud keys go too; their Keystore keys are destroyed by [CloudKeyStore.remove]).
     */
    fun reset() {
        val usage = cloudUsageJson
        kv.edit { clear(); putString(USAGE, usage) }
    }

    /** D18: this month's `CloudUsage` JSON (router counters, persisted after each cloud commit). */
    var cloudUsageJson: String?
        get() = kv.getString(USAGE)
        set(v) = kv.edit { putString(USAGE, v) }

    /** D21: "Debug log (includes transcripts)", default off; every flavour (it never leaves the device). */
    var debugLog: Boolean
        get() = kv.getBoolean(DEBUG_LOG, false)
        set(v) = kv.edit { putBoolean(DEBUG_LOG, v) }

    /** D233: when the Murmur server last answered whether it has an app update. */
    var updateCheckedAt: Long
        get() = kv.getLong("update_checked_at", 0)
        set(v) = kv.edit { putLong("update_checked_at", v) }

    /** The server (`host:port`) [updateCheckedAt] is about. */
    var updateServer: String
        get() = kv.getString("update_server").orEmpty()
        set(v) = kv.edit { putString("update_server", v) }

    /** D121: the Home card "Set up AI cleanup" was dismissed. */
    var setupCleanupDismissed: Boolean
        get() = kv.getBoolean("setup_cleanup_dismissed", false)
        set(v) = kv.edit { putBoolean("setup_cleanup_dismissed", v) }

    /**
     * "Keep last dictation audio (debug)", default off: the last few dictations' 16 kHz PCM as WAV
     * in app-private `files/debug/audio/` (never for protected targets), deleted after 72 h.
     */
    var keepDebugAudio: Boolean
        get() = kv.getBoolean(KEEP_DEBUG_AUDIO, false)
        set(v) = kv.edit { putBoolean(KEEP_DEBUG_AUDIO, v) }

    /** The ASR model the server reported in its last successful health probe (debug log `model`). */
    var serverAsrModel: String?
        get() = kv.getString(SERVER_ASR_MODEL)
        set(v) = kv.edit { putString(SERVER_ASR_MODEL, v) }

    /** Plugin id → times started on this phone (the tile's and shortcuts' most used); never synced. */
    fun pluginUsage(): Map<String, Int> = usageOf(kv.getString(PLUGIN_USAGE))

    fun countPluginRun(id: String) {
        val m = pluginUsage().toMutableMap()
        m[id] = (m[id] ?: 0) + 1
        kv.edit { putString(PLUGIN_USAGE, org.json.JSONObject(m as Map<*, *>).toString()) }
    }

    /**
     * The plugin the Quick Settings tile runs (id), or null: the most used one. Device state, not
     * plugin data: never in the plugins file; the app backup has it with the rest of these prefs.
     */
    var tilePlugin: String?
        get() = kv.getString(TILE_PLUGIN)
        set(v) = kv.edit { putString(TILE_PLUGIN, v) }

    /** True once: the first hold after hold-to-talk became the mode wheel (D154) shows [dev.murmur.bubble.ModeWheel.NOTICE]. */
    fun takeWheelNotice(): Boolean {
        if (kv.getBoolean(WHEEL_NOTICE, false)) return false
        kv.edit { putBoolean(WHEEL_NOTICE, true) }
        return true
    }

    /** True once: the first dictation whose AI cleanup timed out shows [dev.murmur.bubble.PreviewContent.CLEANUP_TIMED_OUT]. */
    fun takeCleanupTimeoutHint(): Boolean = once(CLEANUP_TIMEOUT_HINT)

    /** True once: AI cleanup › Give up after becomes the one limit (the cloud's own limits follow it). */
    fun takeGiveUpAfterMigration(): Boolean = once(GIVE_UP_AFTER_MIGRATED)

    private fun once(key: String): Boolean {
        if (kv.getBoolean(key, false)) return false
        kv.edit { putBoolean(key, true) }
        return true
    }

    companion object {
        const val FILE = "dev"

        /** [PLUGIN_USAGE]'s JSON → plugin id → starts (also read once by the Carousel migration, D168). */
        fun usageOf(json: String?): Map<String, Int> = runCatching {
            val o = org.json.JSONObject(json ?: return emptyMap())
            o.keys().asSequence().associateWith { o.optInt(it) }
        }.getOrDefault(emptyMap())
        private const val HOST = "server.host"
        private const val PORT = "server.port"
        private const val TOKEN = "server.token_sealed"
        /** The removed "Use TLS (wss)" switch; read once by [migrateTlsToScheme]. */
        private const val OLD_TLS = "server.tls"
        /** Set once [migrateTlsToScheme] ran. */
        private const val TLS_SCHEME_MIGRATED = "tls_in_host_scheme"
        private const val CONNECT_TIMEOUT = "server.connect_timeout_ms"
        /** D24: set once the 800 → 2500 ms connect-timeout migration ran (or on any save). */
        private const val CONNECT_TIMEOUT_MIGRATED = "connect_timeout_default_2500"
        const val USAGE = "cloud_usage"
        const val ALLOW_CLOUD_CLEANUP = "allow_cloud_cleanup"
        const val CLEANUP_ORDER = "cleanup_order"
        /** D36: `cleanup_order` entries switched off (csv). */
        const val CLEANUP_OFF = "cleanup_off"
        const val CLOUD_NOTICE = "cloud_notice"
        /** D126: [DevSettings.CommandRoute] wire value; missing = cleanup. */
        const val COMMAND_ROUTE = "command_route"
        /** D178: [Functions.toJson] of the chosen engines; missing = none. */
        const val FUNCTIONS = "functions"
        const val FUNCTIONS_MIGRATED = "functions_migrated"
        /** D178: [DevSettings.openRouterConsent], csv of function wires. */
        const val FUNCTIONS_OR_CONSENT = "functions_openrouter_consent"
        /** Between [addCloudNotice]'s notices: one paragraph each in the banner. */
        const val NOTICE_SEP = "\n\n"
        const val DEBUG_LOG = "debug_log"
        const val KEEP_DEBUG_AUDIO = "debug_keep_audio"
        const val SERVER_ASR_MODEL = "server.last_asr_model"
        const val PLUGIN_USAGE = "plugin_usage"
        const val WHEEL_NOTICE = "wheel_notice_shown"
        const val CLEANUP_TIMEOUT_HINT = "cleanup_timeout_hint_shown"
        const val GIVE_UP_AFTER_MIGRATED = "give_up_after_single_limit"
        const val TILE_PLUGIN = "plugin_tile"
    }
}
