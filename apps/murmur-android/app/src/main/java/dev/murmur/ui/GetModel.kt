package dev.murmur.ui

import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.data.ModelPages.Screen
import dev.murmur.data.PhoneLanguages
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerSlots
import dev.murmur.server.Slot
import java.io.File

/** Every "Get" and "Use <model>" button: gets the phone a speech model for a language, and says first which one it replaces. */
object GetModel {
    /** The bytes of the model [start] would get for [code] (null: the one to begin with); 0 = none fits this phone. */
    fun size(app: MurmurApp, code: String?): Long = offer(app, code)?.second?.bytes ?: 0

    /** [onStarted]: the model is in use, or its download runs. Not called when the user says no. */
    internal fun start(ui: DevUi, code: String?, onStarted: () -> Unit) {
        val app = MurmurApp.of(ui.ctx)
        code?.let { PhoneLanguages.unused(app, it) }?.let { m ->
            return ask(ui, app, m.slot, m.file, m.name, "Use") {
                app.engine.dictateWith(m.slot, m.file)
                onStarted()
            }
        }
        val (m, plan) = offer(app, code) ?: return toast(ui, "No speech model fits this phone.")
        // With a server the phone's models come from its library, and a download from elsewhere stops by itself.
        if (app.dev.hasServer()) return ui.ctx.startActivity(page(ui, plan.slot.screen))
        ask(ui, app, plan.slot, plan.target, m.title, "Get") { PhoneModels.download(ui, m, onStarted)?.let { toast(ui, it) } }
    }

    private fun offer(app: MurmurApp, code: String?) =
        (if (code == null) PhoneModels.recommended(app) else PhoneModels.recommended(app, code))
            ?.let { m -> ServerSlots.plan(m, app.engine.modelDirs()).getOrNull()?.let { m to it } }

    /** Runs [go], after a question when the model at [file] takes the place of another. A Hebrew model has its own. */
    private fun ask(ui: DevUi, app: MurmurApp, slot: Slot, file: File, name: String, button: String, go: () -> Unit) {
        val old = PhoneLanguages.current(app)
        if (old == null || old.file.path == file.path || slot == Slot.HEBREW_ZIPFORMER || slot == Slot.HEBREW_PARAKEET) return go()
        val (new, was) = if (slot == old.slot) name to old.name else engine(slot) to engine(old.slot)
        ui.confirm("Replace $was?", "$new will also replace $was for ${if (old.multilingual) "every language" else "English"}.", button, onYes = go)
    }

    private fun engine(s: Slot) = if (s == Slot.STT_PARAKEET) "Parakeet" else "Whisper"

    private fun page(ui: DevUi, s: Screen) = when (s) {
        Screen.PARAKEET -> ModelImportActivity.parakeetIntent(ui.ctx)
        Screen.HEBREW -> ModelImportActivity.hebrewIntent(ui.ctx)
        else -> android.content.Intent(ui.ctx, ModelImportActivity::class.java)
    }

    private fun toast(ui: DevUi, text: String) = Toast.makeText(ui.ctx, text, Toast.LENGTH_LONG).show()
}
