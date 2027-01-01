package dev.murmur.service

import kotlinx.coroutines.flow.MutableStateFlow

/** The app in front, as the accessibility service sees it; the bubble's service reads it. */
object FrontApp {
    /**
     * A bubble may rest over it with no field focused, whatever "Show the bubble" says
     * ([dev.murmur.policy.BubbleVisibilityPolicy.showsWithoutField]).
     */
    val bubbleAllowed = MutableStateFlow(false)
}
