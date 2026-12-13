package dev.murmur.data

import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Engine.DEVICE
import dev.murmur.data.Functions.Engine.OFF
import dev.murmur.data.Functions.Engine.OPENROUTER
import dev.murmur.data.Functions.Engine.SERVER
import dev.murmur.data.Functions.Fn
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/**
 * The 1.x → 2.0 upgrade (D181): `dev` prefs as 1.16.x stored them (synthetic values) go through the
 * one-time Functions migration as `MurmurApp.migrateFunctions` runs it. Nothing stored is lost or
 * changed (only the `functions*` keys are added), each function keeps the engine it ran on, nothing
 * lands on OpenRouter without its key and consent, and an empty install starts with every function
 * set. Carousel, plugins and the other `murmur_settings` are not touched by 2.0's migration (only
 * `llm_enabled`, kept on while a function uses the phone's AI model).
 */
class Upgrade20Test {
    @Before fun fakeRouterAddress() = FakeCustomAddress.install()

    private val now = 1_792_540_800_000L
    private val all = Functions.Setup(openRouterKey = true, phoneSpeech = true, hebrewModel = true, phoneAi = true)

    /** 1.16.x `dev` prefs: every key a 1.16 phone had written after setup, [kv] laid over. */
    private fun v1(vararg kv: Pair<String, Any>): MemKV = MemKV().apply {
        m["connect_timeout_default_2500"] = true
        m["server.connect_timeout_ms"] = 2500L
        m["tls_in_host_scheme"] = true
        m["give_up_after_single_limit"] = true
        m["wheel_notice_shown"] = true
        m["keep_local_warm"] = true
        m["server.port"] = 7313L
        m["plugin_usage"] = """{"va_r1m2":4}"""
        for ((k, v) in kv) m[k] = v
    }

    private class Upgraded(val m: Map<Fn, Engine>, val dev: DevSettings, val llmEnabled: Boolean)

    /** `MurmurApp.migrateFunctions` on [kv], checking nothing stored is lost or changed. */
    private fun upgrade(kv: MemKV, s: Settings = Settings(llmEnabled = true), setup: Functions.Setup = all): Upgraded {
        val before = HashMap(kv.m)
        val store = DevStore(kv, SecretVault("t", FakeVaultKeys()))
        var m = emptyMap<Fn, Engine>()
        store.migrateFunctions { d -> Functions.migrate(d, s, setup).also { m = it } }
        for ((k, v) in before) assertEquals("dev pref $k", v, kv.m[k])
        assertTrue("only functions* keys added", (kv.m.keys - before.keys).all { it.startsWith("functions") })
        val d = store.load()
        assertEquals(m, d.functions)
        // What the router gets parses and holds every function's choice (Off included).
        val sent = d.toRouterConfigJson().optJSONObject("functions")
        assertEquals((Fn.entries - Fn.CALLS).map { it.wire }.toSet(), sent?.keys()?.asSequence()?.toSet())
        return Upgraded(m, d, s.llmEnabled && Functions.phoneAiUsed(m))
    }

    private fun noOpenRouter(u: Upgraded) =
        assertFalse(u.m.toString(), u.m.containsValue(OPENROUTER) || u.dev.openRouterConsent.isNotEmpty())

    @Test fun everythingLocalStaysOnThePhone() {
        val u = upgrade(v1(
            "allow_server" to false, "allow_client" to true, "route_order" to "client,server,cloud",
            "cleanup_order" to "local,server,cloud", "cleanup_off" to "server,cloud", "allow_cloud_cleanup" to false,
            "command_route" to "local",
        ))
        assertEquals((Fn.entries - Fn.CALLS).associateWith { DEVICE }, u.m)
        assertTrue("the phone's AI model stays loaded", u.llmEnabled)
        noOpenRouter(u)
    }

