package dev.murmur.automation

import android.content.Context
import dev.murmur.data.AndroidKeystoreKeys
import dev.murmur.data.DevStore
import dev.murmur.data.KeyValue
import dev.murmur.data.PluginRow
import dev.murmur.data.PrefsKeyValue
import dev.murmur.data.SecretBox
import dev.murmur.data.SecretVault
import dev.murmur.data.VaultKeys
import java.security.MessageDigest
import java.security.SecureRandom

/**
 * The automation intent (docs/proposals/android-plugins.md "Automation intent", D157): "Allow automation
 * apps" and the automation key. The key is sealed in its own [SecretVault]; only the ciphertext sits in the
 * `dev` prefs as `automation.key_sealed` (backup is off app-wide, and [dev.murmur.data.Backup.isSecret]
 * drops `key_sealed` from a backup file).
 */
class AutomationStore(private val kv: KeyValue, private val vault: SecretBox) {
    constructor(ctx: Context) : this(
        PrefsKeyValue(ctx.getSharedPreferences(DevStore.FILE, Context.MODE_PRIVATE)), SecretVault(ALIAS, Automation.keys),
    )

    /** The switch; on only with a key that still opens (a restore can't turn it on keyless). */
    var enabled: Boolean
        get() = kv.getBoolean(ENABLED, false) && key() != null
        set(on) {
            if (on && key() == null) regenerate()
            kv.edit { putBoolean(ENABLED, on) }
        }

    fun key(): String? = kv.getString(SEALED)?.let(vault::open)?.takeIf { it.isNotEmpty() }

    /** A new key: flows holding the old one stop working. */
    fun regenerate(): String = Automation.newKey().also { k -> kv.edit { putString(SEALED, vault.seal(k)) } }

    companion object {
        const val ALIAS = "murmur_automation_key"
        const val ENABLED = "automation.enabled"
        const val SEALED = "automation.key_sealed"
    }
}

/** One automation call's extras, as sent; [toString] never prints them (D21). */
class AutomationCall(val key: String?, val plugin: String, val text: String?, val app: String) {
    override fun toString() = "AutomationCall"
}

/** What the receiver does with a call ([Automation.decide]). */
sealed interface Verdict {
    /** Switch off: dropped without a word. */
    data object Off : Verdict
    /** Wrong or missing key: nothing runs (at most an hourly notice). */
    data object WrongKey : Verdict
    /** Too soon after the last call that ran. */
    data object Debounced : Verdict
    /** The plugin can't be found or the name is ambiguous: [message] for a toast. */
    data class Failed(val message: String) : Verdict
    /** Hand it to the running service now. */
    data class Run(val plugin: PluginRow, val text: String?, val app: String) : Verdict
    /** Mic not ready or phone locked: post "Tap to run". */
    data class TapToRun(val plugin: PluginRow, val text: String?, val app: String) : Verdict
}

object Automation {
    const val ACTION = "dev.murmur.action.RUN_PLUGIN"
    const val EXTRA_KEY = "key"
    const val EXTRA_PLUGIN = "plugin"
    const val EXTRA_TEXT = "text"
    const val EXTRA_APP = "app"
    const val KEY_LENGTH = 32
    const val MAX_APP = 100
    /** Calls that run closer together than this are dropped (a looping flow can't hammer the mic or a webhook). */
    const val DEBOUNCE_MS = 1_000L
    const val WRONG_KEY_NOTICE_MS = 60 * 60 * 1000L

    /** Tests swap it for a JVM fake (no Android Keystore under Robolectric). */
    @Volatile var keys: VaultKeys = AndroidKeystoreKeys

    private const val ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
    private val random = SecureRandom()

    fun newKey(): String = String(CharArray(KEY_LENGTH) { ALPHABET[random.nextInt(ALPHABET.length)] })

    /** Constant time in the key's length: a wrong guess reveals nothing about how much of it matched. */
    fun keyMatches(stored: String?, given: String?): Boolean =
        stored != null && given != null && MessageDigest.isEqual(stored.toByteArray(), given.toByteArray())

    fun call(extra: (String) -> String?): AutomationCall = AutomationCall(
        key = extra(EXTRA_KEY),
        plugin = extra(EXTRA_PLUGIN)?.trim().orEmpty(),
        text = extra(EXTRA_TEXT)?.takeIf { it.isNotBlank() },
        app = extra(EXTRA_APP)?.trim()?.take(MAX_APP).orEmpty(),
    )

    /** [plugin] by id, else by name (exact after trim, ignoring case), among the runnable ones. */
    fun resolve(rows: List<PluginRow>, plugin: String): Result<PluginRow> {
        val offered = rows.filter { it.offered }
        offered.firstOrNull { it.id == plugin }?.let { return Result.success(it) }
        val named = offered.filter { it.name.trim().equals(plugin, ignoreCase = true) }
        return when {
            named.size == 1 -> Result.success(named.single())
            named.size > 1 -> Result.failure(IllegalArgumentException("Two plugins are called ${named.first().name}"))
            plugin.isEmpty() -> Result.failure(IllegalArgumentException("Automation: no plugin named"))
            else -> Result.failure(IllegalArgumentException("No plugin called $plugin is on"))
        }
    }

    /**
     * The receiver's whole decision; [storedKey] is read (a Keystore decrypt) only with the switch on. [lastRunAt]: when the last accepted call ran (0 = never). A call with
     * text needs the service running; a speaking one also needs it promoted with the mic type and the phone
     * unlocked, else it waits for the user's tap (a notification tap may start the mic).
     */
    fun decide(
        enabled: Boolean, storedKey: () -> String?, call: AutomationCall, rows: () -> List<PluginRow>, now: Long, lastRunAt: Long,
        serviceRunning: Boolean, micReady: Boolean, locked: Boolean,
    ): Verdict {
        if (!enabled) return Verdict.Off
        if (!keyMatches(storedKey(), call.key)) return Verdict.WrongKey
        if (lastRunAt > 0 && now - lastRunAt < DEBOUNCE_MS) return Verdict.Debounced
        val p = resolve(rows(), call.plugin).getOrElse { return Verdict.Failed(it.message.orEmpty()) }
        val ready = if (call.text != null) serviceRunning else serviceRunning && micReady && !locked
        return if (ready) Verdict.Run(p, call.text, call.app) else Verdict.TapToRun(p, call.text, call.app)
    }

    /** The service's own check at run time (D157): an automation run without text never opens the mic while locked. */
    fun mayRun(automation: Boolean, text: String?, locked: Boolean): Boolean = !(automation && text == null && locked)

    /** Settings' Tasker block; [key] masked on screen, whole in the copy. */
    fun taskerBlock(key: String, pluginName: String = "Notes"): String = """
        Action: $ACTION
        Package: dev.murmur
        Class: ${PluginIntentReceiver::class.java.name}
        Target: Broadcast Receiver
        Extra: key:$key
        Extra: plugin:$pluginName
        Extra (optional, no speaking): text:%SMSRB
    """.trimIndent()
}
