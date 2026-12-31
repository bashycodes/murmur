package dev.murmur.bubble

/** What screens show of the bubble. [snoozedUntilMs]: when it comes back by itself; null = not hidden for a while. */
data class BubbleStatus(val running: Boolean = false, val snoozedUntilMs: Long? = null)
