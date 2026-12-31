package dev.murmur.data

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import dev.murmur.bubble.BubblePositioner
import dev.murmur.core.CleanupLevel
import dev.murmur.core.CoreJson
import dev.murmur.core.DictEntry
import dev.murmur.policy.AppCategorizer.Category
import java.io.File

/** SharedPreferences-backed [Settings] + model path + bubble position. */
class SettingsStore(context: Context) {
    private val sp = context.getSharedPreferences("murmur_settings", Context.MODE_PRIVATE)
    /** The `dev` prefs, read only for the Carousel migration's plugin usage (D168). */
    private val devPrefs = context.getSharedPreferences(DevStore.FILE, Context.MODE_PRIVATE)
    private val kv = PrefsKeyValue(sp)

    // Before anything else writes here: only a store that is still empty is a fresh install.
    init {
        sp.all.isEmpty().let { empty ->
            // D239: no key, engine, setting or dictation of the person's either.
            FirstRun.mark(kv, empty && devPrefs.all.isEmpty() && !context.getDatabasePath(HistoryStore.FILE).exists())
            WhatsNew.mark(kv, empty); keepOldDefaults(kv, empty)
        }
    }

    private companion object {
        /** The language default moved auto → phone language; set once that ran (or on any save). */
        const val LANGUAGE_MIGRATED = "language_default_device"
        /** D37: the default moved phone language → keyboard language; set once that ran (or on any save). */
        const val KEYBOARD_MIGRATED = "language_default_keyboard"
        /** D113: the default moved keyboard language -> Automatic; set once that ran (or on any save). */
        const val AUTO_MIGRATED = "language_default_auto"
        /** D134: `other` rows of Code-group apps dropped ([AppStyles.withoutOldCodeDefaults]); set once that ran (or on any save). */
        const val CODE_GROUP_MIGRATED = "app_buckets_code_group"
        const val CAROUSEL_ORDER = "carousel_order"
        const val CAROUSEL_HIDDEN = "carousel_hidden"
    }

    fun load(): Settings {
        // Again here: a Restore replaces these prefs, and an older backup has no flag.
        keepOldDefaults(kv, empty = sp.all.isEmpty())
        return loadSettings()
    }

    private fun loadSettings() = Settings(
        language = loadLanguage(),
        cleanup = CleanupLevel.entries.firstOrNull { it.wire == sp.getString("cleanup", null) } ?: CleanupLevel.NONE,
        retention = Retention.fromKey(sp.getString("retention", null)),
        retryAudioKeep = RetryLogic.keepOf(sp.getInt("retry_audio_keep", RetryLogic.DEFAULT_KEEP)),
        capMinutes = sp.getInt("cap_minutes", 5),
        mockEngine = sp.getBoolean("mock_engine", false),
        userDenylist = sp.getStringSet("user_denylist", emptySet())?.toSet() ?: emptySet(),
        llmEnabled = sp.getBoolean("llm_enabled", false),
        livePreview = sp.getBoolean("live_preview", Settings.DEFAULT_LIVE_PREVIEW),
        shakeToReveal = sp.getBoolean("shake_to_reveal", true),
        shrinkBubble = sp.getBoolean("shrink_bubble", true),
        shrinkToDot = loadShrinkToDot(),
        // Not stored = Everywhere: the default for upgraders too (owner decision).
        bubbleEverywhere = sp.getBoolean("bubble_everywhere", true),
        bubbleScale = loadBubbleScale(),
        carousel = loadCarousel(),
        translateTo = sp.getString("translate_to", null).orEmpty(),
        asrEngine = dev.murmur.core.AsrEngine.entries.firstOrNull { it.wire == sp.getString("asr_engine", null) } ?: dev.murmur.core.AsrEngine.WHISPER,
        endpointSilenceMs = EndpointDefault.load(kv),
        styles = loadStyles(),
        appBuckets = loadAppBuckets(),
        learnFromEdits = sp.getBoolean("learn_from_edits", true),
        keepBothLanguages = sp.getBoolean("keep_both_languages", false),
        theme = AppTheme.fromKey(sp.getString(ThemeDefault.key, null)),
        readAloudSpeed = sp.getFloat("read_aloud_speed", 1f),
        // Until saved per language (and in an older backup), the one "read_aloud_voice" moves under its language.
        readAloudVoices = sp.getString("read_aloud_voices", null)?.let(Settings::parseVoices)
            ?: Settings.migrateVoice(sp.getString("read_aloud_voice", null).orEmpty()),
        readAloudServerModel = sp.getString("read_aloud_server_model", null).orEmpty(),
        readAloudServerVoice = sp.getString("read_aloud_server_voice", null).orEmpty(),
        readAloudMurmurVoice = sp.getString("read_aloud_murmur_voice", null).orEmpty(),
        llmTimeoutMs = sp.getLong("llm_timeout_ms", Settings.ANDROID_LLM_TIMEOUT_MS).coerceIn(200L, 30_000L),
    )

    /** D27: nothing stored (every install before 0.3) = the [dev.murmur.core.Styles] defaults. */
    private fun loadStyles(): dev.murmur.core.Styles {
        val d = dev.murmur.core.Styles()
        fun st(k: String, def: dev.murmur.core.Style) = dev.murmur.core.Style.fromWire(sp.getString(k, null)) ?: def
        return dev.murmur.core.Styles(
            personal = st("style_personal", d.personal), work = st("style_work", d.work),
            email = st("style_email", d.email), other = st("style_other", d.other),
        )
    }

