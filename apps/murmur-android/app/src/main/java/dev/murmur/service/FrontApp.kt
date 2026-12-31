package dev.murmur.service

import kotlinx.coroutines.flow.MutableStateFlow

/** The app in front, as the accessibility service sees it; the bubble's service reads it. */
object FrontApp {
    /**
     * [home]: it is the launcher. [bubbleAllowed]: a bubble may rest over it with no field focused, whatever
     * "Show the bubble" says ([dev.murmur.policy.BubbleVisibilityPolicy.showsWithoutField]).
     */
    data class Now(val pkg: String? = null, val home: Boolean = false, val bubbleAllowed: Boolean = false)

    val now = MutableStateFlow(Now())

    /** Decide again at once: the hidden apps changed and no window event will follow. */
    @Volatile var recheck: () -> Unit = {}
}
