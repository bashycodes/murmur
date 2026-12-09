package dev.murmur.data

import dev.murmur.data.DevSettingsForm.Field
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** §5 Developer settings: validation, defaults, persistence. */
class DevSettingsTest {
    private fun form(f: DevSettingsForm.Input.() -> DevSettingsForm.Input = { this }) =
        DevSettingsForm.validate(DevSettingsForm.Input.of(DevSettings.defaults()).f())

    // ---- host / port (twin of murmur_router::net::validate_host's table) ----

    /** Debug-log `route_order` = the engines the router tries, in order. */
    @Test fun routeOrderWireListsTheEnabledRoutesInOrder() {
        val d = DevSettings.defaults().copy(allowServer = true, allowClient = true, host = "100.64.0.10")
        assertEquals("server,client", d.routeOrderWire())
        assertEquals("client,server", d.copy(routeOrder = listOf(DevSettings.Route.CLIENT, DevSettings.Route.SERVER)).routeOrderWire())
        assertEquals("client", d.copy(allowServer = false).routeOrderWire())
        assertEquals("", d.copy(allowServer = false, allowClient = false).routeOrderWire())
    }

    /** D113: Automatic sends no language when the dictation is expected off the phone. */
    @Test fun expectedRouteIsTheFirstUsableOne() {
        val d = DevSettings.defaults().copy(allowServer = true, allowClient = true, host = "100.64.0.10")
        assertEquals(DevSettings.Route.SERVER, d.expectedRoute())
        assertEquals("server breaker open", DevSettings.Route.CLIENT, d.expectedRoute(serverOpen = true))
        assertEquals("no server set up", DevSettings.Route.CLIENT, d.copy(host = "").expectedRoute())
        assertEquals("phone first", DevSettings.Route.CLIENT, d.copy(routeOrder = listOf(DevSettings.Route.CLIENT, DevSettings.Route.SERVER)).expectedRoute())
        assertNull(d.copy(allowServer = false, allowClient = false).expectedRoute())
    }

    @Test fun validHosts() {
        for (h in listOf("192.168.1.2", "0.0.0.0", "desktop", "box.tail1.ts.net", "::1", "[fd7a:115c:a1e0::1]", "a-b.example.com", "fe80::1", "::ffff:192.168.1.1", "1::", "2001:db8:0:0:0:0:2:1")) {
            assertTrue(h, HostRules.validate(h).isSuccess)
        }
        assertEquals("::1", HostRules.validate(" [::1] ").getOrThrow())
        assertEquals("100.64.0.10", HostRules.validate(" 100.64.0.10 ").getOrThrow())
    }

    @Test fun invalidHosts() {
        for (h in listOf("", "ftp://x", "https://", "wss://x/y", "x/y", "a b", "192.168.01.2", "256.1.1.1", "1.2.3", "host:7313", "-a.com", "a-.com", "a..b", "a_b.com", "[desktop]",
            "1.2.3.4.5", "::1::", "12345::", "fe80::1%wlan0", ":::", "1:2:3:4:5:6:7:8:9", "a".repeat(64), List(5) { "a".repeat(60) }.joinToString(".") + ".com")) {
            assertTrue("'$h' should be invalid", HostRules.validate(h).isFailure)
        }
    }

    @Test fun portMustBe1To65535() {
        for (p in listOf("0", "65536", "-1", "abc", "", "1.5")) assertTrue(p, Field.PORT in form { copy(port = p) }.errors)
        for (p in listOf("1", "7313", "65535", " 443 ")) assertTrue(p, form { copy(port = p) }.canSave)
        assertEquals(443, form { copy(port = " 443 ") }.settings!!.port)
    }

    @Test fun invalidHostBlocksSaveWithInlineError() {
        val r = form { copy(host = "http://10.0.0.2/api") }
        assertFalse(r.canSave)
        assertNull(r.settings)
        assertEquals("enter the host only: https:// or http:// in front is fine, no path", r.errors[Field.HOST])
    }

    @Test fun ipv6IsStoredWithoutBrackets() = assertEquals("fd7a:115c:a1e0::5", form { copy(host = "[fd7a:115c:a1e0::5]") }.settings!!.host)

    // ---- TLS / pin / token / timeouts ----

    /** The Host field's scheme sets TLS (any case); the router still gets the bare host and a `tls` bool. */
    @Test fun tlsFollowsTheHostScheme() {
        for ((typed, stored, tls) in listOf(
            Triple("https://box.example.com", "https://box.example.com", true),
            Triple("WSS://203.0.113.5", "wss://203.0.113.5", true),
            Triple("Https://[2001:db8::1]/", "https://[2001:db8::1]", true),
            Triple("http://homeserver", "http://homeserver", false),
            Triple("ws://100.64.0.10", "ws://100.64.0.10", false),
            Triple("100.64.0.10", "100.64.0.10", false),
        )) {
            val s = form { copy(host = typed) }.settings!!
            assertEquals(typed, stored, s.host)
            assertEquals(typed, tls, s.tls)
            assertEquals(typed, tls, HostRules.tls(typed))
            val wire = org.json.JSONObject(s.routerConfig()).getJSONObject("server")
            assertEquals(typed, HostRules.bare(HostRules.withoutScheme(typed).removeSuffix("/")), wire.getString("host"))
            assertEquals(typed, tls, wire.getBoolean("tls"))
        }
    }

