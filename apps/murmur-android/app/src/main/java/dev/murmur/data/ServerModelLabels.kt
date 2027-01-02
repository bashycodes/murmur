package dev.murmur.data

import dev.murmur.core.HealthReport
import dev.murmur.core.ServerModelName
import dev.murmur.core.ServerModelNames
import dev.murmur.core.cut

/*
 * D98: how the models a server names read: on its engine rows (Speech to text, AI cleanup, the
 * Settings hub and the drawer's Engines card), which keep their plain label when an older server
 * names none, and on Engines' Murmur server page, which then shows its `asr_model`.
 */

/** The speech models, the default then each per-language one by its language's name: "Parakeet · Hebrew: Zipformer"; cut when very long; null = none. */
fun ServerModelNames.speechLabel(): String? =
    (listOfNotNull(speech?.name) + languages.map { (code, m) -> "${HistoryPages.languageName(code)}: ${m.name}" })
        .takeIf { it.isNotEmpty() }?.joinToString(" · ")?.cut(300)

/**
 * Engines' Murmur server page: the speech models of the server that gave this answer; an older server
 * names no `models`: its `asr_model`. null = none named, or it didn't answer.
 */
fun HealthReport?.speechInUse(): String? {
    if (this?.ok != true) return null
    return models.copy(speech = models.speech ?: asrModel?.takeIf { it.isNotEmpty() }?.let(::ServerModelName)).speechLabel()
}

/** The same for its AI cleanup model; null too when it runs none. */
fun HealthReport?.cleanupInUse(): String? = this?.takeIf { it.ok && it.llm == true }?.models?.cleanupLabel()

/** The cleanup model's name; null = none. */
fun ServerModelNames.cleanupLabel(): String? = cleanup?.name

/** "[name] · [model]", or [name] alone when there is no model. A separator, not brackets: titles carry their own. */
fun withModel(name: String, model: String?): String = if (model == null) name else "$name · $model"

/**
 * The models of the server that gave this answer (none when it failed, D254), with the router's cleanup model ([cleanupStatusModel],
 * `cleanup_status.server_llm_model`, kept from the last hello without a probe) ahead of the probe's.
 */
fun HealthReport?.serverModelNames(cleanupStatusModel: String? = null): ServerModelNames {
    if (this?.ok == false) return ServerModelNames()
    val m = this?.models ?: ServerModelNames()
    return if (cleanupStatusModel == null) m else m.copy(cleanup = ServerModelName(title = cleanupStatusModel))
}
