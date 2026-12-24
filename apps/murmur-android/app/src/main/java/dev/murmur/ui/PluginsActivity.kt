package dev.murmur.ui

import android.app.Activity
import android.app.Dialog
import android.content.Intent
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.admin.ServerPlugins
import dev.murmur.data.ImportRow
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import kotlin.concurrent.thread

/**
 * Menu › Plugins (docs/proposals/android-plugins.md, Screens 1–2): every plugin as a row like
 * the PC's (an icon from what it does on a colour from its id, the name, what it does or why it
 * can't run here, and its switch), "New plugin" (the template picker) and the empty state. A row
 * opens [PluginEditorActivity]. The store is the PC's `voice_actions` block, read and changed only
 * through [Plugins]; reloaded on every resume, so an edit shows when you come back. Import / Export
 * in the top bar move plugins between the phone and the PC as a plugins file (D155).
 */
class PluginsActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private var listBox: LinearLayout? = null
    /** The server's plugins file (D224); "" = none. */
    private var serverFile = ""

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        with(ui) {
            fabPage(R.drawable.ic_lw_plus, NEW, { pickTemplate() }, t.bg) {
                topBar(TITLE, DevUi.TopNav.BACK, { finish() }, actions = listOf(
                    DevUi.TopAction(R.drawable.ic_scr_import, IMPORT) { pickFile() },
                    DevUi.TopAction(R.drawable.ic_scr_share, EXPORT) { export() },
                ))
                listBox = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
            }
        }
        // The kept copy at once, then the server's.
        thread(name = "server-plugins") {
            for (fetch in listOf(false, true)) {
                val file = runCatching { ServerPlugins.load(this, fetch) }.getOrDefault("")
                runOnUiThread { if (!isFinishing && !isDestroyed && file != serverFile) { serverFile = file; fill() } }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        fill()
    }

    private fun fill(): Unit = with(ui) {
        val box = listBox ?: return@with
        box.removeAllViews()
        val rows = Plugins.rows(app.settings.voiceActions).getOrElse { e ->
            box.banner().show(e.message.orEmpty(), Tone.BAD)
            return@with
        }
        if (rows.isEmpty()) {
            box.card { emptyState("No plugins yet", INTRO) }
        } else {
            box.note(INTRO)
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
        box.card { navRow(null, FROM_SERVER, if (n == 0) "" else if (n == 1) "1 update" else "$n updates") { pickFromServer(rows) } }
    }

    private fun pickFromServer(rows: List<ImportRow>) = with(ui) {
        pick(FROM_SERVER) { d ->
            for (r in rows) {
                val p = r.plugin ?: continue
                val state = when (r.choices.first()) { "skip" -> "Added"; "replace" -> "Update"; else -> r.problem }
                val sub = listOf(Plugins.does(p), state).filter { it.isNotEmpty() }.joinToString(" · ")
                val open = r.choices.first() != "skip"
                navRow(iconFor(p), r.name, sub, chevron = open) {
                    d.dismiss()
                    startActivity(PluginImportActivity.openServer(this@PluginsActivity, r.id))
                }.view.isEnabled = open
            }
        }
    }

    /**
     * D157 (Screens 17): "Allow automation apps" (off by default) and, when on, the key masked with Copy and
     * Regenerate, and the Tasker block (key masked on screen, whole in the copy; both copies are sensitive clips).
     */
    private fun automation(box: LinearLayout, example: String): Unit = with(ui) {
        val store = dev.murmur.automation.AutomationStore(this@PluginsActivity)
        box.sectionLabel("Automation")
        box.card {
            toggleRow(AUTOMATION, AUTOMATION_RISK, store.enabled).onChange { on -> store.enabled = on; fill() }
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
                    chip(SHOW_DETAILS) { b ->
                        val open = details.visibility != View.VISIBLE
                        details.visibility = if (open) View.VISIBLE else View.GONE
                        b.text = if (open) HIDE_DETAILS else SHOW_DETAILS
                    },
                )
                addView(details)
            }
        }
    }

    private fun copy(label: String, secret: String) =
        ui.announce(if (dev.murmur.admin.SecretClip.copy(this, label, secret)) "Copied" else "Couldn't copy")

    /** One plugin: icon, name (two lines, no preview), why it can't run here, and its switch (off-limits when it can't run here). */
    private fun row(r: PluginRow): View = with(ui) {
        val glyph = glyph(ui, r)
        val name = tv(r.name, TypeScale.ROW, if (r.runnable) p.text else p.muted, TypeScale.W_MEDIUM).apply {
            maxLines = 2; ellipsize = android.text.TextUtils.TruncateAt.END
        }
        val texts = LinearLayout(this@PluginsActivity).apply {
            orientation = LinearLayout.VERTICAL
            addView(name)
            if (r.problem.isNotEmpty()) addView(badge(r.problem, if (r.problem == WINDOWS_ONLY) DevUi.BadgeTone.WARNING else DevUi.BadgeTone.NEUTRAL),
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(3) })
        }
        val sw: Switch = designSwitch(r.enabled && r.runnable).apply {
            isEnabled = r.runnable
            minHeight = dp(48); minimumHeight = dp(48)
            contentDescription = r.name
            setOnCheckedChangeListener { _, on -> setOn(r, on) }
        }
        LinearLayout(this@PluginsActivity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(20), dp(14), dp(16), dp(14))
            minimumHeight = dp(72)
            background = ripple(null)
            isClickable = true; isFocusable = true
            setOnClickListener { startActivity(PluginEditorActivity.edit(this@PluginsActivity, r.id)) }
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
        val choices = listOf("" to "$MOST_USED ($top)") + offered.map { it.id to it.name }
        // A picked plugin now off or deleted: say so, as the tile does, until another is picked (-1 = none checked).
        val now = choices.indexOfFirst { it.first == app.dev.tilePlugin.orEmpty() }
        box.card {
            navRow(null, TILE, choices.getOrNull(now)?.second ?: TILE_GONE) {
                android.app.AlertDialog.Builder(this@PluginsActivity).setTitle(TILE)
                    .setSingleChoiceItems(choices.map { it.second }.toTypedArray(), now) { d, i ->
                        app.dev.tilePlugin = choices[i].first.ifEmpty { null }; d.dismiss(); fill()
                    }
                    .setNegativeButton("Cancel", null).show()
            }
        }
    }

    /** Screen 2: the templates, each with its output icon and one line; picking one opens the editor. */
    private fun pickTemplate() = with(ui) {
        pick(NEW, "Start from a template; you can change it after.") { d ->
            for (tpl in Plugins.TEMPLATES) navRow(PluginIcons.res(tpl.icon) ?: iconFor(tpl.sink), tpl.title, tpl.description) {
                d.dismiss()
                startActivity(PluginEditorActivity.create(this@PluginsActivity, tpl.id))
            }
        }
    }

    /** A dialog of [rows] to pick one from. */
    private fun pick(title: String, hint: String = "", rows: LinearLayout.(Dialog) -> Unit) = with(ui) {
        val d = Dialog(this@PluginsActivity)
        val col = LinearLayout(this@PluginsActivity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(20), dp(16), dp(12))
            addView(tv(title, TypeScale.HEADING, p.text, TypeScale.W_BOLD).apply { setPadding(dp(4), 0, dp(4), dp(4)); isAccessibilityHeading = true })
            if (hint.isNotEmpty()) note(hint)
            card { rows(d) }
        }
        // Scrolls when the rows outgrow the screen (many plugins, large font); the corners stay put.
        d.setContentView(ScrollView(this@PluginsActivity).apply { background = rounded(t.bgSettings, 28); clipToOutline = true; addView(col) })
        d.window?.setBackgroundDrawableResource(android.R.color.transparent)
        d.show()
    }

    // ---- export / import (D155): the file's format and the merge are Rust's ----

    @Suppress("DEPRECATION")
    private fun pickFile() = startActivityForResult(
        Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), REQ_IMPORT,
    )

    /** Screen 13's Export: the file name, Save (system file picker) or Share (as text). */
    private fun export() {
        val file = Plugins.exportFile(app.settings.voiceActions).getOrElse { e ->
            Toast.makeText(this, e.message, Toast.LENGTH_LONG).show(); return
        }
        val name = Plugins.fileName(java.time.LocalDate.now())
        android.app.AlertDialog.Builder(this)
            .setTitle(EXPORT).setMessage(name)
            .setNegativeButton("Cancel", null)
            .setNeutralButton("Share") { _, _ ->
                val send = Intent(Intent.ACTION_SEND).setType("text/plain")
                    .putExtra(Intent.EXTRA_TEXT, file).putExtra(Intent.EXTRA_SUBJECT, name)
                startActivity(Intent.createChooser(send, EXPORT))
            }
            .setPositiveButton("Save") { _, _ ->
                @Suppress("DEPRECATION")
                startActivityForResult(
                    Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/json")
                        .putExtra(Intent.EXTRA_TITLE, name),
                    REQ_EXPORT,
                )
            }
            .show()
    }

    @Deprecated("platform Activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val uri = data?.data ?: return
        if (resultCode != RESULT_OK) return
        when (requestCode) {
            REQ_IMPORT -> startActivity(PluginImportActivity.open(this, uri))
            REQ_EXPORT -> {
                // Made again from the store: the activity may have been recreated behind the picker.
                val text = Plugins.exportFile(app.settings.voiceActions)
                thread(name = "plugins-export") {
                    val r = runCatching { contentResolver.openOutputStream(uri, "wt")!!.use { it.write(text.getOrThrow().toByteArray(Charsets.UTF_8)) } }
                    runOnUiThread { Toast.makeText(this, r.fold({ "Plugins exported" }, { "Export failed: ${it.message}" }), Toast.LENGTH_LONG).show() }
                }
            }
        }
    }

    companion object {
        const val TITLE = "Plugins"
        const val IMPORT = "Import plugins"
        const val FROM_SERVER = "From your Murmur server"
        const val EXPORT = "Export plugins"
        private const val REQ_IMPORT = 40
        private const val REQ_EXPORT = 41
        const val NEW = "New plugin"
        const val WINDOWS_ONLY = "Windows only"
        const val TILE = "Quick Settings tile"
        const val MOST_USED = "Most used"
        const val TILE_GONE = "Plugin off or deleted"
        const val SHOW_DETAILS = "Show details"
        const val HIDE_DETAILS = "Hide details"
        const val AUTOMATION = "Allow automation apps"
        const val AUTOMATION_RISK = "Apps like Tasker can run plugins with the key below."
        const val INTRO = "Send what you say to a web address, a card or an app."

        /** The glyph's background and ink: the plugin's colour, grey when it can't run here. */
        internal fun colors(t: Tokens, r: PluginRow): Pair<Int, Int> = if (!r.runnable) t.badgeNeutralBg to t.badgeNeutralFg else when (Plugins.accent(r.id)) {
            Plugins.Accent.FATHOM -> t.routePhoneBg to t.routePhoneFg
            Plugins.Accent.DAWN -> t.routeServerBg to t.routeServerFg
            Plugins.Accent.GLOW -> t.routeCloudBg to t.routeCloudFg
        }

        /** The plugin's 40 dp tile: its output's icon on its colour (also the share sheet's rows). */
        internal fun glyph(ui: DevUi, r: PluginRow): View = with(ui) {
            val (bg, fg) = colors(t, r)
            android.widget.FrameLayout(ctx).apply {
                background = rounded(bg, 12)
                addView(icon(iconFor(r), fg, 20), android.widget.FrameLayout.LayoutParams(dp(20), dp(20), Gravity.CENTER))
            }
        }

        /** The plugin's own icon (D191), else its output's. */
        fun iconFor(r: PluginRow): Int = PluginIcons.res(r.icon) ?: iconFor(r.sink)

        fun iconFor(sink: String): Int = when (sink) {
            "webhook", "tasker" -> R.drawable.ic_lw_plugin_webhook
            "popup" -> R.drawable.ic_lw_plugin_popup
            "system" -> R.drawable.ic_lw_external
            "script" -> R.drawable.ic_lw_plugin_script
            else -> R.drawable.ic_lw_plugin_paste
        }

        /** Drawer row: how many plugins, and how many are on. */
        fun summary(actionsJson: String): String {
            val rows = Plugins.rows(actionsJson).getOrNull() ?: return ""
            val on = rows.count { it.offered }
            return when {
                rows.isEmpty() -> "Send what you say to a web address or a card"
                else -> "${rows.size} plugin${if (rows.size == 1) "" else "s"}, $on on"
            }
        }
    }
}