    /** D111: plain ws:// to any address, public ones included; TLS only with a TLS scheme. */
    @Test fun publicHostKeepsTlsOff() {
        for (h in listOf("murmur.example.com", "203.0.113.5", "2001:db8::1", "100.64.0.10")) {
            val r = form { copy(allowServer = true, host = h, token = "x".repeat(16)) }
            assertTrue(h, r.canSave)
            assertFalse(h, r.settings!!.tls)
            assertTrue(h, DevSettingsForm.PLAINTEXT in r.warnings)
            val wire = org.json.JSONObject(r.settings!!.routerConfig()).getJSONObject("server")
            assertFalse(h, wire.getBoolean("tls"))
        }
        assertTrue("TLS still works", form { copy(host = "https://203.0.113.5") }.settings!!.tls)
        assertFalse(DevSettingsForm.PLAINTEXT in form { copy(allowServer = true, host = "https://203.0.113.5") }.warnings)
    }

    /** Old prefs with a stray `server.allow_plaintext` key (D100's name) still load; the key is ignored. */
    @Test fun oldPrefsWithAllowPlaintextStillLoad() {
        val kv = MemKV()
        kv.edit {
            putString("server.host", "203.0.113.5")
            putBoolean("server.tls", false)
            putBoolean("server.allow_plaintext", true)
        }
        val s = DevStore(kv, SecretVault("t", FakeVaultKeys())).load()
        assertEquals("203.0.113.5", s.host)
        assertFalse(s.tls)
        assertFalse(s.effective().tls)
    }

    @Test fun pinIsEmptyOr64HexColonsStripped() {
        val hex = "3F:2A" + "9c0b7e4d1f6a8b5c2e9d0a7f4b1c6e3d8a5f2b9c0e7d4a1f6b3c8e5d2a9f"
        val ok = form { copy(host = "wss://10.0.0.2", pin = hex) }
        assertEquals("3f2a9c0b7e4d1f6a8b5c2e9d0a7f4b1c6e3d8a5f2b9c0e7d4a1f6b3c8e5d2a9f", ok.settings!!.tlsPinSha256)
        assertTrue(Field.PIN in form { copy(host = "https://h", pin = "abc") }.errors)
        assertTrue(Field.PIN in form { copy(host = "https://h", pin = "z".repeat(64)) }.errors)
        assertEquals("pin only applies with TLS", "", form { copy(host = "http://h", pin = hex) }.settings!!.tlsPinSha256)
    }

    @Test fun tokenEmptyOrAtLeast16() {
        assertTrue(form { copy(token = "") }.canSave)
        assertTrue(Field.TOKEN in form { copy(token = "short-token") }.errors)
        assertTrue(form { copy(token = "0123456789abcdef") }.canSave)
    }

    @Test fun timeoutRanges() {
        assertTrue(Field.CONNECT_TIMEOUT in form { copy(connectTimeoutMs = "99") }.errors)
        assertTrue(Field.CONNECT_TIMEOUT in form { copy(connectTimeoutMs = "10001") }.errors)
        assertTrue(Field.COMMIT_TIMEOUT in form { copy(commitTimeoutBaseMs = "499") }.errors)
        assertTrue(Field.COMMIT_TIMEOUT in form { copy(commitTimeoutBaseMs = "60001") }.errors)
        assertTrue(form { copy(connectTimeoutMs = "100", commitTimeoutBaseMs = "60000") }.canSave)
    }

    /** The health cache is no longer a setting: always 30 s, whatever an old build stored. */
    @Test fun healthTtlIsAlways30() {
        val kv = MemKV()
        kv.edit { putString("server.host", "203.0.113.5"); putLong("server.health_ttl_s", 120) }
        val s = DevStore(kv, RotBox).load()
        assertEquals(30L, org.json.JSONObject(s.routerConfig()).getJSONObject("server").getLong("health_ttl_s"))
        assertFalse("the old key is dropped", kv.contains("server.health_ttl_s"))
    }

    // ---- toggles ----

    @Test fun defaultsTurnServerAndClientOn() {
        assertEquals(DevSettings(allowServer = true, allowClient = true), DevSettings.defaults())
    }

