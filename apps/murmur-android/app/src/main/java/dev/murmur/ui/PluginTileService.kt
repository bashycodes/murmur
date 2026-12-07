package dev.murmur.ui

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.service.MurmurService

/**
 * The "Run plugin" Quick Settings tile (docs/proposals/android-plugins.md, slice 6): runs the plugin
 * chosen in Settings › Plugins (by default the most used one), through [PluginTrampolineActivity]
 * like a launcher shortcut, so warm, cold and after-reboot starts behave the same. A tap while
 * recording stops it, as a tap on the bubble does. A deleted or switched-off choice opens the
 * Plugins page instead. On a locked phone the tap asks to unlock first, so a locked phone never
 * sends dictation out.
 */
class PluginTileService : TileService() {
    private fun look(): Look {
        val app = MurmurApp.of(this)
        val rows = Plugins.rows(app.settings.voiceActions).getOrNull().orEmpty()
        return look(rows, app.dev.tilePlugin, app.dev.pluginUsage(), app.dictationBusy.value, MurmurService.recording)
    }

    override fun onStartListening() {
        val t = qsTile ?: return
        val l = look()
        t.label = l.label
        t.subtitle = l.subtitle
        t.state = l.state
        t.icon = Icon.createWithResource(this, l.icon)
        t.updateTile()
    }

    override fun onClick() {
        if (isLocked) unlockAndRun { open() } else open()
    }

    // Android 13 has only the Intent form (14+ throws on it), so lint's "use the PendingIntent" can't apply there.
    @android.annotation.SuppressLint("StartActivityAndCollapseDeprecated")
    @Suppress("DEPRECATION")
    private fun open() {
        val id = look().plugin
        val i = if (id != null) PluginTrampolineActivity.intent(this, id) else Intent(this, PluginsActivity::class.java)
        val target = target(this, i, Build.VERSION.SDK_INT)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) startActivityAndCollapse(target as PendingIntent)
        else startActivityAndCollapse(target as Intent)
    }

    /** What the tile shows, and the plugin a tap opens (null: the Plugins page). */
    data class Look(val label: String, val subtitle: String?, val state: Int, val icon: Int, val plugin: String?)

    companion object {
        const val LABEL = "Run plugin"
        const val CHOOSE = "Choose a plugin"
        const val GONE = "Plugin not found"
        const val OFF = "Off"
        const val STOP = "Tap to stop"
        const val WORKING = "Working…"

        /** The tile's plugin: the one picked in Settings, else the most used one that is on (list order on a tie). */
        fun chosen(rows: List<PluginRow>, choice: String?, uses: Map<String, Int>): PluginRow? =
            if (choice != null) rows.firstOrNull { it.id == choice } else PluginShortcuts.top(rows, uses, 1).firstOrNull()

        /** [busy]: recording or processing; only [recording] can be stopped by a tap. */
        fun look(rows: List<PluginRow>, choice: String?, uses: Map<String, Int>, busy: Boolean, recording: Boolean): Look {
            val r = chosen(rows, choice, uses)
            return when {
                // A picked plugin that was deleted or switched off: the tap opens Plugins, where the reason shows.
                r == null && choice != null -> Look(LABEL, GONE, Tile.STATE_INACTIVE, R.drawable.ic_lw_plugin_paste, null)
                r == null -> Look(LABEL, CHOOSE, Tile.STATE_INACTIVE, R.drawable.ic_lw_plugin_paste, null)
                !r.offered -> Look(r.name, r.problem.ifEmpty { OFF }, Tile.STATE_INACTIVE, PluginsActivity.iconFor(r.sink), null)
                recording -> Look(r.name, STOP, Tile.STATE_ACTIVE, PluginsActivity.iconFor(r.sink), r.id)
                busy -> Look(r.name, WORKING, Tile.STATE_ACTIVE, PluginsActivity.iconFor(r.sink), r.id)
                else -> Look(r.name, null, Tile.STATE_INACTIVE, PluginsActivity.iconFor(r.sink), r.id)
            }
        }

        /** Android 14+ takes a PendingIntent; 13 takes the Intent itself (a new task: a service starts it). */
        fun target(c: Context, i: Intent, sdk: Int): Any =
            if (sdk >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) PendingIntent.getActivity(c, 0, i, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            else i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}
