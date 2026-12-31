package dev.murmur.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File

/**
 * Runs only with `-Pmurmur.jniLibDir=…` (tools/host_cloud/run.sh): loads a host x86_64
 * build of the REAL crates/murmur-ffi (not the C stub) through the shipped [NativeMurmurCore]
 * binding and [CoreJson] payloads, with a mock engine. With models: [NativeMurmurCoreModelHostTest].
 */
class NativeMurmurCoreHostTest {
    private fun requireLib() = assumeTrue("host murmur-ffi not built", System.getProperty("murmur.jniReal") == "1")

    @Test fun mockEngineRoundTripsThroughRealCore() {
        requireLib()
        val lib = NativeMurmurCore.loadLibrary()
        assertTrue(lib.toString(), lib is NativeMurmurCore.LibraryState.Loaded)
        assertTrue((lib as NativeMurmurCore.LibraryState.Loaded).version.startsWith("murmur-ffi "))
        val core = NativeMurmurCore.loadModels(ModelConfig(asrPath = "", mockText = "hello btw", threads = 2))
        core.startSession(
            SessionConfig(languages = listOf("en"), dictionary = listOf(DictEntry("btw", "by the way"))),
        )
        assertTrue(core.pushAudio(sine(16_000), 16_000))
        core.setContext(FieldContext(appId = "com.whatsapp", appCategory = "personal_chat"))
        val r = core.commit()
        assertEquals(r.toString(), CommitStatus.RAW_TRANSCRIPT, r.status)
        assertTrue(r.finalText, r.finalText.contains("by the way"))
        assertEquals(1000L, r.timings.audioMs)
        assertEquals(listOf(LearnCandidate("tailskale", "Tailscale", looksLikeName = true)), core.learnEdit("ask tailskale now", "ask Tailscale now"))
        // Bad session JSON can't happen from CoreJson, but a core-side rejection must surface as CoreException.
        core.cancel()
        assertFalse(core.pushAudio(ShortArray(10), 10))
        core.unload()
        assertEquals(CommitStatus.ERROR, core.commit().status)
    }

    /**
     * D17: the shell's real engine assembly (EngineRoute → nativeLoadModels → nativeOpenRouter)
     * against the host library: the session goes through the router and
     * the result carries `route`; both-off and bad configs come back as typed errors.
     * With `-Pmurmur.server=host:port[/token]` (a running murmur-server) the server route is used.
     */
    @Test fun routerRoundTripThroughTheShellsAssembly() {
        requireLib()
        val caps = NativeMurmurCore.capabilities()!!
        assertEquals(1, caps.proto)
        val loader = MurmurCoreLoader { NativeMurmurCore.loadModels(it.copy(mockText = "hello btw")) }
        val plan = dev.murmur.data.EnginePlan.Plan.Native(ModelConfig(asrPath = "", threads = 2), dev.murmur.data.EnginePlan.LlmStatus.Off)
        val server = System.getProperty("murmur.server")?.takeIf { it.isNotBlank() }
        val dev0 = dev.murmur.data.DevSettings(allowServer = server != null && caps.remote, allowClient = true)
        val dev1 = if (server == null) dev0 else dev0.copy(
            host = server.substringBefore('/').substringBeforeLast(':'), port = server.substringBefore('/').substringAfterLast(':').toInt(),
            token = server.substringAfter('/', ""),
        )
        val routed = dev.murmur.data.EngineRoute.plan(plan, dev1) as dev.murmur.data.EngineRoute.Plan.Routed
        val a = dev.murmur.data.EngineRoute.assemble(routed, loader, NativeMurmurCore.routerOpener)
        val r = a.core as NativeMurmurCore
        assertTrue(r.isRouter)
        r.startSession(SessionConfig(languages = listOf("en"), dictionary = listOf(DictEntry("btw", "by the way"))))
        assertTrue(r.pushAudio(sine(16_000), 16_000))
        val res = r.commit()
        assertEquals(res.toString(), CommitStatus.RAW_TRANSCRIPT, res.status)
        assertEquals(listOf(PasteSegment.Text("hello by the way ")), res.pastePlan())
        assertEquals(if (server != null && caps.remote) "remote" else "local", res.route!!.engine)
        assertEquals(res.route, r.routeStatus().last)
        // Settings change in place, then a bad one is refused with its kind.
        r.updateRouter(dev1.copy(routeOrder = dev.murmur.data.DevSettings.orderFor(dev.murmur.data.DevSettings.Prefer.CLIENT)).toRouterConfigJson().toString())
        val bad = runCatching { r.updateRouter("""{"server":{"port":0}}""") }.exceptionOrNull() as CoreException
        assertEquals("bad_config", bad.kind)
        r.resetCircuit()
        r.unload()
        // Both routes off: a typed error before any session.
        val off = runCatching { NativeMurmurCore.routerOpener.open("""{"allow_server":false,"allow_client":false}""", null) }.exceptionOrNull() as CoreException
        assertEquals("no_engine_enabled", off.kind)
        assertTrue(RouterErrors.userMessage(off.kind, off.message!!).startsWith("Dictation disabled"))
        // Test connection to a closed port: never throws.
        val h = NativeMurmurCore.probeServer("""{"host":"127.0.0.1","port":9,"connect_timeout_ms":300}""")
        assertFalse(h.ok)
        assertEquals(if (caps.remote) "connect_failed" else "server_not_configured", h.error)
        if (server != null) {
            val ok = NativeMurmurCore.probeServer(dev1.toServerConfigJson().toString())
            assertTrue(ok.toString(), ok.ok)
            println("HOST-ROUTER probe: ${DevText.probe(ok)}")
        }
    }

