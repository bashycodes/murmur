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
import dev.murmur.data.ImportRow
import dev.murmur.data.Plugins
import kotlin.concurrent.thread

/**
 * Import preview (docs/proposals/android-plugins.md, Screen 13; D155): the plugins of the file in
 * [Intent.getData] against the saved ones. Counts (new / replaced / Windows only), one row per plugin
 * with its choice (Import or Skip; Replace or Skip for an update; Keep both, Replace or Skip for a
 * name clash), Import / Cancel. Nothing is saved before Import; a plugin the phone can't run is
 * imported with its badge, never dropped.
 */
class PluginImportActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private var file = ""
    private val chosen = mutableMapOf<String, String>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        val uri = intent.data ?: return finish()
        thread(name = "plugins-import-read") {
            val text = runCatching {
                contentResolver.openInputStream(uri)!!.use { it.readNBytes(Plugins.MAX_FILE_BYTES + 1) }.toString(Charsets.UTF_8)
            }
            runOnUiThread { if (!isFinishing && !isDestroyed) show(text) }
        }
    }

    /** [text] = the file, or why it couldn't be read (said as is, not "not a plugins file"). */
    private fun show(text: Result<String>) = with(ui) {
        file = text.getOrDefault("")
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

    private fun LinearLayout.preview(rows: List<ImportRow>) = with(ui) {
        rows.forEach { chosen[it.id] = it.choices.first() }
        val counts = tv(counts(rows, chosen), TypeScale.SUB, p.muted).apply {
            setPadding(dp(4), dp(4), dp(4), dp(8))
            accessibilityLiveRegion = android.view.View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        addView(counts)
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
                addView(tv(why(r), TypeScale.SUB, p.muted).apply { setPadding(dp(20), dp(2), dp(16), 0) })
                val box = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(16), 0, dp(16), dp(6)) }
                box.segmented(r.choices.map { LABEL[it] ?: it }, 0) { i ->
                    chosen[r.id] = r.choices[i]
                    counts.text = counts(rows, chosen)
                }.also { s -> s.view.contentDescription = r.name }
                addView(box)
            }
        }
        action("Import", DevUi.Style.PRIMARY) { importChosen() }.isEnabled = rows.isNotEmpty()
        action("Cancel") { finish() }
    }

    private fun importChosen() {
        val s = app.settings
        Plugins.importApply(s.voiceActions, file, chosen)
            .onSuccess { (json, n) ->
                s.voiceActions = json
                Toast.makeText(this, if (n == 1) "Imported 1 plugin" else "Imported $n plugins", Toast.LENGTH_SHORT).show()
                finish()
            }
            .onFailure { ui.announce(it.message.orEmpty()); Toast.makeText(this, it.message, Toast.LENGTH_LONG).show() }
    }

    companion object {
        const val TITLE = "Import plugins"

        val LABEL = mapOf("add" to "Import", "replace" to "Replace", "keep_both" to "Keep both", "skip" to "Skip")

        fun open(c: Context, file: Uri): Intent =
            Intent(c, PluginImportActivity::class.java).setData(file).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)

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
