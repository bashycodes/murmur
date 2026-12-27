package dev.murmur.data

import dev.murmur.core.CleanupLevel
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** The organization setup's entries in this app's settings (D225). */
class OrgSettingsTest {
    private val prev = LiteLLM.check
    @Before fun address() = FakeCustomAddress.install()
    @After fun restore() { LiteLLM.check = prev }

    private val server = DevSettings.defaults().copy(host = "https://murmur.example.com", port = 443, token = "token-0123456789abcdef")
    /** With the AI server of step 1, its key typed. */
    private val ai by lazy { CloudPage.withCustom(server) { copy(baseUrl = "https://ai.example.com/v1").withConsent(5) } }
    private val key = Functions.Setup(phoneSpeech = false, ownAiKey = true)

    /** Every function on this phone or off, as on a fresh install. */
    private fun apply(
        org: String, d: DevSettings = ai, s: Settings = Settings(), setup: Functions.Setup = key,
        engines: Map<Fn, Engine> = Functions.fromJson(JSONObject(org).optJSONObject("engines")),
    ) = OrgSettings.apply(d, s, setup, JSONObject(org), engines, 9)

    @Test fun anEmptySetupChangesNothingButGivesEveryFunctionItsChoice() {
        val r = apply("{}")
        assertEquals(Settings(), r.settings)
        assertEquals(ai.copy(functions = Functions.migrate(ai, Settings(), key)), r.dev)
        // As when the server is typed by hand.
        assertEquals(Engine.SERVER, r.dev.functions[Fn.SPEECH])
        assertTrue(r.notes.isEmpty() && r.ask.isEmpty())
    }

    @Test fun languages() {
        fun lang(l: String, was: String = "de") = apply("""{"languages":$l}""", s = Settings(language = was)).settings.language
        assertEquals("he", lang("""["he"]"""))
        // One setting here: several, none and a language this app doesn't know are Automatic.
        for (l in listOf("""["en","he"]""", "[]", """["xx"]""")) assertEquals(l, Settings.LANGUAGE_AUTO, lang(l))
        assertEquals("a missing entry leaves it alone", "de", apply("{}", s = Settings(language = "de")).settings.language)
    }

    @Test fun cleanupStrength() {
        assertEquals(CleanupLevel.HIGH, apply("""{"cleanup_level":"high"}""").settings.cleanup)
        // This app has no strength "none": AI cleanup is off, whatever engine the setup names for it.
        val none = """{"cleanup_level":"none","engines":{"cleanup":"openrouter"}}"""
        val r = apply(none, d = ai.copy(functions = mapOf(Fn.CLEANUP to Engine.SERVER)), setup = key.copy(openRouterKey = true))
        assertEquals(Engine.OFF, r.dev.functions[Fn.CLEANUP])
        assertTrue("nothing to ask for it", r.ask.isEmpty())
        assertEquals(Settings().cleanup, r.settings.cleanup)
    }

    @Test fun aiServer() {
        val s = Settings(readAloudServerModel = "old-tts", readAloudServerVoice = "nova")
        val r = apply("""{"ai":{"chat_model":"example-chat","voice_model":"example-tts","timeout_ms":15000,"speech_model":"example-asr"}}""", s = s)
        val c = r.dev.cloud.customCleanup
        assertEquals("example-chat", c.model)
        assertEquals("the one limit, and the cloud's own follow it", listOf(15_000L, 15_000L), listOf(r.settings.llmTimeoutMs, c.timeoutMs))
        assertEquals("example-tts", r.settings.readAloudServerModel)
        assertEquals("the voice was the old model's", "", r.settings.readAloudServerVoice)
        assertEquals("the address and its consent are step 1's", ai.cloud.customCleanup.copy(model = "example-chat", timeoutMs = 15_000), c)
    }

    /** D251: the phone's own settings. */
    @Test fun androidEntries() {
        val own = Settings(bubbleScale = 1.25f, shrinkToDot = false, theme = AppTheme.LIGHT, keepBothLanguages = true, capMinutes = 9, retryAudioKeep = 5)
        for ((entry, want) in listOf(
            """"bubble_size":95""" to own.copy(bubbleScale = 0.95f), """"shrink_to_dot":true""" to own.copy(shrinkToDot = true),
            """"theme":"system"""" to own.copy(theme = AppTheme.SYSTEM), """"keep_both_languages":false""" to own.copy(keepBothLanguages = false),
            """"max_dictation_minutes":20""" to own.copy(capMinutes = 20), """"keep_recordings":0""" to own.copy(retryAudioKeep = 0),
        )) assertEquals("the others stay", want, apply("""{"android":{$entry}}""", s = own).settings)
        assertEquals("a missing entry leaves it alone", own, apply("{}", s = own).settings)
    }