    @Test fun yourServerAndOpenRouterWithConsent() {
        val u = upgrade(v1(
            "allow_server" to true, "allow_client" to true, "allow_cloud" to true, "route_order" to "server,cloud,client",
            "server.host" to "https://homebox.example.lan",
            "cleanup_order" to "cloud,server,local", "cleanup_off" to "local", "allow_cloud_cleanup" to true,
            "command_route" to "openrouter",
            "cloud" to CloudSettings(stt = SttSettings().withConsent(now), cleanup = CleanupSettings().withConsent(now)).toJson().toString(),
        ))
        assertEquals(SERVER, u.m[Fn.SPEECH])
        assertEquals(OPENROUTER, u.m[Fn.CLEANUP])
        assertEquals(OPENROUTER, u.m[Fn.TRANSLATE])
        assertEquals(OPENROUTER, u.m[Fn.COMMANDS])
        assertEquals("each function on OpenRouter keeps its consent", setOf(Fn.CLEANUP, Fn.TRANSLATE, Fn.COMMANDS), u.dev.openRouterConsent)
        assertFalse("no text function on the phone: its AI model unloads", u.llmEnabled)
    }

    @Test fun openRouterWithoutConsentOrKeyGetsNothing() {
        val prefs = arrayOf<Pair<String, Any>>(
            "allow_server" to true, "allow_client" to true, "allow_cloud" to true, "route_order" to "cloud,server,client",
            "server.host" to "https://homebox.example.lan",
            "cleanup_order" to "cloud,server,local", "allow_cloud_cleanup" to true, "command_route" to "openrouter",
        )
        val noConsent = upgrade(v1(*prefs))
        val withConsent = "cloud" to CloudSettings(stt = SttSettings().withConsent(now), cleanup = CleanupSettings().withConsent(now)).toJson().toString()
        val noKey = upgrade(v1(*prefs, withConsent), setup = all.copy(openRouterKey = false))
        for (u in listOf(noConsent, noKey)) {
            noOpenRouter(u)
            assertEquals(SERVER, u.m[Fn.SPEECH])
            assertEquals(SERVER, u.m[Fn.CLEANUP])
        }
        // Only OpenRouter was on for speech: Off, never OpenRouter unasked.
        val only = upgrade(v1("allow_server" to false, "allow_client" to false, "allow_cloud" to true, "route_order" to "cloud,server,client"))
        assertEquals(OFF, only.m[Fn.SPEECH])
        noOpenRouter(only)
    }

    @Test fun hebrewFollowsSpeechUnlessTheServerIsKnownNotToReadIt() {
        val server = arrayOf<Pair<String, Any>>(
            "allow_server" to true, "allow_client" to true, "route_order" to "server,client", "server.host" to "https://homebox.example.lan",
        )
        // At the upgrade's start no health report is in yet: Hebrew stays on the Murmur server, as the router sends it.
        assertEquals(SERVER, upgrade(v1(*server))[Fn.HEBREW_SPEECH])
        // Known: a server with a Hebrew model keeps it; one without (and the phone's Hebrew model) moves to the phone.
        assertEquals(SERVER, upgrade(v1(*server), setup = all.copy(serverHebrew = true)).m[Fn.HEBREW_SPEECH])
        assertEquals(DEVICE, upgrade(v1(*server), setup = all.copy(serverHebrew = false)).m[Fn.HEBREW_SPEECH])
    }

    private operator fun Upgraded.get(f: Fn) = m[f]

    @Test fun aFreshInstallStartsWithEveryFunctionSet() {
        val kv = MemKV()
        val store = DevStore(kv, SecretVault("t", FakeVaultKeys()))
        store.migrateFunctions { Functions.migrate(it, Settings(), Functions.Setup()) }
        val d = store.load()
        assertEquals((Fn.entries - Fn.CALLS).toSet(), d.functions.keys)
        assertEquals(DEVICE, d.functions[Fn.SPEECH])
        assertFalse(d.functions.containsValue(OPENROUTER))
        JSONObject(d.toRouterConfigJson().toString()) // the router's config builds
    }

    @Test fun whatsNewShowsOnlyAfterAnUpgrade() {
        val fresh = MemKV()
        WhatsNew.mark(fresh, empty = fresh.m.isEmpty())
        assertFalse(WhatsNew.pending(fresh))
        val upgraded = MemKV().apply { m["language"] = "en"; m["carousel_order"] = "read_aloud\ncommand" }
        WhatsNew.mark(upgraded, empty = upgraded.m.isEmpty())
        assertTrue(WhatsNew.pending(upgraded))
        WhatsNew.seen(upgraded)
        WhatsNew.mark(upgraded, empty = false) // the next start
        assertFalse("shown once", WhatsNew.pending(upgraded))
        assertFalse("a backup never carries it", Backup.exportable(Backup.SETTINGS_PREFS, WhatsNew.PENDING))
    }
}
