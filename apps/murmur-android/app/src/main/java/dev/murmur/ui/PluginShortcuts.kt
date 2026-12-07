package dev.murmur.ui

import android.content.Context
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.Icon
import dev.murmur.MurmurApp
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins

/**
 * Plugins as launcher shortcuts (docs/proposals/android-plugins.md, slice 5): the most used plugins
 * in the app icon's long-press menu (dynamic shortcuts), "Add to home screen" per plugin (pinned),
 * each opening [PluginTrampolineActivity]. Shortcut ids are `plugin:<plugin id>`.
 */
object PluginShortcuts {
    const val PREFIX = "plugin:"
    /** Most launchers show 4 shortcuts in the long-press menu. */
    const val MAX = 4

    /** The menu's plugins: on and runnable here, most used first, list order on a tie. */
    fun top(rows: List<PluginRow>, uses: Map<String, Int>, max: Int = MAX): List<PluginRow> =
        rows.filter { it.offered }.sortedByDescending { uses[it.id] ?: 0 }.take(max)

    /**
     * Re-publishes the menu after a plugin change or use, and renames pinned shortcuts with their
     * plugin. Never throws: a shortcut problem must not break saving a plugin.
     */
    fun sync(ctx: Context) {
        runCatching {
            val sm = ctx.getSystemService(ShortcutManager::class.java) ?: return
            val s = MurmurApp.of(ctx).settings
            val rows = Plugins.rows(s.voiceActions).getOrNull() ?: return
            val room = (sm.maxShortcutCountPerActivity - sm.manifestShortcuts.size).coerceIn(0, MAX)
            val want = top(rows, MurmurApp.of(ctx).dev.pluginUsage(), room)
            // Calls are rate-limited in the background: only when the menu's plugins, order or names change.
            val have = sm.dynamicShortcuts.sortedBy { it.rank }.map { it.id to it.shortLabel.toString() }
            if (want.map { PREFIX + it.id to it.name } != have) sm.setDynamicShortcuts(want.mapIndexed { i, r -> info(ctx, r, i) })
            // shortcut: a pinned shortcut follows a rename only; its glyph keeps the output it was pinned with.
            val names = rows.associate { PREFIX + it.id to it }
            val renamed = sm.pinnedShortcuts.mapNotNull { p -> names[p.id]?.takeIf { it.name != p.shortLabel.toString() } }
            if (renamed.isNotEmpty()) sm.updateShortcuts(renamed.map { info(ctx, it) })
        }.onFailure { android.util.Log.w("PluginShortcuts", "sync failed", it) }
    }

    /** The launcher can pin a shortcut ("Add to home screen" is offered). */
    fun canPin(ctx: Context): Boolean = ctx.getSystemService(ShortcutManager::class.java)?.isRequestPinShortcutSupported == true

    /** Opens the launcher's "Add to home screen" dialog for [r]. */
    fun pin(ctx: Context, r: PluginRow): Boolean =
        runCatching { ctx.getSystemService(ShortcutManager::class.java).requestPinShortcut(info(ctx, r), null) }.getOrDefault(false)

    /** Tells the launcher plugin [id] was used (its own ranking of shortcuts). */
    fun used(ctx: Context, id: String) {
        runCatching { ctx.getSystemService(ShortcutManager::class.java)?.reportShortcutUsed(PREFIX + id) }
    }

    fun info(ctx: Context, r: PluginRow, rank: Int = 0): ShortcutInfo = ShortcutInfo.Builder(ctx, PREFIX + r.id)
        .setShortLabel(r.name)
        .setLongLabel(r.name)
        .setIcon(icon(ctx, r))
        .setIntent(PluginTrampolineActivity.intent(ctx, r.id))
        .setRank(rank)
        .build()

    /** The list's look: the output's glyph on the plugin's colour, as an adaptive icon (108dp, glyph in the safe zone). */
    internal fun icon(ctx: Context, r: PluginRow): Icon {
        val d = ctx.resources.displayMetrics.density
        val size = (108 * d).toInt()
        val (bg, fg) = PluginsActivity.colors(Tokens.LIGHT, r)
        val b = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val c = Canvas(b).apply { drawColor(bg) }
        val g = (40 * d).toInt()
        // The glyph is a nicety: a colour-only icon beats no shortcut.
        runCatching { ctx.getDrawable(PluginsActivity.iconFor(r.sink)) }.getOrNull()?.mutate()?.apply {
            setTint(fg)
            setBounds((size - g) / 2, (size - g) / 2, (size + g) / 2, (size + g) / 2)
            draw(c)
        }
        return Icon.createWithAdaptiveBitmap(b)
    }
}