    /**
     * One-time moves of untouched old defaults ([Settings.migrateDefaultLanguage]): nothing
     * stored, a Phone language the D37 move never reached, or (once) Keyboard language, becomes
     * Automatic (D113).
     */
    private fun loadLanguage(): String {
        val stored = sp.getString("language", null)
        val migrated = sp.getBoolean(LANGUAGE_MIGRATED, false)
        val keyboard = sp.getBoolean(KEYBOARD_MIGRATED, false)
        val auto = sp.getBoolean(AUTO_MIGRATED, false)
        val v = Settings.migrateDefaultLanguage(stored, migrated, keyboard, auto)
        if (!migrated || !keyboard || !auto) {
            sp.edit().putBoolean(LANGUAGE_MIGRATED, true).putBoolean(KEYBOARD_MIGRATED, true).putBoolean(AUTO_MIGRATED, true)
                .putString("language", v).apply()
        }
        return v
    }

    private fun loadAppBuckets(): Map<String, Category> {
        val stored = WritingStyle.parseOverrides(sp.getString("app_buckets", null).orEmpty()).map
        if (sp.getBoolean(CODE_GROUP_MIGRATED, false)) return stored
        val v = AppStyles.withoutOldCodeDefaults(stored)
        sp.edit().putBoolean(CODE_GROUP_MIGRATED, true).putString("app_buckets", WritingStyle.formatOverrides(v)).apply()
        return v
    }

    fun save(s: Settings) {
        sp.edit()
            .putString("language", s.language)
            .putString("cleanup", s.cleanup.wire)
            .putString("retention", s.retention.key)
            .putInt("retry_audio_keep", RetryLogic.keepOf(s.retryAudioKeep))
            .putInt("cap_minutes", s.capMinutes)
            .putBoolean("mock_engine", s.mockEngine)
            .putStringSet("user_denylist", s.userDenylist)
            .putBoolean("llm_enabled", s.llmEnabled)
            .putBoolean("live_preview", s.livePreview)
            .putBoolean("shake_to_reveal", s.shakeToReveal)
            .putBoolean("shrink_bubble", s.shrinkBubble)
            .putBoolean("shrink_to_dot", s.shrinkToDot)
            .putBoolean("bubble_everywhere", s.bubbleEverywhere)
            .putFloat("bubble_scale", s.bubbleScale)
            .putString(CAROUSEL_ORDER, s.carousel.order.joinToString("\n"))
            .putStringSet(CAROUSEL_HIDDEN, s.carousel.hidden)
            .remove("command_button").remove("translate_button")
            .putString("translate_to", s.translateTo)
            .remove("spoken_cleanup") // D199: the rules always run; an old or restored value is dropped
            .putString("asr_engine", s.asrEngine.wire)
            .putInt(EndpointDefault.key, s.endpointSilenceMs)
            .putBoolean(EndpointDefault.D22_MIGRATED, true)
            .putBoolean(LANGUAGE_MIGRATED, true)
            .putBoolean(KEYBOARD_MIGRATED, true)
            .putBoolean(AUTO_MIGRATED, true)
            .also { e -> for (d in OLD_DEFAULTS) e.putBoolean(d.flag, true) }
            .putString(ThemeDefault.key, s.theme.key)
            .putString("style_personal", s.styles.personal.wire)
            .putString("style_work", s.styles.work.wire)
            .putString("style_email", s.styles.email.wire)
            .putString("style_other", s.styles.other.wire)
            .putString("app_buckets", WritingStyle.formatOverrides(s.appBuckets))
            .putBoolean(CODE_GROUP_MIGRATED, true)
            .putBoolean("learn_from_edits", s.learnFromEdits)
            .putBoolean("keep_both_languages", s.keepBothLanguages)
            .putLong("llm_timeout_ms", s.llmTimeoutMs)
            .putFloat("read_aloud_speed", s.readAloudSpeed)
            .putString("read_aloud_voices", Settings.formatVoices(s.readAloudVoices))
            .remove("read_aloud_voice")
            .putString("read_aloud_server_model", s.readAloudServerModel)
            .putString("read_aloud_server_voice", s.readAloudServerVoice)
            .putString("read_aloud_murmur_voice", s.readAloudMurmurVoice)
            .apply()
        _bubbleScale.value = s.bubbleScale
        _shrinkToDot.value = s.shrinkToDot
    }

    /**
     * D168: the first load with no Carousel stored (an upgrade, or an older backup restored) migrates it from
     * the settings it replaced and stores it at once, so the frozen order never follows later plugin starts.
     */
    private fun loadCarousel(): Carousel {
        val hidden = sp.getStringSet(CAROUSEL_HIDDEN, null)
            ?: return Carousel.migrate(
                sp.getString("command_button", null), if (sp.contains("translate_button")) sp.getBoolean("translate_button", true) else null,
                DevStore.usageOf(devPrefs.getString(DevStore.PLUGIN_USAGE, null)),
            ).also { c ->
                sp.edit().putString(CAROUSEL_ORDER, c.order.joinToString("\n")).putStringSet(CAROUSEL_HIDDEN, c.hidden)
                    .remove("command_button").remove("translate_button").apply()
            }
        return Carousel(
            order = sp.getString(CAROUSEL_ORDER, null).orEmpty().split('\n').filter { it.isNotEmpty() },
            hidden = hidden.toSet(),
        )
    }

