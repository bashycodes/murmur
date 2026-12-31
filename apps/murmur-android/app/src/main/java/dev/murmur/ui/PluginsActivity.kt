package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import kotlin.concurrent.thread

/**
 * The plugins on a screen of their own ([PluginsList]), as the Plugins tab shows them. Import / Export move
 * plugins between the phone and the PC as a plugins file (D155); the tab starts them here with
 * [transfer], and the screen closes when that is over.
 */
class PluginsActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private lateinit var list: PluginsList
    /** Set: opened for this import or export only. */
    private val only get() = intent.getStringExtra(EXTRA_TRANSFER)
    /** A file picker is over this screen: a recreation behind it must not open a second one. */
    private var waiting = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        waiting = savedInstanceState?.getBoolean(STATE_WAITING) == true
        with(ui) {
            fabPage(R.drawable.ic_lw_plus, NEW, { pickTemplate() }, t.bg) {
                topBar(TITLE, DevUi.TopNav.BACK, { finish() }, actions = listOf(
                    DevUi.TopAction(R.drawable.ic_scr_import, IMPORT) { pickFile() },
                    DevUi.TopAction(R.drawable.ic_scr_share, EXPORT) { export() },
                ))
                list = PluginsList(this@PluginsActivity, ui).also { addView(it.view) }
            }
        }
        if (!waiting) when (only) { IMPORT -> pickFile(); EXPORT -> export() }
    }

    override fun onResume() {
        super.onResume()
        list.load()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(STATE_WAITING, waiting)
    }

    private fun pickTemplate() = list.pickTemplate()

    private fun done() { if (only != null) finish() }

    // ---- export / import (D155): the file's format and the merge are Rust's ----

    @Suppress("DEPRECATION")
    private fun pickFile() {
        waiting = true
        startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), REQ_IMPORT)
    }

    /** Screen 13's Export: the file name, Save (system file picker) or Share (as text). */
    private fun export() {
        val file = Plugins.exportFile(app.settings.voiceActions).getOrElse { e ->
            Toast.makeText(this, e.message, Toast.LENGTH_LONG).show(); return done()
        }
        val name = Plugins.fileName(java.time.LocalDate.now())
        android.app.AlertDialog.Builder(this)
            .setTitle(EXPORT).setMessage(name)
            .setNegativeButton("Cancel") { _, _ -> done() }
            .setOnCancelListener { done() }
            .setNeutralButton("Share") { _, _ ->
                val send = Intent(Intent.ACTION_SEND).setType("text/plain")
                    .putExtra(Intent.EXTRA_TEXT, file).putExtra(Intent.EXTRA_SUBJECT, name)
                startActivity(Intent.createChooser(send, EXPORT))
                done()
            }
            .setPositiveButton("Save") { _, _ ->
                waiting = true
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
        waiting = false
        val uri = data?.data?.takeIf { resultCode == RESULT_OK } ?: return done()
        when (requestCode) {
            REQ_IMPORT -> { startActivity(PluginImportActivity.open(this, uri)); done() }
            REQ_EXPORT -> {
                // Made again from the store: the activity may have been recreated behind the picker.
                val text = Plugins.exportFile(app.settings.voiceActions)
                thread(name = "plugins-export") {
                    val r = runCatching { contentResolver.openOutputStream(uri, "wt")!!.use { it.write(text.getOrThrow().toByteArray(Charsets.UTF_8)) } }
                    runOnUiThread { Toast.makeText(this, r.fold({ "Plugins exported" }, { "Export failed: ${it.message}" }), Toast.LENGTH_LONG).show(); done() }
                }
            }
        }
    }

    companion object {
        const val TITLE = "Plugins"
        const val IMPORT = "Import plugins"
        const val FROM_SERVER = "From your Murmur server"
        const val EXPORT = "Export plugins"
        /** [IMPORT] or [EXPORT]: only that ([transfer]). */
        private const val EXTRA_TRANSFER = "transfer"
        private const val STATE_WAITING = "waiting"
        /** Runs [what] ([IMPORT] or [EXPORT]) over the screen that starts it. */
        fun transfer(ctx: android.content.Context, what: String): Intent = Intent(ctx, PluginsActivity::class.java).putExtra(EXTRA_TRANSFER, what)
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
    }
}
