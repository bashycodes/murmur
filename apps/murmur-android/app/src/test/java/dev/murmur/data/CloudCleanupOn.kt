package dev.murmur.data

/** [s] with cloud cleanup on, as settings from before the Functions page (D178) have it: its switch, and its provider's consent. */
internal fun withCloudCleanup(s: DevSettings, nowMs: Long): DevSettings = s.copy(
    allowCloudCleanup = true,
    cloud = if (s.cloud.customProvider) s.cloud.copy(customCleanup = s.cloud.customCleanup.withConsent(nowMs))
    else s.cloud.copy(cleanup = s.cloud.cleanup.withConsent(nowMs)),
)

/** Speech to text on OpenRouter with its consent, as the settings from before Functions stored it: first in the route order. */
internal fun withCloudSpeech(s: DevSettings, nowMs: Long): DevSettings = s.copy(
    allowCloud = true,
    routeOrder = if (DevSettings.Route.CLOUD in s.routeOrder) s.routeOrder else listOf(DevSettings.Route.CLOUD) + s.routeOrder,
    cloud = if (s.cloud.stt.consentOk) s.cloud else s.cloud.copy(stt = s.cloud.stt.withConsent(nowMs)),
)
