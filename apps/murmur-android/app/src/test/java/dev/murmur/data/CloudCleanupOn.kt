package dev.murmur.data

/** [s] with cloud cleanup on, as settings from before the Functions page (D178) have it: its switch, and its provider's consent. */
internal fun withCloudCleanup(s: DevSettings, nowMs: Long): DevSettings = s.copy(
    allowCloudCleanup = true,
    cloud = if (s.cloud.customProvider) s.cloud.copy(customCleanup = s.cloud.customCleanup.withConsent(nowMs))
    else s.cloud.copy(cleanup = s.cloud.cleanup.withConsent(nowMs)),
)
