package dev.murmur.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** A10 / W11: each template's "Use when…" example and sample, and the Windows app agreeing on shared ids. */
class PluginExamplesTest {
    @Test fun everyTemplateButBlankHasItsOwnExample() {
        assertEquals(Plugins.TEMPLATES.map { it.id }.filter { it != "blank" }.toSet(), Plugins.EXAMPLES.keys)
        val samples = Plugins.EXAMPLES.values.map { it.second }
        assertEquals("no two templates share a sample", samples.size, samples.toSet().size)
    }

    @Test fun theHintComesFromTheTemplateElseTheName() {
        assertEquals("e.g. I ask for a timer", Plugins.useWhenHint("system_timer", "Timer"))
        assertEquals("e.g. I ask for “Meal plan”", Plugins.useWhenHint(null, " Meal plan "))
        assertEquals("e.g. I ask to send it to my notes", Plugins.useWhenHint("blank", " "))
        assertEquals(Plugins.FALLBACK_SAMPLE, Plugins.sampleFor(""))
    }

    /** Windows' list (one `id: ["use when", "sample"],` per line) gives the same entry for every id both apps have. */
    @Test fun windowsAgreesOnSharedTemplates() {
        val ts = File("../../murmur-windows/ui/src/lib/voice-action-templates.ts")
        assertTrue("run from the app module", ts.isFile)
        val windows = Regex("""^\s*(\w+): \["((?:[^"\\]|\\.)*)", "((?:[^"\\]|\\.)*)"],$""", RegexOption.MULTILINE)
            .findAll(ts.readText()).associate { it.groupValues[1] to (it.groupValues[2] to it.groupValues[3]) }
        assertTrue("Windows' EXAMPLES not found", windows.size >= 5)
        val shared = windows.keys intersect Plugins.EXAMPLES.keys
        assertTrue("webhook" in shared)
        for (id in shared) assertEquals(id, windows[id], Plugins.EXAMPLES[id])
    }
}
