package dev.murmur.data

import dev.murmur.health.AccessibilityHealth

/**
 * What the phone has to allow, in onboarding order:
 * mic → overlay → accessibility (prominent disclosure, ghost check) → battery → notifications.
 * Each row shows its state ("Granted") or the action that fixes it ("Grant").
 */
object SetupChecklist {
    enum class Item { MIC, OVERLAY, ACCESSIBILITY, BATTERY, NOTIFICATIONS }

    /** REQUIRED blocks dictation; RECOMMENDED keeps it alive; OPTIONAL is nice to have. */
    enum class Need { REQUIRED, RECOMMENDED, OPTIONAL }

    data class State(
        val mic: Boolean,
        val overlay: Boolean,
        val a11y: AccessibilityHealth.Status,
        val batteryExempt: Boolean,
        val notifications: Boolean,
        /** The mic row's text: where speech goes and what is kept ([FunctionStatus.mic]). */
        val audio: String = FunctionStatus.recordingsKept(Settings(), debugAudio = false),
    )

    /** [action] null = nothing to do (done, or connecting). */
    data class Row(val item: Item, val title: String, val subtitle: String, val state: String, val ok: Boolean, val action: String?, val need: Need)

    const val A11Y_USE =
        "Reads the text around the cursor and types your words there. Never password or banking fields; " +
            "what it reads goes only to the servers and plugins you choose."

    /** An app installed from a file: Android blocks Accessibility for it, and from 15 on Display over other apps too. */
    const val RESTRICTED = "Greyed out? App info › ⋮ › Allow restricted settings."

    const val A11Y_DISCLOSURE = "$A11Y_USE\n\n$RESTRICTED"

    const val A11Y_GHOST =
        "Turn it off and on again in Accessibility."

    fun rows(s: State): List<Row> {
        val audio = s.audio
        return listOf(
            if (s.mic) Row(Item.MIC, "Microphone", audio, "Granted", true, null, Need.REQUIRED)
            else Row(Item.MIC, "Microphone", audio, "Not granted", false, "Grant", Need.REQUIRED),
            if (s.overlay) Row(Item.OVERLAY, "Display over other apps", "Shows the dictation bubble", "Allowed", true, null, Need.REQUIRED)
            else Row(Item.OVERLAY, "Display over other apps", "Shows the dictation bubble", "Not allowed", false, "Allow", Need.REQUIRED),
            when (s.a11y) {
                AccessibilityHealth.Status.OK -> Row(Item.ACCESSIBILITY, "Accessibility service", "Types the transcript into the focused field", "On", true, null, Need.REQUIRED)
                AccessibilityHealth.Status.STARTING -> Row(Item.ACCESSIBILITY, "Accessibility service", "Turned on, connecting…", "Connecting…", false, null, Need.REQUIRED)
                AccessibilityHealth.Status.DISABLED -> Row(Item.ACCESSIBILITY, "Accessibility service", A11Y_DISCLOSURE, "Off", false, "Turn on", Need.REQUIRED)
                AccessibilityHealth.Status.GHOST -> Row(Item.ACCESSIBILITY, "Accessibility service", A11Y_GHOST, "Not responding", false, "Fix", Need.REQUIRED)
            },
            if (s.batteryExempt) Row(Item.BATTERY, "Battery optimisation", "Android won't stop Murmur in the background", "Unrestricted", true, null, Need.RECOMMENDED)
            else Row(
                Item.BATTERY, "Battery optimisation",
                "Keeps the bubble working in the background",
                "Optimised", false, "Allow", Need.RECOMMENDED,
            ),
            if (s.notifications) Row(Item.NOTIFICATIONS, "Notifications", "Status, session limit and Accessibility alerts", "Allowed", true, null, Need.OPTIONAL)
            else Row(Item.NOTIFICATIONS, "Notifications", "Status, session limit and Accessibility alerts", "Off", false, "Allow", Need.OPTIONAL),
        )
    }
}
