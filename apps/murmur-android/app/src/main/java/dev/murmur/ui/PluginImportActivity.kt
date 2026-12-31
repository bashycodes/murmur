package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.admin.ServerPlugins
import dev.murmur.data.ImportRow
import dev.murmur.data.Plugins
import kotlin.concurrent.thread

/**
 * Import preview (docs/proposals/android-plugins.md, Screen 13; D155): the plugins of the file in
 * [Intent.getData] against the saved ones. Counts (new / replaced / Windows only), one row per plugin
 * with its choice (Import or Skip; Replace or Skip for an update; Keep both, Replace or Skip for a
 * name clash), Import / Cancel. Nothing is saved before Import; a plugin the phone can't run is
 * imported with its badge, never dropped. With [EXTRA_SERVER] it previews that one plugin of the server's
 * (D224): Add or Update.
 */
class PluginImportActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private var file = ""
    /** The id of the server's plugin this previews; null = a file. */
    private var server: String? = null
    private val chosen = mutableMapOf<String, String>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        val uri = intent.data
        server = intent.getStringExtra(EXTRA_SERVER)
        if (uri == null && server == null) return finish()
        thread(name = "plugins-import-read") {
            val text = runCatching {
                if (uri == null) ServerPlugins.load(this, false)
                else contentResolver.openInputStream(uri)!!.use { it.readNBytes(Plugins.MAX_FILE_BYTES + 1) }.toString(Charsets.UTF_8)
            }
            runOnUiThread { if (!isFinishing && !isDestroyed) show(text) }
        }
    }

    /** [text] = the file, or why it couldn't be read (said as is, not "not a plugins file"). */
    private fun show(text: Result<String>): Unit = with(ui) {
        file = text.getOrDefault("")
        server?.let { id ->
            val r = ServerPlugins.rows(app.settings.voiceActions, file).firstOrNull { it.id == id && it.choices.first() != "skip" }
                ?: return@with finish()
            val update = r.choices.first() == "replace"
            screen(t.bg, header = { topBar(if (update) UPDATE else ADD, DevUi.TopNav.BACK, { finish() }) }) {
                preview(listOf(r.copy(choices = r.choices - "skip")), if (update) "Update" else "Add")
            }
            return@with
        }
        val rows = text.fold({ Plugins.importPreview(app.settings.voiceActions, it) }, { e ->
            Result.failure(IllegalStateException("Couldn't read the file: ${e.message ?: e.javaClass.simpleName}"))
        })
        screen(t.bg, header = { topBar(TITLE, DevUi.TopNav.BACK, { finish() }) }) {
            rows.onFailure { e ->
                banner().show(e.message.orEmpty(), Tone.BAD)
                action("Close") { finish() }
            }.onSuccess { list -> preview(list) }
        }
    }

    private fun LinearLayout.preview(rows: List<ImportRow>, ok: String = "Import") = with(ui) {
        rows.forEach { chosen[it.id] = it.choices.first() }
        val counts = tv(counts(rows, chosen), TypeScale.SUB, p.muted).apply {
            setPadding(dp(4), dp(4), dp(4), dp(8))
            accessibilityLiveRegion = android.view.View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        if (server == null) addView(counts)
        if (rows.isEmpty()) note("This file has no plugins.")
        else card {
            for (r in rows) item {
                val head = LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
                    setPadding(dp(20), dp(14), dp(16), 0)
                    addView(tv(r.name, TypeScale.ROW, p.text, TypeScale.W_MEDIUM).apply { maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END },
                        LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                    if (r.problem.isNotEmpty()) addView(badge(r.problem, if (r.problem == PluginsActivity.WINDOWS_ONLY) DevUi.BadgeTone.WARNING else DevUi.BadgeTone.NEUTRAL),
                        LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(8) })
                }
                addView(head)
                for (line in listOf(why(r), Plugins.does(r.plugin), effect(r, server != null)).filter { it.isNotEmpty() })
                    addView(tv(line, TypeScale.SUB, p.muted).apply { setPadding(dp(20), dp(2), dp(16), 0) })
                if (r.choices.size == 1) {
                    setPadding(0, 0, 0, dp(14))
                    return@item
                }
                val box = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(16), 0, dp(16), dp(6)) }
                box.segmented(r.choices.map { LABEL[it] ?: it }, 0) { i ->
                    chosen[r.id] = r.choices[i]
                    counts.text = counts(rows, chosen)
                }.also { s -> s.view.contentDescription = r.name }
                addView(box)
            }
        }
        action(ok, DevUi.Style.PRIMARY) { importChosen() }.isEnabled = rows.isNotEmpty()
        action("Cancel") { finish() }
    }

    private fun importChosen() {
        val s = app.settings
        Plugins.importApply(s.voiceActions, file, chosen, server != null)
            .onSuccess { (json, n) ->
                Plugins.forgetKeys(app.cloudKeys, s.voiceActions, json)
                s.voiceActions = json
                val did = if (server == null) "Imported" else if (chosen.containsValue("replace")) "Updated" else "Added"
                val done = if (n == 1) "$did 1 plugin" else "$did $n plugins"
                val keys = Plugins.missingKeys(app.cloudKeys, json)
                if (keys.isEmpty()) Toast.makeText(this, done, Toast.LENGTH_SHORT).show()
                else Toast.makeText(this, "$done. Add the key for ${dev.murmur.data.Prose.list(keys)}.", Toast.LENGTH_LONG).show()
                finish()
            }
            .onFailure { ui.announce(it.message.orEmpty()); Toast.makeText(this, it.message, Toast.LENGTH_LONG).show() }
    }

    companion object {
        const val TITLE = "Import plugins"
        const val ADD = "Add a plugin"
        const val UPDATE = "Update plugin"
        /** The PC's notes (`prefs.rs`). */
        const val ARRIVES_OFF = "Arrives off"
        const val CHECK_IT = "Replacing switches yours off: check it first"
        const val UNDOES_EDITS = "Replaces your changes"
        private const val EXTRA_SERVER = "server_plugin"

        val LABEL = mapOf("add" to "Import", "replace" to "Replace", "keep_both" to "Keep both", "skip" to "Skip")

        fun open(c: Context, file: Uri): Intent =
            Intent(c, PluginImportActivity::class.java).setData(file).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)

        /** Preview plugin [id] of the server's (D224). */
        fun openServer(c: Context, id: String): Intent = Intent(c, PluginImportActivity::class.java).putExtra(EXTRA_SERVER, id)

        /** What taking it does beyond the choice; "" = nothing to say. */
        fun effect(r: ImportRow, server: Boolean): String = listOfNotNull(
            UNDOES_EDITS.takeIf { r.undoesEdits }, CHECK_IT.takeIf { r.switchesOff }, ARRIVES_OFF.takeIf { server && !r.switchesOff && r.match != "same_id" },
        ).joinToString(". ")

        /** The row's second line: how it relates to the saved plugins. */
        fun why(r: ImportRow): String = when (r.match) {
            "same_id" -> "An update of your “${r.existingName}”"
            "same_name" -> "You have another plugin named “${r.existingName}”"
            else -> "New"
        }

        /** "2 new, 1 replaced, 1 Windows only": what Import will do with the current choices. */
        fun counts(rows: List<ImportRow>, chosen: Map<String, String>): String {
            val c = { r: ImportRow -> chosen[r.id] ?: r.choices.first() }
            val taken = rows.filter { c(it) != "skip" }
            val parts = listOf(
                taken.count { c(it) != "replace" } to "new",
                taken.count { c(it) == "replace" } to "replaced",
                taken.count { it.problem == PluginsActivity.WINDOWS_ONLY } to PluginsActivity.WINDOWS_ONLY,
                (rows.size - taken.size) to "skipped",
            ).filter { it.first > 0 }.map { (n, w) -> "$n $w" }
            return parts.joinToString(", ").ifEmpty { "Nothing to import" }
        }
    }
}
