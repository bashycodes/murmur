package dev.murmur.bubble

/**
 * What screens show of the bubble. [snoozedUntilMs]: when it comes back by itself; null = not hidden for a while.
 * [repair]: it asks for its accessibility to be fixed.
 */
data class BubbleStatus(val running: Boolean = false, val snoozedUntilMs: Long? = null, val repair: Boolean = false)
