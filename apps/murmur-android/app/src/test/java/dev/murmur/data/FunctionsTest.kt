package dev.murmur.data

import dev.murmur.data.DevSettings.CleanupRoute
import dev.murmur.data.DevSettings.CommandRoute
import dev.murmur.data.DevSettings.Route
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Engine.DEVICE
import dev.murmur.data.Functions.Engine.OFF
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
 * D178 one place per job: the migration (golden, from synthetic real-shaped `dev` prefs, odd
 * cases included), the page's write keeping the old lists in step, each function on its own cloud engine (D200), and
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
        assertEquals("not known whether the Murmur server reads Hebrew: speech's engine, as the router does", SERVER, m[Fn.HEBREW_SPEECH])
        val notHe = all.copy(serverHebrew = false)
        assertEquals("known not to: the phone's Hebrew model", DEVICE, migrated(d, Settings(llmEnabled = true), notHe)[Fn.HEBREW_SPEECH])
        assertEquals("…only with one", SERVER, migrated(d, Settings(llmEnabled = true), notHe.copy(hebrewModel = false))[Fn.HEBREW_SPEECH])
        assertEquals("it does: speech's engine", SERVER, migrated(d, Settings(llmEnabled = true), all.copy(serverHebrew = true))[Fn.HEBREW_SPEECH])
        assertEquals(SERVER, m[Fn.CLEANUP])
        assertEquals(SERVER, m[Fn.TRANSLATE])
        assertEquals("commands never on the server: the next cleaner", DEVICE, m[Fn.COMMANDS])
        assertEquals("no token saved: the phone reads", DEVICE, m[Fn.READ_ALOUD])
        assertNull("calls store nothing", m[Fn.CALLS])
    }

    /** D178: migration writes a value for every function, Off when nothing runs it, so nothing falls back later. */
    @Test fun readAloudMissingOnceOthersAreChosenIsOff() {
        assertNull(Functions.readAloud(emptyMap()))
        assertEquals(OFF, Functions.readAloud(mapOf(Fn.SPEECH to SERVER)))
        assertEquals(SERVER, Functions.readAloud(mapOf(Fn.READ_ALOUD to SERVER)))
    }

    @Test fun migrationWritesEveryFunctionOffIncluded() {
        val m = migrated(prefs("allow_server" to false, "allow_client" to false, "allow_cloud_cleanup" to false, "cleanup_off" to "server,local,cloud"), Settings(), all.copy(phoneSpeech = false, phoneAi = false))
        assertEquals(Fn.entries.toSet() - Fn.CALLS, m.keys)
        assertEquals(OFF, m[Fn.CLEANUP]); assertEquals(OFF, m[Fn.TRANSLATE])
    }

    /** The router gets Off too; D200: either cloud engine as chosen, the AI server Off only when the router can't read its settings. */
    @Test fun theRouterGetsOffAndNeverAMovedChoice() {
        val c = DevSettings.defaults().cloud
        val m = mapOf(Fn.CLEANUP to OFF, Fn.TRANSLATE to OWN_AI, Fn.SPEECH to SERVER, Fn.CALLS to DEVICE)
        assertEquals(mapOf(Fn.CLEANUP to OFF, Fn.TRANSLATE to OWN_AI, Fn.SPEECH to SERVER), Functions.forRouter(m, c, emptySet()))
        val bad = c.copy(customCleanup = CustomCleanupSettings(baseUrl = "not a url"))
        assertEquals(mapOf(Fn.CLEANUP to OFF, Fn.TRANSLATE to OFF, Fn.SPEECH to SERVER), Functions.forRouter(m, bad, emptySet()))
    }

    /** D200 upgrade: what an AI-server user had (one provider) reaches the router unchanged. */
    @Test fun anUpgradedAiServerUserKeepsEveryEngine() {
        val d = DevSettings.defaults().copy(
            cloud = CloudSettings(cleanupProvider = CleanupProvider.CUSTOM, customCleanup = own.withConsent(1), cleanup = CleanupSettings().withConsent(1)),
            functions = mapOf(Fn.SPEECH to DEVICE, Fn.CLEANUP to OWN_AI, Fn.TRANSLATE to OWN_AI, Fn.COMMANDS to OPENROUTER, Fn.READ_ALOUD to OWN_AI),
            openRouterConsent = setOf(Fn.COMMANDS),
        )
        val j = org.json.JSONObject(d.routerConfig())
        assertEquals("custom", j.getJSONObject("cloud").getString("cleanup_provider"))
        assertEquals(Functions.toJson(d.functions - Fn.CALLS).toString(), j.getJSONObject("functions").toString())
        // The store keeps the same choices.
        val store = DevStore(MemKV(), SecretVault("t", FakeVaultKeys()))
        store.save(d)
        assertEquals(d.functions, store.load().functions); assertTrue(store.load().cloud.customProvider)
    }

    @Test fun aPhoneOnlyUserWithTheCloudAndTheOwnServer() {
        val d = prefs(
            "allow_server" to false, "allow_client" to true, "route_order" to "cloud,client,server", "allow_cloud" to true,
            "cleanup_order" to "local,server,cloud", "cleanup_off" to "server", "allow_cloud_cleanup" to true,
            "command_route" to "own_server",
            "cloud" to CloudSettings(stt = SttSettings().withConsent(now), cleanup = CleanupSettings().withConsent(now), customCleanup = own).toJson().toString(),
        )
        val m = migrated(d, Settings(llmEnabled = true))
        assertEquals(OPENROUTER, m[Fn.SPEECH])
        assertEquals("OpenRouter reads Hebrew", OPENROUTER, m[Fn.HEBREW_SPEECH])
        assertEquals(DEVICE, m[Fn.CLEANUP])
        assertEquals("translation tries this phone last (D90)", OPENROUTER, m[Fn.TRANSLATE])
        assertEquals(OWN_AI, m[Fn.COMMANDS])
        val ownGone = d.copy(cloud = d.cloud.copy(customCleanup = CustomCleanupSettings()))
        assertEquals("the own AI server not set up: what cleanup runs", DEVICE, migrated(ownGone, Settings(llmEnabled = true))[Fn.COMMANDS])
    }

    @Test fun oddCases() {
        // No server address: speech skips it to the phone; AI model off: cleanup skips the phone.
        val noHost = prefs("allow_server" to true, "allow_client" to true, "route_order" to "server,client", "cleanup_order" to "local,server,cloud")
        assertEquals(DEVICE, migrated(noHost)[Fn.SPEECH])
        assertEquals("AI model off, no server address, cloud off: Off, stored", OFF, migrated(noHost)[Fn.CLEANUP])
        // Only OpenRouter on, without its key (or consent): Off, never OpenRouter unasked.
        val cloudOnly = prefs("allow_server" to false, "allow_client" to false, "allow_cloud" to true, "route_order" to "cloud,server,client")
        assertEquals(OFF, migrated(cloudOnly, setup = all.copy(openRouterKey = false))[Fn.SPEECH])
        assertEquals(OFF, migrated(cloudOnly)[Fn.SPEECH])
        // Everything off: no speech engine, the tile asks for one.
        val off = prefs("allow_server" to false, "allow_client" to false)
        assertEquals(OFF, migrated(off)[Fn.SPEECH])
        // An AI model imported but switched off is not the phone's engine.
        assertEquals(OFF, migrated(noHost, Settings(llmEnabled = true), all.copy(phoneAi = false))[Fn.CLEANUP])
        // The own AI server picked but not ready: it isn't set up, so cleanup takes the next entry.
        val ownHalf = prefs(
            "cleanup_order" to "cloud,local,server", "allow_cloud_cleanup" to true,
            "cloud" to CloudSettings(cleanupProvider = CleanupProvider.CUSTOM, customCleanup = own.copy(model = "")).toJson().toString(),
        )
        assertEquals(DEVICE, migrated(ownHalf, Settings(llmEnabled = true))[Fn.CLEANUP])
        // Read aloud: a server voice with address and token = the Murmur server; turned off + a model = own AI.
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

        val off = (Functions.set(clean.dev, clean.settings, all, Fn.CLEANUP, OFF, false, now) as Functions.Outcome.Done).change
        assertEquals(OFF, off.dev.functions[Fn.CLEANUP])
        assertTrue(CleanupEngines.plannedFor(off.settings, off.dev).isEmpty())
        assertFalse(off.settings.llmEnabled)
    }

    @Test fun refusalsAndConsent() {
        val bare = DevSettings.defaults()
        val none = Functions.Setup()
        assertTrue(Functions.set(bare, Settings(), none, Fn.SPEECH, SERVER, false, now) is Functions.Outcome.Refused)
        assertTrue("commands never on the Murmur server", Functions.set(bare, Settings(), all, Fn.COMMANDS, SERVER, false, now) is Functions.Outcome.Refused)
        assertTrue(Functions.set(bare, Settings(), all, Fn.CALLS, SERVER, false, now) is Functions.Outcome.Refused)
        // D198: refusals name the engine in a sentence, never a lowercased label.
        assertEquals("Commands & plugins can't run on the Murmur server.", (Functions.set(bare, Settings(), all, Fn.COMMANDS, SERVER, false, now) as Functions.Outcome.Refused).message)
        assertEquals("Set up the Murmur server in Settings first.", (Functions.set(bare, Settings(), none, Fn.SPEECH, SERVER, false, now) as Functions.Outcome.Refused).message)
        assertEquals(Functions.Outcome.Confirm(Functions.Plan(audio = true)), Functions.set(bare, Settings(), all, Fn.SPEECH, OPENROUTER, false, now))
        assertEquals(Functions.Outcome.Confirm(Functions.Plan(text = true)), Functions.set(bare, Settings(), all, Fn.TRANSLATE, OPENROUTER, false, now))
        // An older stored consent never covers a new use: it asks again.
        val consented = bare.copy(cloud = CloudSettings(cleanup = CleanupSettings().withConsent(1)))
        assertEquals(Functions.Outcome.Confirm(Functions.Plan(text = true)), Functions.set(consented, Settings(), all, Fn.COMMANDS, OPENROUTER, false, now))
        // The own AI server, not a third party, never asks; its consent is recorded for the router.
        val ownSet = bare.copy(cloud = CloudSettings(customCleanup = own))
        val ownC = (Functions.set(ownSet, Settings(), all, Fn.COMMANDS, OWN_AI, false, now) as Functions.Outcome.Done).change.dev
        assertTrue(ownC.cloud.customCleanup.consentOk)
        val ownT = (Functions.set(ownSet, Settings(), all, Fn.TRANSLATE, OWN_AI, false, now) as Functions.Outcome.Done).change.dev
        assertFalse("only AI cleanup's pick sets the stored provider", ownT.cloud.customProvider); assertTrue(ownT.cloud.customCleanup.consentOk)
        val ok = (Functions.set(bare, Settings(), all, Fn.SPEECH, OPENROUTER, true, now) as Functions.Outcome.Done).change.dev
        assertTrue(ok.cloud.stt.consentOk)
        assertEquals(Route.CLOUD, ok.routeOrder.first())
        assertTrue(ok.cloudRouted)
        assertEquals(setOf(Fn.SPEECH), ok.openRouterConsent)
        assertEquals("No speech model", Functions.missing(bare, none.copy(phoneSpeech = false), Fn.SPEECH, DEVICE))
        assertEquals("No Hebrew model", Functions.missing(bare, none, Fn.HEBREW_SPEECH, DEVICE))
        assertEquals(Functions.NOT_SET_UP, Functions.missing(bare.copy(host = "203.0.113.5"), none, Fn.READ_ALOUD, SERVER))
    }

    private fun done(o: Functions.Outcome) = (o as Functions.Outcome.Done).change

    @Test fun aPickNeverMovesAnotherFunction() {
        // D200: AI cleanup and Translate on the AI server; AI cleanup → OpenRouter asks only its consent.
        val d = DevSettings.defaults().copy(
            cloud = CloudSettings(cleanupProvider = CleanupProvider.CUSTOM, customCleanup = own),
            functions = mapOf(Fn.SPEECH to DEVICE, Fn.CLEANUP to OWN_AI, Fn.TRANSLATE to OWN_AI),
        )
        assertEquals(Functions.Outcome.Confirm(Functions.Plan(text = true)), Functions.set(d, Settings(), all, Fn.CLEANUP, OPENROUTER, false, now))
        assertEquals(CloudText.cleanupConsent(), Functions.confirmText(Functions.Plan(text = true), d.cloud.stt))
        val c = done(Functions.set(d, Settings(), all, Fn.CLEANUP, OPENROUTER, true, now)).dev
        assertEquals(mapOf(Fn.SPEECH to DEVICE, Fn.CLEANUP to OPENROUTER, Fn.TRANSLATE to OWN_AI), c.functions)
        assertFalse(c.cloud.customProvider); assertTrue(c.cloud.cleanup.consentOk)
        assertEquals(setOf(Fn.CLEANUP), c.openRouterConsent)
        val sent = Functions.forRouter(c.functions, c.cloud, c.openRouterConsent)
        assertEquals(OPENROUTER, sent[Fn.CLEANUP]); assertEquals(OWN_AI, sent[Fn.TRANSLATE])
    }

    @Test fun speechStaysOnOpenRouterWhenCleanupMovesToTheAiServer() {
        val d = DevSettings.defaults().copy(
            allowClient = true, allowCloud = true, routeOrder = listOf(Route.CLOUD, Route.CLIENT),
            cloud = CloudSettings(stt = SttSettings().withConsent(1), cleanup = CleanupSettings().withConsent(1), customCleanup = own),
            functions = mapOf(Fn.SPEECH to OPENROUTER, Fn.CLEANUP to OPENROUTER, Fn.TRANSLATE to OPENROUTER),
            openRouterConsent = setOf(Fn.SPEECH, Fn.CLEANUP, Fn.TRANSLATE),
        )
        val c = done(Functions.set(d, Settings(), all, Fn.CLEANUP, OWN_AI, false, now)).dev
        assertEquals(mapOf(Fn.SPEECH to OPENROUTER, Fn.CLEANUP to OWN_AI, Fn.TRANSLATE to OPENROUTER), c.functions)
        assertTrue(c.cloud.customProvider); assertTrue(c.cloud.customCleanup.consentOk)
        assertTrue("cloud speech stays on", c.effective().cloudRouted)
        assertEquals(setOf(Fn.SPEECH, Fn.TRANSLATE), c.openRouterConsent)
        assertEquals(mapOf(Fn.SPEECH to OPENROUTER, Fn.CLEANUP to OWN_AI, Fn.TRANSLATE to OPENROUTER), Functions.forRouter(c.functions, c.cloud, c.openRouterConsent))
    }

    @Test fun writingTheOldListsNeverMovesAFunction() {
        val store = DevStore(MemKV(), SecretVault("t", FakeVaultKeys()))
        val fns = mapOf(Fn.CLEANUP to OWN_AI, Fn.TRANSLATE to OWN_AI, Fn.COMMANDS to OPENROUTER)
        store.save(DevSettings.defaults().copy(cloud = CloudSettings(customCleanup = own), functions = fns))
        assertEquals(fns, store.load().functions)
        store.saveCloud(cloud = store.load().cloud.copy(cleanupProvider = CleanupProvider.CUSTOM), allowCloudCleanup = false, cleanupOrder = listOf(CleanupRoute.SERVER))
        assertEquals(fns, store.load().functions)
        // The Murmur server page's Save passes them through.
        store.save(DevSettingsForm.validate(DevSettingsForm.Input.of(store.load())).settings!!)
        assertEquals(fns, store.load().functions)
        // AI cleanup's pick keeps the old lists in step, but never moves Translate or Commands.
        val c = done(Functions.set(store.load().copy(host = "203.0.113.5"), Settings(), all, Fn.CLEANUP, SERVER, false, now)).dev
        assertEquals(fns + (Fn.CLEANUP to SERVER), c.functions)
    }

    @Test fun theCloudCountsInTheMigrationOnlyWithItsKeyAndConsent() {
        val cloudFirst = prefs(
            "cleanup_order" to "cloud,server,local", "allow_cloud_cleanup" to true, "server.host" to "203.0.113.5",
            "command_route" to "openrouter",
            "cloud" to CloudSettings(cleanup = CleanupSettings().withConsent(now)).toJson().toString(),
        )
        val noKey = migrated(cloudFirst, Settings(llmEnabled = true), all.copy(openRouterKey = false))
        assertEquals("no key: the next engine that works", SERVER, noKey[Fn.CLEANUP])
        assertEquals(SERVER, noKey[Fn.TRANSLATE])
        assertEquals("commands on OpenRouter without a key: what cleanup runs, without the server", DEVICE, noKey[Fn.COMMANDS])
        val keyed = migrated(cloudFirst, Settings(llmEnabled = true))
        assertEquals(OPENROUTER, keyed[Fn.CLEANUP]); assertEquals(OPENROUTER, keyed[Fn.COMMANDS])
        val noConsent = prefs("cleanup_order" to "cloud,server,local", "allow_cloud_cleanup" to true, "server.host" to "203.0.113.5", "command_route" to "openrouter")
        assertEquals(SERVER, migrated(noConsent)[Fn.CLEANUP])
        assertEquals("AI model off and no other cleaner", OFF, migrated(noConsent)[Fn.COMMANDS])
    }

    @Test fun whetherYourServerReadsHebrewComesFromItsHealthReport() {
        fun h(speech: String?, vararg langs: String) = dev.murmur.core.HealthReport(ok = true, models = dev.murmur.core.ServerModelNames(
            speech = speech?.let { dev.murmur.core.ServerModelName(it) },
            languages = langs.associateWith { dev.murmur.core.ServerModelName("zipformer-$it") },
        ))
        assertEquals(true, Functions.serverHebrew(h("parakeet-tdt-0.6b-v2", "he")))
        assertEquals("Whisper is multilingual", true, Functions.serverHebrew(h("ggml-large-v3-turbo-whisper")))
        assertEquals(false, Functions.serverHebrew(h("parakeet-tdt-0.6b-v2")))
        assertNull("an older server names no model", Functions.serverHebrew(h(null)))
        assertNull("not reachable", Functions.serverHebrew(dev.murmur.core.HealthReport(ok = false)))
        assertNull(Functions.serverHebrew(null))
    }

    @Test fun thePhonesAiModelLoadsOnlyWhileAFunctionRunsOnIt() {
        val d = DevSettings.defaults().copy(host = "203.0.113.5")
        val on = done(Functions.set(d, Settings(llmEnabled = false), all, Fn.CLEANUP, DEVICE, false, now))
        assertTrue(on.settings.llmEnabled)
        val withTranslate = done(Functions.set(on.dev, on.settings, all, Fn.TRANSLATE, DEVICE, false, now))
        val away = done(Functions.set(withTranslate.dev, withTranslate.settings, all, Fn.CLEANUP, SERVER, false, now))
        assertTrue("Translate still uses it", away.settings.llmEnabled)
        val off = done(Functions.set(away.dev, away.settings, all, Fn.TRANSLATE, SERVER, false, now))
        assertFalse("nothing on this phone: unloaded", off.settings.llmEnabled)
        assertFalse(Functions.phoneAiUsed(mapOf(Fn.SPEECH to DEVICE, Fn.READ_ALOUD to DEVICE)))
    }

    @Test fun theRouterGetsTheChoicesItCanTake() {
        val d = DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to SERVER, Fn.CLEANUP to OPENROUTER, Fn.READ_ALOUD to DEVICE), openRouterConsent = setOf(Fn.CLEANUP))
        val o = JSONObject(d.routerJson()).getJSONObject("functions")
        assertEquals("server", o.getString("speech"))
        assertEquals("openrouter", o.getString("cleanup"))
        assertEquals(DevSettings.fromRouterConfigJson(d.routerJson()).functions, d.functions)
        // The own AI server picked but not set up is sent as chosen, so it fails naming it (D178).
        val half = d.copy(functions = mapOf(Fn.CLEANUP to OWN_AI), cloud = CloudSettings(cleanupProvider = CleanupProvider.CUSTOM))
        assertEquals(OWN_AI.wire, JSONObject(half.routerJson()).getJSONObject("functions").getString("cleanup"))
        assertFalse("none chosen: nothing sent", JSONObject(DevSettings.defaults().routerJson()).has("functions"))
    }

    /** Speech and Hebrew speech each have their own OpenRouter consent: Hebrew's yes never sends Speech's audio. */
    @Test fun eachFunctionHasItsOwnOpenRouterConsent() {
        val d = DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to OPENROUTER, Fn.HEBREW_SPEECH to SERVER))
        val he = (Functions.set(d, Settings(), all, Fn.HEBREW_SPEECH, OPENROUTER, true, now) as Functions.Outcome.Done).change.dev
        assertEquals(setOf(Fn.HEBREW_SPEECH), he.openRouterConsent)
        val sent = JSONObject(he.routerJson()).getJSONObject("functions")
        assertEquals("openrouter", sent.getString("hebrew_speech"))
        assertEquals("Speech wasn't asked: Off for the router", "off", sent.getString("speech"))
        assertEquals("…which says it needs its OK", "speech", JSONObject(he.routerJson()).getJSONArray("functions_unconsented").getString(0))
        // Leaving OpenRouter drops the consent; coming back asks again.
        val off = (Functions.set(he, Settings(), all, Fn.HEBREW_SPEECH, OFF, false, now) as Functions.Outcome.Done).change.dev
        assertTrue(off.openRouterConsent.isEmpty())
        assertTrue(Functions.set(off, Settings(), all, Fn.HEBREW_SPEECH, OPENROUTER, false, now) is Functions.Outcome.Confirm)
    }

    /** A saved AI server key belongs to the host it was typed for: a pick never allows it at another one (D225). */
    @Test fun aPickNeverAllowsASavedKeyAtAnotherAddress() {
        val d = DevSettings.defaults().copy(cloud = CloudSettings(customCleanup = own.copy(consentHost = "old.example.com", consentAtMs = 1)))
        fun pick(f: Fn, keySaved: Boolean) =
            (Functions.set(d, Settings(), all.copy(ownAiKey = keySaved), f, OWN_AI, false, now) as Functions.Outcome.Done).change.dev.cloud.customCleanup
        for (f in listOf(Fn.CLEANUP, Fn.COMMANDS, Fn.TRANSLATE)) {
            assertEquals("$f", "old.example.com", pick(f, keySaved = true).consentHost)
            assertTrue("$f, no key to lend", pick(f, keySaved = false).consentOk)
        }
    }
}
