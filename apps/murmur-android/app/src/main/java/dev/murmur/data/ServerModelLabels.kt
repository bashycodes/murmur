package dev.murmur.data

import dev.murmur.core.HealthReport
import dev.murmur.core.ServerModelName
import dev.murmur.core.ServerModelNames

/*
 * D98: how the models a server names read on its engine rows (Speech to text, AI cleanup, the
 * Settings hub and the drawer's Engines card). An older server names none, so every row keeps
 * its plain label.
 */

/** The speech models, the default then each per-language one by its language's name: "Parakeet · Hebrew: Zipformer"; null = none. */
fun ServerModelNames.speechLabel(): String? =
    (listOfNotNull(speech?.name) + languages.map { (code, m) -> "${HistoryPages.languageName(code).take(80)}: ${m.name}" })
        .takeIf { it.isNotEmpty() }?.joinToString(" · ")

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
 * The models a connected probe ([this]) names, with the router's cleanup model ([cleanupStatusModel],
 * `cleanup_status.server_llm_model`, kept from the last hello without a probe) ahead of the probe's.
 */
fun HealthReport?.serverModelNames(cleanupStatusModel: String? = null): ServerModelNames {
    val m = this?.takeIf { it.ok }?.models ?: ServerModelNames()
    return if (cleanupStatusModel == null) m else m.copy(cleanup = ServerModelName(title = cleanupStatusModel))
}
