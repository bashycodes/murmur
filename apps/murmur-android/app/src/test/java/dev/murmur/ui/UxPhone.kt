package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.content.pm.ResolveInfo
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.admin.AdminApi
import dev.murmur.admin.AdminResult
import dev.murmur.admin.CreatedKey
import dev.murmur.admin.KeyView
import dev.murmur.admin.ServerPlugins
import dev.murmur.admin.TeamDictionary
import dev.murmur.admin.UsersKeys
import dev.murmur.admin.WhoAmI
import dev.murmur.automation.AutomationRunActivity
import dev.murmur.automation.AutomationStore
import dev.murmur.core.AsrEngine
import dev.murmur.core.DictEntry
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.AppTheme
import dev.murmur.data.Carousel
import dev.murmur.data.DevPages
import dev.murmur.data.DevSettings
import dev.murmur.data.DictionaryPages.Kind
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.FakeCustomAddress
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.HistoryRow
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.data.Retention
import dev.murmur.data.SettingsPages
import dev.murmur.data.ShellPages
import dev.murmur.learn.Suggestion
import dev.murmur.learn.Suggestions
import dev.murmur.policy.AppCategorizer
import dev.murmur.server.Hub
import dev.murmur.server.LibraryJson
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.mobileData
import dev.murmur.service.MurmurAccessibilityService
import dev.murmur.ui.UiTestKit.idle
import org.json.JSONArray
import org.json.JSONObject
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowSettings
import java.io.File
import java.io.RandomAccessFile

/**
 * A phone in full use (every value is made up) and every screen on it, for [UxSafetyTest] and
 * [ScreenSizeTest]. The screens come from the manifest and from the enums that list an activity's
 * pages, so a new one is there by itself.
 */
internal class UxPhone {
    private val ctx: Context get() = RuntimeEnvironment.getApplication()
    val app get() = MurmurApp.of(ctx)
    private val restore = ArrayList<() -> Unit>()
    private var before = emptySet<Thread>()

    // ---- the screens ----

    private companion object {
        /** They act on what another app or the launcher hands them, and show no page of their own. */
        val TRAMPOLINES = setOf(PluginTrampolineActivity::class.java, PluginShareActivity::class.java, AutomationRunActivity::class.java)

        const val PLUGIN = "va_p01"
    }

    /** Each screen's name and what opens it. */
    fun screens(): Map<String, Intent> = buildMap {
        for (c in activities()) {
            val name = c.simpleName.removeSuffix("Activity")
            put(name, Intent(ctx, c))
            for ((page, i) in pages(c)) put("$name $page", i)
        }
    }

    private fun activities(): List<Class<*>> =
        ctx.packageManager.getPackageInfo(ctx.packageName, PackageManager.GET_ACTIVITIES).activities!!
            .filter { it.targetActivity == null && it.name.startsWith("dev.murmur.") }
            .map { Class.forName(it.name) }.filter { it !in TRAMPOLINES }

