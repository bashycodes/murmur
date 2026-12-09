package dev.murmur.data

import dev.murmur.data.DevSettings.CleanupRoute
import dev.murmur.data.DevSettings.CommandRoute
import dev.murmur.data.DevSettings.Route
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Engine.DEVICE
import dev.murmur.data.Functions.Engine.OPENROUTER
import dev.murmur.data.Functions.Engine.OWN_AI
import dev.murmur.data.Functions.Engine.SERVER
import dev.murmur.data.Functions.Fn
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/**
 * D178 Settings → Functions: the migration (golden, from synthetic real-shaped `dev` prefs, odd
 * cases included), the page's write keeping the old lists in step, the one Cloud provider, and
 * what reaches the router.
 */
class FunctionsTest {
    @Before fun fakeRouterAddress() = FakeCustomAddress.install()

    private val now = 1_792_540_800_000L
    private val own = CustomCleanupSettings(baseUrl = "http://10.0.0.5:4000/v1", model = "gpt-4o-mini")
    private val all = Functions.Setup(openRouterKey = true, phoneSpeech = true, hebrewModel = true, phoneAi = true)

    /** The `dev` prefs as a phone stores them (keys as DevStore writes them), loaded like the app does. */
    private fun prefs(vararg kv: Pair<String, Any>): DevSettings {
        val m = MemKV()
        m.edit { for ((k, v) in kv) when (v) { is Boolean -> putBoolean(k, v); is Long -> putLong(k, v); else -> putString(k, v.toString()) } }
        return DevStore(m, SecretVault("t", FakeVaultKeys())).load()
    }

    private fun migrated(d: DevSettings, s: Settings = Settings(), setup: Functions.Setup = all) = Functions.migrate(d, s, setup)

    @Test fun aServerUserKeepsWhatRunsToday() {
        // Server first, phone as the old fallback; AI cleanup on the server; commands "same as cleanup".
        val d = prefs(
            "allow_server" to true, "allow_client" to true, "route_order" to "server,client",
            "server.host" to "https://desktop.example.lan", "server.port" to 7313L,
            "cleanup_order" to "server,local,cloud", "cleanup_off" to "cloud", "allow_cloud_cleanup" to false,
        )
        val m = migrated(d, Settings(llmEnabled = true))
        assertEquals(SERVER, m[Fn.SPEECH])
        assertEquals("no Hebrew list: speech's engine", SERVER, m[Fn.HEBREW_SPEECH])
        assertEquals(SERVER, m[Fn.CLEANUP])
        assertEquals(SERVER, m[Fn.TRANSLATE])
        assertEquals("commands never on the server: the next cleaner", DEVICE, m[Fn.COMMANDS])
        assertEquals("no token saved: the phone reads", DEVICE, m[Fn.READ_ALOUD])
        assertNull("calls store nothing", m[Fn.CALLS])
    }

    @Test fun aPhoneOnlyUserWithTheCloudAndTheOwnServer() {
        val d = prefs(
            "allow_server" to false, "allow_client" to true, "route_order" to "cloud,client,server", "allow_cloud" to true,
            "cleanup_order" to "local,server,cloud", "cleanup_off" to "server", "allow_cloud_cleanup" to true,
            "command_route" to "own_server",
            "cloud" to CloudSettings(stt = SttSettings().withConsent(now), cleanup = CleanupSettings().withConsent(now)).toJson().toString(),
        )
        val m = migrated(d, Settings(llmEnabled = true))
        assertEquals(OPENROUTER, m[Fn.SPEECH])
        assertEquals(DEVICE, m[Fn.CLEANUP])
        assertEquals("translation tries this phone last (D90)", OPENROUTER, m[Fn.TRANSLATE])
        assertEquals(OWN_AI, m[Fn.COMMANDS])
    }

