package dev.murmur.ui

import android.app.Activity
import android.app.Dialog
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.admin.ServerPlugins
import dev.murmur.data.ImportRow
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import kotlin.concurrent.thread

/**
 * Every plugin as a row like the PC's (an icon from what it does on a colour from its id, the name, what it
 * does or why it can't run here, and its switch), the server's plugins, the tile picker and the automation
 * block: the content of the Plugins tab and of [PluginsActivity]. A row opens [PluginEditorActivity]. The
 * store is the PC's `voice_actions` block, read and changed only through [Plugins]; the host calls [load]
 * whenever it shows, so an edit is there when you come back.
 */
internal class PluginsList(private val activity: Activity, private val ui: DevUi) {
    private val app get() = MurmurApp.of(activity)
    val view = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
    /** The server's plugins file (D224); "" = none. */
    private var serverFile = ""

    /** A read of the server's plugins runs; [again]: the page was shown meanwhile, and the server may be another one now. */
    private var loading = false
    private var again = false

    /** For the host, whenever it shows: the plugins as stored now, then the server's (the kept copy at once, then its own). */
    fun load() {
        fill()
        loadServer()
    }

    private fun loadServer() {
        again = loading
        if (loading) return
        loading = true
        thread(name = "server-plugins") {
            for (fetch in listOf(false, true)) {
                val file = runCatching { ServerPlugins.load(activity, fetch) }.getOrDefault("")
                activity.runOnUiThread { if (alive() && file != serverFile) { serverFile = file; fill() } }
            }
            activity.runOnUiThread { loading = false; if (again && alive()) loadServer() }
        }
    }

    private fun alive() = !activity.isFinishing && !activity.isDestroyed

    private fun fill(): Unit = with(ui) {
        val box = view
        box.removeAllViews()
        val rows = Plugins.rows(app.settings.voiceActions).getOrElse { e ->
            box.banner().show(e.message.orEmpty(), Tone.BAD)
            return@with
        }
        if (rows.isEmpty()) {
            box.card { emptyState("No plugins yet", PluginsActivity.INTRO) }
        } else {
            box.note(PluginsActivity.INTRO)
            val (here, pc) = rows.partition { it.runnable }
            if (here.isNotEmpty()) { box.sectionLabel("On this phone"); box.card { here.forEach { addView(row(it)) } } }
            if (pc.isNotEmpty()) { box.sectionLabel("Only on your PC"); box.card { pc.forEach { addView(row(it)) } } }
            here.filter { it.offered }.takeIf { it.isNotEmpty() }?.let { tilePicker(box, it) }
        }
        serverRow(box)
        automation(box, rows.firstOrNull { it.offered }?.name ?: "Notes")
    }

    /** D224: the server's plugins, when it has any, and how many added ones have an update. */
    private fun serverRow(box: LinearLayout): Unit = with(ui) {
        val rows = ServerPlugins.rows(app.settings.voiceActions, serverFile).ifEmpty { return@with }
        val n = rows.count { it.match == "same_id" && it.choices.first() == "replace" }
        box.card { navRow(null, PluginsActivity.FROM_SERVER, if (n == 0) "" else if (n == 1) "1 update" else "$n updates") { pickFromServer(rows) } }
    }