    private fun loadBubbleScale() = Settings.bubbleScaleOf(sp.getFloat("bubble_scale", 1f))
    private val _bubbleScale = kotlinx.coroutines.flow.MutableStateFlow(loadBubbleScale())
    /** The saved "Bubble size", so the running bubble resizes the moment it changes. */
    val bubbleScale: kotlinx.coroutines.flow.StateFlow<Float> = _bubbleScale

    private fun loadShrinkToDot() = sp.getBoolean("shrink_to_dot", true)
    private val _shrinkToDot = kotlinx.coroutines.flow.MutableStateFlow(loadShrinkToDot())
    /** The saved "Shrink to a dot", so a minimised bubble redraws the moment it changes. */
    val shrinkToDot: kotlinx.coroutines.flow.StateFlow<Boolean> = _shrinkToDot

    var modelPath: String?
        get() = sp.getString("model_path", null)
        set(v) { sp.edit().putString("model_path", v).apply() }

    /** Imported Parakeet model directory (filesDir/parakeet/<name>/). */
    var parakeetPath: String?
        get() = sp.getString("parakeet_path", null)
        set(v) { sp.edit().putString("parakeet_path", v).apply() }

    /** The Hebrew model slot, an imported directory (filesDir/hebrew/<kind>/), see [HebrewModels]. */
    var hebrewModelPath: String?
        get() = sp.getString("hebrew_model_path", null)
        set(v) { sp.edit().putString("hebrew_model_path", v).apply() }

    /** Imported GGUF for LLM cleanup (filesDir/llm/…). */
    var llmModelPath: String?
        get() = sp.getString("llm_model_path", null)
        set(v) { sp.edit().putString("llm_model_path", v).apply() }

    /**
     * Plugins: the PC's `voice_actions` block as is (`""` = none), read and edited only through
     * [Plugins] (the shared Rust model). Backed up with the other settings, webhook URLs included.
     */
    var voiceActions: String
        get() = sp.getString("voice_actions", null).orEmpty()
        set(v) { sp.edit().putString("voice_actions", v).commit(); onPluginsChange?.invoke() }

    /** Called after [voiceActions] changes (the launcher shortcuts follow). */
    var onPluginsChange: (() -> Unit)? = null

    /** Webhook hosts the privacy sheet was accepted for (shown once per address). */
    fun pluginHostAccepted(host: String): Boolean = host in sp.getString("plugin_hosts_ok", null).orEmpty().split('\n')
    fun acceptPluginHost(host: String) {
        val all = sp.getString("plugin_hosts_ok", null).orEmpty().split('\n').filter { it.isNotEmpty() } + host
        sp.edit().putString("plugin_hosts_ok", all.distinct().joinToString("\n")).apply()
    }

    /** D211: the Contacts permission prompt was shown once for a contact field (allowed or not, never again). */
    var contactsAsked: Boolean
        get() = sp.getBoolean("contacts_asked", false)
        set(v) { sp.edit().putBoolean("contacts_asked", v).apply() }

    /** D239: the first-run setup's way so far, the current step last ([FirstRun]); empty = no setup. */
    var firstRun: List<FirstRun.Step>
        get() = FirstRun.load(kv)
        set(v) = FirstRun.save(kv, v)

    /** "What's new in Murmur 2.0" is still to show ([WhatsNew.mark]); set false once shown. */
    var whatsNewPending: Boolean
        get() = WhatsNew.pending(kv)
        set(v) { if (v) kv.edit { putBoolean(WhatsNew.PENDING, true) } else WhatsNew.seen(kv) }

    /** The user pressed "Stop" on the service; the watchdog and boot receiver leave it stopped. */
    var serviceStoppedByUser: Boolean
        get() = sp.getBoolean("service_stopped_by_user", false)
        set(v) { sp.edit().putBoolean("service_stopped_by_user", v).apply() }

    val bubblePosition = object : BubblePositioner.Store {
    override fun load(): BubblePositioner.Saved? {
        val side = sp.getString("bubble_side", null) ?: return null
        return BubblePositioner.Saved(
            runCatching { BubblePositioner.Side.valueOf(side) }.getOrDefault(BubblePositioner.Side.RIGHT),
            sp.getInt("bubble_y", BubblePositioner.DEFAULT_Y_INDEX),
        )
    }

    override fun save(s: BubblePositioner.Saved) {
        sp.edit().putString("bubble_side", s.side.name).putInt("bubble_y", s.yIndex).apply()
    }
    }
}

/** Dictionary + snippets persisted as the shared export JSON `[{word, replacement, isSnippet}]`. */
class DictionaryStore(context: Context) {
    private val file = File(context.filesDir, "dictionary.json")
    @Volatile private var cache: List<DictEntry>? = null

    @Synchronized
    fun all(): List<DictEntry> = cache ?: (if (file.exists()) runCatching { CoreJson.decodeDictionary(file.readText()) }.getOrDefault(emptyList()) else emptyList())
        .also { cache = it }

    /**
     * D68: runs after every save, outside the store lock (the engine reloads when the dictionary
     * got its first word or lost its last, and its load reads the dictionary).
     */
    @Volatile var onChange: (() -> Unit)? = null

    /** D213: every read-modify-write ([update]) holds the store lock, or a save could drop a [recordUse] count. */
    fun replaceAll(entries: List<DictEntry>) {
        write(entries)
        onChange?.invoke()
    }