    @Test fun oddCases() {
        // No server address: speech skips it to the phone; AI model off: cleanup skips the phone.
        val noHost = prefs("allow_server" to true, "allow_client" to true, "route_order" to "server,client", "cleanup_order" to "local,server,cloud")
        assertEquals(DEVICE, migrated(noHost)[Fn.SPEECH])
        assertNull("AI model off, no server address, cloud off: no cleanup engine", migrated(noHost)[Fn.CLEANUP])
        // Every route on but none set up: the first allowed one, so its failure names it (D171).
        val cloudOnly = prefs("allow_server" to false, "allow_client" to false, "allow_cloud" to true, "route_order" to "cloud,server,client")
        assertEquals(OPENROUTER, migrated(cloudOnly, setup = all.copy(openRouterKey = false))[Fn.SPEECH])
        // Everything off: no speech engine, the tile asks for one.
        val off = prefs("allow_server" to false, "allow_client" to false)
        assertNull(migrated(off)[Fn.SPEECH])
        // An AI model imported but switched off is not the phone's engine.
        assertNull(migrated(noHost, Settings(llmEnabled = true), all.copy(phoneAi = false))[Fn.CLEANUP])
        // The own AI server picked but not ready: it isn't set up, so cleanup takes the next entry.
        val ownHalf = prefs(
            "cleanup_order" to "cloud,local,server", "allow_cloud_cleanup" to true,
            "cloud" to CloudSettings(cleanupProvider = CleanupProvider.CUSTOM, customCleanup = own.copy(model = "")).toJson().toString(),
        )
        assertEquals(DEVICE, migrated(ownHalf, Settings(llmEnabled = true))[Fn.CLEANUP])
        // Read aloud: a server voice with address and token = your server; turned off + a model = own AI.
        val token = prefs("server.host" to "203.0.113.5")
        assertEquals(SERVER, Functions.today(token.copy(token = "0123456789abcdef-x"), Settings(), all, Fn.READ_ALOUD))
        assertEquals(OWN_AI, Functions.today(token, Settings(readAloudMurmurVoice = Settings.SERVER_VOICE_OFF, readAloudServerModel = "tts-1"), all, Fn.READ_ALOUD))
        // A choice already there is kept; an unknown function or engine from a newer build is dropped.
        val chosen = prefs("functions" to """{"cleanup":"openrouter","meetings":"server","speech":"pigeon"}""")
        assertEquals(OPENROUTER, chosen.functions[Fn.CLEANUP])
        assertEquals(setOf(Fn.CLEANUP), chosen.functions.keys)
        assertEquals(OPENROUTER, migrated(chosen)[Fn.CLEANUP])
    }

    @Test fun theMigrationRunsOnceAndNothingChangesForTheRouter() {
        val m = MemKV()
        m.edit { putString("server.host", "203.0.113.5"); putString("cleanup_order", "server,local,cloud") }
        val store = DevStore(m, SecretVault("t", FakeVaultKeys()))
        val before = store.load()
        store.migrateFunctions { Functions.migrate(it, Settings(), all) }
        val after = store.load()
        assertEquals(SERVER, after.functions[Fn.SPEECH])
        assertEquals(Route.SERVER, after.expectedRoute())
        assertEquals(before.copy(functions = after.functions), after)
        store.migrateFunctions { error("runs once") }
    }

    @Test fun aPickKeepsTheOldListsInStep() {
        val d = prefs("server.host" to "203.0.113.5", "allow_client" to false, "route_order" to "server,client")
        val s = Settings()
        val c = (Functions.set(d, s, all, Fn.SPEECH, DEVICE, false, now) as Functions.Outcome.Done).change
        assertEquals(DEVICE, c.dev.functions[Fn.SPEECH])
        assertEquals(listOf(Route.CLIENT, Route.SERVER), c.dev.routeOrder)
        assertTrue(c.dev.allowClient)
        assertEquals(Route.CLIENT, c.dev.expectedRoute())

        val clean = (Functions.set(d, s, all, Fn.CLEANUP, DEVICE, false, now) as Functions.Outcome.Done).change
        assertEquals(CleanupRoute.LOCAL, clean.dev.cleanupOrder.first())
        assertTrue("the AI model loads", clean.settings.llmEnabled)
        assertEquals(listOf(CleanupRoute.LOCAL), CleanupEngines.plannedFor(clean.settings, clean.dev))
        assertFalse(clean.dev.offPhoneCleanup)

        val cmd = (Functions.set(d.copy(cloud = CloudSettings(customCleanup = own)), s, all, Fn.COMMANDS, OWN_AI, false, now) as Functions.Outcome.Done).change
        assertEquals(CommandRoute.OWN_SERVER, cmd.dev.commandRoute)

        val off = (Functions.set(clean.dev, clean.settings, all, Fn.CLEANUP, null, false, now) as Functions.Outcome.Done).change
        assertNull(off.dev.functions[Fn.CLEANUP])
        assertTrue(CleanupEngines.plannedFor(off.settings, off.dev).isEmpty())
        assertFalse(off.settings.llmEnabled)
    }

