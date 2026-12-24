package dev.murmur.data

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The Kotlin side of Plugins: parsing Rust's rows and outcomes, and the list's look (same as the PC's). */
class PluginsTest {
    private val fake = FakePluginsNative(FakePluginsNative.SAMPLE)
    private val before = Plugins.native.also { Plugins.native = fake }

    @After fun restore() { Plugins.native = before }

    @Test fun rowsComeFromTheSharedSummary() {
        val rows = Plugins.rows("").getOrThrow()
        assertEquals(FakePluginsNative.SAMPLE, rows)
    }

    @Test fun onlyAnOnRunnablePluginIsFound() {
        assertEquals("va_k3m9", Plugins.find("", "va_k3m9")?.id)
        assertNull("off", Plugins.find("", "va_0002"))
        assertNull("Windows only", Plugins.find("", "va_a7q2"))
        assertNull("gone", Plugins.find("", "va_none"))
    }

    @Test fun importRowsAndErrorsParse() {
        fake.preview = """{"ok":true,"rows":[{"id":"va_a7q2","name":"Start agent","match":"same_name","existing_id":"va_x","existing_name":"Start agent",
            "choice":"keep_both","choices":["keep_both","replace","skip"],"enabled":true,"sink_kind":"script","problem":"Windows only"}]}"""
        val agent = PluginRow("va_a7q2", "Start agent", true, "script", runnable = false, editable = false, problem = "Windows only")
        assertEquals(listOf(ImportRow("va_a7q2", "Start agent", "same_name", "Start agent", listOf("keep_both", "replace", "skip"), agent, "Windows only")), Plugins.importPreview("", "f").getOrThrow())
        fake.preview = """{"ok":false,"error":"This plugins file was made by a newer version of Murmur. Update Murmur to import it."}"""
        assertTrue(Plugins.importPreview("", "f").exceptionOrNull()!!.message!!.contains("Update Murmur"))
        assertEquals("imported" to 2, Plugins.importApply("saved", "f", mapOf("va_a7q2" to "skip")).getOrThrow())
        assertEquals(listOf("saved", "f", """{"va_a7q2":"skip"}""", "false"), fake.applied.single())
        assertEquals("murmur-plugins-2026-12-07.json", Plugins.fileName(java.time.LocalDate.of(2026, 12, 7)))
    }

    @Test fun outcomesParse() {
        val s = PluginSend("{}", "Notes", "Hi.", "hi", "", 0)
        fake.reply = """{"outcome":"failed","message":"Webhook failed (HTTP 500)"}"""
        assertEquals(PluginOutcome.Failed("Webhook failed (HTTP 500)"), Plugins.run(s))
        fake.reply = """{"outcome":"popup","text":"Hi."}"""
        assertEquals(PluginOutcome.Popup("Hi."), Plugins.run(s))
        fake.reply = "not json"
        assertTrue(Plugins.run(s) is PluginOutcome.Failed)
    }

    @Test fun aSaveErrorChangesNothing() {
        fake.saveError = "the webhook URL must start with https:// or http://"
        assertEquals(fake.saveError, Plugins.save("old", Plugins.put(null, "X", true, "webhook", "ftp://x")).exceptionOrNull()?.message)
    }

    /** Vectors from the PC's `pluginAccent` (ui/src/lib/voice-actions.ts), so a plugin keeps its colour on both. */
    @Test fun accentMatchesThePc() {
        mapOf("va_k3m9" to Plugins.Accent.FATHOM, "va_t5x1" to Plugins.Accent.GLOW, "va_0001" to Plugins.Accent.DAWN, "va_abcd" to Plugins.Accent.DAWN, "va_zzzz" to Plugins.Accent.GLOW)
            .forEach { (id, a) -> assertEquals(id, a, Plugins.accent(id)) }
    }

    @Test fun theRowSaysWhatItDoesAndNeverTheQuery() {
        val (hook, popup, paste) = FakePluginsNative.SAMPLE
        assertEquals("Sends to hooks.example.com", Plugins.does(hook))
        assertEquals("Shows in a card", Plugins.does(popup))
        assertEquals("Pastes where you are", Plugins.does(paste))
        assertEquals("https://hooks.example.com/in?…", Plugins.redact(hook.url))
    }

    @Test fun theListLineSaysWhatItDoesWithoutTheHost() {
        val (hook, popup) = FakePluginsNative.SAMPLE
        assertEquals("Sends to a web address", Plugins.subtitle(hook))
        assertEquals("Shows in a card", Plugins.subtitle(popup))
        assertEquals("the AI step first", "A task.", Plugins.subtitle(hook.copy(useWhen = "I ask", ai = Plugins.ai("\n a task. \nMore.", emptyList()).toString())))
        assertEquals("When I ask about my notes", Plugins.subtitle(popup.copy(useWhen = "I ask about\nmy notes")))
        assertEquals("When asked", Plugins.subtitle(popup.copy(useWhen = "when asked")))
    }

    @Test fun theFieldsBoxReadsLikeThePcs() {
        val f = Plugins.parseFields(" title \n due: YYYY-MM-DD or null\n\n list ")
        assertEquals(listOf(PluginField("title"), PluginField("due", "YYYY-MM-DD or null"), PluginField("list")), f)
        assertEquals("title\ndue: YYYY-MM-DD or null\nlist", Plugins.fieldsText(f))
        val (prompt, back) = Plugins.aiOf(Plugins.ai("A task.", f).toString())
        assertEquals("A task." to f, prompt to back)
        assertEquals("" to emptyList<PluginField>(), Plugins.aiOf(""))
    }

    @Test fun everyTemplatesFieldsSurviveTheFieldsBox() {
        for (t in Plugins.TEMPLATES) t.ai?.second?.let { assertEquals(t.id, it, Plugins.parseFields(Plugins.fieldsText(it))) }
        // Its hints hold `;`: saving it keeps exactly its three fields, hints whole.
        val dnd = Plugins.parseFields(Plugins.fieldsText(DoNotDisturb.AI.second))
        assertEquals(listOf("until", "minutes", "mode"), dnd.map { it.name })
        assertTrue(dnd[0].hint.endsWith("null if a length was said"))
    }

    @Test fun interpretGivesTheFieldsOrWhyNot() {
        val core: () -> dev.murmur.core.MurmurCore = { throw IllegalStateException("not used by the fake") }
        val f = org.json.JSONObject(Plugins.interpret(core, "{}", "x", 0).getOrThrow())
        assertEquals("Water the plants" to "2026-12-08", f.getString("title") to f.getString("due"))
        fake.interpretReply = """{"ok":false,"error":"AI couldn't read fields: its answer wasn't JSON"}"""
        assertEquals("AI couldn't read fields: its answer wasn't JSON", Plugins.interpret(core, "{}", "x", 0).exceptionOrNull()?.message)
        Plugins.native = object : PluginsNative by fake {
            override fun interpret(core: () -> dev.murmur.core.MurmurCore, aiJson: String, text: String, nowMs: Long, offsetMin: Int): String = core().pluginInterpret(aiJson, text, nowMs, offsetMin)
        }
        assertTrue("an engine still loading is a failure, not a crash",
            Plugins.interpret({ throw dev.murmur.core.CoreException("Speech model is still loading…", dev.murmur.core.CoreException.KIND_LOADING) }, "{}", "x", 0)
                .exceptionOrNull()!!.message!!.startsWith("AI couldn't read fields: Speech model is still loading"))
    }

    @Test fun previewChecksLikeThePc() {
        val f = listOf(PluginField("title"))
        assertEquals("List at least one field.", Plugins.checkPreview(emptyList(), "buy milk"))
        assertEquals("Type some sample text.", Plugins.checkPreview(f, " "))
        assertEquals("Sample text is longer than 4000 characters.", Plugins.checkPreview(f, "x".repeat(4001)))
        assertNull(Plugins.checkPreview(f, "x".repeat(4000)))
    }
}