    /** The pages an activity shows besides the one it opens on. */
    private fun pages(c: Class<*>): Map<String, Intent> = when (c) {
        MainActivity::class.java -> ShellPages.Tab.entries.associate { it.name to MainActivity.intent(ctx, it) }
        SettingsActivity::class.java -> SettingsPages.Page.entries.associate { it.name to SettingsActivity.intent(ctx, it).putExtra(SettingsActivity.EXTRA_LANG, "en") } +
            Fn.entries.filter { it != Fn.CALLS }.associate { "function ${it.name}" to FunctionsPage.intent(ctx, it) }
        EnginesActivity::class.java -> Engine.entries.filter { it != Engine.OFF }.associate { it.name to EnginesActivity.intent(ctx, it) } +
            ("models and limits" to EnginesActivity.modelsAndLimits(ctx))
        DeveloperActivity::class.java -> DevPages.Page.entries.filter { it != DevPages.Page.SERVER }
            .associate { it.name to Intent(ctx, c).putExtra(DeveloperActivity.EXTRA_PAGE, it.name) }
        DictionaryActivity::class.java -> mapOf(
            "word" to DictionaryActivity.editIntent(ctx, Kind.WORDS, "Quillford"), "snippet" to DictionaryActivity.editIntent(ctx, Kind.SNIPPETS, "my address"),
        )
        HistoryActivity::class.java -> mapOf("row" to HistoryActivity.detailIntent(ctx, app.history.recent().first().id))
        NoteEditorActivity::class.java -> mapOf("note" to NoteEditorActivity.note(ctx, "n1"))
        PluginEditorActivity::class.java -> mapOf("plugin" to PluginEditorActivity.edit(ctx, PLUGIN))
        ModelImportActivity::class.java -> mapOf(
            "parakeet" to ModelImportActivity.parakeetIntent(ctx), "hebrew" to ModelImportActivity.hebrewIntent(ctx), "ai" to ModelImportActivity.llmIntent(ctx),
        )
        else -> emptyMap()
    }

    /** Opens [i], scrolls to its end, hands it to [look], and leaves it with the system's Back. */
    @Suppress("DEPRECATION", "UNCHECKED_CAST")
    fun visit(i: Intent, look: (Activity) -> Unit = {}) {
        val c = Robolectric.buildActivity(Class.forName(i.component!!.className) as Class<out Activity>, i).setup().visible()
        settle()
        val a = c.get()
        a.findViewById<ScrollView?>(dev.murmur.R.id.screen_scroll)?.let { it.scrollTo(0, it.getChildAt(0).height) }
        idle()
        look(a)
        a.onBackPressed()
        idle()
        c.pause().stop().destroy()
        settle()
    }

    /** Pages load on threads of their own and post back: until none of those works. */
    private fun settle() {
        val end = System.nanoTime() + 5_000_000_000
        var quiet = 0
        while (quiet < 3 && System.nanoTime() < end) {
            idle()
            val busy = Thread.getAllStackTraces().keys.any { it !in before && it.state != Thread.State.WAITING && it.state != Thread.State.TIMED_WAITING }
            quiet = if (busy) 0 else quiet + 1
            Thread.sleep(3)
        }
    }

    // ---- what the person has ----

    /** Everything kept for the person, by where it is: a preference, a file, a History row. */
    fun kept(): Map<String, String> = buildMap {
        for (f in File(ctx.dataDir, "shared_prefs").list().orEmpty().filter { it.endsWith(".xml") }) {
            val name = f.removeSuffix(".xml")
            for ((k, v) in ctx.getSharedPreferences(name, Context.MODE_PRIVATE).all) put("$name: $k", v.toString())
        }
        // The debug log says which screen was open: that is its job.
        for (f in ctx.filesDir.walk().filter { it.isFile && !it.startsWith(File(ctx.filesDir, "debug")) })
            put(f.relativeTo(ctx.filesDir).path, if (f.length() < 1 shl 20) f.readText() else "${f.length()} bytes")
        for (r in app.history.all()) put("history ${r.id}", r.toString() + app.history.versions(r.id))
    }

