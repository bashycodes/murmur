package dev.murmur.ui

import android.app.Activity
import android.app.Dialog
import android.os.SystemClock
import android.view.View
import android.view.ViewConfiguration
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.admin.ServerPlugins
import dev.murmur.data.Functions
import dev.murmur.data.ImportRow
import dev.murmur.data.Plugins
import dev.murmur.data.TaskerOutput
import kotlin.concurrent.thread

/** "Add a plugin": a template that works as it is, is added with one tap; the others open the form. Shown by [PluginsActivity]. */
internal class AddPluginPage(private val activity: Activity, private val ui: DevUi) {
    private val app get() = MurmurApp.of(activity)
    val view = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
    private val needsAi: View
    private val server: LinearLayout
    /** Under each one-tap template's row, where [showAdded] says what it did: the row stays under the finger. */
    private val lines = HashMap<String, LinearLayout>()
    /** The template whose line shows, and the plugin it made. */
    var added: Pair<String, String>? = null
        private set
    /** Until then a tap may be the second one of a double tap, on what has just moved under the finger. */
    private var settled = 0L

    init {
        with(ui) {
            val templates = Plugins.picker(TaskerOutput.installed(activity) != null)
            fun LinearLayout.template(t: Plugins.Template, go: () -> Unit) =
                navRow(PluginIcons.res(t.icon) ?: dev.murmur.R.drawable.ic_lw_plus, t.title, t.description, endIcon = if (t.ready) dev.murmur.R.drawable.ic_lw_plus else dev.murmur.R.drawable.ic_lw_chevron) { tap(go) }
            needsAi = view.card { navRow(null, NEEDS_PLACE, NEEDS_PLACE_LINE) { activity.startActivity(FunctionsPage.intent(activity, Functions.Fn.COMMANDS)) } }
            view.card {
                for (t in templates.filter { it.ready }) {
                    template(t) { add(t) }
                    lines[t.id] = item { visibility = View.GONE }
                }
            }
            lateinit var fromServer: LinearLayout
            view.card {
                for (t in templates.filter { !it.ready }) {
                    if (t.id == "blank") fromServer = item { visibility = View.GONE }
                    template(t) { activity.startActivity(PluginEditorActivity.create(activity, t.id)) }
                }
            }
            server = fromServer
        }
    }

    /** For the host, whenever it shows. */
    fun load() {
        needsAi.visibility = if (pluginsAiReady(app)) View.GONE else View.VISIBLE
        showServer()
        loadServer()
    }

    // ---- one tap ----

    private fun tap(go: () -> Unit) { if (SystemClock.uptimeMillis() >= settled) go() }

    private fun add(t: Plugins.Template) {
        // Its line is there: a second tap would make a second one.
        if (added?.first == t.id) return
        val s = app.settings
        Plugins.save(s.voiceActions, Plugins.fromTemplate(t))
            .onSuccess { (json, id) -> s.voiceActions = json; showAdded(t.id, id) }
            .onFailure { Toast.makeText(activity, it.message, Toast.LENGTH_LONG).show() }
    }

    /** Says under [template]'s row that it made plugin [id]; the last one's line goes. */
    fun showAdded(template: String, id: String) {
        hideAdded()
        val line = lines[template] ?: return
        added = template to id
        val name = Plugins.TEMPLATES.first { it.id == template }.title
        with(ui) {
            line.actionLine("$name added. Hold the bubble to use it.", "Undo" to { tap { undo(id) } },
                "Edit" to { tap { activity.startActivity(PluginEditorActivity.edit(activity, id)) } })
        }
        line.visibility = View.VISIBLE
    }

    /** Also for the host, when the page is left. */
    fun hideAdded() {
        added = null
        settled = SystemClock.uptimeMillis() + ViewConfiguration.getDoubleTapTimeout()
        for (l in lines.values) { l.removeAllViews(); l.visibility = View.GONE }
    }

    private fun undo(id: String) {
        val s = app.settings
        Plugins.save(s.voiceActions, Plugins.delete(id))
            .onSuccess { s.voiceActions = it.first; hideAdded() }
            .onFailure { Toast.makeText(activity, it.message, Toast.LENGTH_LONG).show() }
    }

    // ---- the server's plugins (D224) ----

    /** The server's plugins file; "" = none. */
    private var serverFile = ""

    /** A read of the server's plugins runs; [again]: the page was shown meanwhile, and the server may be another one now. */
    private var loading = false
    private var again = false

    /** The kept copy at once, then the server's own. */
    private fun loadServer() {
        again = loading
        if (loading) return
        loading = true
        thread(name = "server-plugins") {
            for (fetch in listOf(false, true)) {
                val file = runCatching { ServerPlugins.load(activity, fetch) }.getOrDefault("")
                activity.runOnUiThread { if (alive() && file != serverFile) { serverFile = file; showServer() } }
            }
            activity.runOnUiThread { loading = false; if (again && alive()) loadServer() }
        }
    }