    @Synchronized
    private fun write(entries: List<DictEntry>) {
        val tmp = File(file.parentFile, "dictionary.json.tmp")
        tmp.writeText(CoreJson.encodeDictionary(entries))
        tmp.renameTo(file)
        cache = entries
    }

    /** An edited entry keeps the use count of the word it replaces (D213). */
    fun upsert(e: DictEntry) = update { all ->
        val old = all.firstOrNull { it.word.equals(e.word, ignoreCase = true) }
        DictionaryMerge.merge(all, listOf(if (old != null && e.uses == 0) e.copy(uses = old.uses) else e))
    }

    /**
     * D213: +1 use for every entry [usedIn] names (indices into the list it gets; the core's
     * `Dictionary::used_in`). No [onChange]: counts don't change the engine.
     */
    @Synchronized
    fun recordUse(usedIn: (List<DictEntry>) -> List<Int>) {
        val all = all()
        val hit = usedIn(all).toSet()
        if (hit.isNotEmpty()) write(all.mapIndexed { i, e -> if (i in hit) e.copy(uses = e.uses + 1) else e })
    }
    fun remove(word: String) = update { all -> all.filterNot { it.word.equals(word, ignoreCase = true) } }
    fun importJson(json: String): Int { val inc = CoreJson.decodeDictionary(json); update { DictionaryMerge.merge(it, inc) }; return inc.size }

    /** Read, change and write under the store lock; [onChange] runs after, outside it (D68). */
    private fun update(f: (List<DictEntry>) -> List<DictEntry>) {
        synchronized(this) { write(f(all())) }
        onChange?.invoke()
    }
    fun exportJson(): String = CoreJson.encodeDictionary(all())
}

/** Learn-from-edits suggestions ([dev.murmur.learn.Suggestions]): words only, `learn_suggestions.json`. */
class SuggestionStore(context: Context) {
    private val file = File(context.filesDir, "learn_suggestions.json")
    @Volatile private var cache: dev.murmur.learn.Suggestions? = null

    @Synchronized
    fun load(): dev.murmur.learn.Suggestions = cache
        ?: dev.murmur.learn.Suggestions.decode(runCatching { file.takeIf { it.exists() }?.readText() }.getOrNull()).also { cache = it }

    /** Read-modify-write under the store lock; [f] returns the new value (same = no write). */
    @Synchronized
    fun update(f: (dev.murmur.learn.Suggestions) -> dev.murmur.learn.Suggestions): dev.murmur.learn.Suggestions {
        val old = load()
        val new = f(old)
        if (new != old) {
            val tmp = File(file.parentFile, "learn_suggestions.json.tmp")
            tmp.writeText(dev.murmur.learn.Suggestions.encode(new))
            tmp.renameTo(file)
            cache = new
        }
        return new
    }
}

data class HistoryRow(
    val id: Long,
    val createdAt: Long,
    val appId: String?,
    val status: String,
    val asrText: String,
    val finalText: String,
    val inserted: Boolean,
    val audioMs: Long,
    /** Why AI cleanup was not used ([LlmOutcome]); on an ERROR row why the dictation failed ([FailReason], D241). */
    val fallbackReason: String? = null,
    val asrMs: Long = 0,
    val llmMs: Long = 0,
    val totalMs: Long = 0,
    /**
     * v3: how the insert ended ([dev.murmur.debug.InsertOutcome] wire values: inserted,
     * target_changed, target_protected, paste_failed, empty, error); null = saved before v3.
     */
    val insertOutcome: String? = null,
    /** v3: [dev.murmur.core.RouteInfo.engine] (local / remote / cloud); null = unknown. */
    val route: String? = null,
    /**
     * v4, Command Mode rows only ([status] = [COMMAND]): the selected text the instruction
     * rewrote; null = speak-to-generate. [asrText] holds the instruction, [finalText] the result.
     */
    val commandOriginal: String? = null,
    /**
     * v5: the writing-style bucket ([FieldContext.appCategory][dev.murmur.core.FieldContext.appCategory])
     * of the dictation's app, so a retry picks the same style; null = saved before v5.
     */
    val appCategory: String? = null,
    /**
     * v6 (D90): the transform that replaced the dictation when it was typed (e.g. "Translate to
     * French") and its text; [finalText] keeps the dictation itself. Null = typed as dictated.
     */
    val transform: String? = null,
    val transformed: String? = null,
    /**
     * v7 (D131), the detail page's "how it was made"; null = saved before v7 (or not reported).
     * [sttModel]: the speech model the result named (cloud speech only). [llmModel]: the AI cleanup
     * model whose text was used. [cleanupLevel] / [style]: the wire names sent with the dictation.
     * [language]: the transcript's language.
     */
    val sttModel: String? = null,
    val llmModel: String? = null,
    val cleanupLevel: String? = null,
    val style: String? = null,
    val language: String? = null,
    /** v8 (D180): what a plugin run did, [PluginTrace] JSON; null = no plugin ran, or saved before v8. */
    val pluginTrace: String? = null,
) {
    val isCommand: Boolean get() = status == COMMAND
    /** [fallbackReason] where it is about AI cleanup. */
    val cleanupReason: String? get() = fallbackReason.takeIf { status != dev.murmur.core.CommitStatus.ERROR.name }
    /** Command Mode read the selection aloud ([commandOriginal]); there is no result text. */
    val isSpoken: Boolean get() = isCommand && insertOutcome == dev.murmur.debug.InsertOutcome.SPOKEN

    companion object {
        /** [status] of a Command Mode row (not a [dev.murmur.core.CommitStatus]). */
        const val COMMAND = "COMMAND"

        fun ofCommand(r: dev.murmur.command.CommandRecord, createdAt: Long) = HistoryRow(
            0, createdAt, r.appId, COMMAND, r.instruction, r.result.orEmpty(),
            inserted = r.outcome == dev.murmur.debug.InsertOutcome.INSERTED, audioMs = 0,
            insertOutcome = r.outcome, commandOriginal = r.original,
        )
    }
}

