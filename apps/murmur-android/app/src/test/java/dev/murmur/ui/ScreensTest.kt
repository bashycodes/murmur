package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.app.ActivityManager
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.content.pm.ResolveInfo
import android.net.Uri
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.widget.FrameLayout
import android.widget.TextView
import dev.murmur.AccessibilityBridge
import dev.murmur.MurmurApp
import dev.murmur.admin.AdminApi
import dev.murmur.admin.AdminResult
import dev.murmur.admin.CreatedKey
import dev.murmur.admin.KeyView
import dev.murmur.admin.ServerPlugins
import dev.murmur.admin.TeamDictionary
import dev.murmur.admin.TeamDictionaryApi
import dev.murmur.admin.TeamRefresh
import dev.murmur.admin.UsersKeys
import dev.murmur.admin.WhoAmI
import dev.murmur.automation.AutomationStore
import dev.murmur.bubble.BubbleStatus
import dev.murmur.calls.CallTranscript
import dev.murmur.core.DictEntry
import dev.murmur.core.HealthReport
import dev.murmur.core.MeetingSegment
import dev.murmur.core.NativeMurmurCore
import dev.murmur.core.PasteKey
import dev.murmur.core.ServerModelName
import dev.murmur.core.ServerModelNames
import dev.murmur.data.AppTheme
import dev.murmur.data.CloudCatalog
import dev.murmur.data.CustomCleanupSettings
import dev.murmur.data.DevSettings
import dev.murmur.data.DictionaryPages.Kind
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.FakeCustomAddress
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.FirstRun
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HistoryRow
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.data.Retention
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.ShellPages.Tab
import dev.murmur.learn.Suggestion
import dev.murmur.learn.Suggestions
import dev.murmur.server.AppUpdates
import dev.murmur.server.FakeInstaller
import dev.murmur.server.FakeUpdateCalls
import dev.murmur.server.Hub
import dev.murmur.server.LibraryJson
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.mobileData
import dev.murmur.service.MurmurAccessibilityService
import dev.murmur.ui.UiTestKit.Look
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ErrorCollector
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowSettings
import java.io.File
import java.io.RandomAccessFile
import java.time.Duration

