package dev.murmur.data

import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** A1/A2: every status line, the mic row and the privacy footer come from the Functions map. */
class FunctionStatusTest {
    private fun d(vararg m: Pair<Fn, Engine>) = DevSettings.defaults().copy(functions = m.toMap())

    @Test fun lineNamesTheEngineAndItsModelWithoutTheRulesFallback() {
        val or = d(Fn.CLEANUP to Engine.OPENROUTER)
        val model = or.cloud.cleanup.model.substringAfter('/')
        assertEquals("AI cleanup: OpenRouter · $model", FunctionStatus.line(Fn.CLEANUP, or))
        assertFalse("rules" in FunctionStatus.line(Fn.CLEANUP, or))
        assertEquals("OpenRouter · " + or.cloud.stt.model.substringAfter('/'), FunctionStatus.text(Fn.SPEECH, d(Fn.SPEECH to Engine.OPENROUTER)))
        assertEquals("This phone", FunctionStatus.text(Fn.CLEANUP, d(Fn.CLEANUP to Engine.DEVICE)))
        // No choice reads as Off; Calls always run on the phone.
        assertEquals("Off", FunctionStatus.text(Fn.CLEANUP, d()))
        assertEquals("This phone", FunctionStatus.text(Fn.CALLS, d()))
        val own = d(Fn.CLEANUP to Engine.OWN_AI).let { it.copy(cloud = it.cloud.copy(customCleanup = it.cloud.customCleanup.copy(model = "qwen3-8b"))) }
        assertEquals("Your own AI server · qwen3-8b", FunctionStatus.text(Fn.CLEANUP, own))
        assertEquals("Your own AI server", FunctionStatus.text(Fn.READ_ALOUD, own.copy(functions = mapOf(Fn.READ_ALOUD to Engine.OWN_AI))))
    }

    @Test fun usageListsTheFunctionsOnAnEngine() {
        val m = d(Fn.SPEECH to Engine.DEVICE, Fn.READ_ALOUD to Engine.SERVER)
        assertEquals("Used by Read aloud", FunctionStatus.usage(m, Engine.SERVER))
        assertEquals("Not used", FunctionStatus.usage(m, Engine.OPENROUTER))
        assertEquals(listOf(Fn.SPEECH, Fn.CALLS), FunctionStatus.usedBy(m, Engine.DEVICE))
    }

    @Test fun micSaysWhereAudioBecomesText() {
        assertEquals("Audio is turned into text on this phone; never stored", FunctionStatus.mic(d(Fn.SPEECH to Engine.DEVICE), false))
        assertEquals("Audio is turned into text on your server; never stored", FunctionStatus.mic(d(Fn.SPEECH to Engine.SERVER), false))
        assertEquals("Audio is turned into text by OpenRouter; never stored (except debug audio)", FunctionStatus.mic(d(Fn.SPEECH to Engine.OPENROUTER), true))
        assertEquals("Audio is never stored", FunctionStatus.mic(d(), false))
    }

    @Test fun footerListsWhatLeavesThePhone() {
        assertEquals("Nothing leaves this phone", FunctionStatus.leaves(d(Fn.SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.OFF)))
        assertEquals(
            "Sent to your server: Speech to text\nSent to OpenRouter: AI cleanup and Commands & plugins",
            FunctionStatus.leaves(d(Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OPENROUTER, Fn.COMMANDS to Engine.OPENROUTER, Fn.TRANSLATE to Engine.DEVICE)),
        )
        assertEquals("Sent to your own AI server: Read aloud", FunctionStatus.leaves(d(Fn.READ_ALOUD to Engine.OWN_AI)))
    }
}