/**
 * Deleted transcripts must not stay readable in free pages or the WAL file.
 * `secure_delete` zeroes freed content on every connection; after a delete / purge / clear the
 * WAL is checkpointed and truncated, and a full clear also VACUUMs the file.
 */
object HistoryHygiene {
    const val ON_OPEN = "PRAGMA secure_delete=ON"
    const val AFTER_DELETE = "PRAGMA wal_checkpoint(TRUNCATE)"
    const val AFTER_CLEAR = "VACUUM"
}

/**
 * Local-only history (plain SQLite). D35: the recordings of the newest rows live beside it in
 * [audio] (for "Retry with current settings"); a recording and a row's versions go with the row.
 */
class HistoryStore(
    context: Context,
    val audio: RetryAudioStore = RetryAudioStore(File(context.filesDir, "retry_audio")),
) : SQLiteOpenHelper(context, FILE, null, 8) {
    companion object { const val FILE = "history.db" }

    override fun onConfigure(db: SQLiteDatabase) {
        super.onConfigure(db)
        db.rawQuery(HistoryHygiene.ON_OPEN, null).use { it.moveToFirst() }
    }

    /** Flush deletions out of the WAL (no-op without WAL). */
    private fun scrub(vacuum: Boolean = false) {
        runCatching {
            val db = writableDatabase
            db.rawQuery(HistoryHygiene.AFTER_DELETE, null).use { it.moveToFirst() }
            if (vacuum) db.execSQL(HistoryHygiene.AFTER_CLEAR)
        }
    }

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """CREATE TABLE history(id INTEGER PRIMARY KEY AUTOINCREMENT, created_at INTEGER NOT NULL,
               app_id TEXT, status TEXT NOT NULL, asr_text TEXT NOT NULL, final_text TEXT NOT NULL,
               inserted INTEGER NOT NULL, audio_ms INTEGER NOT NULL)""",
        )
        db.execSQL("CREATE INDEX history_created ON history(created_at)")
        addV2Columns(db)
        addV3Columns(db)
        addV4Columns(db)
        addV5(db)
        addV6(db)
        addV7(db)
        addV8(db)
    }

    /** v8 (D180): what a plugin run did, for the detail page. */
    private fun addV8(db: SQLiteDatabase) {
        db.execSQL("ALTER TABLE history ADD COLUMN plugin_trace TEXT")
    }

    /** v7 (D131): how the dictation was made, for the detail page. */
    private fun addV7(db: SQLiteDatabase) {
        for (c in listOf("stt_model", "llm_model", "cleanup_level", "style", "language")) db.execSQL("ALTER TABLE history ADD COLUMN $c TEXT")
    }

    /** v6 (D90): the applied transform (the translation) beside the dictation. */
    private fun addV6(db: SQLiteDatabase) {
        for (c in listOf("transform", "transformed")) db.execSQL("ALTER TABLE history ADD COLUMN $c TEXT")
    }

    /** v5 (D35): the app's style bucket, and the earlier texts of retried rows (0 = the original). */
    private fun addV5(db: SQLiteDatabase) {
        db.execSQL("ALTER TABLE history ADD COLUMN app_category TEXT")
        db.execSQL(
            """CREATE TABLE history_versions(id INTEGER PRIMARY KEY AUTOINCREMENT, history_id INTEGER NOT NULL,
               n INTEGER NOT NULL, created_at INTEGER NOT NULL, status TEXT NOT NULL, asr_text TEXT NOT NULL,
               final_text TEXT NOT NULL, route TEXT, UNIQUE(history_id, n))""",
        )
    }

    /** v4: Command Mode's original selection (status COMMAND rows only). */
    private fun addV4Columns(db: SQLiteDatabase) {
        db.execSQL("ALTER TABLE history ADD COLUMN command_original TEXT")
    }

    /** v3: the insert outcome and route (fix/route-order); NULL for older rows = unknown. */
    private fun addV3Columns(db: SQLiteDatabase) {
        for (c in listOf("insert_outcome", "route")) db.execSQL("ALTER TABLE history ADD COLUMN $c TEXT")
    }

    /** v2: why the LLM fell back, and per-stage timings (the device latency checklist reads them). */
    private fun addV2Columns(db: SQLiteDatabase) {
        db.execSQL("ALTER TABLE history ADD COLUMN fallback_reason TEXT")
        for (c in listOf("asr_ms", "llm_ms", "total_ms")) db.execSQL("ALTER TABLE history ADD COLUMN $c INTEGER NOT NULL DEFAULT 0")
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) addV2Columns(db)
        if (oldVersion < 3) addV3Columns(db)
        if (oldVersion < 4) addV4Columns(db)
        if (oldVersion < 5) addV5(db)
        if (oldVersion < 6) addV6(db)
        if (oldVersion < 7) addV7(db)
        if (oldVersion < 8) addV8(db)
    }

    /** The new row's id, or null when [retention] saves nothing (or the insert failed). */
    fun add(row: HistoryRow, retention: Retention): Long? {
        if (!retention.stores) return null
        val id = writableDatabase.insert("history", null, values(row))
        purge(retention, row.createdAt)
        return id.takeIf { it > 0 }
    }

    private fun values(row: HistoryRow) = ContentValues().apply {
        put("created_at", row.createdAt); put("app_id", row.appId); put("status", row.status)
        put("asr_text", row.asrText); put("final_text", row.finalText)
        put("inserted", if (row.inserted) 1 else 0); put("audio_ms", row.audioMs)
        put("fallback_reason", row.fallbackReason); put("asr_ms", row.asrMs); put("llm_ms", row.llmMs); put("total_ms", row.totalMs)
        put("insert_outcome", row.insertOutcome); put("route", row.route)
        put("command_original", row.commandOriginal)
        put("app_category", row.appCategory)
        put("transform", row.transform); put("transformed", row.transformed)
        put("stt_model", row.sttModel); put("llm_model", row.llmModel); put("cleanup_level", row.cleanupLevel)
        put("style", row.style); put("language", row.language)
        put("plugin_trace", row.pluginTrace)
    }

    fun purge(retention: Retention, now: Long = System.currentTimeMillis()) {
        val cutoff = retention.cutoff(now) ?: return
        if (writableDatabase.delete("history", "created_at < ?", arrayOf(cutoff.toString())) > 0) {
            dropOrphans()
            scrub(vacuum = retention == Retention.NEVER)
        }
    }

    fun delete(id: Long) {
        writableDatabase.delete("history", "id = ?", arrayOf(id.toString()))
        dropOrphans()
        scrub()
    }

    /** Versions and recordings whose row is gone (deleted, expired, cleared, replaced). */
    private fun dropOrphans() {
        writableDatabase.delete("history_versions", "history_id NOT IN (SELECT id FROM history)", null)
        runCatching { audio.retain(audio.ids().intersect(ids().toSet())) }
    }

    /** Every row id, newest first. */
    private fun ids(): List<Long> =
        readableDatabase.rawQuery("SELECT id FROM history ORDER BY created_at DESC, id DESC", null).use { c ->
            buildList { while (c.moveToNext()) add(c.getLong(0)) }
        }

    /** D35: keep [pcm] as row [id]'s recording, then only the newest [keep] rows keep theirs. */
    fun recordAudio(id: Long, pcm: ShortArray, keep: Int) {
        if (keep <= 0 || pcm.isEmpty()) return
        audio.save(id, pcm)
        pruneAudio(keep)
    }

    /** D35: only the newest [keep] rows keep their recording (0 = none). */
    fun pruneAudio(keep: Int) {
        val ids = RetryLogic.keepIds(ids(), keep)
        audio.retain(audio.ids().intersect(ids))
    }

    fun hasAudio(id: Long): Boolean = audio.has(id)

    /** Ids among [ids] whose recording is kept. */
    fun withAudio(ids: Collection<Long>): Set<Long> = audio.ids().intersect(ids.toSet())

    /** Plugins: row [id]'s outcome changed (a failed send went through on Send again). */
    fun setOutcome(id: Long, outcome: String) {
        writableDatabase.update("history", android.content.ContentValues().apply { put("insert_outcome", outcome) }, "id = ?", arrayOf(id.toString()))
    }

    fun row(id: Long): HistoryRow? = rows("created_at DESC", null, "id = ?", arrayOf(id.toString())).firstOrNull()

    /** Every text of row [id], oldest first (empty for a row never retried). */
    fun versions(id: Long): List<HistoryVersion> = versionsFor(listOf(id))[id].orEmpty()

    fun versionsFor(ids: Collection<Long>): Map<Long, List<HistoryVersion>> {
        if (ids.isEmpty()) return emptyMap()
        val out = HashMap<Long, MutableList<HistoryVersion>>()
        for (chunk in ids.chunked(500)) {
            val q = chunk.joinToString(",") { "?" }
            readableDatabase.rawQuery(
                "SELECT history_id, n, created_at, status, asr_text, final_text, route FROM history_versions WHERE history_id IN ($q) ORDER BY history_id, n",
                chunk.map { it.toString() }.toTypedArray(),
            ).use { c ->
                while (c.moveToNext()) out.getOrPut(c.getLong(0)) { mutableListOf() } +=
                    HistoryVersion(c.getInt(1), c.getLong(2), c.getString(3), c.getString(4), c.getString(5), c.getString(6))
            }
        }
        return out
    }

    /**
     * D35: row [id] was retried and got [r]. Version 0 keeps the text as it was (first retry
     * only), the new text becomes the next version and the row's text. Returns the row as it
     * was and the new version's number, or null when the row is gone.
     */
    fun applyRetry(
        id: Long, r: dev.murmur.core.CommitResult, now: Long = System.currentTimeMillis(), level: String? = null, style: String? = null,
    ): Pair<HistoryRow, Int>? = addVersion(id, now) { RetryLogic.retried(it, r, level, style) }

    /**
     * D68: the user corrected row [id]'s text to [text]. Kept like a retry (D35): version 0 holds
     * the text as it was (first change only), the correction becomes the next version and the
     * row's text. A translation, which is not the corrected text's, first becomes a version of its own.
     * Returns the row as it was, or null when the row is gone or [text] is no change.
     */
    fun applyCorrection(id: Long, text: String, now: Long = System.currentTimeMillis()): HistoryRow? =
        addVersion(id, now, first = { it.transformed?.ifBlank { null } }) { old ->
            old.copy(finalText = text, transform = null, transformed = null).takeIf { text.isNotBlank() && text != old.finalText }
        }?.first

    /** [applyRetry] / [applyCorrection]: [next] turns the row into its new version (null = no change); [first]: a text kept as the version before it. */
    private fun addVersion(id: Long, now: Long, first: (HistoryRow) -> String? = { null }, next: (HistoryRow) -> HistoryRow?): Pair<HistoryRow, Int>? {
        val db = writableDatabase
        db.beginTransaction()
        try {
            val old = row(id) ?: return null
            val new = next(old) ?: return null
            val vs = versions(id)
            if (vs.isEmpty()) db.insertOrThrow("history_versions", null, versionValues(id, RetryLogic.original(old)))
            var n = (vs.maxOfOrNull { it.n } ?: 0) + 1
            first(old)?.let { db.insertOrThrow("history_versions", null, versionValues(id, RetryLogic.original(old).copy(n = n++, finalText = it))) }
            db.insertOrThrow("history_versions", null, versionValues(id, HistoryVersion(n, now, new.status, new.asrText, new.finalText, new.route)))
            db.update("history", values(new), "id = ?", arrayOf(id.toString()))
            db.setTransactionSuccessful()
            return old to n
        } finally {
            db.endTransaction()
        }
    }

    private fun versionValues(id: Long, v: HistoryVersion) = ContentValues().apply {
        put("history_id", id); put("n", v.n); put("created_at", v.createdAt); put("status", v.status)
        put("asr_text", v.asrText); put("final_text", v.finalText); put("route", v.route)
    }

    fun recent(limit: Int = 500): List<HistoryRow> = rows("created_at DESC", limit.toString())

    /** The [limit] rows before row [beforeId] (null = the newest), newest first. */
    fun page(beforeId: Long?, limit: Int = 100): List<HistoryRow> {
        val order = "created_at DESC, id DESC"
        if (beforeId == null) return rows(order, limit.toString())
        // By time first: a restored backup's ids don't follow it.
        return rows(order, limit.toString(), "(created_at, id) < (SELECT created_at, id FROM history WHERE id = ?)", arrayOf(beforeId.toString()))
    }

    /** [page] of the rows with [query] in one of their texts, among all rows. Read here: SQLite's LIKE knows upper and lower case only in English. */
    fun search(query: String, beforeId: Long?, limit: Int = 100): List<HistoryRow> {
        val q = query.trim()
        val out = ArrayList<HistoryRow>()
        var before = beforeId
        while (out.size < limit) {
            val p = page(before, 500)
            out += p.filter { HistoryView.matches(it, q) }
            before = p.lastOrNull()?.id ?: break
        }
        return out.take(limit)
    }

    /** Every saved row, oldest first (backup export). */
    fun all(): List<HistoryRow> = rows("created_at ASC, id ASC", null)

    private fun rows(order: String, limit: String?, where: String? = null, args: Array<String>? = null): List<HistoryRow> =
        readableDatabase.query("history", null, where, args, null, null, order, limit).use { c ->
            buildList {
                while (c.moveToNext()) add(
                    HistoryRow(
                        id = c.getLong(c.getColumnIndexOrThrow("id")),
                        createdAt = c.getLong(c.getColumnIndexOrThrow("created_at")),
                        appId = c.getString(c.getColumnIndexOrThrow("app_id")),
                        status = c.getString(c.getColumnIndexOrThrow("status")),
                        asrText = c.getString(c.getColumnIndexOrThrow("asr_text")),
                        finalText = c.getString(c.getColumnIndexOrThrow("final_text")),
                        inserted = c.getInt(c.getColumnIndexOrThrow("inserted")) != 0,
                        audioMs = c.getLong(c.getColumnIndexOrThrow("audio_ms")),
                        fallbackReason = c.getString(c.getColumnIndexOrThrow("fallback_reason")),
                        asrMs = c.getLong(c.getColumnIndexOrThrow("asr_ms")),
                        llmMs = c.getLong(c.getColumnIndexOrThrow("llm_ms")),
                        totalMs = c.getLong(c.getColumnIndexOrThrow("total_ms")),
                        insertOutcome = c.getString(c.getColumnIndexOrThrow("insert_outcome")),
                        route = c.getString(c.getColumnIndexOrThrow("route")),
                        commandOriginal = c.getString(c.getColumnIndexOrThrow("command_original")),
                        appCategory = c.getString(c.getColumnIndexOrThrow("app_category")),
                        transform = c.getString(c.getColumnIndexOrThrow("transform")),
                        transformed = c.getString(c.getColumnIndexOrThrow("transformed")),
                        sttModel = c.getString(c.getColumnIndexOrThrow("stt_model")),
                        llmModel = c.getString(c.getColumnIndexOrThrow("llm_model")),
                        cleanupLevel = c.getString(c.getColumnIndexOrThrow("cleanup_level")),
                        style = c.getString(c.getColumnIndexOrThrow("style")),
                        language = c.getString(c.getColumnIndexOrThrow("language")),
                        pluginTrace = c.getString(c.getColumnIndexOrThrow("plugin_trace")),
                    ),
                )
            }
        }

    /**
     * Backup restore: every row replaced by [rows] in one transaction (a failure keeps the old
     * ones), then [retention] applied as after any insert.
     */
    fun replaceAll(rows: List<HistoryRow>, retention: Retention, now: Long = System.currentTimeMillis()) {
        val db = writableDatabase
        db.beginTransaction()
        try {
            db.delete("history", null, null)
            db.delete("history_versions", null, null)
            for (r in rows) db.insertOrThrow("history", null, values(r))
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        runCatching { audio.clear() } // restored rows get new ids: no recording belongs to them
        scrub(vacuum = true)
        purge(retention, now)
    }

    /** Every saved dictation, oldest first, for the one-time Insights backfill (failed ones and Command Mode left out). */
    fun statsRows(): List<InsightsStore.Row> =
        readableDatabase.query("history", arrayOf("created_at", "app_id", "final_text", "audio_ms"), "status NOT IN ('ERROR', 'COMMAND')", null, null, null, "created_at ASC").use { c ->
            buildList { while (c.moveToNext()) add(InsightsStore.Row(c.getLong(0), c.getString(1), c.getString(2), c.getLong(3))) }
        }

    fun clear() {
        writableDatabase.delete("history", null, null)
        writableDatabase.delete("history_versions", null, null)
        runCatching { audio.clear() }
        scrub(vacuum = true)
    }
}