    @Test fun missingModelSurfacesCoreError() {
        requireLib()
        val e = runCatching { NativeMurmurCore.loadModels(ModelConfig(asrPath = "/nonexistent/ggml.bin")) }.exceptionOrNull()
        assertTrue(e.toString(), e is CoreException && !e.message.isNullOrBlank())
    }

    @Test fun missingPluginFallsBackToAsrOnlyThroughEnginePlan() {
        requireLib()
        val model = File.createTempFile("model", ".gguf").apply { deleteOnExit() }.path // the plugin fails before it is read
        val plan = dev.murmur.data.EnginePlan.Plan.Native(
            ModelConfig(asrPath = "", mockText = "hello", llmPath = model, llmLib = "/nonexistent/libmurmur_llm.so", threads = 2),
            dev.murmur.data.EnginePlan.LlmStatus.Loaded(File(model).name),
        )
        val r = dev.murmur.data.EnginePlan.load(plan, NativeMurmurCore)
        assertTrue(r.toString(), r.core != null && r.llm is dev.murmur.data.EnginePlan.LlmStatus.Failed)
        assertTrue(r.llm.toString(), "/nonexistent/libmurmur_llm.so" in r.llm.toString())
        r.core!!.unload()
    }

    /**
     * Handle lease on the real library: pushAudio (AudioRecord thread), poll/partial (timer), commit
     * (worker) and unload (Settings save / onTrimMemory) race on the same handle. Before the lease,
     * unload freed the box under a running call (use-after-free → SIGSEGV / garbage); now every call
     * either runs on a live handle or sees "unloaded", and the native free happens exactly once.
     */
    @Test fun unloadRacingPushPollCommitNeverFreesUnderACall() {
        requireLib()
        repeat(40) { round ->
            val core = NativeMurmurCore.loadModels(ModelConfig(asrPath = "", mockText = "hello btw", threads = 2)) as NativeMurmurCore
            core.startSession(SessionConfig(languages = listOf("en")))
            val stop = java.util.concurrent.atomic.AtomicBoolean(false)
            val errors = java.util.concurrent.ConcurrentLinkedQueue<Throwable>()
            fun loop(body: () -> Unit) = kotlin.concurrent.thread {
                try { while (!stop.get()) body() } catch (t: Throwable) { errors += t }
            }
            val frame = sine(1600)
            val threads = listOf(
                loop { core.pushAudio(frame, frame.size) },
                loop { core.partial() },
                loop {
                    runCatching { core.startSession(SessionConfig(languages = listOf("en"))) }
                        .onFailure { if (it !is CoreException) throw it }
                    core.pushAudio(frame, frame.size)
                    val r = core.commit()
                    check(r.status != CommitStatus.ERROR || r.error in setOf("unloaded", "cancelled") || r.error!!.contains("session")) { r.toString() }
                },
                loop { core.cancel() },
            )
            Thread.sleep(5L + round % 7)
            core.unload()
            Thread.sleep(5)
            stop.set(true)
            threads.forEach { it.join(10_000) }
            assertTrue(errors.joinToString { it.toString() }, errors.isEmpty())
            assertTrue("native engine freed", core.awaitFreed(10_000))
            assertEquals(CommitStatus.ERROR, core.commit().status)
            assertFalse(core.pushAudio(frame, frame.size))
            assertEquals(null, core.partial())
        }
    }

    private fun sine(n: Int) = ShortArray(n) { (Math.sin(it * 0.05) * 8000).toInt().toShort() }
}
