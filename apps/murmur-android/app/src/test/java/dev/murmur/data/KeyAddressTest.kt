package dev.murmur.data

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** D228: a saved key goes only to the server it was saved for, whatever the settings say. */
class KeyAddressTest {
    private val check = LiteLLM.check
    private val kv = MemKV()
    private val vault = object : VaultKeys {
        val real = FakeVaultKeys()
        var broken = false
        override fun key(alias: String) = if (broken) error("keystore") else real.key(alias)
        override fun delete(alias: String) = real.delete(alias)
    }
    private val store = DevStore(kv, SecretVault("t", vault))
    private val keys = CloudKeyStore(kv) { SecretVault(SecretVault.cloudAlias(it), vault) }
    private val aiKey = CloudKeyStore.PREFIX + LiteLLM.ID

    @Before fun setUp() = FakeCustomAddress.install()
    @After fun tearDown() { LiteLLM.check = check }

    private fun at(url: String, consent: Boolean = true) = store.save(
        CloudPage.withCustom(store.load()) { copy(baseUrl = url).let { if (consent) it.withConsent(5) else it.copy(consentHost = "", consentAtMs = 0) } },
    )
    private fun allowed() = store.load().cloud.customCleanup.consentOk
    /** As a version before D228 stored it: no address. */
    private fun old(k: String) { kv.m[k] = (kv.m[k] as String).substringBefore('\n') }

    private fun table(list: String) = org.json.JSONObject(javaClass.classLoader!!.getResource("rules/key_addresses.json")!!.readText()).getJSONArray(list).let { t -> List(t.length(), t::getJSONArray) }

    /** The same table as Rust's `key_may_go` and `same_server`; its other AI rows need the real library ([dev.murmur.core.KeyAddressHostTest]). */
    @Test fun bothRulesAnswerTheTableTheRustOnesDo() {
        for (r in table("ai_server")) assertEquals(r.toString(), r.getBoolean(2), LiteLLM.keyMayGo(r.getString(0), r.getString(1)))
        for (r in table("murmur_server")) {
            val saved = HostRules.validate(r.getString(0)).getOrThrow()
            val goes = HostRules.validate(r.getString(2)).getOrNull()?.let { HostRules.sameServer(it, r.getInt(3), saved, r.getInt(1)) } ?: false
            assertEquals(r.toString(), r.getBoolean(4), goes)
        }
    }

    @Test fun anAiKeyGoesToItsOwnServerInAnySpelling() {
        val saved = "http://10.0.0.5:4000/v1"
        keys.set(LiteLLM.ID, "sk-LEAKCHECK", saved)
        // The path and port are the person's to change there (D52), and https:// may be added.
        for (same in listOf(saved, "http://10.0.0.5:4000", "http://10.0.0.5:4000/v1/", "HTTP://10.0.0.5/v1", "https://10.0.0.5:4443")) {
            at(same); assertTrue(same, allowed()); assertFalse(same, keys.aiKeyElsewhere(same))
            at(same, consent = false); assertTrue("$same: the key's address is the consent", allowed())
        }
        for (other in listOf("http://10.0.0.6:4000/v1", "http://ai.example.lan:4000/v1", "http://10.0.0.5.example.com/v1")) {
            at(other); assertFalse(other, allowed()); assertTrue(other, keys.aiKeyElsewhere(other))
        }
        keys.set(LiteLLM.ID, "sk-LEAKCHECK", "https://AI.example.lan/v1")
        at("https://ai.example.lan:443"); assertTrue(allowed())
        at("http://ai.example.lan"); assertFalse("not without https", allowed())
        at("")
        assertFalse(allowed())
    }

    @Test fun aMurmurKeyGoesToItsOwnServerInAnySpelling() {
        val token = "LEAKCHECK-token-1"
        fun saved(host: String) = store.save(store.load().copy(host = host, port = 8765, token = token))
        fun shown(host: String, port: Long = 8765): String { kv.m["server.host"] = host; kv.m["server.port"] = port; return store.load().token }
        saved("Desktop.example.com")
        for (same in listOf("Desktop.example.com", "desktop.example.com", "wss://desktop.example.com")) assertEquals(same, token, shown(same))
        assertEquals("", shown("other.example.com"))
        assertEquals("another port is another server", "", shown("desktop.example.com", 8766))
        saved("wss://desktop.example.com")
        assertEquals("not without TLS", "", shown("desktop.example.com"))
        saved("fd00::5")
        assertEquals(token, shown("wss://[FD00::5]"))
    }

