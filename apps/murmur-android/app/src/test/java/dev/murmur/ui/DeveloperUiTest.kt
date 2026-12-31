package dev.murmur.ui

import android.app.Activity
import android.content.ClipboardManager
import android.content.DialogInterface
import android.content.Intent
import android.widget.Button
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.admin.OrgNative
import dev.murmur.core.CommitResult
import dev.murmur.core.CommitStatus
import dev.murmur.core.HealthReport
import dev.murmur.data.CustomCleanupSettings
import dev.murmur.data.DevPages
import dev.murmur.data.DevSettings
import dev.murmur.data.DevStore
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.FakeCustomAddress
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HistoryRow
import dev.murmur.data.LastDictation
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.data.Plugins
import dev.murmur.data.Retention
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.rowsTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import dev.murmur.ui.settings.AboutPage
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog
import java.io.File

/** On About Murmur: the status, the report, the debug log and audio, the reset. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class DeveloperUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val native = Plugins.native
    private val org = OrgNative.linked to OrgNative.call
    private val address = LiteLLM.check

    @Before fun keystore() { FakeAndroidKeystore.install() }

    @After fun tearDown() {
        worked()
        Plugins.native = native; FakeAndroidKeystore.remove()
        OrgNative.linked = org.first; OrgNative.call = org.second; LiteLLM.check = address
        app.debugFile.clear(); app.debugAudio.clear(); app.history.clear()
    }

    /** The page's threads are done and what they posted is shown. */
    private fun worked() {
        for (t in Thread.getAllStackTraces().keys.filter { it.name.startsWith("about-") }) t.join(5_000)
        idle()
    }

    private fun about(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.ABOUT)).setup().visible().get().also { worked() }

    private fun described(a: Activity, name: String) = walk(a.window.decorView).filterIsInstance<Button>().filter { it.contentDescription == name && UiTestKit.visible(it) }
    private fun tap(a: Activity, name: String) { described(a, name).single().performClick(); worked(); worked() }
    private fun answer(button: Int) { ShadowAlertDialog.getLatestAlertDialog().getButton(button).performClick(); worked(); worked() }
    /** The text under the label [title]. */
    private fun value(a: Activity, title: String) = texts(a).let { it[it.indexOf(title) + 1] }

    // ---- status ----

    @Test fun theStatusNamesTheProblemAndNeverClaimsAnUncheckedServerWorks() {
        fun speech() = value(about(), "Speech to text")
        app.dev.save(DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.OFF)))
        assertEquals("No speech model", speech())
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", token = "tok_0123456789abcdef", functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OPENROUTER)))
        assertEquals("Not checked yet", speech())
        for ((error, text) in listOf("connect_failed" to "The Murmur server isn't answering", "auth_failed" to "The Murmur server rejects the key", null to "Works")) {
            val at = System.currentTimeMillis()
            app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = error == null, error = error, checkedAtMs = at), at)
            assertEquals(text, speech())
        }
        assertEquals("Not set up", value(about(), "AI cleanup"))
        app.cloudKeys.set(OpenRouter.ID, "sk-or-v1-example")
        assertEquals("OpenRouter needs your OK", value(about(), "AI cleanup"))
        app.dev.save(app.dev.load().copy(openRouterConsent = setOf(Fn.CLEANUP)))
        assertEquals("Works", value(about(), "AI cleanup"))
        app.failures.after(app.dev.load(), HistoryRow(0, 1, null, CommitStatus.RAW_TRANSCRIPT.name, "a", "a", false, 1, fallbackReason = "llm_error: http_500"), false, 1)
        assertTrue(value(about(), "AI cleanup"), value(about(), "AI cleanup").startsWith("OpenRouter"))
        assertTrue(value(about(), "Bubble"), value(about(), "Bubble").startsWith("Needs: Microphone"))
    }

    /** The router never sends such a job: the Settings tab says so too. */
    @Test fun aJobWithoutItsConsentOrItsServersKeyNeverReadsWorks() {
        FakeCustomAddress.install()
        fun tab(title: String) = rowTitled(UiTestKit.settingsTab(), title).contentDescription.toString()
        app.cloudKeys.set(OpenRouter.ID, "sk-or-v1-example")
        app.dev.save(DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to Engine.OPENROUTER, Fn.CLEANUP to Engine.OPENROUTER), openRouterConsent = setOf(Fn.SPEECH, Fn.CLEANUP)))
        assertEquals("Works" to "Works", about().let { value(it, "Speech to text") to value(it, "AI cleanup") })
        assertEquals("Speech to text, OpenRouter", tab("Speech to text"))
        app.dev.clearOpenRouterConsents() // what a restore does
        assertEquals("OpenRouter needs your OK" to "OpenRouter needs your OK", about().let { value(it, "Speech to text") to value(it, "AI cleanup") })
        assertEquals("Speech to text, OpenRouter, needs your OK", tab("Speech to text"))

        fun own(url: String) = app.dev.save(app.dev.load().let { d -> d.copy(functions = mapOf(Fn.CLEANUP to Engine.OWN_AI), cloud = d.cloud.copy(customCleanup = CustomCleanupSettings(url, "example-chat"))) })
        app.cloudKeys.set(LiteLLM.ID, "example-key", "https://ai.example.com/v1")
        own("https://ai.example.com/v1")
        assertEquals("Works", value(about(), "AI cleanup"))
        own("https://other.example.com/v1")
        assertEquals("The AI server needs its key", value(about(), "AI cleanup"))
        assertEquals("AI cleanup, AI server, needs its key", tab("AI cleanup"))
    }

    /** Hebrew speech, Translate and Commands & plugins have no row here, but without the OK they fail. */
    @Test fun aJobWithoutARowOfItsOwnIsNamedWhileItNeedsTheOk() {
        fun tab(title: String) = rowTitled(UiTestKit.settingsTab(), title).contentDescription.toString()
        app.cloudKeys.set(OpenRouter.ID, "sk-or-v1-example")
        val all = setOf(Fn.SPEECH, Fn.HEBREW_SPEECH, Fn.CLEANUP, Fn.TRANSLATE, Fn.COMMANDS)
        fun missing(vararg f: Fn) = app.dev.save(DevSettings.defaults().copy(functions = all.associateWith { Engine.OPENROUTER }, openRouterConsent = all - f.toSet()))
        missing(Fn.HEBREW_SPEECH, Fn.COMMANDS)
        assertEquals("Hebrew speech: OpenRouter needs your OK", value(about(), "Speech to text"))
        assertEquals("Commands & plugins: OpenRouter needs your OK", value(about(), "AI cleanup"))
        assertEquals("Speech to text, OpenRouter, Hebrew speech needs your OK", tab("Speech to text"))
        assertEquals("AI cleanup, OpenRouter, Commands & plugins needs your OK", tab("AI cleanup"))
        assertTrue("Needs your OK" in texts(UiTestKit.settingsTab()))
        missing()
        assertEquals("Works" to "Works", about().let { value(it, "Speech to text") to value(it, "AI cleanup") })
        assertEquals("Speech to text, OpenRouter", tab("Speech to text"))
    }

    @Test fun speechNamesHebrewsPlaceWhenThatOneFails() {
        app.cloudKeys.set(OpenRouter.ID, "sk-or-v1-example")
        fun hebrewOn(e: Engine) = app.dev.save(DevSettings.defaults().copy(
            host = "murmur.example.com", functions = mapOf(Fn.SPEECH to Engine.OPENROUTER, Fn.HEBREW_SPEECH to e), openRouterConsent = setOf(Fn.SPEECH),
        ))
        hebrewOn(Engine.SERVER)
        val at = System.currentTimeMillis()
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = false, error = "connect_failed", checkedAtMs = at), at)
        assertEquals("Hebrew speech: The Murmur server isn't answering", value(about(), "Speech to text"))
        // On the phone without a model, which only someone who dictates Hebrew needs.
        hebrewOn(Engine.OFF)
        assertEquals("Works", value(about(), "Speech to text"))
        hebrewOn(Engine.DEVICE)
        assertEquals("Works", value(about(), "Speech to text"))
        app.settings.save(app.settings.load().copy(language = "he"))
        assertEquals("Hebrew speech: No Hebrew model", value(about(), "Speech to text"))
    }

    // ---- the report ----

    @Test fun theCopiedReportHoldsNoDictationAddressOrKey() {
        val secrets = listOf("murmur.example.com", "ai.example.com", "tok_0123456789abcdef", "sk-or-v1-example", "water the plants")
        val d = DevSettings.defaults()
        app.dev.save(d.copy(
            host = secrets[0], token = secrets[2], functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OWN_AI),
            cloud = d.cloud.copy(customCleanup = CustomCleanupSettings("https://${secrets[1]}", "example-chat")),
        ))
        app.cloudKeys.set(OpenRouter.ID, secrets[3])
        app.history.add(HistoryRow(0, 1, null, "FORMATTED", secrets[4], secrets[4], true, 800), Retention.KEEP)
        app.debugFile.write("""{"final":"${secrets[4]}"}""")
        app.lastRoute.value = LastDictation(CommitResult(CommitStatus.ERROR, secrets[4], secrets[4], error = "no answer from ${secrets[0]}", route = dev.murmur.core.RouteInfo(engine = "remote", server = secrets[0])), 1)
        val at = System.currentTimeMillis()
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = false, error = "connect_failed", message = "tcp ${secrets[0]}", checkedAtMs = at), at)
        val a = about()
        walk(a.window.decorView).filterIsInstance<Button>().single { it.text.toString() == AboutPage.COPY_REPORT }.performClick(); idle()
        val report = a.getSystemService(ClipboardManager::class.java).primaryClip!!.getItemAt(0).text.toString()
        for (want in listOf(dev.murmur.data.AppVersion.current.detail(), "Speech to text: Murmur server", "last check failed, connect_failed", "Last dictation: Murmur server")) assertTrue("$want in $report", want in report)
        for (s in secrets) assertFalse("$s in $report", s in report)
    }

    // ---- debug log and audio ----

    @Test fun withTheLogOffAndEntriesLeftClearIsStillThere() {
        assertTrue("off and empty: only the switch", described(about(), AboutPage.CLEAR_LOG).isEmpty())
        app.debugFile.write("""{"event":"example"}""")
        val a = about()
        assertFalse(app.dev.debugLog)
        for (b in listOf("View the debug log", "Share the debug log")) assertEquals(b, 1, described(a, b).size)
        tap(a, AboutPage.CLEAR_LOG)
        assertEquals(0, app.debugFile.size())
        assertTrue(described(a, AboutPage.CLEAR_LOG).isEmpty())
    }

    @Test fun turningTheLogOffAsksBeforeItClears() {
        app.dev.debugLog = true
        app.debugFile.write("""{"event":"example"}""")
        val a = about()
        rowTitled(a, "Debug log").performClick(); worked()
        assertFalse(app.dev.debugLog)
        answer(DialogInterface.BUTTON_NEGATIVE)
        assertEquals("kept", 1, app.debugFile.size())
        rowTitled(a, "Debug log").performClick(); worked()
        rowTitled(a, "Debug log").performClick(); worked()
        answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals(0, app.debugFile.size())
    }

    @Test fun withTheAudioOffAndFilesLeftClearIsStillThere() {
        assertTrue(described(about(), AboutPage.CLEAR_AUDIO).isEmpty())
        app.debugAudio.save(System.currentTimeMillis(), ShortArray(160))
        val a = about()
        assertFalse(app.dev.keepDebugAudio)
        tap(a, AboutPage.CLEAR_AUDIO)
        assertEquals(0, app.debugAudio.list().size)
        assertTrue(described(a, AboutPage.CLEAR_AUDIO).isEmpty())
    }

    @Test fun openingThePageDeletesAudioOlderThanItSays() {
        app.debugAudio.save(System.currentTimeMillis(), ShortArray(160))
        app.debugAudio.dir.listFiles()!!.single().setLastModified(System.currentTimeMillis() - 73 * 3_600_000L)
        about()
        assertTrue(app.debugAudio.list().isEmpty())
    }

    // ---- reset ----

    /** Every key the reset can delete, by the group of the question that names it. A new key in the store needs a line here. */
    private val groups = mapOf(
        "Where things run" to setOf(
            "allow_server", "allow_client", "allow_cloud", "route_order", "allow_cloud_cleanup", "cleanup_order", "cleanup_off", "command_route",
            "functions", "functions_migrated", "functions_openrouter_consent",
        ),
        // The AI server's address is in "cloud", with OpenRouter's settings.
        "Server and AI server addresses, and the server's time limits" to setOf(
            "server.host", "server.port", "server.tls", "tls_in_host_scheme", "server.tls_pin_sha256", "server.connect_timeout_ms", "server.commit_timeout_base_ms",
            "connect_timeout_default_2500", "server.last_asr_model", "update_checked_at", "update_server", "cloud",
        ),
        "All keys, also those of plugins and automation apps" to setOf("server.token_sealed", "cloud.key_sealed.", "automation.enabled", "automation.key_sealed"),
        "OpenRouter settings" to setOf("cloud", "cloud_notice", "give_up_after_single_limit"),
        "Your organization's setup" to emptySet(), // a file: organization.json
        "Tile plugin, debug log and debug audio switches" to setOf("plugin_tile", "plugin_usage", "debug_log", "debug_keep_audio"),
    )
    /** Nothing the user set: that a tip was shown once. */
    private val tips = setOf("wheel_notice_shown", "cleanup_timeout_hint_shown")
    /** The reset puts it back. */
    private val stays = "keep_local_warm"

    @Test fun everyKeyTheResetDeletesIsInAGroupItNames() {
        assertEquals(AboutPage.RESET_GROUPS, groups.keys.toList())
        val src = File("src/main/java/dev/murmur")
        val store = src.resolve("data/DevStore.kt").readText()
        val keys = Regex("""\b(?:get|put)(?:Boolean|Long|Int|String|Float)\("([^"]+)"""").findAll(store).map { it.groupValues[1] } +
            Regex("""const val \w+ = "([a-z_.0-9]+)"""").findAll(store.substringAfter("class DevStore")).map { it.groupValues[1] } + "cloud.key_sealed." +
            Regex(""""(automation\.\w+)"""").findAll(src.resolve("automation/Automation.kt").readText()).map { it.groupValues[1] }
        assertEquals(emptySet<String>(), keys.toSet() - groups.values.flatten().toSet() - tips - stays - DevStore.FILE - DevStore.USAGE)
    }

    @Test fun theResetNamesItsGroupsAndCancelDeletesNothing() {
        val hook = FakePluginsNative.SAMPLE[0].copy(url = "https://hooks.example.com/in", keyHeader = "X-Api-Key", json = """{"id":"va_k3m9","steps":[{"key_header":"X-Api-Key"}]}""")
        Plugins.native = FakePluginsNative(listOf(hook))
        val id = Plugins.keyId(hook.id)
        app.cloudKeys.set(id, "example-key", hook.url)
        app.cloudKeys.set(OpenRouter.ID, "sk-or-v1-example")
        app.settings.voiceActions = hook.json
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", token = "tok_0123456789abcdef", functions = mapOf(Fn.SPEECH to Engine.SERVER), keepLocalWarm = false))
        app.dev.debugLog = true; app.dev.tilePlugin = hook.id; app.dev.cloudUsageJson = """{"month":"2026-01"}"""
        val organization = File(ctx.filesDir, "organization.json").apply { writeText("{}") }
        OrgNative.linked = { true }
        OrgNative.call = { r -> JSONObject(r).let { if (it.getString("do") == "forget") File(it.getString("state")).delete() }; """{"ok":true,"value":{}}""" }
        app.history.add(HistoryRow(0, 1, null, "FORMATTED", "a", "A.", true, 800), Retention.KEEP)
        fun prefs() = ctx.getSharedPreferences(DevStore.FILE, 0).all.toMap()
        val before = prefs()
        val a = about()
        rowTitled(a, AboutPage.RESET).performClick()
        val said = shadowOf(ShadowAlertDialog.getLatestAlertDialog()).message.toString()
        for (g in AboutPage.RESET_GROUPS + AboutPage.RESET_KEEPS) assertTrue("$g in $said", g in said)
        answer(DialogInterface.BUTTON_NEGATIVE)
        assertEquals(before, prefs())
        assertTrue(organization.exists())
        assertTrue(app.cloudKeys.has(id) && app.cloudKeys.has(OpenRouter.ID))
        rowTitled(a, AboutPage.RESET).performClick(); answer(DialogInterface.BUTTON_POSITIVE)
        assertFalse(app.cloudKeys.has(id) || app.cloudKeys.has(OpenRouter.ID))
        assertEquals("" to "", app.dev.load().let { it.host to it.token })
        assertFalse(app.dev.debugLog)
        assertFalse("not a place or a key", app.dev.load().keepLocalWarm)
        assertEquals("this month's costs stay", """{"month":"2026-01"}""", app.dev.cloudUsageJson)
        assertFalse(organization.exists())
        assertEquals("dictations stay", 1, app.history.recent().size)
        assertEquals("plugins stay", hook.json, app.settings.voiceActions)
        assertTrue("still the page", rowsTitled(a, AboutPage.RESET).isNotEmpty())
    }
}
