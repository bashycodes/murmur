package dev.murmur.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The real library as in [NativeMurmurCoreHostTest], with real models: tools/host_native/run.sh gives it a whisper
 * model and jfk.wav (`-Pmurmur.model`, `-Pmurmur.wav`), pushed in 100 ms frames exactly like MicRecorder, and an AI
 * cleanup model with its plugin (`-Pmurmur.llmModel`, `-Pmurmur.llmLib`). Timings: `build/reports/host-native/timings.txt`.
 */
class NativeMurmurCoreModelHostTest {
    private fun requireLib() = assumeTrue("tools/host_native/run.sh", System.getProperty("murmur.jniReal") == "1")

    @Test fun whisperTranscribesWavThroughKotlinBinding() {
        requireLib()
        val model = System.getProperty("murmur.model").orEmpty()
        val wav = System.getProperty("murmur.wav").orEmpty()
        assumeTrue("no model/wav", File(model).isFile && File(wav).isFile)
        val pcm = readWav16kMono(File(wav))
        val threads = System.getProperty("murmur.threads")?.toIntOrNull() ?: 4

        val t0 = System.nanoTime()
        val core = NativeMurmurCore.loadModels(ModelConfig(asrPath = model, threads = threads))
        val loadMs = (System.nanoTime() - t0) / 1_000_000
        try {
            core.startSession(
                SessionConfig(languages = listOf("en"), dictionary = listOf(DictEntry("Kennedy", null))),
            )
            core.setContext(FieldContext(appId = "com.google.android.keep", appCategory = "document"))
            var pushMaxUs = 0L
            val frame = ShortArray(1600)
            var off = 0
            while (off < pcm.size) {
                val n = minOf(1600, pcm.size - off)
                System.arraycopy(pcm, off, frame, 0, n)
                val p0 = System.nanoTime()
                assertTrue("push rejected at $off", core.pushAudio(frame, n))
                pushMaxUs = maxOf(pushMaxUs, (System.nanoTime() - p0) / 1000)
                off += n
            }
            val c0 = System.nanoTime()
            val r = core.commit()
            val commitMs = (System.nanoTime() - c0) / 1_000_000
            val report = "model=${File(model).name} threads=$threads load_ms=$loadMs commit_wall_ms=$commitMs " +
                "push_max_us=$pushMaxUs core_timings=${r.timings} status=${r.status}\ntext=${r.finalText}\n"
            println(report)
            File(System.getProperty("murmur.reportDir") ?: "build/reports/host-native").apply { mkdirs() }
                .resolve("timings.txt").appendText(report)
            assertTrue(r.toString(), r.status == CommitStatus.RAW_TRANSCRIPT || r.status == CommitStatus.FORMATTED)
            assertTrue(r.finalText, r.finalText.lowercase().contains("what your country can do for you"))
            assertEquals(pcm.size / 16L, r.timings.audioMs)
            assertEquals(0L, r.timings.droppedSamples)
        } finally {
            core.unload()
        }
    }

    // ---- LLM cleanup through the real binding (murmur-ffi `llm` + the murmur-llm plugin) ----

    private fun llm(): Pair<String, String>? {
        val model = System.getProperty("murmur.llmModel").orEmpty()
        val lib = System.getProperty("murmur.llmLib").orEmpty()
        return if (File(model).isFile && File(lib).isFile) model to lib else null
    }

    /** The shell's own settings path: LLM on, light cleanup (the Android default when enabled). */
    private fun llmSession(budgetMs: Long) =
        dev.murmur.data.Settings(language = "en", llmEnabled = true).toSessionConfig(emptyList()).copy(llmTimeoutMs = budgetMs)

    private fun report(line: String) {
        println(line)
        File(System.getProperty("murmur.reportDir") ?: "build/reports/host-native").apply { mkdirs() }.resolve("timings.txt").appendText(line + "\n")
    }