    fun setUp() {
        UiTestKit.awaitStartUp()
        FakeAndroidKeystore.install(); restore += { FakeAndroidKeystore.remove() }
        library(NativeMurmurCore.LibraryState.Loaded("murmur-ffi")).let { was -> restore += { library(was) } }
        LiteLLM.check.let { was -> restore += { LiteLLM.check = was } }; FakeCustomAddress.install()
        Plugins.native.let { was -> restore += { Plugins.native = was } }; Plugins.native = FakePluginsNative(PLUGINS)
        ServerPlugins.load.let { was -> restore += { ServerPlugins.load = was } }; ServerPlugins.load = { _, _ -> "" }
        UsersKeys.factory.let { was -> restore += { UsersKeys.factory = was } }; UsersKeys.factory = { Keys }
        TeamDictionary.factory.let { was -> restore += { TeamDictionary.factory = was } }; TeamDictionary.factory = { null }
        PhoneModels.source.let { was -> restore += { PhoneModels.source = was } }
        LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText()).let { list -> PhoneModels.source = { list } }
        ServerDownloads.transport.let { was -> restore += { ServerDownloads.transport = was } }; ServerDownloads.transport = { Hub() }
        shadowOf(ctx.getSystemService(ActivityManager::class.java)).setMemoryInfo(ActivityManager.MemoryInfo().apply { totalMem = 8L shl 30 })
        mobileData(app, false)
        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS)
        ShadowSettings.setCanDrawOverlays(true); restore += { ShadowSettings.setCanDrawOverlays(false) }
        Settings.Secure.putString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, "${ctx.packageName}/${MurmurAccessibilityService::class.java.name}")
        shadowOf(ctx.getSystemService(PowerManager::class.java)).setIgnoringBatteryOptimizations(ctx.packageName, true)
        for ((pkg, label) in listOf("com.example.mail" to "Mail", "com.example.tasks" to "Tasks", "com.example.journal" to "Journal")) install(pkg, label)
        models()
        settings()
        content()
        // Keys that a load may move are written once: only what a screen writes is a change.
        app.settings.save(app.settings.load()); app.dev.save(app.dev.load())
        // Today's look for an update is done: Home notes when it looked last.
        app.dev.load().let { app.dev.updateServer = "${it.host}:${it.port}" }; app.dev.updateCheckedAt = System.currentTimeMillis()
        idle()
        before = Thread.getAllStackTraces().keys.toSet()
    }

    fun tearDown() = restore.asReversed().forEach { it() }

    /** The native library's state, which this JVM doesn't have: without it every page says that it is missing. */
    private fun library(s: Any?): Any? = NativeMurmurCore::class.java.getDeclaredField("state").run { isAccessible = true; get(null).also { set(null, s) } }

    private fun models() {
        fun model(f: File, bytes: Long) = f.also { RandomAccessFile(it, "rw").use { r -> r.setLength(bytes) } }.path
        fun folder(parent: File, name: String) = File(parent, name).apply {
            mkdirs()
            for (n in listOf("encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt")) model(File(this, n), 2_000_000)
        }
        app.settings.parakeetPath = folder(app.engine.parakeetDir(), "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8").path
        app.settings.hebrewModelPath = folder(app.engine.hebrewDir(), "example-hebrew").also {
            File(it, HebrewModels.ENGINE_FILE).writeText("""{"engine":"parakeet","title":"Example Hebrew"}""")
        }.path
        app.settings.llmModelPath = model(File(app.engine.llmDir(), "example-1.5b-instruct-q4_k_m.gguf"), 3_000_000)
    }

    private fun settings() {
        val s = app.settings
        s.firstRun = emptyList(); s.whatsNewPending = false
        s.voiceActions = JSONObject().put("actions", JSONArray(PLUGINS.map { JSONObject().put("id", it.id).put("name", it.name) })).toString()
        val wheel = Carousel(hidden = setOf(Carousel.COPY_LAST)).run { withAutoPlaced(PLUGINS.filter { it.offered }.map { it.id }) ?: this }
        s.save(s.load().copy(
            capMinutes = 15, retryAudioKeep = 100, bubbleScale = 0.75f, shrinkToDot = false, keepBothLanguages = true, asrEngine = AsrEngine.PARAKEET,
            theme = AppTheme.SYSTEM, carousel = wheel, appBuckets = mapOf("com.example.tasks" to AppCategorizer.Category.WORK), userDenylist = setOf("com.example.journal"),
        ))
        app.dev.save(DevSettings.defaults().copy(host = "https://murmur.example.com", port = 443, token = "tok_0123456789abcdef"))
        app.dev.debugLog = true
        app.cloudKeys.set(OpenRouter.ID, "sk-or-0123456789")
        AutomationStore(ctx).enabled = true
        File(ctx.filesDir, "organization.json").writeText("""{"applied":"murmur.example.com:443","name":"Example Works","model_pending":false}""")
        for ((f, e) in mapOf(
            Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.OPENROUTER,
            Fn.TRANSLATE to Engine.OPENROUTER, Fn.COMMANDS to Engine.OPENROUTER, Fn.READ_ALOUD to Engine.SERVER,
        )) {
            val done = Functions.set(app.dev.load(), s.load(), app.functionsSetup(), f, e, confirmed = true, nowMs = 1_796_000_000_000)
            val change = (done as? Functions.Outcome.Done ?: error("$f on $e: $done")).change
            app.dev.save(change.dev); s.save(change.settings)
        }
    }

    private fun content() {
        val now = System.currentTimeMillis()
        app.dictionary.replaceAll(listOf(
            DictEntry("Quillford", uses = 14), DictEntry("Postgres", uses = 3), DictEntry("Anouk", "a nook"), DictEntry("my address", "12 Example Street, Quillford", isSnippet = true, uses = 5),
        ))
        app.suggestions.update { Suggestions(listOf(Suggestion("Brindle", "brindel", "com.example.mail", now, 2))) }
        app.documents.save("scratchpad", "Ask about the parking permit")
        app.documents.save("n1", "Packing list\nTent, stove, two maps, rain jackets")
        fun said(ago: Long, status: String, text: String) = app.history.add(
            HistoryRow(0, now - ago * 60_000, "com.example.mail", status, text.lowercase(), text, true, 4_200, route = "local", insertOutcome = "inserted", language = "en"), Retention.KEEP,
        )
        said(3_000, "FORMATTED", "The print shop wants the files as PDF, with the fonts embedded.")
        said(90, "ERROR", "")
        said(5, "FORMATTED", "Let's move the workshop to Thursday at ten.")
        app.insights.record(now, "a few words to count", 4_200, "com.example.mail")
    }

    private fun install(pkg: String, label: String) {
        val ai = ApplicationInfo().apply { packageName = pkg; nonLocalizedLabel = label }
        shadowOf(ctx.packageManager).installPackage(PackageInfo().apply { packageName = pkg; applicationInfo = ai })
        shadowOf(ctx.packageManager).addResolveInfoForIntent(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), ResolveInfo().apply {
            activityInfo = ActivityInfo().apply { packageName = pkg; name = "$pkg.Main"; applicationInfo = ai; nonLocalizedLabel = label }
            nonLocalizedLabel = label
        })
    }

    private object Keys : AdminApi {
        override fun whoami() = AdminResult.Ok(WhoAmI("k-1", "Alex", true))
        override fun listKeys() = AdminResult.Ok(listOf(KeyView("k-1", "Alex", admin = true, created = 1_790_000_000, current = true), KeyView("k-2", "Old tablet", created = 1_780_000_000)))
        override fun createKey(name: String, admin: Boolean): AdminResult<CreatedKey> = error("nobody asked")
        override fun revokeKey(id: String): AdminResult<KeyView> = error("nobody asked")
    }

    /** Eleven, nine of them on: with the four built-in items and Auto, 13 show on the wheel while Copy last is hidden. */
    private val PLUGINS = (1..11).map { n ->
        val id = "va_p%02d".format(n)
        val sink = listOf("webhook", "popup", "paste")[n % 3]
        val web = sink == "webhook"
        PluginRow(
            id, "Example plugin $n", enabled = n <= 9, sink = sink, url = if (web) "https://hooks.example.com/$n" else "", host = if (web) "hooks.example.com" else "",
            json = "{\"id\":\"$id\"}", useWhen = "I ask for example $n",
        )
    }
}