    private fun pickFromServer(rows: List<ImportRow>) = with(ui) {
        pick(PluginsActivity.FROM_SERVER) { d ->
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

    /**
     * D157 (Screens 17): "Allow automation apps" (off by default) and, when on, the key masked with Copy and
     * Regenerate, and the Tasker block (key masked on screen, whole in the copy; both copies are sensitive clips).
     */
    private fun automation(box: LinearLayout, example: String): Unit = with(ui) {
        val store = dev.murmur.automation.AutomationStore(activity)
        box.sectionLabel("Automation")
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

    /** One plugin: icon, name (two lines, no preview), why it can't run here, and its switch (off-limits when it can't run here). */
    private fun row(r: PluginRow): View = with(ui) {
        val glyph = PluginsActivity.glyph(ui, r)
        val name = tv(r.name, TypeScale.ROW, if (r.runnable) p.text else p.muted, TypeScale.W_MEDIUM).apply {
            maxLines = 2; ellipsize = android.text.TextUtils.TruncateAt.END
        }
        val texts = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            addView(name)
            if (r.problem.isNotEmpty()) addView(badge(r.problem, if (r.problem == PluginsActivity.WINDOWS_ONLY) DevUi.BadgeTone.WARNING else DevUi.BadgeTone.NEUTRAL),
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(3) })
        }
        val sw: Switch = designSwitch(r.enabled && r.runnable).apply {
            isEnabled = r.runnable
            minHeight = dp(48); minimumHeight = dp(48)
            contentDescription = r.name
            setOnCheckedChangeListener { _, on -> setOn(r, on) }
        }
        LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(20), dp(14), dp(16), dp(14))
            minimumHeight = dp(72)
            background = ripple(null)
            isClickable = true; isFocusable = true
            setOnClickListener { activity.startActivity(PluginEditorActivity.edit(activity, r.id)) }
            addView(glyph, LinearLayout.LayoutParams(dp(40), dp(40)).apply { marginEnd = dp(14) })
            addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginEnd = dp(12) })
            addView(sw)
            contentDescription = listOf(r.name, r.problem).filter { it.isNotEmpty() }.joinToString(", ")
            for (i in 0 until childCount) if (getChildAt(i) !== sw) getChildAt(i).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, "Edit"))
                }
            }
        }
    }

    private fun setOn(r: PluginRow, on: Boolean) {
        val s = app.settings
        Plugins.save(s.voiceActions, Plugins.enable(r.id, on))
            .onSuccess { s.voiceActions = it.first }
            .onFailure { ui.announce(it.message.orEmpty()); fill() }
    }

    /** Screen 11 (A16): one row naming the plugin the Quick Settings tile runs; a tap picks another (until then, the most used). */
    private fun tilePicker(box: LinearLayout, offered: List<PluginRow>) = with(ui) {
        val top = PluginTileService.chosen(offered, null, app.dev.pluginUsage())?.name.orEmpty()
        val choices = listOf("" to "${PluginsActivity.MOST_USED} ($top)") + offered.map { it.id to it.name }
        // A picked plugin now off or deleted: say so, as the tile does, until another is picked (-1 = none checked).
        val now = choices.indexOfFirst { it.first == app.dev.tilePlugin.orEmpty() }
        box.card {
            navRow(null, PluginsActivity.TILE, choices.getOrNull(now)?.second ?: PluginsActivity.TILE_GONE) {
                android.app.AlertDialog.Builder(activity).setTitle(PluginsActivity.TILE)
                    .setSingleChoiceItems(choices.map { it.second }.toTypedArray(), now) { d, i ->
                        app.dev.tilePlugin = choices[i].first.ifEmpty { null }; d.dismiss(); fill()
                    }
                    .setNegativeButton("Cancel", null).show()
            }
        }
    }

    /** Screen 2: the templates, each with its output icon and one line; picking one opens the editor. */
    fun pickTemplate() = with(ui) {
        pick(PluginsActivity.NEW, "Start from a template; you can change it after.") { d ->
            for (tpl in Plugins.TEMPLATES) navRow(PluginIcons.res(tpl.icon) ?: PluginsActivity.iconFor(tpl.sink), tpl.title, tpl.description) {
                d.dismiss()
                activity.startActivity(PluginEditorActivity.create(activity, tpl.id))
            }
        }
    }

    /** A dialog of [rows] to pick one from. */
    private fun pick(title: String, hint: String = "", rows: LinearLayout.(Dialog) -> Unit) = with(ui) {
        val d = Dialog(activity)
        val col = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(20), dp(16), dp(12))
            addView(tv(title, TypeScale.HEADING, p.text, TypeScale.W_BOLD).apply { setPadding(dp(4), 0, dp(4), dp(4)); isAccessibilityHeading = true })
            if (hint.isNotEmpty()) note(hint)
            card { rows(d) }
        }
        // Scrolls when the rows outgrow the screen (many plugins, large font); the corners stay put.
        d.setContentView(ScrollView(activity).apply { background = rounded(t.bgSettings, 28); clipToOutline = true; addView(col) })
        d.window?.setBackgroundDrawableResource(android.R.color.transparent)
        d.show()
    }
}