    @Test fun llmCleansTranscriptThroughKotlinBinding() {
        requireLib()
        val (model, lib) = llm() ?: return assumeTrue("no LLM model/plugin", false)
        val raw = "so um i think we should meet tomorrow at noon and uh bring the slides"
        val t0 = System.nanoTime()
        val core = NativeMurmurCore.loadModels(ModelConfig(asrPath = "", mockText = raw, llmPath = model, llmLib = lib, threads = 4))
        val loadMs = (System.nanoTime() - t0) / 1_000_000
        try {
            core.startSession(llmSession(budgetMs = 60_000))
            core.setContext(FieldContext(appId = "com.google.android.gm", appCategory = "email"))
            assertTrue(core.pushAudio(sine(16_000), 16_000))
            val r = core.commit()
            report("llm model=${File(model).name} load_ms=$loadMs llm_ms=${r.timings.llmMs} status=${r.status} fallback=${r.fallbackReason}\nraw=$raw\nllm=${r.finalText}")
            assertEquals(r.toString(), CommitStatus.FORMATTED, r.status)
            assertTrue(r.timings.llmMs > 0)
            assertTrue(r.finalText, r.finalText.contains("tomorrow", ignoreCase = true) && r.finalText.contains("slides"))
        } finally {
            core.unload()
        }
    }

    @Test fun llmOffInSettingsNeverCallsTheModel() {
        requireLib()
        val (model, lib) = llm() ?: return assumeTrue("no LLM model/plugin", false)
        val core = NativeMurmurCore.loadModels(ModelConfig(asrPath = "", mockText = "um hello there", llmPath = model, llmLib = lib, threads = 4))
        try {
            core.startSession(dev.murmur.data.Settings(language = "en", llmEnabled = false).toSessionConfig(emptyList()))
            core.pushAudio(sine(16_000), 16_000)
            val r = core.commit()
            assertEquals(CommitStatus.RAW_TRANSCRIPT, r.status)
            assertEquals(0L, r.timings.llmMs)
        } finally {
            core.unload()
        }
    }

    @Test fun whisperThenLlmInOneJvmProcess() {
        requireLib()
        val (llmModel, lib) = llm() ?: return assumeTrue("no LLM model/plugin", false)
        val model = System.getProperty("murmur.model").orEmpty()
        val wav = System.getProperty("murmur.wav").orEmpty()
        assumeTrue("no model/wav", File(model).isFile && File(wav).isFile)
        val pcm = readWav16kMono(File(wav))
        val core = NativeMurmurCore.loadModels(ModelConfig(asrPath = model, llmPath = llmModel, llmLib = lib, threads = 4))
        try {
            core.startSession(llmSession(budgetMs = 60_000))
            core.setContext(FieldContext(appId = "com.google.android.keep", appCategory = "document"))
            val frame = ShortArray(1600)
            var off = 0
            while (off < pcm.size) {
                val n = minOf(1600, pcm.size - off)
                System.arraycopy(pcm, off, frame, 0, n)
                core.pushAudio(frame, n); off += n
            }
            val r = core.commit()
            report("whisper+llm asr=${File(model).name} llm=${File(llmModel).name} asr_ms=${r.timings.asrMs} llm_ms=${r.timings.llmMs} status=${r.status} fallback=${r.fallbackReason}\ntext=${r.finalText}")
            assertTrue(r.toString(), r.status == CommitStatus.FORMATTED || r.status == CommitStatus.RAW_TRANSCRIPT)
            assertTrue(r.toString(), r.fallbackReason == null || r.fallbackReason == "llm_timeout")
            assertTrue(r.finalText, r.finalText.lowercase().contains("country"))
        } finally {
            core.unload()
        }
    }

    private fun sine(n: Int) = ShortArray(n) { (Math.sin(it * 0.05) * 8000).toInt().toShort() }

    /** Minimal RIFF reader: PCM16, 16 kHz, mono only (what MicRecorder produces). */
    private fun readWav16kMono(f: File): ShortArray {
        val b = ByteBuffer.wrap(f.readBytes()).order(ByteOrder.LITTLE_ENDIAN)
        require(String(f.readBytes(), 0, 4, Charsets.US_ASCII) == "RIFF")
        var pos = 12
        var data: ShortArray? = null
        while (pos + 8 <= b.limit()) {
            val id = String(ByteArray(4) { b.get(pos + it) }, Charsets.US_ASCII)
            val len = b.getInt(pos + 4)
            if (id == "fmt ") {
                require(b.getShort(pos + 8).toInt() == 1 && b.getShort(pos + 10).toInt() == 1 &&
                    b.getInt(pos + 12) == 16_000 && b.getShort(pos + 22).toInt() == 16) { "need PCM16 16k mono" }
            } else if (id == "data") {
                data = ShortArray(len / 2) { b.getShort(pos + 8 + it * 2) }
            }
            pos += 8 + len + (len and 1)
        }
        return requireNotNull(data) { "no data chunk" }
    }
}
