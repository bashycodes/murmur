package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.text.InputType
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.data.CloudInput
import dev.murmur.data.LiteLLM
import kotlin.concurrent.thread

/** The AI server's model, picked from the server's own list, else typed: the one dialog of its page and of the jobs' pages. [save] gets the pick. */
internal class OwnModelPicker(private val a: Activity, private val ui: DevUi, private val save: (String) -> Unit) {
    private val app get() = MurmurApp.of(a)
    private val current get() = app.dev.load().cloud.customCleanup.model
    /** What Connect just read from the saved address. */
    var models: List<String> = emptyList()

    fun open() {
        if (models.isNotEmpty()) return choose(models)
        val url = LiteLLM.normalizeBaseUrl(app.dev.load().cloud.customCleanup.baseUrl) ?: return type()
        val wait = AlertDialog.Builder(a).setTitle(TITLE).setMessage("Loading…")
            .setNegativeButton("Cancel", null).setPositiveButton(TYPE) { _, _ -> type() }.show()
        thread(name = "custom-models") {
            val found = EnginesActivity.ownModels(app, url, null).models
            a.runOnUiThread {
                if (a.isDestroyed || !wait.isShowing) return@runOnUiThread
                wait.dismiss()
                if (found.isEmpty()) type() else choose(found)
            }
        }
    }

    private fun choose(list: List<String>) {
        AlertDialog.Builder(a).setTitle(TITLE)
            .setSingleChoiceItems((list + TYPE).toTypedArray(), list.indexOf(current)) { d, i ->
                d.dismiss()
                when {
                    i == list.size -> type()
                    LiteLLM.validModelId(list[i]) -> save(list[i])
                    else -> Toast.makeText(a, "That id has spaces or is too long.", Toast.LENGTH_LONG).show()
                }
            }
            .setNegativeButton("Cancel", null).show()
    }

    private fun type() = ui.textDialog(
        TITLE, current, "gpt-4o-mini", InputType.TYPE_CLASS_TEXT, "As the AI server names it.", { CloudInput.customModel(it).error },
    ) { raw -> save(CloudInput.customModel(raw).value!!) }

    private companion object {
        const val TITLE = "Model"
        const val TYPE = "Type a model id…"
    }
}