/**
 * A one-time "an install from before keeps the old default" step for a changed default. Each runs
 * once (until its [flag] is set, by the step or by any save) against one emptiness check taken
 * before any step writes ([keepOldDefaults]): only an empty store is a fresh install.
 */
internal interface OldDefault {
    val flag: String
    fun keepOld(kv: KeyValue, empty: Boolean)
}

/** Every [OldDefault], in order; [SettingsStore.save] sets all their flags. */
internal val OLD_DEFAULTS: List<OldDefault> = listOf(StrengthDefault, ThemeDefault, EndpointDefault)

internal fun keepOldDefaults(kv: KeyValue, empty: Boolean) {
    for (d in OLD_DEFAULTS) d.keepOld(kv, empty)
}

/**
 * The AI cleanup strength default moved Light → Medium ([Settings.DEFAULT_STRENGTH]). An install
 * from before that ran at Light whenever no strength was picked (stored NONE or no `cleanup` key
 * at all), so [keepOld] writes that Light down once; only an [empty] store is a fresh install and
 * runs at Medium. A picked strength is never touched.
 */
internal object StrengthDefault : OldDefault {
    const val MIGRATED = "strength_default_medium"
    override val flag = MIGRATED

    override fun keepOld(kv: KeyValue, empty: Boolean) {
        if (kv.getBoolean(MIGRATED, false)) return
        val stored = CleanupLevel.entries.firstOrNull { it.wire == kv.getString("cleanup") } ?: CleanupLevel.NONE
        val keepLight = !empty && stored == CleanupLevel.NONE
        kv.edit {
            putBoolean(MIGRATED, true)
            if (keepLight) putString("cleanup", CleanupLevel.LIGHT.wire)
        }
    }
}