    @Test fun bothOffIsSavableButFlaggedClearly() {
        val r = form { copy(allowServer = false, allowClient = false) }
        assertTrue(r.canSave)
        assertTrue(r.settings!!.bothOff)
        assertTrue(DevSettingsForm.BOTH_OFF in r.warnings)
    }

    @Test fun serverOnWithoutHostWarnsNotConfigured() {
        assertTrue(DevSettingsForm.NO_HOST in form { copy(host = "") }.warnings)
    }

    @Test fun toStringNeverLeaksTheToken() {
        val s = DevSettings(allowServer = true, allowClient = true, token = "super-secret-token-123")
        assertFalse(s.toString().contains("super-secret"))
    }

    // ---- persistence ----

    private class MemKV : KeyValue {
        val m = HashMap<String, Any?>()
        override fun getString(k: String) = m[k] as String?
        override fun getBoolean(k: String, d: Boolean) = m[k] as Boolean? ?: d
        override fun getLong(k: String, d: Long) = m[k] as Long? ?: d
        override fun getInt(k: String, d: Int) = m[k] as Int? ?: d
        override fun contains(k: String) = k in m
        override fun edit(block: KeyValue.Editor.() -> Unit) = object : KeyValue.Editor {
            override fun putString(k: String, v: String?) { if (v == null) m.remove(k) else m[k] = v }
            override fun putBoolean(k: String, v: Boolean) { m[k] = v }
            override fun putLong(k: String, v: Long) { m[k] = v }
            override fun putInt(k: String, v: Int) { m[k] = v }
            override fun remove(k: String) { m.remove(k) }
            override fun clear() = m.clear()
        }.block()
    }

    /** Reversible stand-in for the Keystore box; proves only ciphertext is stored. */
    private object RotBox : SecretBox {
        override fun seal(plain: String) = "sealed:" + plain.reversed()
        override fun open(sealed: String) = sealed.removePrefix("sealed:").reversed().takeIf { sealed.startsWith("sealed:") }
    }

    @Test fun storeRoundTripsEveryFieldAndSealsTheToken() {
        val kv = MemKV()
        val store = DevStore(kv, RotBox)
        assertEquals(DevSettings.defaults(), store.load())
        val s = DevSettings(
            allowServer = true, allowClient = false, routeOrder = DevSettings.orderFor(DevSettings.Prefer.CLIENT), host = "wss://[fd7a:115c:a1e0::5]", port = 9000,
            tlsPinSha256 = "a".repeat(64), token = "0123456789abcdef-tok", connectTimeoutMs = 1200,
            commitTimeoutBaseMs = 5000, keepLocalWarm = false,
        )
        store.save(s)
        assertEquals(s, store.load())
        assertFalse("plain token never stored", kv.m.values.any { it == "0123456789abcdef-tok" })
        assertTrue(kv.m["server.token_sealed"].toString().startsWith("sealed:"))
        store.save(s.copy(token = ""))
        assertFalse("clearing the token removes the ciphertext", kv.contains("server.token_sealed"))
    }

    /** D126: old prefs (no key) keep today's route; a choice persists, survives the Developer form, and the default removes the key. */
    @Test fun commandRouteDefaultsToCleanupAndPersists() {
        val kv = MemKV()
        kv.edit { putString("server.host", "203.0.113.5") }
        val store = DevStore(kv, RotBox)
        assertEquals(DevSettings.CommandRoute.CLEANUP, store.load().commandRoute)
        assertFalse(store.load().toRouterConfigJson().has("command_route"))
        store.saveCommandRoute(DevSettings.CommandRoute.OWN_SERVER)
        assertEquals("own_server", kv.m[DevStore.COMMAND_ROUTE])
        val s = store.load()
        assertEquals(DevSettings.CommandRoute.OWN_SERVER, s.commandRoute)
        assertEquals("own_server", org.json.JSONObject(s.routerConfig()).getString("command_route"))
        // D173: the router names Hebrew speech for a Hebrew dictation's failure; the fixtures' shape stays.
        assertTrue(org.json.JSONObject(s.routerConfig()).getBoolean("hebrew_speech"))
        assertFalse(s.toRouterConfigJson().has("hebrew_speech"))
        // The Developer page's Save rewrites every field: the route passes through it.
        store.save(DevSettingsForm.validate(DevSettingsForm.Input.of(s)).settings!!)
        assertEquals(DevSettings.CommandRoute.OWN_SERVER, store.load().commandRoute)
        store.saveCommandRoute(DevSettings.CommandRoute.CLEANUP)
        assertFalse(kv.contains(DevStore.COMMAND_ROUTE))
        // A newer build's value reads as the default.
        kv.edit { putString(DevStore.COMMAND_ROUTE, "robot") }
        assertEquals(DevSettings.CommandRoute.CLEANUP, store.load().commandRoute)
    }