/**
 * Every screen a person can reach, on a phone in use (all of its content is made up). A normal run opens
 * each once and looks for its title. `tools/screens.sh` sets `murmur.screens`, and then those whose name
 * contains it are drawn in every [Look] to app/build/reports/screens/all/.
 *
 * A new screen gets a line in [screens]; a new settings page, function or engine is there by itself.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w360dp-h640dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ScreensTest {
    @get:Rule val errors = ErrorCollector()

    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val now = System.currentTimeMillis()
    private val open = ArrayList<ActivityController<out Activity>>()
    private val opened = HashSet<String>()

    @Test fun everyScreen() {
        val only = System.getProperty("murmur.screens")
        val picked = screens().filterKeys { only == null || only in it }
        assertTrue("no screen's name contains \"$only\"", picked.isNotEmpty())
        // There from here on, even if every screen fails: tools/screens.sh then removes their old pictures.
        if (only != null) File("build/reports/screens/all").mkdirs()
        for (look in if (only == null) listOf(Look.LIGHT) else Look.entries) look.use {
            for ((name, screen) in picked) errors.checkSucceeds {
                try {
                    phone()
                    val a = screen.opens()
                    settle()
                    val headings = walk(a.window.decorView).filter { it is TextView && it.isAccessibilityHeading && it.text.isNotBlank() && visible(it) }
                    // Of the headings only the bar's is in a FrameLayout (DevUi.buildTopBar).
                    assertTrue("no title" + if (screen.barTitle) " in the top bar" else "", headings.any { !screen.barTitle || it.parent is FrameLayout })
                    if (only != null) { UiTestKit.bars(a); UiTestKit.drawPage(a, "all", "$name-${look.file}") }
                } catch (e: Throwable) {
                    throw AssertionError("$name (${look.file}): $e", e)
                } finally {
                    open.forEach { it.pause().stop().destroy() }; open.clear()
                }
            }
        }
        if (only == null) errors.checkSucceeds {
            val all = ctx.packageManager.getPackageInfo(ctx.packageName, PackageManager.GET_ACTIVITIES).activities!!.map { it.targetActivity ?: it.name }
            assertEquals("activities without a line in screens()", emptySet<String>(), all.filter { it.startsWith("dev.murmur.") }.toSet() - noScreen - opened)
        }
    }

    /** [barTitle]: its title is in the top bar; without, a heading on the page is enough. */
    private class Screen(val barTitle: Boolean, val opens: () -> Activity)

    /** The activities that show no screen of the app: they start something else and finish, or are in a debug build only. */
    private val noScreen = setOf("ui.PluginTrampolineActivity", "ui.PermissionsActivity", "automation.AutomationRunActivity", "debug.BenchActivity", "probe.EnglishProbeActivity").map { "dev.murmur.$it" }

    /** The name of each screen's pictures, and what opens it on the phone [phone] sets up. */
    private fun screens(): Map<String, Screen> = buildMap {
        fun screen(name: String, barTitle: Boolean = true, opens: () -> Activity) =
            check(put(name, Screen(barTitle, opens)) == null) { "two screens are named $name" }

        screen("home") { open<MainActivity>() }
        screen("home-not-ready") { unset(); open<MainActivity>() }
        screen("home-notices") { problems(); open<MainActivity>() }
        for (t in Tab.entries - Tab.HOME) screen(t.name.lowercase()) { open(MainActivity.intent(ctx, t)) }
        screen("dictionary-edit") { open(DictionaryActivity.editIntent(ctx, Kind.WORDS, "Quillford")) }
        screen("dictionary-new") { open(DictionaryActivity.editIntent(ctx, Kind.WORDS, null)) }
        screen("snippets-edit") { open(DictionaryActivity.editIntent(ctx, Kind.SNIPPETS, "my address")) }

        screen("history-details") { open(HistoryActivity.detailIntent(ctx, app.history.recent().first().id)) }
        screen("insights") { open<InsightsActivity>() }
        screen("notes") { open<NotesActivity>() }
        screen("notes-editor") { open(Intent(ctx, NoteEditorActivity::class.java).putExtra(NoteEditorActivity.EXTRA_DOC, "n2")) }
        screen("calls") { open<CallsActivity>() }
        screen("calls-transcript") { open(CallsActivity.detailIntent(ctx, "c1")) }

        for (p in Page.entries - Page.FUNCTIONS) screen("settings-" + wire(p)) { open(SettingsActivity.intent(ctx, p).putExtra(SettingsActivity.EXTRA_LANG, "en")) }
        // Calls run on the phone only: its row on the list opens nothing.
        for (f in Fn.entries - Fn.CALLS) screen("functions-" + wire(f)) { open(FunctionsPage.intent(ctx, f)) }
        for (e in Engine.entries - Engine.OFF) screen("engines-" + wire(e)) { open(EnginesActivity.intent(ctx, e)) }
        screen("users-keys") { open<UsersKeysActivity>() }

        // The tab's list in a window of its own, for the Quick Settings tile and automation apps.
        screen("plugins-window") { open<PluginsActivity>() }
        screen("plugins-add") { install("net.dinglisch.android.taskerm", "Tasker"); open(PluginsActivity.page(ctx, PluginsActivity.NEW)) }
        screen("plugins-add-one-tap") { open(PluginsActivity.page(ctx, PluginsActivity.NEW)).also { UiTestKit.rowTitled(it, "Timer").performClick() } }
        screen("plugins-automation-apps") { open(PluginsActivity.page(ctx, PluginsActivity.AUTOMATION_PAGE)) }
        screen("plugins-editor") { open(PluginEditorActivity.edit(ctx, NOTES_PLUGIN.id)) }
        screen("plugins-editor-new") { open(PluginEditorActivity.create(ctx, "webhook")) }
        screen("plugins-import") {
            val file = Uri.parse("content://files.example/plugins.json")
            shadowOf(ctx.contentResolver).registerInputStream(file, "{}".byteInputStream())
            open(PluginImportActivity.open(ctx, file))
        }
        screen("plugins-add-from-server") { open(PluginImportActivity.openServer(ctx, "va_new1")) }
        screen("plugins-share-sheet", barTitle = false) { open(Intent(ctx, PluginShareActivity::class.java).setAction(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "The workshop moved to Thursday at ten.")) }

        for (u in CloudCatalog.Use.entries) screen("models-openrouter-" + wire(u)) { open(Intent(ctx, ModelPickerActivity::class.java).putExtra(ModelPickerActivity.EXTRA_USE, u.wire)) }
        val imports = mapOf(
            "get" to ModelImportActivity.getIntent(ctx), "whisper" to Intent(ctx, ModelImportActivity::class.java), "parakeet" to ModelImportActivity.parakeetIntent(ctx),
            "hebrew" to ModelImportActivity.hebrewIntent(ctx), "ai" to ModelImportActivity.llmIntent(ctx),
        )
        for ((n, i) in imports) screen("models-$n") { open(i) }
        screen("models-parakeet-no-server") { app.dev.save(DevSettings.defaults()); open(ModelImportActivity.parakeetIntent(ctx)) }

        screen("organization") { app.dev.save(DevSettings.defaults()); open(OrgSetupActivity.intent(ctx)) }
        for ((n, s) in listOf(FirstRun.Step.WELCOME, FirstRun.Step.MIC, FirstRun.Step.OVERLAY, FirstRun.Step.ACCESSIBILITY, FirstRun.Step.TRY).withIndex()) screen("first-run-${n + 1}-${wire(s)}", barTitle = false) {
            unset()
            app.settings.firstRun = listOf(FirstRun.Step.WELCOME, s).distinct()
            open(FirstRunActivity.intent(ctx))
        }
    }

    private fun wire(e: Enum<*>) = e.name.lowercase().replace('_', '-')

    private inline fun <reified A : Activity> open() = open(Intent(ctx, A::class.java))

    @Suppress("UNCHECKED_CAST")
    private fun open(i: Intent): Activity =
        i.component!!.className.also { opened += it }.let { Robolectric.buildActivity(Class.forName(it) as Class<out Activity>, i) }.also { open += it }.setup().visible().get()

    /** Pages load on threads of their own and post back: until none of those works, then to the end of what slides or fades. Fails if they don't end. */
    private fun settle() {
        val end = System.nanoTime() + 20_000_000_000
        var quiet = 0
        while (quiet < 3) {
            idle()
            val busy = Thread.getAllStackTraces().keys.filter { it !in before && it.state != Thread.State.WAITING && it.state != Thread.State.TIMED_WAITING }
            check(busy.isEmpty() || System.nanoTime() < end) { "still working after 20 s: ${busy.map { it.name }}" }
            quiet = if (busy.isEmpty()) quiet + 1 else 0
            Thread.sleep(3)
        }
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
    }

    private var before = emptySet<Thread>()

    // ---- the phone ----

    private val fake = FakePluginsNative()
    private val restore = ArrayList<() -> Unit>()

    /** The native library's state, which this JVM doesn't have: loaded, or every page says that it is missing, with this machine's paths. */
    private fun library(s: Any?): Any? = NativeMurmurCore::class.java.getDeclaredField("state").run { isAccessible = true; get(null).also { set(null, s) } }

    @Before fun setUp() {
        UiTestKit.awaitStartUp()
        FakeAndroidKeystore.install(); restore += { FakeAndroidKeystore.remove() }
        library(NativeMurmurCore.LibraryState.Loaded("murmur-ffi")).let { was -> restore += { library(was) } }
        LiteLLM.check.let { was -> restore += { LiteLLM.check = was } }; FakeCustomAddress.install()
        Plugins.native.let { was -> restore += { Plugins.native = was } }; Plugins.native = fake
        ServerPlugins.load.let { was -> restore += { ServerPlugins.load = was } }; ServerPlugins.load = { _, _ -> "file" }
        UsersKeys.factory.let { was -> restore += { UsersKeys.factory = was } }; UsersKeys.factory = { Keys }
        TeamDictionary.factory.let { was -> restore += { TeamDictionary.factory = { null }; app.team.refreshNow(); TeamDictionary.factory = was } }; TeamDictionary.factory = { Team }
        PhoneModels.source.let { was -> restore += { PhoneModels.source = was } }
        LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText()).let { list -> PhoneModels.source = { list } }
        ServerDownloads.transport.let { was -> restore += { ServerDownloads.transport = was } }; ServerDownloads.transport = { Hub() }
        ModelPickerActivity.catalog.let { was -> restore += { ModelPickerActivity.catalog = was } }; ModelPickerActivity.catalog = { use, _, _ -> if (use == "stt") STT_MODELS else CLEANUP_MODELS }
        shadowOf(ctx.getSystemService(ActivityManager::class.java)).setMemoryInfo(ActivityManager.MemoryInfo().apply { totalMem = 8L shl 30 })
        mobileData(app, false)
        content()
        updates
        choose()
        before = Thread.getAllStackTraces().keys.toSet()
    }

    @After fun tearDown() {
        ShadowSettings.setCanDrawOverlays(false)
        app.accessibility = null
        FirstRunActivity.blocked = false; FirstRunActivity.away = null
        restore.asReversed().forEach { it() }
    }

    /** What a screen may have changed, as it is on a phone that is all set up: permissions, a server, the engines. */
    private fun phone() {
        shadowOf(ctx).grantPermissions(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS)
        ShadowSettings.setCanDrawOverlays(true)
        Settings.Secure.putString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, "${ctx.packageName}/${MurmurAccessibilityService::class.java.name}")
        app.accessibility = Connected
        shadowOf(ctx.getSystemService(PowerManager::class.java)).setIgnoringBatteryOptimizations(ctx.packageName, true)
        FirstRunActivity.blocked = false; FirstRunActivity.away = null
        app.bubbleStatus.value = BubbleStatus(running = true)
        app.failures.clear(Engine.SERVER)
        failed?.let(app.history::delete); failed = null
        if (app.updates !== updates) app.updates = updates
        // Each save waits for the disk, seconds on a busy machine: only what the last screen changed.
        if (app.settings.firstRun.isNotEmpty()) app.settings.firstRun = emptyList()
        if (app.dev.load() != inUse) app.dev.save(inUse)
        val at = System.currentTimeMillis()
        val models = ServerModelNames(ServerModelName("qwen3-4b", "Qwen3 4B"), ServerModelName("parakeet-tdt-0.6b-v3", "Parakeet TDT 0.6B"), mapOf("he" to ServerModelName("ivrit-turbo", "Hebrew turbo")))
        app.serverHealth.record(inUse.effective(), HealthReport(ok = true, server = "murmur.example.com", serverVersion = "9.9.9", llm = true, workers = 2, busy = 0, asrBackend = "parakeet", asrModel = "parakeet-tdt-0.6b-v3", models = models, checkedAtMs = at), at)
        app.engineTests.record(EnginesActivity.OWN_AI, app.ownAiSetup(inUse), true, "3 models", atMs = at)
        app.engineTests.record(OpenRouter.NAME, app.cloudKeys.masked(OpenRouter.ID).orEmpty(), true, "Key works", atMs = at)
    }

    /** The server and the engines of [phone]. */
    private var inUse = DevSettings.defaults().let { d ->
        d.copy(
            host = "https://murmur.example.com", port = 443, token = "tok_0123456789abcdef",
            cloud = d.cloud.copy(monthlyBudgetUsd = 5.0, customCleanup = CustomCleanupSettings(AI_ADDRESS, "example-chat", consentHost = "ai.example.com", consentAtMs = now)),
        )
    }

    /** Each function's engine, as the Functions page chooses it. */
    private fun choose() {
        phone()
        var st = app.settings.load()
        for ((f, e) in listOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OWN_AI, Fn.COMMANDS to Engine.OPENROUTER, Fn.TRANSLATE to Engine.OWN_AI, Fn.READ_ALOUD to Engine.DEVICE)) {
            val c = (Functions.set(inUse, st, app.functionsSetup(), f, e, confirmed = true, nowMs = now) as Functions.Outcome.Done).change
            inUse = c.dev; st = c.settings
        }
        app.settings.save(st)
    }

    private val updates by lazy { app.updates }
    /** The dictation [problems] adds. */
    private var failed: Long? = null

    /** The server went away: a notice for it, the failed dictation with its recording, and an update besides. */
    private fun problems() {
        val row = HistoryRow(
            0, now, "com.google.android.gm", "ERROR", "", "", false, 4_200, route = "remote", insertOutcome = "error", language = "en",
            fallbackReason = "Speech to text is set to the Murmur server, which can't be reached.",
        )
        failed = app.history.add(row, Retention.KEEP)!!.also { app.history.audio.save(it, ShortArray(16_000) { 3_000 }) }
        app.failures.after(app.dev.load(), row, hebrew = false, nowMs = now)
        app.dev.updateCheckedAt = 0 // it asks once a day
        app.updates = AppUpdates(app, FakeUpdateCalls(), FakeInstaller(), { it() })
    }

    /** As it comes out of the box: no permission is given and no engine is set up. */
    private fun unset() {
        shadowOf(ctx).denyPermissions(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS)
        ShadowSettings.setCanDrawOverlays(false)
        Settings.Secure.putString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, "")
        app.accessibility = null
        app.bubbleStatus.value = BubbleStatus()
        shadowOf(ctx.getSystemService(PowerManager::class.java)).setIgnoringBatteryOptimizations(ctx.packageName, false)
        app.dev.save(DevSettings.defaults())
    }

    /** What the person has said, saved and installed. */
    private fun content() {
        for ((pkg, label) in listOf("com.google.android.gm" to "Gmail", "com.whatsapp" to "WhatsApp", "com.Slack" to "Slack", "com.example.tasks" to "Tasks", "com.example.journal" to "Journal")) install(pkg, label)
        val hour = 3_600_000L
        fun said(ago: Long, pkg: String, text: String, route: String = "remote", inserted: Boolean = true) = app.history.add(
            HistoryRow(
                0, now - ago, pkg, "FORMATTED", text.lowercase().filter { it.isLetter() || it == ' ' }, text, inserted, 4_200, asrMs = 310, llmMs = 640, totalMs = 1_020,
                insertOutcome = if (inserted) "inserted" else "target_changed", route = route, appCategory = "work", sttModel = "Parakeet TDT 0.6B", llmModel = "example-chat",
                cleanupLevel = "medium", style = "formal", language = "en",
            ),
            Retention.KEEP,
        )
        said(75 * hour, "com.example.journal", "Finished the second chapter. The lighthouse part still needs a better ending.")
        said(50 * hour, "com.Slack", "The print shop wants the files as PDF, with the fonts embedded.")
        said(27 * hour, "com.whatsapp", "Running ten minutes late, please start without me.", route = "local")
        said(26 * hour, "com.google.android.gm", "Hi Robin,\n\nThanks for the drafts. I like the second one. Could you make the title a little larger and send it again by Friday?\n\nBest,\nAlex")
        said(2 * hour, "com.example.tasks", "Water the plants and call the bike shop.", inserted = false)
        said(hour, "com.Slack", "Let's move the workshop to Thursday at ten. I'll book the big room and bring the sample kits.")
        for (day in 0L..8L) app.insights.record(now - day * 24 * hour, "word ".repeat(120 + (day * 97 % 260).toInt()), 70_000, if (day % 3 == 0L) "com.Slack" else "com.google.android.gm")

        app.dictionary.replaceAll(listOf(
            DictEntry("Quillford", uses = 14), DictEntry("kestrel labs", "Kestrel Labs", uses = 6), DictEntry("Postgres", uses = 3), DictEntry("a nook", "Anouk"),
            DictEntry("my address", "12 Example Street, Quillford", isSnippet = true, uses = 5), DictEntry("sign off", "Best regards,\nAlex", isSnippet = true, uses = 9),
        ))
        app.team.refreshNow()
        app.suggestions.update { Suggestions(listOf(Suggestion("Brindle", "brindel", "com.Slack", now, 2), Suggestion("Okafor", "oh car for", "com.google.android.gm", now))) }
        app.documents.save("scratchpad", "Ask about the parking permit")
        app.documents.save("n1", "Packing list\nTent, stove, two maps, rain jackets")
        app.documents.save("n2", "Workshop plan\n\nStart with the sample kits, then the short film.\nLeave twenty minutes for questions.")
        app.callsStore.save(CallTranscript("c1", now - hour, now - 2 * hour, "Call with the bike shop.m4a", 95_000, "en", listOf(
            MeetingSegment(0, 6_000, "Hello, I'm calling about the blue bike."), MeetingSegment(6_000, 14_000, "It's ready. You can pick it up until six."), MeetingSegment(14_000, 17_000, "Great, I'll come by at five."),
        )))
        app.callsStore.save(CallTranscript("c2", now - 30 * hour, now - 30 * hour, "Call with the library.m4a", 41_000, "en", listOf(MeetingSegment(0, 5_000, "Your book has arrived."))))

        fake.rows = listOf(NOTES_PLUGIN, PluginRow("va_card", "Meeting summary", true, "popup", useWhen = "I ask for a summary", icon = "checklist", json = "{\"id\":\"va_card\"}"))
        val offered = PluginRow("va_new1", "Add a task", true, "webhook", "https://hooks.example.com/tasks", "hooks.example.com")
        fun row(r: PluginRow, match: String, vararg choices: String) = fake.item(r).put("match", match).put("existing_id", "").put("existing_name", r.name).put("choice", choices[0]).put("choices", JSONArray(choices.toList()))
        fake.preview = JSONObject().put("ok", true).put("rows", JSONArray(listOf(row(offered, "new", "add", "skip"), row(NOTES_PLUGIN, "same_id", "replace", "skip")))).toString()
        AutomationStore(ctx).enabled = true

        app.cloudKeys.set(OpenRouter.ID, "sk-or-0123456789"); app.cloudKeys.set(LiteLLM.ID, "sk-0123456789", AI_ADDRESS)
        // Only their sizes show.
        fun model(f: File, bytes: Long) = f.also { RandomAccessFile(it, "rw").use { r -> r.setLength(bytes) } }.path
        app.settings.modelPath = model(File(app.engine.modelsDir(), "ggml-small-q5_1.bin"), 190_000_000)
        app.settings.llmModelPath = model(File(app.engine.llmDir(), "qwen2.5-1.5b-instruct-q4_k_m.gguf"), 1_120_000_000)
        app.settings.save(app.settings.load().copy(theme = AppTheme.SYSTEM, userDenylist = setOf("com.example.journal"), appBuckets = mapOf("com.example.tasks" to dev.murmur.policy.AppCategorizer.Category.WORK)))
    }

    private fun install(pkg: String, label: String) {
        val ai = ApplicationInfo().apply { packageName = pkg; nonLocalizedLabel = label }
        shadowOf(ctx.packageManager).installPackage(PackageInfo().apply { packageName = pkg; applicationInfo = ai })
        shadowOf(ctx.packageManager).addResolveInfoForIntent(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), ResolveInfo().apply {
            activityInfo = ActivityInfo().apply { packageName = pkg; name = "$pkg.Main"; applicationInfo = ai; nonLocalizedLabel = label }
            nonLocalizedLabel = label
        })
    }

    private object Connected : AccessibilityBridge {
        override suspend fun insertTextAndVerify(text: String) = error("not drawn")
        override suspend fun sendKey(key: PasteKey) = error("not drawn")
        override fun captureFieldContext() = null
        override fun onDictationActive(active: Boolean) {}
    }

    private object Keys : AdminApi {
        val keys = listOf(
            KeyView("k-1", "Alex", admin = true, created = 1_790_000_000, lastUsed = 1_796_000_000, lastConnected = 1_796_000_000, client = "murmur-android 9.9.9", dictations = 412, audioMs = 5_400_000, downloads = 2, downloadBytes = 1_300_000_000, current = true),
            KeyView("k-2", "Robin's laptop", created = 1_792_000_000, lastUsed = 1_795_900_000, client = "murmur-windows 9.9.9", dictations = 87, audioMs = 900_000),
            KeyView("k-3", "Old tablet", created = 1_780_000_000, revoked = 1_791_000_000),
        )
        override fun whoami() = AdminResult.Ok(WhoAmI("k-1", "Alex", true))
        override fun listKeys() = AdminResult.Ok(keys)
        override fun createKey(name: String, admin: Boolean): AdminResult<CreatedKey> = error("not drawn")
        override fun revokeKey(id: String): AdminResult<KeyView> = error("not drawn")
    }

    private object Team : TeamDictionaryApi {
        val words = listOf(DictEntry("Quillford Fair"), DictEntry("tam sin", "Tamsin"))
        override fun cached() = AdminResult.Ok(words)
        override fun refresh() = AdminResult.Ok(TeamRefresh(words, false))
        override fun add(word: String, replacement: String): AdminResult<List<DictEntry>> = error("not drawn")
        override fun remove(word: String): AdminResult<List<DictEntry>> = error("not drawn")
    }

    private companion object {
        const val AI_ADDRESS = "https://ai.example.com/v1"
        val NOTES_PLUGIN = PluginRow(
            "va_notes", "Send to my notes", true, "webhook", "https://hooks.example.com/notes", "hooks.example.com", hasAi = true,
            ai = """{"prompt":"A note for my notebook.","fields":[{"name":"title"},{"name":"due","hint":"YYYY-MM-DD or null"}]}""",
            json = "{\"id\":\"va_notes\"}", useWhen = "I ask to save a note", icon = "sticky_note_2", body = "{\"title\":\"{{fields.title}}\",\"text\":\"{{text}}\"}", keyHeader = "X-Api-Key",
        )
        const val STT_MODELS = """[{"id":"openai/whisper-large-v3-turbo","name":"Whisper Large V3 Turbo","stt_path":"transcriptions","zdr":true,"recommended":true,"price_label":"${'$'}0.04/h audio","badges":["ZDR","fast"]},
            {"id":"example/listen-mini","name":"Listen Mini","stt_path":"chat_audio","zdr":true,"price_label":"≈ ${'$'}0.12/h + output","badges":["ZDR","chat model, may paraphrase"]}]"""
        const val CLEANUP_MODELS = """[{"id":"example/tidy-small","name":"Tidy Small","context_length":131072,"zdr":true,"recommended":true,"price_label":"≈ ${'$'}0.0002 per dictation","badges":["ZDR","fast"]},
            {"id":"example/tidy-large","name":"Tidy Large","context_length":1000000,"zdr":true,"price_label":"≈ ${'$'}0.0031 per dictation","badges":["ZDR"]}]"""
    }
}
