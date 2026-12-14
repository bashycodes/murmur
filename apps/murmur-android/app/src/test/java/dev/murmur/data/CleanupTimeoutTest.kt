package dev.murmur.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** AI cleanup › Give up after: one time limit for every engine, as on Windows; a timeout is said plainly. */
class CleanupTimeoutTest {
    @Test fun theChosenTimeReachesTheSession() {
        assertEquals(8_000L, Settings(llmEnabled = true, llmTimeoutMs = 8_000).toSessionConfig(emptyList()).llmTimeoutMs)
        assertEquals(listOf(1_500L, 3_000L, 5_000L, 8_000L, 15_000L), Settings.GIVE_UP_AFTER_MS)
        assertEquals(Settings.ANDROID_LLM_TIMEOUT_MS, Settings().llmTimeoutMs)
    }

    @Test fun bothCloudLimitsFollowItWithinTheirRanges() {
        val d = DevSettings.defaults()
        fun limits(ms: Long) = CloudPage.withCleanupTimeouts(d, ms).cloud.let { it.cleanup.timeoutMs to it.customCleanup.timeoutMs }
        assertEquals(5_000L to 5_000L, limits(5_000))
        assertEquals("OpenRouter's limit tops at 8 s", 8_000L to 15_000L, limits(15_000))
        assertEquals(1_500L to 1_500L, limits(1_500))
    }

    @Test fun theMoveToOneLimitNeverWaitsLess() {
        val off = DevSettings.defaults()
        assertEquals("cloud cleanup off: kept", 3_000L, CloudPage.giveUpAfterFrom(3_000, off))
        val custom = CloudPage.withCustom(off.copy(allowCloudCleanup = true).let { it.copy(cloud = it.cloud.copy(cleanupProvider = CleanupProvider.CUSTOM)) }) { copy(timeoutMs = 4_000) }
        assertEquals("the AI server's 4 s: the next choice up", 5_000L, CloudPage.giveUpAfterFrom(3_000, custom))
        assertEquals("a longer pick is kept", 8_000L, CloudPage.giveUpAfterFrom(8_000, custom))
        val openRouter = off.copy(allowCloudCleanup = true)
        assertEquals(3_000L, CloudPage.giveUpAfterFrom(3_000, openRouter))
    }

    @Test fun aTimeoutSaysHowLongItWaited() {
        assertEquals("AI cleanup timed out after 4.5 s — rules used", LlmOutcome.label("llm_timeout", llmMs = 4_520))
        assertEquals("AI cleanup timed out after 3 s — rules used", LlmOutcome.label("llm_timeout", llmMs = 3_010))
        assertEquals("not recorded: the old words", "AI too slow, formatted text used", LlmOutcome.label("llm_timeout"))
        assertEquals("AI cleaned", LlmOutcome.label("formatted", llmMs = 900))
    }

    @Test fun aLongerWaitStretchesTheDictationsLimit() {
        val base = dev.murmur.session.DictationController.PROCESSING_TIMEOUT_MS
        fun limit(ms: Long) = dev.murmur.session.DictationController.processingTimeoutMs(ms)
        assertEquals(base, limit(1_500))
        assertEquals(base, limit(3_000))
        assertEquals("each of the three engines may wait 12 s longer", base + 36_000, limit(15_000))
    }

    @Test fun theHintIsShownOnce() {
        val store = DevStore(MemKV(), SecretVault("t", FakeVaultKeys()))
        assertTrue(store.takeCleanupTimeoutHint())
        assertFalse(store.takeCleanupTimeoutHint())
    }
}