    private fun alive() = !activity.isFinishing && !activity.isDestroyed

    /** Its row, only when it offers any, with how many added ones have an update. */
    private fun showServer(): Unit = with(ui) {
        val rows = ServerPlugins.rows(app.settings.voiceActions, serverFile)
        val n = rows.count { it.match == "same_id" && it.choices.first() == "replace" }
        server.removeAllViews()
        server.visibility = if (rows.isEmpty()) View.GONE else View.VISIBLE
        if (rows.isNotEmpty()) server.navRow(dev.murmur.R.drawable.ic_scr_import, PluginsActivity.FROM_SERVER, if (n == 0) "" else if (n == 1) "1 update" else "$n updates") { tap { pickFromServer(rows) } }
    }

    private fun pickFromServer(rows: List<ImportRow>) = with(ui) {
        val d = Dialog(activity)
        val col = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(20), dp(16), dp(12))
            addView(tv(PluginsActivity.FROM_SERVER, TypeScale.HEADING, p.text, TypeScale.W_BOLD).apply { setPadding(dp(4), 0, dp(4), dp(4)); isAccessibilityHeading = true })
            card {
                for (r in rows) {
                    val state = when (r.choices.first()) { "skip" -> "Added"; "replace" -> "Update"; else -> r.problem }
                    val sub = listOf(Plugins.does(r.plugin), state).filter { it.isNotEmpty() }.joinToString(" · ")
                    val open = r.choices.first() != "skip"
                    navRow(PluginsActivity.iconFor(r.plugin), r.name, sub, chevron = open) {
                        d.dismiss()
                        activity.startActivity(PluginImportActivity.openServer(activity, r.id))
                    }.view.isEnabled = open
                }
            }
        }
        // Scrolls when the rows outgrow the screen (many plugins, large font); the corners stay put.
        d.setContentView(ScrollView(activity).apply { background = rounded(t.bgSettings, 28); clipToOutline = true; addView(col) })
        d.window?.setBackgroundDrawableResource(android.R.color.transparent)
        d.show()
    }

    companion object {
        const val NEEDS_PLACE = "These need AI"
        const val NEEDS_PLACE_LINE = "Choose where it runs"
    }
}

/**
 * "Automation apps" (D157, Screens 17): "Allow automation apps" (off by default) and, when on, the key masked with Copy
 * and Regenerate, and the Tasker block (key masked on screen, whole in the copy; both copies are sensitive clips).
 * Shown by [PluginsActivity].
 */
internal class AutomationPage(private val activity: Activity, private val ui: DevUi) {
    val view = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }

    init { fill() }

    private fun fill(): Unit = with(ui) {
        val box = view
        val example = Plugins.rows(MurmurApp.of(activity).settings.voiceActions).getOrNull()?.firstOrNull { it.offered }?.name ?: "Notes"
        val store = dev.murmur.automation.AutomationStore(activity)
        box.removeAllViews()
        box.card {
            toggleRow(PluginsActivity.AUTOMATION, PluginsActivity.AUTOMATION_RISK, store.enabled).onChange { on -> store.enabled = on; fill() }
            val key = store.key()
            if (!store.enabled || key == null) return@card
            item {
                infoRow("Automation key", dev.murmur.data.CloudText.mask(key))
                chipRow(
                    chip("Copy") { copy("Automation key", key) },
                    chip("Regenerate") {
                        confirm("New automation key?", "Flows that use the old key stop working until you paste the new one.", "Regenerate", onYes = {
                            store.regenerate(); fill()
                        })
                    },
                )
            }
            item {
                // A16: the intent text only on request; the copy holds all of it.
                val details = LinearLayout(context).apply {
                    orientation = LinearLayout.VERTICAL; visibility = View.GONE
                    addView(tv("Tasker: Send Intent", TypeScale.META, p.muted).apply { setPadding(dp(20), dp(12), dp(20), 0) })
                    selectableText(dev.murmur.automation.Automation.taskerBlock(dev.murmur.data.CloudText.mask(key), example), TypeScale.SUB).apply {
                        typeface = android.graphics.Typeface.MONOSPACE
                    }
                }
                chipRow(
                    chip("Copy setup") { copy("Copy setup", dev.murmur.automation.Automation.taskerBlock(key, example)) },
                    chip(PluginsActivity.SHOW_DETAILS) { b ->
                        val open = details.visibility != View.VISIBLE
                        details.visibility = if (open) View.VISIBLE else View.GONE
                        b.text = if (open) PluginsActivity.HIDE_DETAILS else PluginsActivity.SHOW_DETAILS
                    },
                )
                addView(details)
            }
        }
    }

    private fun copy(label: String, secret: String) =
        ui.announce(if (dev.murmur.admin.SecretClip.copy(activity, label, secret)) "Copied" else "Couldn't copy")
}