    /** Settings saved from any page keep a key that isn't for the server shown there; a typed one replaces it. */
    @Test fun aHiddenMurmurKeyIsKeptUntilAnotherIsTyped() {
        store.save(store.load().copy(host = "192.0.2.2", token = "LEAKCHECK-token-1"))
        kv.m["server.host"] = "192.0.2.1"
        store.save(store.load().copy(keepLocalWarm = false))
        kv.m["server.host"] = "192.0.2.2"
        assertEquals("LEAKCHECK-token-1", store.load().token)
        kv.m["server.host"] = "192.0.2.1"
        store.save(store.load().copy(token = "LEAKCHECK-token-2"))
        assertEquals("LEAKCHECK-token-2", store.load().token)
        store.save(store.load().copy(token = ""))
        assertFalse("cleared by the person", kv.contains("server.token_sealed"))
    }

    @Test fun oldKeysAreBoundOnceToTheServersSetUpNow() {
        store.save(store.load().copy(host = "192.0.2.2", token = "LEAKCHECK-token-1"))
        keys.set(LiteLLM.ID, "sk-LEAKCHECK"); at("https://ai.example.com/v1")
        old("server.token_sealed"); old(aiKey)
        store.bindOldKeys()
        assertEquals("LEAKCHECK-token-1" to true, store.load().token to allowed())
        // Later starts change nothing, whatever is set up then.
        at("https://other.example.com/v1"); kv.m["server.host"] = "192.0.2.1"
        store.bindOldKeys()
        assertEquals("" to false, store.load().token to allowed())
        at("https://ai.example.com/v1", consent = false); assertTrue(allowed())
    }

    /** Without that server's consent the old key was not used there either: it stays for no server. */
    @Test fun anOldAiKeyWithoutConsentIsBoundToNoServer() {
        keys.set(LiteLLM.ID, "sk-LEAKCHECK"); old(aiKey)
        at("https://ai.example.com/v1", consent = false)
        store.bindOldKeys()
        at("https://ai.example.com/v1"); assertFalse(allowed())
        assertEquals("not lost", "sk-LEAKCHECK", keys.get(LiteLLM.ID))
    }

    /** The native library can't be asked: nothing is decided, and the next start does it. */
    @Test fun anOldAiKeyWaitsWhenItsAddressCantBeRead() {
        keys.set(LiteLLM.ID, "sk-LEAKCHECK"); at("https://ai.example.com/v1"); old(aiKey)
        LiteLLM.check = CustomAddressCheck { _, _ -> CustomAddress(error = "unavailable") }
        store.bindOldKeys()
        FakeCustomAddress.install()
        store.bindOldKeys()
        assertTrue(allowed())
    }

    @Test fun aKeyThatCantBeStoredLeavesTheOldOneWithItsServer() {
        keys.set(LiteLLM.ID, "sk-LEAKCHECK-old", "https://ai.example.com/v1"); at("https://ai.example.com/v1")
        vault.broken = true
        assertThrows(Exception::class.java) { keys.set(LiteLLM.ID, "sk-LEAKCHECK-new", "https://other.example.com/v1") }
        vault.broken = false
        assertEquals("sk-LEAKCHECK-old" to "https://ai.example.com/v1", keys.saved(LiteLLM.ID)!!.run { key to address })
        assertTrue(allowed())
    }

    /** Each key has its own entry: neither can be read as the other's. */
    @Test fun theOpenRouterKeyAndTheAiServersStayApart() {
        keys.set(OpenRouter.ID, "sk-or-LEAKCHECK"); keys.set(LiteLLM.ID, "sk-LEAKCHECK", "https://ai.example.com/v1")
        assertEquals("sk-or-LEAKCHECK" to "sk-LEAKCHECK", keys.get(OpenRouter.ID) to keys.get(LiteLLM.ID))
        keys.remove(LiteLLM.ID)
        assertTrue(keys.has(OpenRouter.ID)); assertFalse(keys.aiKeyElsewhere("https://openrouter.ai/api/v1"))
    }
}