    /** D251: the model, and nothing else of OpenRouter's. */
    @Test fun openRouterCleanupModel() {
        val own = CloudPage.withPrivacy(CloudPage.withCleanup(ai) { copy(model = "own/model", sort = "price") }, zdr = false)
        val was = apply("{}", d = own).dev
        assertEquals("a missing entry leaves it alone", "own/model", was.cloud.cleanup.model)
        assertEquals(CloudPage.withCleanup(was) { copy(model = "example/chat:nitro") }, apply("""{"openrouter":{"cleanup_model":"example/chat:nitro"}}""", d = own).dev)
    }

    @Test fun enginesOnlyChangeWhatTheyName() {
        val on = ai.copy(functions = Functions.migrate(ai, Settings(), key) + (Fn.TRANSLATE to Engine.SERVER))
        val r = apply("""{"engines":{"speech":"server","cleanup":"own_ai"},"ai":{"chat_model":"example-chat"}}""", d = on)
        assertEquals(Engine.SERVER, r.dev.functions[Fn.SPEECH])
        assertEquals(Engine.OWN_AI, r.dev.functions[Fn.CLEANUP])
        assertTrue(r.dev.cloud.customProvider && r.dev.allowCloudCleanup)
        assertEquals("unnamed ones stay", Engine.SERVER, r.dev.functions[Fn.TRANSLATE])
        assertEquals(on.functions.keys, r.dev.functions.keys)
        assertTrue(r.notes.toString(), r.notes.isEmpty())
    }

    /** Speech and AI on this phone also before the models are here: audio must not go on to a server the setup moved it off. */
    @Test fun thisPhoneBeforeItsModels() {
        val org = """{"engines":{"speech":"device","hebrew_speech":"device","cleanup":"device"}}"""
        val on = ai.copy(functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.SERVER))
        val r = apply(org, d = on)
        for (f in listOf(Fn.SPEECH, Fn.HEBREW_SPEECH, Fn.CLEANUP)) assertEquals(Engine.DEVICE, r.dev.functions[f])
        val lacks = OrgSettings.phoneNotes(r.dev, key, JSONObject(org), coming = emptySet())
        assertEquals(listOf("Add a model in Settings › Engines › This phone for: Speech to text, Hebrew speech, AI cleanup."), lacks)
        // What the setup didn't put here is not its business, speech is.
        assertEquals(listOf("Add a model in Settings › Engines › This phone for: Speech to text."), OrgSettings.phoneNotes(r.dev, key, JSONObject(), coming = emptySet()))
        assertTrue("its model comes next", OrgSettings.phoneNotes(r.dev, key, JSONObject(), coming = setOf(Fn.SPEECH)).isEmpty())
        assertTrue(OrgSettings.phoneNotes(r.dev, Functions.Setup(phoneSpeech = true), JSONObject(), coming = emptySet()).isEmpty())
    }

    @Test fun openRouterWaitsForAYesOrNamesItsMissingKey() {
        val org = """{"engines":{"speech":"openrouter","cleanup":"openrouter"}}"""
        val asks = apply(org, setup = key.copy(openRouterKey = true))
        assertEquals(listOf(Fn.SPEECH, Fn.CLEANUP), asks.ask)
        val none = apply(org)
        assertEquals(listOf("Add an OpenRouter key in Settings › Engines for: Speech to text, AI cleanup."), none.notes)
        for (r in listOf(asks, none)) {
            assertFalse("no consent for the person", r.dev.cloud.stt.consentOk || r.dev.cloud.cleanup.consentOk || r.dev.openRouterConsent.isNotEmpty())
            assertFalse(Engine.OPENROUTER in r.dev.functions.values)
        }
    }

    @Test fun anAiServerThatIsMissing() {
        val org = """{"engines":{"cleanup":"own_ai"}}"""
        assertEquals(listOf("The server names no AI server this phone can use. Ask your admin; not set up yet: AI cleanup."), apply(org, d = server).notes)
        assertEquals(listOf("The setup names no AI model. Ask your admin; not set up yet: AI cleanup."), apply(org).notes)
    }

    /** D121: a saved key stays with the host it was typed for. */
    @Test fun aSavedKeyIsNeverAllowedAtAnotherAddress() {
        val moved = CloudPage.withCustom(server) { copy(baseUrl = "https://ai.example.com/v1", model = "m", consentHost = "old.example.com", consentAtMs = 5) }
        for (f in listOf("cleanup", "translate")) {
            val r = apply("""{"engines":{"$f":"own_ai"}}""", d = moved)
            assertFalse(f, r.dev.cloud.customCleanup.consentOk)
            assertEquals(listOf("If your AI server needs a key, add it in Settings › Engines."), r.notes)
            // Without a saved key the address is the consent.
            assertTrue(f, apply("""{"engines":{"$f":"own_ai"}}""", d = moved, setup = key.copy(ownAiKey = false)).dev.cloud.customCleanup.consentOk)
        }
    }

    @Test fun runsNamesEveryFunctionButCalls() {
        val r = OrgSettings.runs()
        assertEquals(Fn.entries.filter { it != Fn.CALLS }.map { it.wire }.toSet(), r.keys().asSequence().toSet())
        assertEquals("""["device","server","openrouter"]""", r.getJSONArray("speech").toString())
    }
}
