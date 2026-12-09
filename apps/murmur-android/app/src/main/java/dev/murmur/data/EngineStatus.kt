package dev.murmur.data

/**
 * Settings → Engines (ui/EnginesActivity): each engine card's status badge, as on Windows. A
 * connection engine is "Not set up" until its address or key is saved, then "Not tested" until a
 * Test of those saved settings ran: "Connected", or "Error" with the cause beside it.
 */
object EngineStatus {
    enum class Badge(val text: String) {
        NOT_SET_UP("Not set up"), NOT_TESTED("Not tested"), CONNECTED("Connected"), ERROR("Error"), READY("Ready"),
    }

    /** [test]: the last Test of the saved settings, null = none since they were saved. */
    fun of(setUp: Boolean, test: Boolean?): Badge = when {
        !setUp -> Badge.NOT_SET_UP
        test == null -> Badge.NOT_TESTED
        test -> Badge.CONNECTED
        else -> Badge.ERROR
    }

    /** This phone: ready once it has a speech model to dictate with. */
    fun phone(speechReady: Boolean): Badge = if (speechReady) Badge.READY else Badge.NOT_SET_UP

    /** What TalkBack reads for a card: "OpenRouter, Error: key rejected". */
    fun spoken(engine: String, badge: Badge, cause: String?): String =
        "$engine, ${badge.text}" + (cause?.takeIf { badge == Badge.ERROR && it.isNotBlank() }?.let { ": $it" } ?: "")

    /**
     * The last Test of the own AI server and of OpenRouter, for the saved setup it ran against
     * ([setup]: what the page can see of it, a masked key at most, never a secret). A Test of
     * other settings, or new settings saved since, leaves the engine "Not tested".
     */
    class Tests {
        private data class Entry(val setup: String, val ok: Boolean, val cause: String?)
        private val last = HashMap<String, Entry>()

        @Synchronized fun record(engine: String, setup: String, ok: Boolean, cause: String? = null) {
            last[engine] = Entry(setup, ok, cause)
        }

        @Synchronized fun forget(engine: String) { last.remove(engine) }

        /** The result for [setup], null = not tested since it was saved. */
        @Synchronized fun result(engine: String, setup: String): Boolean? = last[engine]?.takeIf { it.setup == setup }?.ok

        @Synchronized fun cause(engine: String, setup: String): String? = last[engine]?.takeIf { it.setup == setup && !it.ok }?.cause
    }
}