    /** D126: OpenRouter only with its cleanup consent; the own AI server and the rest need none (D121). */
    @Test fun commandRouteOpenRouterNeedsItsConsent() {
        val d = DevSettings.defaults()
        assertEquals(DevSettings.COMMAND_OPENROUTER_NO_CONSENT, d.commandRouteRefusal(DevSettings.CommandRoute.OPENROUTER))
        for (r in listOf(DevSettings.CommandRoute.CLEANUP, DevSettings.CommandRoute.OWN_SERVER, DevSettings.CommandRoute.LOCAL)) {
            assertNull(r.wire, d.commandRouteRefusal(r))
        }
        val consented = d.copy(cloud = CloudSettings(cleanup = CleanupSettings().withConsent(1_792_540_900_000)))
        assertNull(consented.commandRouteRefusal(DevSettings.CommandRoute.OPENROUTER))
    }

    /** The "Use TLS" switch moves into the host's scheme, once; the other removed settings' keys go. */
    @Test fun tlsSwitchMigratesToTheHostScheme() {
        fun load(host: String?, tls: Boolean?): Pair<DevSettings, MemKV> {
            val kv = MemKV()
            kv.edit {
                host?.let { putString("server.host", it) }
                tls?.let { putBoolean("server.tls", it) }
                putString("parakeet_decoding", "beam"); putBoolean("show_engine_badge", true)
            }
            return DevStore(kv, RotBox).load() to kv
        }
        val (on, kv) = load("203.0.113.5", true)
        assertEquals("wss://203.0.113.5", on.host); assertTrue(on.tls)
        for (k in listOf("server.tls", "parakeet_decoding", "show_engine_badge")) assertFalse(k, kv.contains(k))
        assertEquals("wss://[2001:db8::1]", load("2001:db8::1", true).first.host)
        assertEquals("off stays bare (plain)", "203.0.113.5", load("203.0.113.5", false).first.host)
        assertEquals("a scheme is kept", "http://203.0.113.5", load("http://203.0.113.5", true).first.host)
        assertEquals("no host stays empty", "", load(null, true).first.host)
        // Idempotent: a later stray `server.tls` (or a second load) changes nothing.
        kv.edit { putString("server.host", "homeserver"); putBoolean("server.tls", true) }
        assertEquals("homeserver", DevStore(kv, RotBox).load().host)
        assertEquals("homeserver", DevStore(kv, RotBox).load().host)
    }

    @Test fun debugLogDefaultsOffAndPersists() {
        val kv = MemKV()
        val store = DevStore(kv, RotBox)
        assertFalse(store.debugLog)
        store.debugLog = true
        assertTrue(DevStore(kv, RotBox).debugLog)
        store.save(DevSettings.defaults())
        assertTrue("a settings save leaves the toggle alone", store.debugLog)
        store.reset()
        assertFalse("reset to defaults turns it off", store.debugLog)
    }

    @Test fun unreadableTokenLoadsAsEmpty() {
        val kv = MemKV().apply { m["server.token_sealed"] = "garbage" }
        assertEquals("", DevStore(kv, RotBox).load().token)
    }

    @Test fun routeOrderDrivesPreferAndToleratesUnknownRoutes() {
        assertEquals(DevSettings.Prefer.SERVER, DevSettings(true, true).prefer)
        assertEquals(DevSettings.Prefer.CLIENT, DevSettings(true, true, routeOrder = DevSettings.orderFor(DevSettings.Prefer.CLIENT)).prefer)
        assertEquals(listOf(DevSettings.Route.CLIENT, DevSettings.Route.SERVER), DevSettings.parseOrder("cloud_openai,client"))
        assertEquals(DevSettings.DEFAULT_ORDER, DevSettings.parseOrder(null))
    }

    // ---- D24 connect timeout ----

    @Test fun connectTimeoutDefaultIs2500AndAStored800Migrates() {
        assertEquals(2500L, DevSettings(allowServer = true, allowClient = true).connectTimeoutMs)
        assertEquals(2500L, DevSettings.migrateConnectTimeout(null, migrated = false))
        assertEquals("old default", 2500L, DevSettings.migrateConnectTimeout(800, migrated = false))
        assertEquals("user value", 1200L, DevSettings.migrateConnectTimeout(1200, migrated = false))
        assertEquals("800 chosen after the migration", 800L, DevSettings.migrateConnectTimeout(800, migrated = true))
        val kv = MemKV().apply { m["server.connect_timeout_ms"] = 800L }
        val store = DevStore(kv, RotBox)
        assertEquals(2500L, store.load().connectTimeoutMs)
        assertEquals("written back once", 2500L, kv.m["server.connect_timeout_ms"])
        store.save(store.load().copy(connectTimeoutMs = 800))
        assertEquals("a deliberate 800 survives", 800L, store.load().connectTimeoutMs)
    }
}
