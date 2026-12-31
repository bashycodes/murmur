package dev.murmur.core

import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.CloudPage
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.LiteLLM
import dev.murmur.data.RouterOpener
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

/** D228 through the real native library (tools/host_cloud/run.sh): what an AI server on this machine really gets. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class KeyAddressHostTest {
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())
    private val ai = ServerSocket(0, 50, InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)))
    /** Each request's Authorization header; "" = none. */
    private val got = CopyOnWriteArrayList<String>()

    @Before fun setUp() {
        assumeTrue("host murmur-ffi not built", System.getProperty("murmur.jniReal") == "1")
        assumeTrue("host murmur-ffi built without feature cloud", NativeMurmurCore.cloudCapabilities().cloud)
        FakeAndroidKeystore.install()
        thread(isDaemon = true) {
            while (true) runCatching { ai.accept() }.getOrElse { return@thread }.use { s ->
                val head = s.getInputStream().bufferedReader().lineSequence().takeWhile { it.isNotEmpty() }.toList()
                got += head.firstOrNull { it.startsWith("authorization:", ignoreCase = true) }?.substringAfter(':')?.trim().orEmpty()
                s.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"data\":[]}".toByteArray())
            }
        }
    }

    @After fun tearDown() { ai.close(); FakeAndroidKeystore.remove() }

    private fun useAiServer(url: String, key: String) {
        app.cloudKeys.set(LiteLLM.ID, key, url)
        app.dev.save(CloudPage.withCustom(app.dev.load().copy(allowServer = true, allowClient = false, host = "127.0.0.1", port = 9)) { copy(baseUrl = url, model = "example-chat").withConsent(5) })
    }

    /** The table Rust's `key_may_go` answers, with the addresses read as on a phone. */
    @Test fun theAddressRuleIsTheRouters() {
        val t = org.json.JSONObject(javaClass.classLoader!!.getResource("rules/key_addresses.json")!!.readText())
        for (list in listOf("ai_server", "ai_server_canonical_host")) t.getJSONArray(list).let { l -> List(l.length(), l::getJSONArray) }
            .forEach { r -> assertEquals(r.toString(), r.getBoolean(2), LiteLLM.keyMayGo(r.getString(0), r.getString(1))) }
    }

    /** The load read the settings, then took its time; the AI server and its key changed before it read the key. */
    @Test fun aServerAndKeyChangedDuringALoadStayTogether() {
        val (old, new) = listOf("http://localhost", "http://127.0.0.1").map { "$it:${ai.localPort}/v1" }
        useAiServer(old, "sk-LEAKCHECK-old")
        val h = EngineHolder(app, opener = RouterOpener { json, local ->
            useAiServer(new, "sk-LEAKCHECK-new")
            NativeMurmurCore.routerOpener.open(json, local)
        })
        h.ensureLoaded()
        val end = System.currentTimeMillis() + 10_000
        while (h.state.value !is EngineHolder.State.Ready) {
            if (System.currentTimeMillis() > end) throw AssertionError("not loaded: ${h.state.value}")
            Thread.sleep(10)
        }
        assertEquals(null, h.router()!!.customCleanupModels(old, null).error)
        assertEquals(null, h.router()!!.customCleanupModels(new, null).error)
        assertEquals("the old server, then the key's own", listOf("", "Bearer sk-LEAKCHECK-new"), got.toList())
    }

    /** D265: Connect and the quiet check with a saved key load no engine, and no other server gets the key. */
    @Test fun aSavedKeyIsCheckedWithoutTheEngine() {
        val (other, own) = listOf("http://localhost", "http://127.0.0.1").map { "$it:${ai.localPort}/v1" }
        useAiServer(own, "sk-LEAKCHECK-own")
        val h = EngineHolder(app)
        for (url in listOf(own, other)) assertEquals(null, h.customCleanupModels(url, null).error)
        assertEquals(null, h.customCleanupModels(other, "sk-LEAKCHECK-typed").error)
        assertEquals(listOf("Bearer sk-LEAKCHECK-own", "", "Bearer sk-LEAKCHECK-typed"), got.toList())
        assertEquals(EngineHolder.State.NotLoaded, h.state.value)
    }
}