    @Test fun refusalsAndConsent() {
        val bare = DevSettings.defaults()
        val none = Functions.Setup()
        assertTrue(Functions.set(bare, Settings(), none, Fn.SPEECH, SERVER, false, now) is Functions.Outcome.Refused)
        assertTrue("commands never on your server", Functions.set(bare, Settings(), all, Fn.COMMANDS, SERVER, false, now) is Functions.Outcome.Refused)
        assertTrue(Functions.set(bare, Settings(), all, Fn.CALLS, SERVER, false, now) is Functions.Outcome.Refused)
        assertEquals(Functions.Outcome.AskConsent(audio = true), Functions.set(bare, Settings(), all, Fn.SPEECH, OPENROUTER, false, now))
        assertEquals(Functions.Outcome.AskConsent(audio = false), Functions.set(bare, Settings(), all, Fn.TRANSLATE, OPENROUTER, false, now))
        val ok = (Functions.set(bare, Settings(), all, Fn.SPEECH, OPENROUTER, true, now) as Functions.Outcome.Done).change.dev
        assertTrue(ok.cloud.stt.consentOk)
        assertEquals(Route.CLOUD, ok.routeOrder.first())
        assertTrue(ok.cloudRouted)
        assertEquals("No speech model", Functions.missing(bare, none.copy(phoneSpeech = false), Fn.SPEECH, DEVICE))
        assertEquals("No Hebrew model", Functions.missing(bare, none, Fn.HEBREW_SPEECH, DEVICE))
        assertEquals(Functions.NOT_SET_UP, Functions.missing(bare.copy(host = "203.0.113.5"), none, Fn.READ_ALOUD, SERVER))
    }

    @Test fun oneCloudProviderMovesTheTextFunctionsTogether() {
        val d = DevSettings.defaults().copy(cloud = CloudSettings(customCleanup = own, cleanup = CleanupSettings().withConsent(now)))
        val first = (Functions.set(d, Settings(), all, Fn.TRANSLATE, OPENROUTER, false, now) as Functions.Outcome.Done).change.dev
        val c = (Functions.set(first, Settings(), all, Fn.CLEANUP, OWN_AI, false, now) as Functions.Outcome.Done).change
        assertTrue(c.dev.cloud.customProvider)
        assertEquals(OWN_AI, c.dev.functions[Fn.TRANSLATE])
        assertEquals("Translate moved too: the phone uses one cloud provider.", c.note)
        // The Cloud page's provider switch (saveCloud) moves them back.
        val m = MemKV()
        val store = DevStore(m, SecretVault("t", FakeVaultKeys()))
        store.save(c.dev)
        store.saveCloud(cloud = c.dev.cloud.copy(cleanupProvider = CleanupProvider.OPENROUTER))
        assertEquals(mapOf(Fn.CLEANUP to OPENROUTER, Fn.TRANSLATE to OPENROUTER), store.load().functions)
        // Speech on OpenRouter is dropped once the own AI server is the provider (no cloud speech then, D78).
        assertEquals(emptyMap<Fn, Engine>(), Functions.followProvider(mapOf(Fn.SPEECH to OPENROUTER), CloudSettings(cleanupProvider = CleanupProvider.CUSTOM)))
    }

    @Test fun theRouterGetsTheChoicesItCanTake() {
        val d = DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to SERVER, Fn.CLEANUP to OPENROUTER, Fn.READ_ALOUD to DEVICE))
        val o = JSONObject(d.routerJson()).getJSONObject("functions")
        assertEquals("server", o.getString("speech"))
        assertEquals("openrouter", o.getString("cleanup"))
        assertEquals(DevSettings.fromRouterConfigJson(d.routerJson()).functions, d.functions)
        // The own AI server picked but no longer set up is sent as OpenRouter: its choice stays out.
        val half = d.copy(functions = mapOf(Fn.CLEANUP to OWN_AI), cloud = CloudSettings(cleanupProvider = CleanupProvider.CUSTOM))
        assertFalse(JSONObject(half.routerJson()).has("functions"))
        assertFalse("none chosen: nothing sent", JSONObject(DevSettings.defaults().routerJson()).has("functions"))
    }
}