/**
 * An [OldDefault] whose old default was what a missing [key] meant: a non-empty store without
 * [key] gets [writeOld] once; a stored value is never touched.
 */
internal abstract class KeepWhenMissing(override val flag: String, val key: String) : OldDefault {
    protected abstract fun KeyValue.Editor.writeOld()

    override fun keepOld(kv: KeyValue, empty: Boolean) {
        if (kv.getBoolean(flag, false)) return
        kv.edit {
            putBoolean(flag, true)
            if (!empty && !kv.contains(key)) writeOld()
        }
    }
}

/**
 * D104: the theme default moved System → Dark ([AppTheme]). An install from before had no
 * setting and followed the phone, so it keeps System.
 */
internal object ThemeDefault : KeepWhenMissing("theme_default_dark", "theme") {
    override fun KeyValue.Editor.writeOld() = putString(key, AppTheme.SYSTEM.key)
}

/**
 * D104: a tap (hands-free) dictation no longer ends by itself after silence by default
 * ([Settings.DEFAULT_ENDPOINT_SILENCE_MS] = 0; it was 1.5 s). An install from before that never
 * saved Settings stopped after 1.5 s, so it keeps that. A stored value (0 included) stays.
 */
internal object EndpointDefault : KeepWhenMissing("endpoint_default_off", "endpoint_silence_ms") {
    /** D22: the default moved 2000 → 1500 ms; set once that ran (or on any save). */
    const val D22_MIGRATED = "endpoint_default_1500"

    override fun KeyValue.Editor.writeOld() = putInt(key, Settings.RECOMMENDED_ENDPOINT_SILENCE_MS)

    /** The stored endpoint, after the one-time D22 move of an untouched 2000 ([Settings.migrateEndpointMs]). */
    fun load(kv: KeyValue): Int {
        val stored = if (kv.contains(key)) kv.getInt(key, Settings.DEFAULT_ENDPOINT_SILENCE_MS) else null
        val migrated = kv.getBoolean(D22_MIGRATED, false)
        val v = Settings.migrateEndpointMs(stored, migrated)
        if (!migrated) kv.edit {
            putBoolean(D22_MIGRATED, true)
            if (stored != null && v != stored) putInt(key, v)
        }
        return v
    }
}

